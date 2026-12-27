use actions_monitor_lib::domain::accounts::{Account, Source};
use actions_monitor_lib::domain::link::Link;
use actions_monitor_lib::domain::model::*;
use actions_monitor_lib::domain::settings::Settings;
use actions_monitor_lib::engine::{Connection, Engine, Problem};
use actions_monitor_lib::ports::*;
use async_trait::async_trait;
use chrono::{DateTime, Duration as Span, NaiveTime, TimeZone, Utc};
use std::collections::HashMap;
use std::sync::{Arc, Mutex};
use std::time::Duration;

fn now() -> DateTime<Utc> {
    Utc.with_ymd_and_hms(2026, 12, 22, 12, 0, 0).unwrap()
}

fn run(repo: &str, id: u64, conclusion: Conclusion, mins_ago: i64) -> Run {
    let at = now() - Span::minutes(mins_ago);
    Run {
        id, attempt: 1, repo: repo.into(), workflow_id: 1, workflow: "CI".into(), branch: "main".into(),
        status: RunStatus::Completed, conclusion: Some(conclusion), commit_message: "fix login".into(),
        head_sha: String::new(), tree: String::new(), event: String::new(), actor: "me".into(), url: String::new(), created_at: at, started_at: at, updated_at: at,
    }
}

#[derive(Default)]
struct GitHub {
    answers: Mutex<HashMap<String, Result<Vec<Run>, ApiError>>>,
    asked: Mutex<Vec<String>>,
    job_requests: Mutex<Vec<u64>>,
    remaining: Mutex<HashMap<String, u32>>,
    /// Runs asked for by themselves, and what GitHub says; NotFound if nothing is set.
    singles: Mutex<HashMap<u64, Result<Run, ApiError>>>,
    single_requests: Mutex<Vec<u64>>,
    /// The jobs of these runs; any other run has one job that failed at "Run tests".
    jobs: Mutex<HashMap<u64, Result<Vec<Job>, ApiError>>>,
    /// Why jobs were not started, and how often that was asked.
    reason: Mutex<Option<String>>,
    reason_requests: Mutex<u32>,
    /// Happens while such a run is being asked for.
    meanwhile: Mutex<Option<Box<dyn FnOnce() + Send>>>,
}

impl GitHub {
    fn answer(&self, repo: &str, answer: Result<Vec<Run>, ApiError>) {
        self.answers.lock().unwrap().insert(repo.into(), answer);
    }
}

#[async_trait]
impl RunSource for GitHub {
    async fn runs(&self, repo: &str) -> Result<Fetched<Vec<Run>>, ApiError> {
        self.asked.lock().unwrap().push(repo.into());
        let data = self.answers.lock().unwrap().get(repo).cloned().unwrap_or(Ok(vec![]))?;
        let remaining = self.remaining.lock().unwrap().get(repo).copied().unwrap_or(5000);
        Ok(Fetched { data, remaining, reset: now() + Span::hours(1) })
    }
    async fn run(&self, _: &str, run_id: u64) -> Result<Run, ApiError> {
        self.single_requests.lock().unwrap().push(run_id);
        if let Some(act) = self.meanwhile.lock().unwrap().take() { act() }
        self.singles.lock().unwrap().get(&run_id).cloned().unwrap_or(Err(ApiError::NotFound))
    }
    async fn jobs(&self, _: &str, run_id: u64) -> Result<Vec<Job>, ApiError> {
        self.job_requests.lock().unwrap().push(run_id);
        if let Some(jobs) = self.jobs.lock().unwrap().get(&run_id).cloned() { return jobs }
        Ok(vec![Job { id: 1, name: "test".into(), failed: true, failed_step: Some("Run tests".into()), ran: true }])
    }
    async fn job_log(&self, _: &str, _: u64) -> Result<String, ApiError> { Ok(String::new()) }
    async fn refusal(&self, _: &str, _: u64) -> Result<Option<String>, ApiError> {
        *self.reason_requests.lock().unwrap() += 1;
        Ok(self.reason.lock().unwrap().clone())
    }
}

#[async_trait]
impl RunControl for GitHub {
    async fn rerun_failed(&self, _: &str, _: u64) -> Result<(), ApiError> { Ok(()) }
    async fn rerun_all(&self, _: &str, _: u64) -> Result<(), ApiError> { Ok(()) }
    async fn cancel(&self, _: &str, _: u64) -> Result<(), ApiError> { Ok(()) }
}

/// Stands at noon until a test moves it.
#[derive(Default)]
struct TestClock {
    seconds_later: Mutex<i64>,
}
impl TestClock {
    fn pass(&self, seconds: i64) { *self.seconds_later.lock().unwrap() += seconds }
}
impl Clock for TestClock {
    fn now(&self) -> DateTime<Utc> { now() + Span::seconds(*self.seconds_later.lock().unwrap()) }
    fn local_time(&self) -> NaiveTime {
        NaiveTime::from_hms_opt(12, 0, 0).unwrap() + Span::seconds(*self.seconds_later.lock().unwrap())
    }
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
    engine: Engine,
}

impl World {
    async fn sync(&self) -> (actions_monitor_lib::engine::Snapshot, Duration) {
        self.engine.sync().await
    }
}

fn world_with(settings: Arc<Memory>) -> World {
    let github = Arc::new(GitHub::default());
    let toasts = Arc::new(Toasts::default());
    let clock = Arc::new(TestClock::default());
    let engine = Engine::new(github.clone(), github.clone(), clock.clone(), toasts.clone(), settings.clone());
    World { github, toasts, settings, clock, engine }
}

