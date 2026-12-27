use actions_monitor_lib::domain::link::Link;
use actions_monitor_lib::domain::merge::{Target, Way};
use actions_monitor_lib::domain::model::*;
use actions_monitor_lib::domain::pulls::{Pull, PullState, Review, Standing, Verdict};
use actions_monitor_lib::domain::settings::Settings;
use actions_monitor_lib::merge_watch::MergeWatch;
use actions_monitor_lib::merging::Merging;
use actions_monitor_lib::ports::*;
use async_trait::async_trait;
use chrono::{DateTime, Duration, NaiveTime, TimeZone, Utc};
use std::sync::{Arc, Mutex};

fn noon() -> DateTime<Utc> {
    Utc.with_ymd_and_hms(2026, 12, 27, 12, 0, 0).unwrap()
}

fn run(conclusion: Option<Conclusion>, ended: DateTime<Utc>) -> Run {
    Run {
        id: 1, attempt: 1, repo: "me/app".into(), workflow_id: 1, workflow: "CI".into(), branch: "dev".into(), head_sha: String::new(), tree: String::new(),
        event: "push".into(), status: if conclusion.is_some() { RunStatus::Completed } else { RunStatus::InProgress }, conclusion,
        commit_message: String::new(), actor: String::new(), url: String::new(), created_at: noon(), started_at: noon(), updated_at: ended,
    }
}

type Hook = Box<dyn Fn() + Send + Sync>;

/// A pull request that can be merged, until a test changes it.
struct GitHub {
    state: Mutex<Result<PullState, ApiError>>,
    reviews: Mutex<Vec<Review>>,
    checks: Mutex<Vec<Run>>,
    /// The runs of the commit a merge made.
    after: Mutex<Vec<Run>>,
    /// GitHub does not answer about runs.
    offline: Mutex<bool>,
    /// Number 99 is not answered before this.
    gate: tokio::sync::Notify,
    answer: Mutex<Result<Option<String>, ApiError>>,
    merged: Mutex<Vec<(Target, Way)>>,
    /// Happens while the state is read, or a merge is sent.
    while_looking: Mutex<Option<Hook>>,
    while_merging: Mutex<Option<Hook>>,
}

#[async_trait]
impl PullSource for GitHub {
    async fn open_pulls(&self, _: &str) -> Result<Vec<Pull>, ApiError> { unreachable!() }
    async fn reviews(&self, _: &str, _: u64) -> Result<Vec<Review>, ApiError> { Ok(self.reviews.lock().unwrap().clone()) }
    async fn state(&self, _: &str, _: u64) -> Result<PullState, ApiError> {
        if let Some(hook) = self.while_looking.lock().unwrap().as_ref() { hook() }
        self.state.lock().unwrap().clone()
    }
    async fn runs_of(&self, _: &str, sha: &str) -> Result<Vec<Run>, ApiError> {
        if *self.offline.lock().unwrap() { return Err(ApiError::Offline); }
        Ok(if sha == "abc" { &self.checks } else { &self.after }.lock().unwrap().clone())
    }
}

