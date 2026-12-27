//! Watches the open pull requests for the moment they can be merged.
use crate::domain::pulls::{review_of, Pull, ReviewState, Standing, LISTED};
use crate::domain::quiet::silence;
use crate::domain::ready::{checked, key, prune, untold, PullKey};
use crate::domain::resting::Resting;
use crate::notices;
use crate::ports::{ApiError, Clock, Notifier, PullSource, SettingsStore};
use std::collections::HashSet;
use std::sync::{Arc, Mutex};

/// Most pull requests looked into in one repository, newest first.
const LOOKS: usize = 20;

pub struct ReadyWatch {
    pulls: Arc<dyn PullSource>,
    clock: Arc<dyn Clock>,
    notifier: Arc<dyn Notifier>,
    settings: Arc<dyn SettingsStore>,
    /// Those that could be merged at the last look.
    marks: Mutex<HashSet<PullKey>>,
}

impl ReadyWatch {
    pub fn new(pulls: Arc<dyn PullSource>, clock: Arc<dyn Clock>, notifier: Arc<dyn Notifier>, settings: Arc<dyn SettingsStore>) -> Self {
        Self { pulls, clock, notifier, settings, marks: Mutex::default() }
    }

    pub fn is_ready(&self, pull: &Pull) -> bool {
        self.marks.lock().unwrap().contains(&key(pull))
    }

    /// Looks at the open pull requests of every watched repository, and tells of those that have
    /// become ready. What could not be read keeps its mark.
    pub async fn check(&self) {
        let settings = self.settings.load();
        let before = self.marks.lock().unwrap().clone();
        let mut resting = Resting::new(&settings.owners);
        let (mut answered, mut whole, mut open, mut ready) = (Vec::new(), Vec::new(), Vec::new(), Vec::new());
        let mut marks: HashSet<PullKey> = HashSet::new();
        for repo in &settings.watched {
            if resting.why(repo).is_some() {
                continue;
            }
            let Ok(pulls) = self.pulls.open_pulls(repo).await.inspect_err(|error| resting.note(repo, error)) else {
                continue;
            };
            for pull in pulls.iter().filter(|p| !p.draft).take(LOOKS) {
                let marked = before.contains(&key(pull));
                let found = match resting.why(repo) {
                    Some(error) => Err(error),
                    None => self.look(pull, marked).await.inspect_err(|error| resting.note(repo, error)),
                };
                if found == Ok(true) {
                    ready.push(pull.clone());
                }
                if found == Ok(true) || (found.is_err() && marked) {
                    marks.insert(key(pull));
                }
            }
            answered.push(repo.clone());
            // One missing from a full list may still be open.
            if pulls.len() < LISTED {
                whole.push(repo.clone());
            }
            open.extend(pulls);
        }
        marks.extend(before.into_iter().filter(|(repo, ..)| settings.watched.contains(repo) && !answered.contains(repo)));
        *self.marks.lock().unwrap() = marks;

        // Read again: the requests took a while, and a pause may have begun.
        let settings = self.settings.load();
        let quiet = silence(settings.quiet.as_ref(), settings.paused_until, self.clock.now(), self.clock.local_time()).is_some();
        let mut told = settings.told_ready.clone();
        prune(&mut told, &settings.watched, &whole, &open);
        // Those get merged, and that is told.
        ready.retain(|pull| !settings.waiting.iter().any(|w| w.covers(pull)));
        let new = untold(&ready, &mut told, &settings.mutes, quiet);
        if told != settings.told_ready {
            self.settings.remember(&mut |s| s.told_ready = told.clone());
        }
        if let Some(notice) = notices::ready(&new) {
            self.notifier.notify(notice);
        }
    }

    /// `marked`: the runs of its commit had passed before. GitHub no longer calls it clean when
    /// one is run again.
    async fn look(&self, pull: &Pull, marked: bool) -> Result<bool, ApiError> {
        Ok(self.pulls.state(&pull.repo, pull.number).await?.standing == Standing::Clean
            && review_of(&self.pulls.reviews(&pull.repo, pull.number).await?) != ReviewState::ChangesRequested
            && (marked || checked(&self.pulls.runs_of(&pull.repo, &pull.head_sha).await?)))
    }
}
