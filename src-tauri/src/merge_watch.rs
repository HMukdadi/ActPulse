//! Merges what the user agreed to once its checks pass, and tells when a merge is through.
use crate::domain::merge::{Target, Way};
use crate::domain::pulls::Pull;
use crate::domain::quiet::silence;
use crate::domain::through::{progress, unanswered, Followed, Progress};
use crate::domain::told::Told;
use crate::domain::waiting::{too_long, Step, Waiting, Why};
use crate::engine::explain;
use crate::merging::{Merging, Turn};
use crate::notices;
use crate::ports::{ApiError, Clock, Notifier, PullSource, SettingsStore};
use std::sync::Arc;

pub struct MergeWatch {
    merging: Arc<Merging>,
    pulls: Arc<dyn PullSource>,
    clock: Arc<dyn Clock>,
    notifier: Arc<dyn Notifier>,
    settings: Arc<dyn SettingsStore>,
}

impl MergeWatch {
    pub fn new(merging: Arc<Merging>, pulls: Arc<dyn PullSource>, clock: Arc<dyn Clock>, notifier: Arc<dyn Notifier>, settings: Arc<dyn SettingsStore>) -> Self {
        Self { merging, pulls, clock, notifier, settings }
    }

    /// Merges it once its checks pass. An earlier agreement about the same pull request is replaced.
    pub fn wait_for(&self, target: Target, way: Way) -> anyhow::Result<()> {
        let waiting = Waiting { target, way, since: self.clock.now() };
        self.settings.update(&mut |s| {
            s.waiting.retain(|w| !w.is_for(&waiting.target.repo, waiting.target.number));
            s.waiting.push(waiting.clone());
        })
    }

    /// False when there was nothing to cancel any more. An error when a restart can undo it.
    pub fn cancel(&self, repo: &str, number: u64) -> Result<bool, String> {
        let mut had = false;
        let saved = self.settings.remember(&mut |s| {
            had = s.waiting.iter().any(|w| w.is_for(repo, number));
            s.waiting.retain(|w| !w.is_for(repo, number));
        });
        if had && !saved {
            return Err("Cancelled, but this could not be saved. It can come back if ActPulse restarts within 2 hours.".into());
        }
        Ok(had)
    }

    /// Tells when everything this merge started has ended. `sha`: the commit it made.
    pub fn follow(&self, target: &Target, sha: Option<String>) {
        let Some(sha) = sha else { return };
        let followed = Followed { repo: target.repo.clone(), number: target.number, sha, since: self.clock.now() };
        self.settings.remember(&mut |s| s.followed.push(followed.clone()));
    }

    /// Whether this very commit is to be merged into this branch.
    pub fn is_waiting(&self, pull: &Pull) -> bool {
        self.settings.load().waiting.iter().any(|w| w.covers(pull))
    }

    /// One look at everything. True when a pull request is no longer waited for.
    pub async fn check(&self) -> bool {
        self.tell_held_back();
        self.drop_unwatched();
        let mut changed = false;
        for waiting in self.settings.load().waiting {
            changed |= self.advance(&waiting).await;
        }
        for followed in self.settings.load().followed {
            self.see(&followed).await;
        }
        changed
    }

    /// True when it is no longer waited for.
    async fn advance(&self, waiting: &Waiting) -> bool {
        // Before anything is asked: a computer that slept must not merge on waking.
        if too_long(waiting, self.clock.now()) {
            return self.stop(waiting, Why::TooLong.text());
        }
        let turn = self.merging.turn().await;
        match turn.look(&waiting.target).await {
            Ok(Step::Wait) => false,
            Ok(Step::Stop(why)) => self.stop(waiting, why.text()),
            // It may also have slept during the look.
            Ok(Step::Merge) if too_long(waiting, self.clock.now()) => self.stop(waiting, Why::TooLong.text()),
            Ok(Step::Merge) => self.merge(turn, waiting).await,
            Err(ApiError::Offline | ApiError::RateLimited { .. } | ApiError::Unclear | ApiError::Other(_)) => false,
            Err(error) => self.stop(waiting, &explain(error)),
        }
    }

    async fn merge(&self, turn: Turn<'_>, waiting: &Waiting) -> bool {
        // Saved as dealt with before it is sent, so that no restart can send it twice.
        if !self.take(waiting) {
            return false;
        }
        let target = &waiting.target;
        match turn.send(target, waiting.way).await {
            Ok(sha) => {
                self.follow(target, sha);
                self.tell(notices::merged(target));
            }
            Err(refusal) if refusal.unclear => self.tell(notices::perhaps_merged(target)),
            Err(refusal) => self.tell(notices::not_merged(target, &refusal.why)),
        }
        true
    }

    fn stop(&self, waiting: &Waiting, why: &str) -> bool {
        let taken = self.take(waiting);
        if taken {
            self.tell(notices::not_merged(&waiting.target, why));
        }
        taken
    }

    /// Ends an agreement. False when it was cancelled or its repository removed meanwhile, or when
    /// that cannot be saved.
    fn take(&self, waiting: &Waiting) -> bool {
        let mut had = false;
        let saved = self.settings.update(&mut |s| {
            had = s.waiting.contains(waiting) && s.watched.contains(&waiting.target.repo);
            s.waiting.retain(|w| w != waiting);
        });
        saved.is_ok() && had
    }

    async fn see(&self, followed: &Followed) {
        let runs = self.pulls.runs_of(&followed.repo, &followed.sha).await;
        let now = self.clock.now();
        let end = match runs {
            Ok(runs) => progress(followed, &runs, now),
            Err(_) if unanswered(followed, now) => Progress::Forget,
            Err(_) => Progress::Going,
        };
        if end == Progress::Going {
            return;
        }
        self.settings.remember(&mut |s| s.followed.retain(|f| f != followed));
        if let Progress::Through(summary) = end {
            self.tell(notices::through(followed, &summary));
        }
    }

    fn drop_unwatched(&self) {
        let settings = self.settings.load();
        let watched = |repo: &String| settings.watched.contains(repo);
        if settings.waiting.iter().all(|w| watched(&w.target.repo)) && settings.followed.iter().all(|f| watched(&f.repo)) {
            return;
        }
        self.settings.remember(&mut |s| {
            s.waiting.retain(|w| s.watched.contains(&w.target.repo));
            s.followed.retain(|f| s.watched.contains(&f.repo));
        });
    }

    /// Now, or when quiet hours or a pause have ended.
    fn tell(&self, told: Told) {
        if self.quiet() {
            self.settings.remember(&mut |s| s.untold.push(told.clone()));
        } else {
            self.notifier.notify(notices::of(told));
        }
    }

    fn tell_held_back(&self) {
        if self.settings.load().untold.is_empty() || self.quiet() {
            return;
        }
        let mut held = Vec::new();
        self.settings.remember(&mut |s| held = std::mem::take(&mut s.untold));
        held.into_iter().for_each(|told| self.notifier.notify(notices::of(told)));
    }

    fn quiet(&self) -> bool {
        let settings = self.settings.load();
        silence(settings.quiet.as_ref(), settings.paused_until, self.clock.now(), self.clock.local_time()).is_some()
    }
}