fn account(id: &str, login: &str) -> Account {
    Account { id: id.into(), login: login.into(), source: Source::Token }
}

/// (repo, account id); accounts `a1` is `me`, `a2` is `work`.
fn world_of(repos: &[(&str, &str)]) -> World {
    let settings = Arc::new(Memory::default());
    {
        let mut s = settings.0.lock().unwrap();
        s.accounts = Some(vec![account("a1", "me"), account("a2", "work")]);
        s.watched = repos.iter().map(|r| r.0.to_string()).collect();
        s.owners = repos.iter().map(|r| (r.0.into(), r.1.into())).collect();
    }
    world_with(settings)
}

fn world(watched: &[&str]) -> World {
    world_of(&watched.iter().map(|repo| (*repo, "a1")).collect::<Vec<_>>())
}

fn watch(w: &World, repo: &str, account: &str) {
    let mut s = w.settings.0.lock().unwrap();
    s.watched.push(repo.into());
    s.owners.insert(repo.into(), account.into());
}

fn problem(snapshot: &actions_monitor_lib::engine::Snapshot, account: &str) -> Option<Problem> {
    snapshot.accounts.iter().find(|a| a.id == account).and_then(|a| a.problem.clone())
}

fn count(toasts: &Toasts) -> usize {
    toasts.0.lock().unwrap().len()
}

#[tokio::test]
async fn syncs_only_watched_repos() {
    let w = world(&["me/a"]);
    w.github.answer("me/a", Ok(vec![run("me/a", 1, Conclusion::Failure, 5)]));
    let (snapshot, delay) = w.sync().await;
    assert_eq!(*w.github.asked.lock().unwrap(), ["me/a"]);
    assert_eq!(snapshot.connection, Connection::Ok);
    assert!(snapshot.runs[0].needs_you);
    assert_eq!(snapshot.runs[0].streak.count, 1);
    assert_eq!(delay, Duration::from_secs(60));
}

#[tokio::test]
async fn no_watched_repos_says_so() {
    assert_eq!(world(&[]).engine.sync().await.0.connection, Connection::NoRepos);
}

#[tokio::test]
async fn a_refused_account_is_not_asked_about_its_other_repos() {
    let w = world(&["me/a", "me/b"]);
    w.github.answer("me/a", Err(ApiError::Unauthorized));
    let (snapshot, delay) = w.sync().await;
    assert_eq!((snapshot.connection.clone(), delay), (Connection::Ok, Duration::MAX));
    assert_eq!(problem(&snapshot, "a1"), Some(Problem::SignIn));
    assert_eq!(*w.github.asked.lock().unwrap(), ["me/a"]);
}

#[tokio::test]
async fn offline_keeps_last_runs() {
    let w = world(&["me/a"]);
    w.github.answer("me/a", Ok(vec![run("me/a", 1, Conclusion::Success, 5)]));
    w.sync().await;
    w.github.answer("me/a", Err(ApiError::Offline));
    let (snapshot, _) = w.sync().await;
    assert_eq!(snapshot.connection, Connection::Offline);
    assert_eq!(snapshot.runs.len(), 1);
}

#[tokio::test]
async fn rate_limited_waits_until_reset() {
    let w = world(&["me/a"]);
    let reset = now() + Span::minutes(10);
    w.github.answer("me/a", Err(ApiError::RateLimited { reset }));
    let (snapshot, delay) = w.sync().await;
    assert_eq!(problem(&snapshot, "a1"), Some(Problem::RateLimited { until: reset }));
    assert_eq!(delay, Duration::from_secs(600));
}

#[tokio::test]
async fn not_found_repo_is_reported_and_others_still_load() {
    let w = world(&["me/gone", "me/a"]);
    w.github.answer("me/gone", Err(ApiError::NotFound));
    w.github.answer("me/a", Ok(vec![run("me/a", 1, Conclusion::Success, 5)]));
    let (snapshot, _) = w.sync().await;
    assert_eq!(snapshot.runs.len(), 1);
    assert_eq!(snapshot.repo_errors[0].repo, "me/gone");
}

#[tokio::test]
async fn notifies_through_the_port_with_run_key() {
    let w = world(&["me/a"]);
    w.sync().await;
    w.github.answer("me/a", Ok(vec![run("me/a", 9, Conclusion::Failure, 1)]));
    w.sync().await;
    w.sync().await;
    let toasts = w.toasts.0.lock().unwrap();
    assert_eq!(toasts.len(), 1);
    assert_eq!(toasts[0].title, "CI failed on me/a");
    assert_eq!(toasts[0].body, "main: fix login");
    assert_eq!(toasts[0].open, Link::Run((9, 1)));
    assert_eq!(toasts[0].rerun, Some(("me/a".into(), (9, 1))));
}

#[tokio::test]
async fn ledger_survives_restart() {
    let w = world(&["me/a"]);
    w.sync().await;
    w.github.answer("me/a", Ok(vec![run("me/a", 9, Conclusion::Failure, 1)]));
    w.sync().await;

    let restarted = world_with(w.settings.clone());
    restarted.github.answer("me/a", Ok(vec![run("me/a", 9, Conclusion::Failure, 1)]));
    restarted.sync().await;
    assert_eq!(count(&restarted.toasts), 0);
}

