use actions_monitor_lib::domain::link::Link;
use actions_monitor_lib::domain::merge::{Target, Way};
use actions_monitor_lib::domain::model::*;
use actions_monitor_lib::domain::pulls::{Pull, PullState, Review, Standing, Verdict};
use actions_monitor_lib::domain::settings::Settings;
use actions_monitor_lib::domain::waiting::Waiting;
use actions_monitor_lib::ports::*;
use actions_monitor_lib::ready_watch::ReadyWatch;
use async_trait::async_trait;
use chrono::{DateTime, Duration, NaiveTime, TimeZone, Utc};
use std::sync::{Arc, Mutex};

fn noon() -> DateTime<Utc> {
    Utc.with_ymd_and_hms(2026, 12, 22, 12, 0, 0).unwrap()
}

/// One open pull request and all that GitHub says about it.
#[derive(Clone)]
struct Entry {
    pull: Pull,
    clean: Result<bool, ApiError>,
    reviews: Vec<Review>,
    /// The conclusions of its runs; None for one under way.
    runs: Vec<Option<Conclusion>>,
}

fn entry(number: u64) -> Entry {
    Entry {
        pull: Pull {
            repo: "me/app".into(), number, title: "Add login".into(), author: "sam".into(), draft: false,
            head_sha: format!("sha{number}"), base: "main".into(), url: String::new(), updated_at: noon(),
        },
        clean: Ok(true),
        reviews: Vec::new(),
        runs: vec![Some(Conclusion::Success)],
    }
}

#[derive(Default)]
struct GitHub {
    open: Mutex<Vec<Entry>>,
    offline: Mutex<bool>,
    asked: Mutex<u32>,
}

impl GitHub {
    fn find(&self, wanted: impl Fn(&Pull) -> bool) -> Entry {
        *self.asked.lock().unwrap() += 1;
        self.open.lock().unwrap().iter().find(|e| wanted(&e.pull)).cloned().unwrap()
    }
}

#[async_trait]
impl PullSource for GitHub {
    async fn open_pulls(&self, repo: &str) -> Result<Vec<Pull>, ApiError> {
        if *self.offline.lock().unwrap() {
            return Err(ApiError::Offline);
        }
        Ok(self.open.lock().unwrap().iter().map(|e| e.pull.clone()).filter(|p| p.repo == repo).collect())
    }
    async fn reviews(&self, _: &str, number: u64) -> Result<Vec<Review>, ApiError> {
        Ok(self.find(|p| p.number == number).reviews)
    }
    async fn state(&self, _: &str, number: u64) -> Result<PullState, ApiError> {
        let Entry { pull, clean, .. } = self.find(|p| p.number == number);
        let standing = if clean? { Standing::Clean } else { Standing::Conflict };
        Ok(PullState { open: true, standing, head_sha: pull.head_sha, base: pull.base })
    }
    async fn runs_of(&self, repo: &str, sha: &str) -> Result<Vec<Run>, ApiError> {
        Ok(self.find(|p| p.head_sha == sha).runs.into_iter().map(|conclusion| Run {
            id: 1, attempt: 1, repo: repo.into(), workflow_id: 1, workflow: "CI".into(), branch: "dev".into(),
            status: if conclusion.is_some() { RunStatus::Completed } else { RunStatus::InProgress }, conclusion,
            commit_message: String::new(), head_sha: sha.into(), tree: String::new(), event: String::new(), actor: String::new(), url: String::new(),
            created_at: noon(), started_at: noon(), updated_at: noon(),
        }).collect())
    }
}

struct TestClock(Mutex<DateTime<Utc>>);
impl Clock for TestClock {
    fn now(&self) -> DateTime<Utc> { *self.0.lock().unwrap() }
    fn local_time(&self) -> NaiveTime { NaiveTime::from_hms_opt(12, 0, 0).unwrap() }
}

#[derive(Default)]
struct Toasts(Mutex<Vec<Notice>>);
impl Notifier for Toasts {
    fn notify(&self, notice: Notice) { self.0.lock().unwrap().push(notice) }
}

#[derive(Default)]
struct Memory(Mutex<Settings>);
impl SettingsStore for Memory {
    fn load(&self) -> Settings { self.0.lock().unwrap().clone() }
    fn update(&self, change: &mut dyn FnMut(&mut Settings)) -> anyhow::Result<()> {
        change(&mut self.0.lock().unwrap());
        Ok(())
    }
}

struct World {
    github: Arc<GitHub>,
    toasts: Arc<Toasts>,
    settings: Arc<Memory>,
    clock: Arc<TestClock>,
    watch: ReadyWatch,
}

impl World {
    fn new(open: Vec<Entry>) -> World {
        let github = Arc::new(GitHub { open: Mutex::new(open), ..GitHub::default() });
        let (toasts, settings) = (Arc::new(Toasts::default()), Arc::new(Memory::default()));
        settings.0.lock().unwrap().watched = vec!["me/app".into()];
        let clock = Arc::new(TestClock(Mutex::new(noon())));
        let watch = ReadyWatch::new(github.clone(), clock.clone(), toasts.clone(), settings.clone());
        World { github, toasts, settings, clock, watch }
    }
    fn change(&self, change: impl FnOnce(&mut Entry)) {
        change(&mut self.github.open.lock().unwrap()[0]);
    }
    /// The titles told by one more check.
    async fn check(&self) -> Vec<String> {
        self.watch.check().await;
        self.toasts.0.lock().unwrap().drain(..).map(|n| n.title).collect()
    }
    fn marked(&self) -> bool {
        self.watch.is_ready(&self.github.open.lock().unwrap()[0].pull)
    }
}

