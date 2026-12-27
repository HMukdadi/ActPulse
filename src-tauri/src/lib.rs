pub mod accounts;
pub mod auth;
pub mod commands;
pub mod cost_store;
pub mod domain;
pub mod engine;
pub mod files;
pub mod github;
pub mod merge_watch;
pub mod merging;
pub mod notices;
pub mod ports;
pub mod ready_watch;
pub mod settings;
pub mod shell;
pub mod watch;

use crate::ports::{HistorySource, PullSource, RunnerSource, UsageSource};
use crate::watch::Watch;
use crate::accounts::Accounts;
use crate::auth::{SystemGh, SystemVault};
use crate::domain::accounts::Account;
use crate::domain::link::{self, Link};
use crate::domain::model::RunKey;
use crate::github::router::{GitHubApi, Router};
use crate::commands::{AppState, View};
use crate::engine::{refused, Connection, Engine, Snapshot};
use crate::github::client::GitHubClient;
use crate::ports::{AccountApi, RunSource, SettingsStore, TokenStore, TokenVault, WorkflowStarter};
use crate::cost_store::JsonCosts;
use crate::domain::costs::Sources;
use crate::merge_watch::MergeWatch;
use crate::merging::Merging;
use crate::ready_watch::ReadyWatch;
use crate::settings::JsonSettings;
use crate::shell::links::{step, Inbox, Step};
use crate::shell::notify::{spend_code, ToastNotifier};
use crate::shell::{tray, updates, window::{apply_theme, show_main}, SystemClock};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};
use tauri::{AppHandle, Emitter, Manager, WindowEvent};
use tokio::sync::Notify;

const API: &str = "https://api.github.com";
const HIDDEN: &str = "--tray";
const RUNNERS_EVERY: Duration = Duration::from_secs(5 * 60);
const PULLS_EVERY: Duration = Duration::from_secs(2 * 60);
/// Until the check loop has carried over the accounts there is nothing to ask.
const UNTIL_ACCOUNTS: Duration = Duration::from_secs(10);

/// Whether to open the window at launch. A restart after an update repeats the old
/// arguments, so `SHOW` wins over `HIDDEN`.
fn opens_window(args: &[String]) -> bool {
    let has = |wanted: &str| args.iter().any(|a| a == wanted);
    has(updates::SHOW) || !has(HIDDEN)
}

/// The link this start came with. A restart after an update repeats the old arguments, so
/// a link in those is not new.
fn asked_link(args: &[String]) -> Option<Link> {
    if args.iter().any(|a| a == updates::SHOW) { None } else { link::in_args(args) }
}

/// A click while the app runs, or while it is still starting.
fn arrive(app: &AppHandle, link: Link) {
    if let Some(link) = app.state::<Inbox>().arrive(link) {
        follow(app, link, false);
    }
}

/// Does what a clicked notification asks. `started`: the click came before the app had started.
fn follow(app: &AppHandle, link: Link, started: bool) {
    let settings = app.state::<AppState>().settings.clone();
    match step(link, |run, code| spend_code(settings.as_ref(), run, code)) {
        Step::ShowWindow => show_main(app),
        Step::ShowInsights => ask(app, View::Insights),
        Step::ShowPulls => ask(app, View::Pulls),
        Step::ShowRun(run) => ask(app, View::Run { run, problem: None }),
        Step::Rerun { repo, run } => {
            tauri::async_runtime::spawn(rerun(app.clone(), repo, run, started));
        }
    }
}

/// Opens the run if GitHub refused, to say why, or if the click also `started` the app.
async fn rerun(app: AppHandle, repo: String, run: RunKey, started: bool) {
    let state = app.state::<AppState>();
    let refusal = state.engine.control().rerun_failed(&repo, run.0).await.err();
    if started || refusal.is_some() {
        let problem = refusal.map(|error| format!("Re-run not started: {}", refused(error)));
        ask(&app, View::Run { run, problem });
    }
    state.hurry();
}

/// Opens the main window at a view. The window takes the view when it is ready for it.
fn ask(app: &AppHandle, view: View) {
    *app.state::<AppState>().asked.lock().unwrap() = Some(view);
    let _ = app.emit("view-asked", ());
    show_main(app);
}