#[tokio::test]
async fn newly_watched_repo_is_silent_on_first_sync() {
    let w = world(&["me/a"]);
    w.sync().await;
    watch(&w, "me/b", "a1");
    w.github.answer("me/b", Ok(vec![run("me/b", 2, Conclusion::Failure, 1)]));
    w.sync().await;
    assert_eq!(count(&w.toasts), 0);
}

#[tokio::test]
async fn needs_you_runs_carry_the_failed_step_asked_for_once() {
    let w = world(&["me/a"]);
    w.github.answer("me/a", Ok(vec![run("me/a", 2, Conclusion::Failure, 1), run("me/a", 1, Conclusion::Success, 9)]));
    w.sync().await;
    let (snapshot, _) = w.sync().await;
    assert_eq!(snapshot.runs[0].failed_step.as_deref(), Some("Run tests"));
    assert_eq!(snapshot.runs[1].failed_step, None);
    assert_eq!(*w.github.job_requests.lock().unwrap(), [2]);
}

#[tokio::test]
async fn a_revoked_token_tells_the_user_once() {
    let w = world(&["me/a"]);
    w.sync().await;
    w.github.answer("me/a", Err(ApiError::Unauthorized));
    w.sync().await;
    w.sync().await;
    let toasts = w.toasts.0.lock().unwrap();
    assert_eq!(toasts.len(), 1);
    assert_eq!(toasts[0].title, "me: signed out of GitHub");
}

#[tokio::test]
async fn no_accounts_is_signed_out() {
    let w = world(&["me/a"]);
    w.settings.0.lock().unwrap().accounts = Some(Vec::new());
    let (snapshot, delay) = w.sync().await;
    assert_eq!((snapshot.connection, delay), (Connection::SignedOut, Duration::MAX));
    assert_eq!(count(&w.toasts), 0);
    assert!(w.github.asked.lock().unwrap().is_empty());
    // Not yet carried over from 0.2.0: look again soon.
    w.settings.0.lock().unwrap().accounts = None;
    assert_eq!(w.sync().await.1, Duration::from_secs(60));
}

#[tokio::test]
async fn a_token_that_could_not_be_read_is_tried_again() {
    let w = world(&["me/a"]);
    w.github.answer("me/a", Err(ApiError::NoToken));
    let (snapshot, delay) = w.sync().await;
    assert_eq!((problem(&snapshot, "a1"), delay), (Some(Problem::SignIn), Duration::from_secs(60)));
    w.sync().await;
    assert_eq!(w.github.asked.lock().unwrap().len(), 2);
}

#[tokio::test]
async fn a_failure_pushed_off_the_newest_page_still_needs_you() {
    let w = world(&["me/a"]);
    w.github.answer("me/a", Ok(vec![run("me/a", 1, Conclusion::Failure, 30)]));
    w.sync().await;
    let other = Run { workflow_id: 2, ..run("me/a", 2, Conclusion::Success, 1) };
    w.github.answer("me/a", Ok(vec![other.clone()]));
    let (snapshot, _) = w.sync().await;
    assert!(snapshot.runs.iter().any(|v| v.run.id == 1 && v.needs_you));
    w.github.answer("me/a", Ok(vec![run("me/a", 3, Conclusion::Success, 0), other]));
    let (snapshot, _) = w.sync().await;
    assert!(snapshot.runs.iter().all(|v| v.run.id != 1 && !v.needs_you));
}

#[tokio::test]
async fn one_refused_account_does_not_stop_the_others() {
    let w = world_of(&[("me/a", "a1"), ("work/b", "a2")]);
    w.sync().await;
    w.github.answer("me/a", Err(ApiError::Unauthorized));
    w.github.answer("work/b", Ok(vec![run("work/b", 3, Conclusion::Failure, 1)]));
    let (snapshot, delay) = w.sync().await;
    w.sync().await;
    assert_eq!((problem(&snapshot, "a1"), problem(&snapshot, "a2"), delay), (Some(Problem::SignIn), None, Duration::from_secs(60)));
    let titles: Vec<String> = w.toasts.0.lock().unwrap().iter().map(|n| n.title.clone()).collect();
    assert_eq!(titles.len(), 2);
    assert!(titles.contains(&"me: signed out of GitHub".to_string()) && titles.contains(&"CI failed on work/b".to_string()));
}

#[tokio::test]
async fn a_limited_account_waits_alone() {
    let w = world_of(&[("me/a", "a1"), ("work/b", "a2")]);
    w.github.answer("me/a", Err(ApiError::RateLimited { reset: now() + Span::minutes(10) }));
    w.sync().await;
    w.github.asked.lock().unwrap().clear();
    let (snapshot, delay) = w.sync().await;
    assert_eq!(*w.github.asked.lock().unwrap(), ["work/b"]);
    assert!(matches!(problem(&snapshot, "a1"), Some(Problem::RateLimited { .. })));
    assert_eq!(delay, Duration::from_secs(60));
}

#[tokio::test]
async fn all_refused_waits_for_a_sign_in() {
    let w = world_of(&[("me/a", "a1"), ("work/b", "a2")]);
    w.github.answer("me/a", Err(ApiError::Unauthorized));
    w.github.answer("work/b", Err(ApiError::Unauthorized));
    assert_eq!(w.sync().await.1, Duration::MAX);
    w.github.asked.lock().unwrap().clear();
    let (snapshot, _) = w.sync().await;
    assert!(w.github.asked.lock().unwrap().is_empty());
    assert_eq!(snapshot.accounts.iter().filter(|a| a.problem == Some(Problem::SignIn)).count(), 2);
    w.engine.retry("a1").await;
    w.sync().await;
    assert_eq!(*w.github.asked.lock().unwrap(), ["me/a"]);
}

