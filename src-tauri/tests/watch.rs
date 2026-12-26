use actions_monitor_lib::domain::accounts::{Account, Source};
use actions_monitor_lib::domain::link::Link;
use actions_monitor_lib::domain::runners::Runner;
use actions_monitor_lib::domain::settings::Settings;
use actions_monitor_lib::domain::usage::UsageItem;
use actions_monitor_lib::ports::*;
use actions_monitor_lib::watch::Watch;
use async_trait::async_trait;
use chrono::{DateTime, Duration, NaiveTime, TimeZone, Utc};
use std::sync::{Arc, Mutex};

#[derive(Default)]
struct GitHub {
    minutes: Mutex<f64>,
    /// Dollars a minute.
    price: Mutex<f64>,
    usage_error: Mutex<Option<ApiError>>,
    offline: Mutex<bool>,
    broken: Mutex<bool>,
    asked: Mutex<u32>,
    refused: Mutex<bool>,
    runner_requests: Mutex<u32>,
}

#[async_trait]
impl UsageSource for GitHub {
    async fn usage(&self, account: &Account, _: i32, _: u32) -> Result<Vec<UsageItem>, ApiError> {
        *self.asked.lock().unwrap() += 1;
        if account.login == "away" {
            return Err(ApiError::Offline);
        }
        if let Some(error) = self.usage_error.lock().unwrap().clone() {
            return Err(error);
        }
        let quantity = *self.minutes.lock().unwrap();
        Ok(vec![UsageItem {
            product: "actions".into(), sku: "Actions Linux".into(), unit: "Minutes".into(),
            quantity, gross_amount: quantity * *self.price.lock().unwrap(), net_amount: 0.0, repo: None,
        }])
    }
}