#[cfg_attr(mobile, tauri::mobile_entry_point)]
pub fn run() {
    tauri::Builder::default()
        .manage(Inbox::default())
        // First, so a second launch hands over before anything else starts.
        .plugin(tauri_plugin_single_instance::init(|app, args, _| arrive(app, asked_link(&args).unwrap_or(Link::Open))))
        .plugin(tauri_plugin_autostart::init(tauri_plugin_autostart::MacosLauncher::LaunchAgent, Some(vec![HIDDEN])))
        .plugin(tauri_plugin_clipboard_manager::init())
        .plugin(tauri_plugin_opener::init())
        .plugin(tauri_plugin_positioner::init())
        .plugin(tauri_plugin_updater::Builder::new().build())
        .invoke_handler(tauri::generate_handler![
            updates::check_update,
            updates::install_update,
            updates::updated_from,
            updates::news_seen,
            commands::get_snapshot,
            commands::take_view,
            commands::links_work,
            commands::refresh,
            commands::rerun,
            commands::cancel,
            commands::failed_log,
            commands::run_log,
            commands::save_log,
            commands::copy_error,
            commands::run_targets,
            commands::startable,
            commands::start_workflow,
            commands::dismiss,
            commands::pause_notifications,
            commands::ring_when_done,
            commands::list_repos,
            commands::list_pulls,
            commands::merge_way,
            commands::merge_pull,
            commands::merge_later,
            commands::cancel_merge,
            commands::list_minutes,
            commands::list_runners,
            commands::list_trends,
            commands::list_costs,
            commands::get_settings,
            commands::save_settings,
            commands::list_accounts,
            commands::gh_logins,
            commands::add_account,
            commands::sign_in_again,
            commands::remove_account,
            commands::open_url,
            commands::show_main_window,
        ])
        .on_window_event(|window, event| match event {
            // Closing only hides: the app keeps watching from the tray.
            WindowEvent::CloseRequested { api, .. } => {
                api.prevent_close();
                let _ = window.hide();
            }
            WindowEvent::Focused(false) if window.label() == "tray" => {
                tray::note_blur();
                let _ = window.hide();
            }
            _ => {}
        })
        .setup(|app| {
            let handle = app.handle().clone();
            start(&handle)?;
            let args: Vec<String> = std::env::args().collect();
            if opens_window(&args) {
                show_main(&handle);
            }
            for link in asked_link(&args).into_iter().chain(app.state::<Inbox>().open()) {
                follow(&handle, link, true);
            }
            Ok(())
        })
        .run(tauri::generate_context!())
        .expect("error while running tauri application");
}

/// Builds the adapters, connects them and starts checking.
fn start(app: &AppHandle) -> Result<(), Box<dyn std::error::Error>> {
    let settings: Arc<dyn SettingsStore> =
        Arc::new(JsonSettings::new(app.path().app_config_dir()?.join("settings.json")));
    apply_theme(app, settings.load().theme);
    // A new user has not seen another version.
    if settings.load().is_new() {
        updates::note_version(app, settings.as_ref());
    }
    let vault: Arc<dyn TokenVault> = Arc::new(SystemVault);
    let tokens = vault.clone();
    let router = Arc::new(Router::new(
        settings.clone(),
        Box::new(move |account: &Account| Arc::new(GitHubClient::new(API.into(), tokens.for_account(account))) as Arc<dyn GitHubApi>),
    ));
    let probe = Box::new(|token: Arc<dyn TokenStore>| Arc::new(GitHubClient::new(API.into(), token)) as Arc<dyn AccountApi>);
    let accounts = Arc::new(Accounts::new(settings.clone(), vault, Arc::new(SystemGh), probe));
    let source: Arc<dyn RunSource> = router.clone();
    let starter: Arc<dyn WorkflowStarter> = router.clone();
    let pulls: Arc<dyn PullSource> = router.clone();
    let usage: Arc<dyn UsageSource> = router.clone();
    let runners: Arc<dyn RunnerSource> = router.clone();
    let clicked = app.clone();
    let on_click = Arc::new(move |link| arrive(&clicked, link));
    let notifier = Arc::new(ToastNotifier::new(app.config().identifier.clone(), settings.clone(), on_click));
    let watch = Watch::new(usage.clone(), runners.clone(), Arc::new(SystemClock), notifier.clone(), settings.clone());
    let ready = Arc::new(ReadyWatch::new(pulls.clone(), Arc::new(SystemClock), notifier.clone(), settings.clone()));
    let merging = Arc::new(Merging::new(pulls.clone(), router.clone()));
    let merges = Arc::new(MergeWatch::new(merging.clone(), pulls.clone(), Arc::new(SystemClock), notifier.clone(), settings.clone()));
    let engine = Arc::new(Engine::new(source.clone(), router.clone(), Arc::new(SystemClock), notifier, settings.clone()));

    let history: Arc<dyn HistorySource> = router.clone();
    let store = Arc::new(JsonCosts(app.path().app_config_dir()?.join("costs.json")));
    let costs = Sources { jobs: router.clone(), usage: usage.clone(), store };

    app.manage(AppState { engine, source, starter, pulls, ready, merging, merges, usage, runners, history, trends: Default::default(), costs, known_costs: Default::default(), last_minutes: Default::default(), last_runners: Default::default(), accounts, router, settings, latest: Mutex::new(None), asked: Mutex::new(None), wake: Notify::new(), hurry_until: Mutex::new(None) });
    tray::create(app)?;
    tauri::async_runtime::spawn(check_forever(app.clone()));
    tauri::async_runtime::spawn(watch_forever(app.clone(), watch));
    tauri::async_runtime::spawn(watch_pulls_forever(app.clone()));
    Ok(())
}