#[tokio::test]
async fn a_repo_without_an_account_is_reported() {
    let w = world_of(&[("old/c", "gone"), ("me/a", "a1")]);
    let (snapshot, _) = w.sync().await;
    assert_eq!(snapshot.repo_errors[0].repo, "old/c");
    assert_eq!(*w.github.asked.lock().unwrap(), ["me/a"]);
}

#[tokio::test]
async fn an_account_paused_for_lack_of_requests_says_so() {
    let w = world_of(&[("me/a", "a1"), ("work/b", "a2")]);
    w.github.remaining.lock().unwrap().insert("me/a".into(), 40);
    let (snapshot, _) = w.sync().await;
    assert_eq!(problem(&snapshot, "a1"), Some(Problem::RateLimited { until: now() + Span::hours(1) }));
    assert_eq!(snapshot.healthy(), ["a2"]);
}

#[tokio::test]
async fn watching_means_at_least_one_account_is_being_checked() {
    let w = world_of(&[("me/a", "a1"), ("work/b", "a2")]);
    w.github.answer("me/a", Err(ApiError::Unauthorized));
    assert!(w.sync().await.0.watching());
    w.github.answer("work/b", Err(ApiError::Unauthorized));
    assert!(!w.sync().await.0.watching());
}

fn asked(w: &World) -> Vec<String> {
    let mut asked = std::mem::take(&mut *w.github.asked.lock().unwrap());
    asked.sort();
    asked
}

#[tokio::test]
async fn each_account_is_asked_again_at_its_own_pace() {
    let w = world_of(&[("me/a", "a1"), ("work/b", "a2")]);
    let going = Run { status: RunStatus::InProgress, conclusion: None, ..run("me/a", 1, Conclusion::Other, 1) };
    w.github.answer("me/a", Ok(vec![going]));
    assert_eq!(w.sync().await.1, Duration::from_secs(15));
    asked(&w);
    w.clock.pass(16);
    let (_, delay) = w.engine.tick().await;
    assert_eq!(asked(&w), ["me/a"]);
    assert_eq!(delay, Duration::from_secs(15));
    // A check someone asked for takes everyone along.
    w.sync().await;
    assert_eq!(asked(&w), ["me/a", "work/b"]);
}

#[tokio::test]
async fn a_resting_accounts_repo_error_stays() {
    let w = world(&["me/gone"]);
    w.github.answer("me/gone", Err(ApiError::NotFound));
    w.sync().await;
    assert_eq!(w.engine.tick().await.0.repo_errors.len(), 1);
}

#[tokio::test]
async fn being_offline_does_not_count_as_having_checked() {
    let w = world(&["me/a"]);
    w.github.answer("me/a", Err(ApiError::Offline));
    w.sync().await;
    asked(&w);
    w.engine.tick().await;
    assert_eq!(asked(&w), ["me/a"]);
}

#[tokio::test]
async fn a_sign_out_during_quiet_hours_is_told_when_they_end() {
    let w = world(&["me/a"]);
    let time = |h| NaiveTime::from_hms_opt(h, 0, 0).unwrap();
    w.settings.0.lock().unwrap().quiet = Some(actions_monitor_lib::domain::quiet::QuietHours { start: time(11), end: time(13) });
    w.github.answer("me/a", Err(ApiError::Unauthorized));
    assert_eq!(w.sync().await.1, Duration::from_secs(3600));
    assert_eq!(count(&w.toasts), 0);
    w.clock.pass(3600);
    assert_eq!(w.engine.tick().await.1, Duration::MAX);
    assert_eq!(count(&w.toasts), 1);
}

#[tokio::test]
async fn a_passed_limit_is_no_longer_reported_even_if_the_repo_then_fails() {
    let w = world(&["me/a"]);
    w.github.answer("me/a", Err(ApiError::RateLimited { reset: now() + Span::seconds(60) }));
    w.sync().await;
    w.clock.pass(61);
    w.github.answer("me/a", Err(ApiError::NotFound));
    assert_eq!(problem(&w.sync().await.0, "a1"), None);
}

#[tokio::test]
async fn runs_are_shown_before_failed_steps_are_looked_up() {
    let w = world(&["me/a"]);
    w.github.answer("me/a", Ok(vec![run("me/a", 1, Conclusion::Failure, 5)]));
    let (mut snapshot, _) = w.engine.check(true).await;
    assert_eq!((snapshot.runs[0].failed_step.clone(), w.github.job_requests.lock().unwrap().len()), (None, 0));
    assert!(w.engine.add_failed_steps(&mut snapshot).await);
    assert_eq!(snapshot.runs[0].failed_step.as_deref(), Some("Run tests"));
    // Known names are in the first answer from then on.
    let (mut again, _) = w.engine.check(true).await;
    assert_eq!(again.runs[0].failed_step.as_deref(), Some("Run tests"));
    assert!(!w.engine.add_failed_steps(&mut again).await);
}