#[async_trait]
impl RunnerSource for GitHub {
    async fn runners(&self, _: &str) -> Result<Vec<Runner>, ApiError> {
        *self.runner_requests.lock().unwrap() += 1;
        if *self.refused.lock().unwrap() {
            return Err(ApiError::Unauthorized);
        }
        if *self.broken.lock().unwrap() {
            return Err(ApiError::Offline);
        }
        let online = !*self.offline.lock().unwrap();
        Ok(vec![Runner { id: 1, name: "box".into(), os: "Linux".into(), online, busy: false }])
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
    watch: Watch,
}

impl World {
    fn titles(&self) -> Vec<String> {
        self.toasts.0.lock().unwrap().drain(..).map(|n| n.title).collect()
    }
    fn set(&self, change: impl FnOnce(&mut Settings)) {
        change(&mut self.settings.0.lock().unwrap());
    }
}

fn world(login: &str) -> World {
    let github = Arc::new(GitHub { price: Mutex::new(0.006), ..GitHub::default() });
    let toasts = Arc::new(Toasts::default());
    let settings = Arc::new(Memory::default());
    let clock = Arc::new(TestClock(Mutex::new(Utc.with_ymd_and_hms(2026, 12, 23, 12, 0, 0).unwrap())));
    {
        let mut s = settings.0.lock().unwrap();
        s.accounts = Some(vec![Account { id: "a1".into(), login: login.into(), source: Source::Token }]);
        s.watched = vec!["me/app".into()];
    }
    let watch = Watch::new(github.clone(), github.clone(), clock.clone(), toasts.clone(), settings.clone());
    World { github, toasts, settings, clock, watch }
}

#[tokio::test]
async fn an_offline_runner_is_told_once() {
    let w = world("me");
    w.watch.check_runners().await;
    *w.github.offline.lock().unwrap() = true;
    w.watch.check_runners().await;
    w.watch.check_runners().await;
    assert_eq!(w.titles(), ["box is offline"]);
}

#[tokio::test]
async fn a_failed_request_is_not_an_offline_runner() {
    let w = world("me");
    w.watch.check_runners().await;
    *w.github.broken.lock().unwrap() = true;
    w.watch.check_runners().await;
    assert!(w.titles().is_empty());
}

#[tokio::test]
async fn minutes_warn_once_a_month() {
    let w = world("me");
    *w.github.minutes.lock().unwrap() = 1700.0;
    w.watch.check_minutes().await;
    w.watch.check_minutes().await;
    assert_eq!(w.titles(), ["80% of your Actions allowance used"]);
    *w.github.minutes.lock().unwrap() = 2100.0;
    w.watch.check_minutes().await;
    assert_eq!(w.titles(), ["100% of your Actions allowance used"]);
    *w.clock.0.lock().unwrap() += Duration::days(20);
    w.watch.check_minutes().await;
    assert_eq!(w.titles(), ["100% of your Actions allowance used"]);
}

#[tokio::test]
async fn a_changed_allowance_warns_afresh() {
    let w = world("me");
    *w.github.minutes.lock().unwrap() = 1700.0;
    w.watch.check_minutes().await;
    w.set(|s| s.included_dollars = Some(18));
    w.watch.check_minutes().await;
    assert_eq!(w.titles().len(), 1);
    w.set(|s| s.included_dollars = Some(11));
    w.watch.check_minutes().await;
    assert_eq!(w.titles(), ["80% of your Actions allowance used"]);
}

#[tokio::test]
async fn nothing_is_recorded_while_paused() {
    let w = world("me");
    let until = w.clock.now() + Duration::hours(1);
    w.watch.check_runners().await;
    w.set(|s| s.paused_until = Some(until));
    *w.github.offline.lock().unwrap() = true;
    *w.github.minutes.lock().unwrap() = 1700.0;
    w.watch.check_runners().await;
    w.watch.check_minutes().await;
    assert!(w.titles().is_empty());
    *w.clock.0.lock().unwrap() += Duration::hours(2);
    w.watch.check_runners().await;
    w.watch.check_minutes().await;
    assert_eq!(w.titles(), ["box is offline", "80% of your Actions allowance used"]);
}

#[tokio::test]
async fn no_request_for_an_empty_login() {
    let w = world("");
    w.watch.check_minutes().await;
    assert_eq!(*w.github.asked.lock().unwrap(), 0);
}

#[tokio::test]
async fn a_runner_that_died_around_a_restart_is_still_told() {
    let w = world("me");
    w.watch.check_runners().await;
    let again = Watch::new(w.github.clone(), w.github.clone(), w.clock.clone(), w.toasts.clone(), w.settings.clone());
    *w.github.offline.lock().unwrap() = true;
    again.check_runners().await;
    assert_eq!(w.titles(), ["box is offline"]);
}

// 4: a refused account is not asked again in the same round
#[tokio::test]
async fn a_refused_account_is_left_alone_for_the_round() {
    let w = world("me");
    w.set(|s| {
        s.watched = vec!["me/a".into(), "me/b".into()];
        s.owners = [("me/a", "a1"), ("me/b", "a1")].map(|(r, a)| (r.into(), a.into())).into();
    });
    *w.github.refused.lock().unwrap() = true;
    w.watch.check_runners().await;
    assert_eq!(*w.github.runner_requests.lock().unwrap(), 1);
}

#[tokio::test]
async fn dearer_minutes_warn_sooner() {
    let w = world("me");
    *w.github.price.lock().unwrap() = 0.010;
    *w.github.minutes.lock().unwrap() = 1000.0;
    w.watch.check_minutes().await;
    let told = w.toasts.0.lock().unwrap();
    assert_eq!(told[0].title, "80% of your Actions allowance used");
    assert_eq!(told[0].body, "me: $10.00 of $12 this month.");
    assert_eq!(told[0].open, Link::Insights);
}

impl World {
    /// Minutes until the allowance is to be checked again.
    async fn wait(&self) -> u64 {
        self.watch.check_minutes().await.as_secs() / 60
    }
    fn fail_usage(&self, error: ApiError) {
        *self.github.usage_error.lock().unwrap() = Some(error);
    }
}

#[tokio::test]
async fn an_answered_check_waits_an_hour() {
    assert_eq!(world("me").wait().await, 60);
}

#[tokio::test]
async fn a_failed_or_silent_check_waits_five_minutes() {
    let w = world("me");
    w.fail_usage(ApiError::Offline);
    assert_eq!(w.wait().await, 5);
    let w = world("me");
    let until = w.clock.now() + Duration::hours(3);
    w.set(|s| s.paused_until = Some(until));
    assert_eq!(w.wait().await, 5);
}

#[tokio::test]
async fn an_unknown_login_waits_five_minutes() {
    assert_eq!(world("").wait().await, 5);
}

#[tokio::test]
async fn a_limited_check_waits_for_github() {
    let w = world("me");
    w.fail_usage(ApiError::RateLimited { reset: w.clock.now() + Duration::minutes(40) });
    assert_eq!(w.wait().await, 40);
    w.fail_usage(ApiError::RateLimited { reset: w.clock.now() });
    assert_eq!(w.wait().await, 5);
}

#[tokio::test]
async fn another_account_does_not_shorten_the_wait_for_github() {
    let w = world("me");
    w.set(|s| s.accounts.as_mut().unwrap().push(Account { id: "a2".into(), login: "away".into(), source: Source::Token }));
    w.fail_usage(ApiError::RateLimited { reset: w.clock.now() + Duration::minutes(40) });
    assert_eq!(w.wait().await, 40);
}

#[tokio::test]
async fn a_refusal_counts_as_an_answer() {
    for error in [ApiError::Forbidden, ApiError::NotFound, ApiError::Unauthorized] {
        let w = world("me");
        w.fail_usage(error);
        assert_eq!(w.wait().await, 60);
    }
}

#[tokio::test]
async fn a_wrong_clock_never_waits_more_than_an_hour() {
    let w = world("me");
    w.fail_usage(ApiError::RateLimited { reset: w.clock.now() + Duration::hours(5) });
    assert_eq!(w.wait().await, 60);
}