async fn check_forever(app: AppHandle) {
    let state = app.state::<AppState>();
    // Whether someone asked for this check, rather than the clock.
    let mut forced = true;
    loop {
        // Carries over the login of 0.2.0; tried again while GitHub's command line cannot answer.
        state.accounts.migrate().await;
        let (mut snapshot, delay) = state.engine.check(forced).await;
        let connection = snapshot.connection.clone();
        publish(&app, &snapshot);
        // Shown first, so the screen does not wait for the failing steps to be looked up.
        if state.engine.add_failed_steps(&mut snapshot).await {
            publish(&app, &snapshot);
        }
        if connection == Connection::Ok {
            state.accounts.fill_logins(&snapshot.healthy()).await;
        }
        // Signed out means waiting for a command to wake the loop, not for time to pass.
        // Never hurry past a request limit or while there is no connection.
        let hurried = state.hurry_until.lock().unwrap().is_some_and(|until| Instant::now() < until)
            && connection == Connection::Ok;
        let longest = if hurried { 15 } else { 24 * 60 * 60 };
        let wait = delay.min(Duration::from_secs(longest));
        forced = tokio::select! {
            _ = state.wake.notified() => true,
            _ = tokio::time::sleep(wait) => hurried,
        };
    }
}

async fn watch_forever(app: AppHandle, watch: Watch) {
    let state = app.state::<AppState>();
    let mut minutes_due: Option<Instant> = None;
    loop {
        if state.settings.load().accounts.is_some() {
            watch.check_runners().await;
            if minutes_due.is_none_or(|due| Instant::now() >= due) {
                let wait = watch.check_minutes().await;
                minutes_due = Some(Instant::now() + wait);
            }
        }
        let wait = if minutes_due.is_none() { UNTIL_ACCOUNTS } else { RUNNERS_EVERY };
        tokio::time::sleep(wait).await;
    }
}

async fn watch_pulls_forever(app: AppHandle) {
    let state = app.state::<AppState>();
    loop {
        let known = state.settings.load().accounts.is_some();
        if known {
            if state.merges.check().await {
                state.hurry();
                let _ = app.emit("pulls-changed", ());
            }
            state.ready.check().await;
        }
        tokio::time::sleep(if known { PULLS_EVERY } else { UNTIL_ACCOUNTS }).await;
    }
}

fn publish(app: &AppHandle, snapshot: &Snapshot) {
    let waiting = snapshot.runs.iter().filter(|r| r.needs_you).count();
    // Never while the lock below is held: this waits for the main thread, which may want the lock.
    tray::set_count(app, waiting, snapshot.watching());
    show(app, Some(snapshot.clone()));
}

/// Shows this snapshot, or the last one again, with the pause and the bells as they are now.
/// One lock for all of it, so that an older list or bell cannot come last.
pub(crate) fn show(app: &AppHandle, newer: Option<Snapshot>) {
    let state = app.state::<AppState>();
    let mut latest = state.latest.lock().unwrap();
    if newer.is_some() {
        *latest = newer;
    }
    let Some(snapshot) = latest.as_mut() else { return };
    let settings = state.settings.load();
    snapshot.paused_until = settings.paused_until.filter(|until| *until > chrono::Utc::now());
    snapshot.mark_bells(&settings.bells);
    let _ = app.emit("snapshot-updated", &*snapshot);
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_link_opens_the_window_but_not_again_after_an_update() {
        let args = |list: &[&str]| list.iter().map(|a| a.to_string()).collect::<Vec<_>>();
        let started = args(&["app", "actpulse://insights"]);
        assert!(opens_window(&started));
        assert_eq!(asked_link(&started), Some(Link::Insights));
        assert_eq!(asked_link(&args(&["app", "actpulse://insights", updates::SHOW])), None);
        assert_eq!(asked_link(&args(&["app"])), None);
    }

    #[test]
    fn a_view_reads_as_the_screens_expect() {
        let json = |view| serde_json::to_string(&view).unwrap();
        assert_eq!(json(commands::View::Run { run: (7, 2), problem: None }), r#"{"kind":"run","run":[7,2],"problem":null}"#);
        assert_eq!(json(commands::View::Insights), r#"{"kind":"insights"}"#);
        assert_eq!(json(commands::View::Pulls), r#"{"kind":"pulls"}"#);
    }

    #[test]
    fn an_update_from_a_tray_start_comes_back_with_its_window() {
        let args = |list: &[&str]| list.iter().map(|a| a.to_string()).collect::<Vec<_>>();
        assert!(opens_window(&args(&["app"])));
        assert!(!opens_window(&args(&["app", HIDDEN])));
        assert!(opens_window(&args(&["app", HIDDEN, updates::SHOW])));
    }
}