#[tokio::test]
async fn a_token_source_that_is_not_answering_is_not_a_sign_out() {
    let w = world(&["me/a"]);
    w.github.answer("me/a", Err(ApiError::Other("The GitHub command line is not answering yet.".into())));
    let (snapshot, delay) = w.sync().await;
    assert_eq!((problem(&snapshot, "a1"), count(&w.toasts)), (None, 0));
    assert!(delay < Duration::MAX && !snapshot.watching());
    // A definite answer afterwards is still announced.
    w.github.answer("me/a", Err(ApiError::NoToken));
    w.sync().await;
    w.sync().await;
    assert_eq!(count(&w.toasts), 1);
}

#[tokio::test]
async fn a_pause_silences_alerts_until_it_ends() {
    let w = world(&["me/a"]);
    w.sync().await;
    w.settings.0.lock().unwrap().paused_until = Some(now() + Span::hours(1));
    w.github.answer("me/a", Ok(vec![run("me/a", 1, Conclusion::Failure, 1)]));
    let (snapshot, _) = w.sync().await;
    assert_eq!((count(&w.toasts), snapshot.paused_until), (0, Some(now() + Span::hours(1))));

    w.clock.pass(3601);
    let mut next = run("me/a", 2, Conclusion::Failure, 0);
    next.workflow_id = 2;
    w.github.answer("me/a", Ok(vec![next, run("me/a", 1, Conclusion::Failure, 1)]));
    let (snapshot, _) = w.sync().await;
    assert_eq!((count(&w.toasts), snapshot.paused_until), (1, None));
}

#[tokio::test]
async fn a_sign_out_during_a_pause_is_told_when_it_ends() {
    let w = world(&["me/a"]);
    w.settings.0.lock().unwrap().paused_until = Some(now() + Span::seconds(30));
    w.github.answer("me/a", Err(ApiError::Unauthorized));
    assert_eq!(w.sync().await.1, Duration::from_secs(30));
    assert_eq!(count(&w.toasts), 0);
    w.clock.pass(30);
    w.sync().await;
    assert_eq!(count(&w.toasts), 1);
}

fn under_way(repo: &str, id: u64, mins_ago: i64) -> Run {
    Run { status: RunStatus::InProgress, conclusion: None, ..run(repo, id, Conclusion::Other, mins_ago) }
}

fn ring(settings: &Memory, repo: &str, id: u64) {
    settings.0.lock().unwrap().bells.set(id, repo, true);
}

fn titles(w: &World) -> Vec<String> {
    w.toasts.0.lock().unwrap().iter().map(|n| n.title.clone()).collect()
}

/// `me/a`, checked once with run 1 under way and its bell on.
async fn belled() -> World {
    let w = world(&["me/a"]);
    w.github.answer("me/a", Ok(vec![under_way("me/a", 1, 5)]));
    w.sync().await;
    ring(&w.settings, "me/a", 1);
    w
}

#[tokio::test]
async fn a_belled_run_is_told_once_when_it_ends() {
    let w = belled().await;
    let (snapshot, _) = w.sync().await;
    assert!(snapshot.runs[0].belled && titles(&w).is_empty());
    w.github.answer("me/a", Ok(vec![run("me/a", 1, Conclusion::Success, 5)]));
    let (snapshot, _) = w.sync().await;
    w.sync().await;
    assert_eq!(titles(&w), ["CI passed on me/a"]);
    assert!(!snapshot.runs[0].belled && !w.settings.load().bells.has(1));
}

#[tokio::test]
async fn a_belled_failure_gives_one_notification() {
    let w = belled().await;
    w.github.answer("me/a", Ok(vec![run("me/a", 1, Conclusion::Failure, 5)]));
    w.sync().await;
    w.sync().await;
    assert_eq!(titles(&w), ["CI failed on me/a"]);
    assert_eq!(w.toasts.0.lock().unwrap()[0].rerun, Some(("me/a".into(), (1, 1))));
}

#[tokio::test]
async fn a_bell_rings_for_a_muted_repo() {
    let w = belled().await;
    w.settings.0.lock().unwrap().mutes.repos.insert("me/a".into());
    w.github.answer("me/a", Ok(vec![run("me/a", 1, Conclusion::Failure, 5)]));
    w.sync().await;
    assert_eq!(titles(&w), ["CI failed on me/a"]);
}

#[tokio::test]
async fn a_bell_waits_out_a_pause() {
    let w = belled().await;
    w.settings.0.lock().unwrap().paused_until = Some(now() + Span::hours(1));
    w.github.answer("me/a", Ok(vec![run("me/a", 1, Conclusion::Failure, 5)]));
    w.sync().await;
    assert!(titles(&w).is_empty());
    w.clock.pass(3601);
    w.sync().await;
    w.sync().await;
    assert_eq!(titles(&w), ["CI failed on me/a"]);
}

#[tokio::test]
async fn a_belled_run_off_the_first_page_is_asked_for() {
    let w = belled().await;
    w.github.answer("me/a", Ok(vec![run("me/a", 2, Conclusion::Success, 1)]));
    w.github.singles.lock().unwrap().insert(1, Err(ApiError::Offline));
    w.sync().await;
    assert!(titles(&w).is_empty() && w.settings.load().bells.has(1));
    w.github.singles.lock().unwrap().insert(1, Ok(run("me/a", 1, Conclusion::Success, 5)));
    w.sync().await;
    assert_eq!(titles(&w), ["CI passed on me/a"]);
}