#[async_trait]
impl Merger for GitHub {
    async fn way(&self, _: &str) -> Result<Way, ApiError> { Ok(Way::Squash) }
    async fn merge(&self, target: &Target, way: Way) -> Result<Option<String>, ApiError> {
        if let Some(hook) = self.while_merging.lock().unwrap().as_ref() { hook() }
        if target.number == 99 { self.gate.notified().await; }
        self.merged.lock().unwrap().push((target.clone(), way));
        self.answer.lock().unwrap().clone()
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
struct Memory {
    now: Mutex<Settings>,
    unwritable: Mutex<bool>,
}
impl SettingsStore for Memory {
    fn load(&self) -> Settings { self.now.lock().unwrap().clone() }
    fn update(&self, change: &mut dyn FnMut(&mut Settings)) -> anyhow::Result<()> {
        let mut changed = self.load();
        change(&mut changed);
        anyhow::ensure!(!*self.unwritable.lock().unwrap(), "the disk is full");
        *self.now.lock().unwrap() = changed;
        Ok(())
    }
    fn remember(&self, change: &mut dyn FnMut(&mut Settings)) -> bool {
        change(&mut self.now.lock().unwrap());
        !*self.unwritable.lock().unwrap()
    }
}

struct World {
    github: Arc<GitHub>,
    toasts: Arc<Toasts>,
    settings: Arc<Memory>,
    clock: Arc<TestClock>,
    merging: Arc<Merging>,
    watch: MergeWatch,
}

fn target() -> Target {
    Target { repo: "me/app".into(), number: 12, sha: "abc".into(), base: "main".into() }
}

fn passed() -> Vec<Run> {
    vec![run(Some(Conclusion::Success), noon())]
}

impl World {
    /// The checks have passed, and the user has agreed.
    fn new() -> World {
        let state = PullState { open: true, standing: Standing::Clean, head_sha: "abc".into(), base: "main".into() };
        let github = Arc::new(GitHub {
            state: Mutex::new(Ok(state)), reviews: Mutex::default(), checks: Mutex::new(passed()), after: Mutex::default(), offline: Mutex::default(), gate: Default::default(),
            answer: Mutex::new(Ok(Some("made".into()))), merged: Mutex::default(), while_looking: Mutex::default(), while_merging: Mutex::default(),
        });
        let (toasts, settings) = (Arc::new(Toasts::default()), Arc::new(Memory::default()));
        settings.now.lock().unwrap().watched = vec!["me/app".into()];
        let clock = Arc::new(TestClock(Mutex::new(noon())));
        let merging = Arc::new(Merging::new(github.clone(), github.clone()));
        let watch = MergeWatch::new(merging.clone(), github.clone(), clock.clone(), toasts.clone(), settings.clone());
        watch.wait_for(target(), Way::Squash).unwrap();
        World { github, toasts, settings, clock, merging, watch }
    }
    fn state(&self, change: impl FnOnce(&mut PullState)) {
        change(self.github.state.lock().unwrap().as_mut().unwrap());
    }
    fn later(&self, time: Duration) {
        *self.clock.0.lock().unwrap() += time;
    }
    /// What is told by one more check.
    async fn check(&self) -> Vec<(String, String)> {
        self.watch.check().await;
        self.toasts.0.lock().unwrap().drain(..).map(|n| (n.title, n.body)).collect()
    }
    fn merges(&self) -> usize {
        self.github.merged.lock().unwrap().len()
    }
    fn waits(&self) -> bool {
        !self.settings.load().waiting.is_empty()
    }
}

fn watcher(github: &Arc<GitHub>, clock: &Arc<TestClock>, toasts: &Arc<Toasts>, settings: &Arc<Memory>) -> MergeWatch {
    let merging = Arc::new(Merging::new(github.clone(), github.clone()));
    MergeWatch::new(merging, github.clone(), clock.clone(), toasts.clone(), settings.clone())
}

fn told(title: &str, body: &str) -> Vec<(String, String)> {
    vec![(title.into(), body.into())]
}
fn not_merged(why: &str) -> Vec<(String, String)> {
    told("app #12 was not merged", why)
}

#[tokio::test]
async fn merges_once_when_the_checks_pass() {
    let w = World::new();
    *w.github.checks.lock().unwrap() = vec![run(None, noon())];
    assert!(w.check().await.is_empty() && w.waits() && w.merges() == 0);
    *w.github.checks.lock().unwrap() = passed();
    assert_eq!(w.check().await, told("Merged app #12 into main", "Its checks passed."));
    assert_eq!(*w.github.merged.lock().unwrap(), [(target(), Way::Squash)]);
    w.check().await;
    assert!(w.merges() == 1 && !w.waits());
}

#[tokio::test]
async fn never_merges_after_the_limit() {
    let w = World::new();
    w.later(Duration::hours(3));
    assert_eq!(w.check().await, not_merged("Its checks took longer than 2 hours."));
    assert!(w.merges() == 0 && !w.waits());
}

#[tokio::test]
async fn a_computer_that_slept_during_the_look_does_not_merge() {
    let w = World::new();
    let clock = w.clock.clone();
    *w.github.while_looking.lock().unwrap() = Some(Box::new(move || *clock.0.lock().unwrap() = noon() + Duration::hours(9)));
    assert_eq!(w.check().await, not_merged("Its checks took longer than 2 hours."));
    assert_eq!(w.merges(), 0);
}

#[tokio::test]
async fn each_stop_is_told_once_and_forgotten() {
    type Change = fn(&World);
    let cases: [(Change, &str); 6] = [
        (|w| w.state(|s| s.open = false), "It was closed or merged on GitHub."),
        (|w| w.state(|s| s.head_sha = "new".into()), "It has changed since. Look at it again before merging."),
        (|w| w.state(|s| s.base = "release".into()), "It has changed since. Look at it again before merging."),
        (|w| w.state(|s| s.standing = Standing::Conflict), "It has a conflict."),
        (|w| w.github.reviews.lock().unwrap().push(Review { reviewer: "ann".into(), verdict: Verdict::ChangesRequested }), "Someone asked for changes."),
        (|w| *w.github.checks.lock().unwrap() = vec![run(Some(Conclusion::Failure), noon())], "Its checks have not all passed."),
    ];
    for (change, why) in cases {
        let w = World::new();
        change(&w);
        assert_eq!(w.check().await, not_merged(why));
        assert!(w.check().await.is_empty() && !w.waits() && w.merges() == 0);
    }
}

#[tokio::test]
async fn waits_while_github_cannot_be_reached() {
    for error in [ApiError::Offline, ApiError::RateLimited { reset: noon() }, ApiError::Other("GitHub answered 502".into())] {
        let w = World::new();
        *w.github.state.lock().unwrap() = Err(error);
        assert!(w.check().await.is_empty() && w.waits() && w.merges() == 0);
    }
}

#[tokio::test]
async fn a_refused_token_stops() {
    let w = World::new();
    *w.github.state.lock().unwrap() = Err(ApiError::Unauthorized);
    assert_eq!(w.check().await, not_merged("You are signed out. Sign in again."));
    assert!(!w.waits());
}

#[tokio::test]
async fn a_cancel_during_the_look_wins() {
    let w = World::new();
    let settings = w.settings.clone();
    *w.github.while_looking.lock().unwrap() = Some(Box::new(move || settings.now.lock().unwrap().waiting.clear()));
    assert!(w.check().await.is_empty());
    assert_eq!(w.merges(), 0);
}

#[tokio::test]
async fn cancelled_is_not_merged() {
    let w = World::new();
    assert_eq!(w.watch.cancel("me/app", 13), Ok(false));
    assert_eq!(w.watch.cancel("me/app", 12), Ok(true));
    assert!(w.check().await.is_empty() && w.merges() == 0);
    assert_eq!(w.watch.cancel("me/app", 12), Ok(false));
}

#[tokio::test]
async fn an_unclear_answer_is_not_tried_again() {
    let w = World::new();
    *w.github.answer.lock().unwrap() = Err(ApiError::Unclear);
    assert_eq!(w.check().await, told("app #12 may have been merged", "GitHub gave no clear answer. Look there before you try again."));
    w.check().await;
    watcher(&w.github, &w.clock, &w.toasts, &w.settings).check().await;
    assert_eq!(w.merges(), 1);
}

#[tokio::test]
async fn it_is_forgotten_before_it_is_sent() {
    let w = World::new();
    let (settings, seen) = (w.settings.clone(), Arc::new(Mutex::new(None)));
    let see = seen.clone();
    *w.github.while_merging.lock().unwrap() = Some(Box::new(move || *see.lock().unwrap() = Some(settings.load().waiting.len())));
    w.check().await;
    assert_eq!(*seen.lock().unwrap(), Some(0));
}

#[tokio::test]
async fn what_cannot_be_saved_as_sent_is_not_sent() {
    let w = World::new();
    *w.settings.unwritable.lock().unwrap() = true;
    assert!(w.check().await.is_empty() && w.merges() == 0 && w.waits());
    assert!(w.watch.wait_for(target(), Way::Squash).is_err());
    *w.settings.unwritable.lock().unwrap() = false;
    w.check().await;
    assert_eq!(w.merges(), 1);
}

#[tokio::test]
async fn quiet_hours_hold_back_only_the_words() {
    let w = World::new();
    w.settings.now.lock().unwrap().paused_until = Some(noon() + Duration::hours(1));
    assert!(w.check().await.is_empty() && w.merges() == 1);
    w.later(Duration::hours(1));
    assert_eq!(w.check().await, told("Merged app #12 into main", "Its checks passed."));
    assert!(w.check().await.is_empty());
}

#[tokio::test]
async fn an_unwatched_repository_is_dropped_silently() {
    let w = World::new();
    w.watch.follow(&target(), Some("made".into()));
    w.settings.now.lock().unwrap().watched.clear();
    assert!(w.check().await.is_empty() && w.merges() == 0 && !w.waits() && w.settings.load().followed.is_empty());
}

#[tokio::test]
async fn a_muted_repository_is_still_told() {
    let w = World::new();
    w.settings.now.lock().unwrap().mutes.repos.insert("me/app".into());
    assert_eq!(w.check().await.len(), 1);
}

#[tokio::test]
async fn agreeing_again_replaces_the_first() {
    let w = World::new();
    w.later(Duration::minutes(90));
    w.watch.wait_for(Target { sha: "new".into(), ..target() }, Way::Merge).unwrap();
    let waiting = w.settings.load().waiting;
    assert_eq!((waiting.len(), waiting[0].target.sha.as_str(), waiting[0].since), (1, "new", noon() + Duration::minutes(90)));
}

#[tokio::test]
async fn tells_once_when_it_is_through() {
    let w = World::new();
    w.check().await;
    *w.github.after.lock().unwrap() = vec![run(None, noon())];
    assert!(w.check().await.is_empty());
    *w.github.after.lock().unwrap() = vec![run(Some(Conclusion::Success), noon() + Duration::minutes(8))];
    w.later(Duration::minutes(12));
    w.watch.check().await;
    let notice = w.toasts.0.lock().unwrap().remove(0);
    assert_eq!((notice.title.as_str(), notice.body.as_str(), notice.open), ("app #12 is through", "CI passed.", Link::Run((1, 1))));
    assert!(w.check().await.is_empty() && w.settings.load().followed.is_empty());
}

#[tokio::test]
async fn a_merge_without_a_known_commit_is_not_followed() {
    let w = World::new();
    *w.github.answer.lock().unwrap() = Ok(None);
    w.check().await;
    assert!(w.merges() == 1 && w.settings.load().followed.is_empty());
}

#[tokio::test]
async fn a_cancel_that_cannot_be_saved_says_so_and_holds_meanwhile() {
    let w = World::new();
    *w.settings.unwritable.lock().unwrap() = true;
    assert_eq!(w.watch.cancel("me/app", 12), Err("Cancelled, but this could not be saved. It can come back if ActPulse restarts within 2 hours.".into()));
    *w.settings.unwritable.lock().unwrap() = false;
    assert!(w.check().await.is_empty() && w.merges() == 0);
}

#[tokio::test]
async fn looks_only_when_another_merge_is_over() {
    let w = World::new();
    let other = Target { number: 99, ..target() };
    let (_, told, ()) = tokio::join!(w.merging.merge(&other, Way::Squash), w.check(), async {
        // Asked for while the other one is still being merged.
        w.github.reviews.lock().unwrap().push(Review { reviewer: "ann".into(), verdict: Verdict::ChangesRequested });
        w.github.gate.notify_one();
    });
    assert_eq!(told, not_merged("Someone asked for changes."));
    assert_eq!(*w.github.merged.lock().unwrap(), [(other, Way::Squash)]);
}

#[tokio::test]
async fn a_repository_removed_during_the_look_is_not_merged() {
    let w = World::new();
    let settings = w.settings.clone();
    *w.github.while_looking.lock().unwrap() = Some(Box::new(move || settings.now.lock().unwrap().watched.clear()));
    assert!(w.check().await.is_empty());
    assert_eq!(w.merges(), 0);
}

#[tokio::test]
async fn a_night_without_connection_does_not_lose_the_news() {
    let w = World::new();
    w.check().await;
    *w.github.after.lock().unwrap() = vec![run(Some(Conclusion::Success), noon() + Duration::minutes(8))];
    *w.github.offline.lock().unwrap() = true;
    w.later(Duration::hours(15));
    assert!(w.check().await.is_empty());
    *w.github.offline.lock().unwrap() = false;
    assert_eq!(w.check().await, told("app #12 is through", "CI passed."));
}

#[tokio::test]
async fn gives_up_after_a_day_without_an_answer() {
    let w = World::new();
    w.check().await;
    *w.github.offline.lock().unwrap() = true;
    w.later(Duration::hours(24));
    assert!(w.check().await.is_empty() && w.settings.load().followed.is_empty());
}