const READY: &str = "Ready to merge";

#[tokio::test]
async fn tells_once_when_it_becomes_ready() {
    let w = World::new(vec![Entry { runs: vec![Some(Conclusion::Success), None], ..entry(1) }]);
    assert!(w.check().await.is_empty() && !w.marked());
    w.change(|e| e.runs = vec![Some(Conclusion::Success)]);
    w.watch.check().await;
    assert_eq!(w.toasts.0.lock().unwrap()[0].open, Link::Pulls);
    assert!(w.marked());
    assert_eq!(w.check().await, [READY]);
    assert!(w.check().await.is_empty() && w.marked());
}

#[tokio::test]
async fn a_draft_a_conflict_or_requested_changes_is_not_ready() {
    let mut draft = entry(1);
    draft.pull.draft = true;
    let conflict = Entry { clean: Ok(false), ..entry(2) };
    let changes = Entry { reviews: vec![Review { reviewer: "ann".into(), verdict: Verdict::ChangesRequested }], ..entry(3) };
    let w = World::new(vec![draft, conflict, changes]);
    assert!(w.check().await.is_empty());
}

#[tokio::test]
async fn a_solved_conflict_is_noticed() {
    let w = World::new(vec![Entry { clean: Ok(false), ..entry(1) }]);
    assert!(w.check().await.is_empty());
    w.change(|e| e.clean = Ok(true));
    assert_eq!(w.check().await, [READY]);
    // A new one takes the mark away.
    w.change(|e| e.clean = Ok(false));
    assert!(w.check().await.is_empty() && !w.marked());
}

#[tokio::test]
async fn a_new_commit_without_checks_is_not_ready() {
    let w = World::new(vec![entry(1)]);
    w.check().await;
    w.change(|e| { e.pull.head_sha = "new".into(); e.runs.clear(); });
    assert!(w.check().await.is_empty() && !w.marked());
    w.change(|e| e.runs = vec![Some(Conclusion::Success)]);
    assert_eq!(w.check().await, [READY]);
}

#[tokio::test]
async fn two_at_once_make_one_notification() {
    let w = World::new(vec![entry(1), entry(2)]);
    assert_eq!(w.check().await, ["2 pull requests are ready to merge"]);
}

#[tokio::test]
async fn a_restart_does_not_tell_again() {
    let w = World::new(vec![entry(1)]);
    w.check().await;
    let again = ReadyWatch::new(w.github.clone(), w.clock.clone(), w.toasts.clone(), w.settings.clone());
    again.check().await;
    assert!(w.toasts.0.lock().unwrap().is_empty() && w.settings.load().told_ready.len() == 1);
}

#[tokio::test]
async fn told_after_a_pause_if_still_ready() {
    let w = World::new(vec![entry(1)]);
    w.settings.0.lock().unwrap().paused_until = Some(noon() + Duration::hours(1));
    assert!(w.check().await.is_empty() && w.marked());
    *w.clock.0.lock().unwrap() += Duration::hours(2);
    assert_eq!(w.check().await, [READY]);
}

#[tokio::test]
async fn offline_keeps_the_marks_and_tells_nothing() {
    let w = World::new(vec![entry(1)]);
    assert_eq!(w.check().await, [READY]);
    *w.github.offline.lock().unwrap() = true;
    assert!(w.check().await.is_empty() && w.marked());
    *w.github.offline.lock().unwrap() = false;
    // The connection goes while the pull request itself is being read.
    w.change(|e| e.clean = Err(ApiError::Offline));
    assert!(w.check().await.is_empty() && w.marked());
    w.change(|e| e.clean = Ok(true));
    assert!(w.check().await.is_empty() && w.marked());
}

#[tokio::test]
async fn only_the_newest_twenty_are_looked_at() {
    let w = World::new((1..=30).map(|n| Entry { clean: Ok(false), ..entry(n) }).collect());
    w.check().await;
    assert_eq!(*w.github.asked.lock().unwrap(), 20);
}

#[tokio::test]
async fn one_that_is_waited_for_is_not_told_as_ready() {
    let w = World::new(vec![entry(1)]);
    let target = Target { repo: "me/app".into(), number: 1, sha: "sha1".into(), base: "main".into() };
    w.settings.0.lock().unwrap().waiting = vec![Waiting { target, way: Way::Squash, since: noon() }];
    assert!(w.check().await.is_empty() && w.marked());
    // Cancelled, it is news.
    w.settings.0.lock().unwrap().waiting.clear();
    assert_eq!(w.check().await, [READY]);
}

#[tokio::test]
async fn a_full_list_does_not_forget() {
    let w = World::new(vec![entry(1)]);
    assert_eq!(w.check().await, [READY]);
    // Fifty newer ones push it off the list that GitHub gives.
    let newer: Vec<Entry> = (2..=51).map(|n| Entry { clean: Ok(false), ..entry(n) }).collect();
    *w.github.open.lock().unwrap() = newer.clone();
    assert!(w.check().await.is_empty());
    assert!(!w.watch.is_ready(&entry(1).pull));
    *w.github.open.lock().unwrap() = [vec![entry(1)], newer[..49].to_vec()].concat();
    assert!(w.check().await.is_empty() && w.marked());
}

#[tokio::test]
async fn one_that_closed_is_forgotten() {
    let w = World::new(vec![entry(1)]);
    w.check().await;
    w.github.open.lock().unwrap().clear();
    w.check().await;
    assert!(w.settings.load().told_ready.is_empty());
}