#[tokio::test]
async fn a_belled_run_that_is_gone_is_forgotten() {
    let w = belled().await;
    w.github.answer("me/a", Ok(vec![]));
    w.sync().await;
    w.sync().await;
    assert_eq!(*w.github.single_requests.lock().unwrap(), [1]);
    assert!(titles(&w).is_empty() && !w.settings.load().bells.has(1));
}

#[tokio::test]
async fn no_run_is_asked_for_by_itself_without_a_bell() {
    let w = belled().await;
    w.settings.0.lock().unwrap().bells.set(1, "me/a", false);
    w.github.answer("me/a", Ok(vec![]));
    w.sync().await;
    assert!(w.github.single_requests.lock().unwrap().is_empty());
}

#[tokio::test]
async fn a_bell_pressed_during_a_check_is_kept() {
    let w = belled().await;
    w.github.answer("me/a", Ok(vec![under_way("me/a", 2, 1)]));
    w.github.singles.lock().unwrap().insert(1, Ok(run("me/a", 1, Conclusion::Success, 5)));
    let settings = w.settings.clone();
    *w.github.meanwhile.lock().unwrap() = Some(Box::new(move || ring(&settings, "me/a", 2)));
    w.sync().await;
    let bells = w.settings.load().bells;
    assert_eq!((bells.has(1), bells.has(2)), (false, true));
}

const LONGER: &str = "CI is taking longer than usual";

#[tokio::test]
async fn a_slow_run_is_told_once_and_marked() {
    let w = world(&["me/a"]);
    w.github.answer("me/a", Ok(vec![under_way("me/a", 1, 50)]));
    assert!(!w.sync().await.0.runs[0].slow);
    w.clock.pass(11 * 60);
    assert!(w.sync().await.0.runs[0].slow);
    w.sync().await;
    assert_eq!(titles(&w), [LONGER]);
    w.github.answer("me/a", Ok(vec![run("me/a", 1, Conclusion::Success, 50)]));
    assert!(!w.sync().await.0.runs[0].slow);
    assert!(w.settings.load().ledger.told_slow.is_empty());
}

#[tokio::test]
async fn a_slow_run_is_told_after_a_pause_if_it_still_runs() {
    let w = world(&["me/a"]);
    w.settings.0.lock().unwrap().paused_until = Some(now() + Span::hours(1));
    w.github.answer("me/a", Ok(vec![under_way("me/a", 1, 90)]));
    assert!(w.sync().await.0.runs[0].slow);
    assert!(titles(&w).is_empty());
    w.clock.pass(3601);
    w.sync().await;
    assert_eq!(titles(&w), [LONGER]);
}

#[tokio::test]
async fn a_run_does_not_become_slow_while_offline() {
    let w = world(&["me/a"]);
    w.github.answer("me/a", Ok(vec![under_way("me/a", 1, 5)]));
    w.sync().await;
    w.github.answer("me/a", Err(ApiError::Offline));
    w.clock.pass(3 * 3600);
    assert!(!w.sync().await.0.runs[0].slow);
    assert!(titles(&w).is_empty());
}

#[tokio::test]
async fn several_slow_runs_make_one_notification() {
    let w = world(&["me/a"]);
    w.github.answer("me/a", Ok((1..=3).map(|id| under_way("me/a", id, 90)).collect()));
    w.sync().await;
    assert_eq!(titles(&w), ["3 runs are taking longer than usual"]);
    assert_eq!(w.toasts.0.lock().unwrap()[0].open, Link::Open);
}

#[tokio::test]
async fn a_restart_does_not_tell_again() {
    let w = world(&["me/a"]);
    w.github.answer("me/a", Ok(vec![under_way("me/a", 1, 90)]));
    w.sync().await;
    let restarted = world_with(w.settings.clone());
    restarted.github.answer("me/a", Ok(vec![under_way("me/a", 1, 90)]));
    assert!(restarted.sync().await.0.runs[0].slow);
    assert!(titles(&restarted).is_empty());
}

#[tokio::test]
async fn a_queued_run_is_said_to_wait() {
    let w = world(&["me/a"]);
    let queued = Run { status: RunStatus::Queued, ..under_way("me/a", 1, 90) };
    w.github.answer("me/a", Ok(vec![Run { status: RunStatus::Waiting, ..queued.clone() }]));
    w.sync().await;
    // Approved just now, so its own waiting starts here.
    w.github.answer("me/a", Ok(vec![queued]));
    w.sync().await;
    assert!(titles(&w).is_empty());
    w.clock.pass(3700);
    w.sync().await;
    assert_eq!(titles(&w), ["CI has not started yet"]);
}

#[tokio::test]
async fn runs_that_pile_up_behind_a_stopped_runner_make_one_notification() {
    let w = world(&["me/a"]);
    let queued = |id: u64| Run { status: RunStatus::Queued, ..under_way("me/a", id, 60 - 2 * id as i64) };
    w.github.answer("me/a", Ok((1..=10).map(queued).collect()));
    for _ in 0..15 {
        w.sync().await;
        w.clock.pass(120);
    }
    assert_eq!(titles(&w), ["CI has not started yet"]);
    let (snapshot, _) = w.sync().await;
    assert!(snapshot.runs.iter().all(|v| v.slow));
    // One that runs and hangs is something else.
    let hung = under_way("me/a", 11, 90);
    w.github.answer("me/a", Ok((1..=10).map(queued).chain([hung]).collect()));
    w.sync().await;
    assert_eq!(titles(&w), ["CI has not started yet", LONGER]);
}

/// A full disk: nothing can be saved, but the app's own notes are kept.
struct Unsaved(Memory);
impl SettingsStore for Unsaved {
    fn load(&self) -> Settings { self.0.load() }
    fn update(&self, _: &mut dyn FnMut(&mut Settings)) -> anyhow::Result<()> { anyhow::bail!("disk full") }
    fn remember(&self, change: &mut dyn FnMut(&mut Settings)) -> bool { let _ = self.0.update(change); false }
}

#[tokio::test]
async fn nothing_is_told_twice_when_settings_cannot_be_saved() {
    let w = belled().await;
    let settings = Arc::new(Unsaved(Memory(Mutex::new(w.settings.load()))));
    let engine = Engine::new(w.github.clone(), w.github.clone(), w.clock.clone(), w.toasts.clone(), settings);
    let slow = Run { branch: "dev".into(), ..under_way("me/a", 2, 90) };
    let failed = Run { branch: "old".into(), ..run("me/a", 3, Conclusion::Failure, 5) };
    w.github.answer("me/a", Ok(vec![run("me/a", 1, Conclusion::Success, 5), slow, failed]));
    for _ in 0..3 { engine.sync().await; }
    assert_eq!(titles(&w), ["CI passed on me/a", "CI failed on me/a", LONGER]);
}

#[tokio::test]
async fn a_bell_pressed_during_a_look_up_tells_a_failure_once() {
    let w = belled().await;
    w.github.answer("me/a", Ok(vec![run("me/a", 2, Conclusion::Failure, 1)]));
    w.github.singles.lock().unwrap().insert(1, Ok(run("me/a", 1, Conclusion::Success, 5)));
    let settings = w.settings.clone();
    *w.github.meanwhile.lock().unwrap() = Some(Box::new(move || ring(&settings, "me/a", 2)));
    w.sync().await;
    w.sync().await;
    w.sync().await;
    assert_eq!(titles(&w), ["CI passed on me/a", "CI failed on me/a"]);
}

#[tokio::test]
async fn a_failure_found_by_look_up_is_followed_by_its_recovery() {
    let w = belled().await;
    w.github.answer("me/a", Ok(vec![]));
    w.github.singles.lock().unwrap().insert(1, Ok(run("me/a", 1, Conclusion::Failure, 5)));
    w.sync().await;
    w.github.answer("me/a", Ok(vec![run("me/a", 2, Conclusion::Success, 1)]));
    w.sync().await;
    assert_eq!(titles(&w), ["CI failed on me/a", "CI is passing again"]);
}

const LIMIT: &str = "The job was not started because recent account payments have failed or your spending limit needs to be increased.";

/// GitHub lists this run as failed, and never started its job.
fn refuse(w: &World, repo: &str, id: u64, mins_ago: i64) {
    let job = Job { id, name: "test".into(), failed: true, failed_step: None, ran: false };
    w.github.jobs.lock().unwrap().insert(id, Ok(vec![job]));
    *w.github.reason.lock().unwrap() = Some(LIMIT.into());
    w.github.answer(repo, Ok(vec![run(repo, id, Conclusion::Failure, mins_ago)]));
}

#[tokio::test]
async fn a_refused_run_is_told_and_marked_as_not_started() {
    let w = world(&["me/a"]);
    w.sync().await;
    refuse(&w, "me/a", 1, 5);
    let (snapshot, _) = w.sync().await;
    w.sync().await;
    assert_eq!(titles(&w), ["CI did not start on me/a"]);
    assert_eq!(snapshot.runs[0].refused.as_deref(), Some("payment problem or spending limit"));
    // Read once, however often it is shown.
    assert_eq!((w.github.job_requests.lock().unwrap().len(), *w.github.reason_requests.lock().unwrap()), (1, 1));
}

#[tokio::test]
async fn ten_refusals_in_two_repos_make_one_notification() {
    let w = world(&["me/a", "me/b"]);
    w.sync().await;
    for n in 1..=10 {
        refuse(&w, if n % 2 == 0 { "me/a" } else { "me/b" }, n as u64, 60 - n);
        w.sync().await;
    }
    assert_eq!(titles(&w), ["CI did not start on me/b"]);
}

#[tokio::test]
async fn a_refusal_after_a_pass_is_told_again() {
    let w = world(&["me/a"]);
    w.sync().await;
    refuse(&w, "me/a", 1, 9);
    w.sync().await;
    w.github.answer("me/a", Ok(vec![run("me/a", 2, Conclusion::Success, 5)]));
    w.sync().await;
    refuse(&w, "me/a", 3, 1);
    w.sync().await;
    assert_eq!(titles(&w), ["CI did not start on me/a", "CI is passing again", "CI did not start on me/a"]);
}

#[tokio::test]
async fn unreadable_jobs_still_give_the_failure() {
    let w = world(&["me/a"]);
    w.sync().await;
    w.github.jobs.lock().unwrap().insert(1, Err(ApiError::Offline));
    w.github.answer("me/a", Ok(vec![run("me/a", 1, Conclusion::Failure, 5)]));
    let (snapshot, _) = w.sync().await;
    assert_eq!(titles(&w), ["CI failed on me/a"]);
    assert_eq!(snapshot.runs[0].refused, None);
    // Tried again, so that the row can still say more.
    refuse(&w, "me/a", 1, 5);
    assert!(w.sync().await.0.runs[0].refused.is_some());
    assert_eq!(titles(&w).len(), 1);
}

#[tokio::test]
async fn a_belled_refusal_says_it_did_not_start_once() {
    let w = belled().await;
    w.settings.0.lock().unwrap().mutes.repos.insert("me/a".into());
    refuse(&w, "me/a", 1, 5);
    w.sync().await;
    w.sync().await;
    assert_eq!(titles(&w), ["CI did not start on me/a"]);
}

#[tokio::test]
async fn a_refusal_during_a_pause_is_only_marked() {
    let w = world(&["me/a"]);
    w.sync().await;
    w.settings.0.lock().unwrap().paused_until = Some(now() + Span::hours(1));
    refuse(&w, "me/a", 1, 5);
    let (snapshot, _) = w.sync().await;
    assert!(titles(&w).is_empty() && snapshot.runs[0].refused.is_some());
}

#[tokio::test]
async fn an_unrelated_pass_does_not_repeat_a_refusal() {
    let w = world(&["me/a", "me/free"]);
    w.sync().await;
    for n in 0..5 {
        // Free runs, here and in another repository, pass while the allowance is spent.
        w.github.answer("me/free", Ok(vec![Run { workflow_id: 3, ..run("me/free", 100 + n, Conclusion::Success, 50 - 2 * n as i64) }]));
        refuse(&w, "me/a", 1 + n, 51 - 2 * n as i64);
        let own_runner = Run { workflow_id: 2, workflow: "Deploy".into(), ..run("me/a", 200 + n, Conclusion::Success, 50 - 2 * n as i64) };
        let refused = run("me/a", 1 + n, Conclusion::Failure, 51 - 2 * n as i64);
        w.github.answer("me/a", Ok(vec![own_runner, refused]));
        w.sync().await;
    }
    assert_eq!(titles(&w), ["CI did not start on me/a"]);
}

#[tokio::test]
async fn older_and_dismissed_refusals_stay_marked() {
    let w = world(&["me/a"]);
    w.sync().await;
    refuse(&w, "me/a", 1, 9);
    w.sync().await;
    refuse(&w, "me/a", 2, 5);
    w.github.answer("me/a", Ok(vec![run("me/a", 2, Conclusion::Failure, 5), run("me/a", 1, Conclusion::Failure, 9)]));
    w.sync().await;
    w.settings.0.lock().unwrap().dismissed.insert((2, 1));
    let (snapshot, _) = w.sync().await;
    assert_eq!(snapshot.runs.iter().map(|r| (r.needs_you, r.refused.is_some())).collect::<Vec<_>>(), [(false, true), (false, true)]);
}

/// Refused runs 1 to `count`, each on its own branch.
fn refuse_branches(w: &World, count: u64) {
    let runs = (1..=count).map(|n| {
        refuse(w, "me/a", n, 5);
        Run { branch: format!("b{n}"), ..run("me/a", n, Conclusion::Failure, 5) }
    });
    let runs = runs.collect();
    w.github.answer("me/a", Ok(runs));
}

#[tokio::test]
async fn many_refusals_at_once_are_not_called_failures() {
    let w = world(&["me/a"]);
    w.sync().await;
    refuse_branches(&w, 14);
    w.sync().await;
    assert_eq!(titles(&w), ["14 runs did not start"]);
}

#[tokio::test]
async fn one_unreadable_run_does_not_hide_the_other_refusals() {
    let w = world(&["me/a"]);
    w.sync().await;
    refuse_branches(&w, 4);
    w.github.jobs.lock().unwrap().insert(4, Err(ApiError::Other("502".into())));
    w.sync().await;
    let mut told = titles(&w);
    told.sort();
    assert_eq!(told, ["3 runs did not start", "CI failed on me/a"]);
}

#[tokio::test]
async fn a_refusal_told_by_a_bell_is_not_told_again() {
    let w = belled().await;
    refuse(&w, "me/a", 1, 5);
    w.sync().await;
    refuse(&w, "me/a", 2, 1);
    w.sync().await;
    assert_eq!(titles(&w), ["CI did not start on me/a"]);
}

#[tokio::test]
async fn a_restart_marks_every_refusal_again() {
    let w = world(&["me/a"]);
    refuse(&w, "me/a", 1, 9);
    refuse(&w, "me/a", 2, 5);
    let failed = |id, mins_ago| run("me/a", id, Conclusion::Failure, mins_ago);
    w.github.answer("me/a", Ok(vec![failed(2, 5), failed(1, 9), failed(3, 20)]));
    w.sync().await;
    let again = Engine::new(w.github.clone(), w.github.clone(), w.clock.clone(), w.toasts.clone(), w.settings.clone());
    let (snapshot, _) = again.sync().await;
    let shown: Vec<_> = snapshot.runs.iter().map(|r| (r.run.id, r.refused.is_some(), r.failed_step.is_some())).collect();
    assert_eq!(shown, [(2, true, false), (1, true, false), (3, false, false)]);
}

#[tokio::test]
async fn at_most_thirty_failures_are_looked_up_at_a_time() {
    let w = world(&["me/a"]);
    w.github.answer("me/a", Ok((1..=40).map(|n| run("me/a", n, Conclusion::Failure, 100 - n as i64)).collect()));
    let asked = || w.github.job_requests.lock().unwrap().len();
    w.sync().await;
    assert_eq!(asked(), 30);
    w.sync().await;
    assert_eq!(asked(), 40);
}
