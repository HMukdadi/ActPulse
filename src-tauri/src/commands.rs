//! What the screens can ask for. The token goes in, never out.
use crate::domain::costs::{self, Costs};
use crate::domain::merge::{Target, Way};
use crate::domain::model::{Run, RunKey};
use crate::domain::pulls::{self, Pulls};
use crate::domain::last::Last;
use crate::domain::runners::{self, Runner, RunnerList};
use crate::domain::trends::{self, Trends};
use crate::domain::usage::{self, Minutes, MinutesReport};
use crate::ports::{HistorySource, RunnerSource, UsageSource};
use crate::ports::PullSource;
use chrono::{DateTime, Utc};
use crate::accounts::{Accounts, Listing};
use crate::domain::accounts::{display_names, Account, Source};
use crate::github::router::Router;
use crate::domain::alerts::Mutes;
use crate::domain::dispatch::{dispatch_inputs, Input, InputKind};
use crate::domain::logs::{ai_prompt, failed_excerpt, full_text, last_lines, log_file_name, JobLog, PromptContext};
use crate::domain::quiet::QuietHours;
use crate::engine::{refused, Engine, Snapshot};
use crate::ports::{ApiError, Branches, RunSource, SettingsStore, WorkflowStarter};
use crate::shell::scheme;
use crate::shell::window::show_main;
use serde::{Deserialize, Serialize};
use std::collections::HashMap;
use std::fs::OpenOptions;
use std::io::{ErrorKind, Write};
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};
use crate::domain::settings::Theme;
use crate::merge_watch::MergeWatch;
use crate::merging::Merging;
use crate::ready_watch::ReadyWatch;
use crate::shell::window::apply_theme;
use tauri::{AppHandle, Manager, State};
use tauri_plugin_autostart::ManagerExt;
use tauri_plugin_clipboard_manager::ClipboardExt;
use tauri_plugin_opener::OpenerExt;
use tokio::sync::Notify;

/// What a clicked notification asks to see.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase", tag = "kind")]
pub enum View {
    /// `problem`: why a re-run asked for did not start.
    Run { run: RunKey, problem: Option<String> },
    Insights,
    Pulls,
}

pub struct AppState {
    pub engine: Arc<Engine>,
    pub source: Arc<dyn RunSource>,
    pub starter: Arc<dyn WorkflowStarter>,
    pub pulls: Arc<dyn PullSource>,
    pub ready: Arc<ReadyWatch>,
    pub merging: Arc<Merging>,
    pub merges: Arc<MergeWatch>,
    pub usage: Arc<dyn UsageSource>,
    pub runners: Arc<dyn RunnerSource>,
    pub history: Arc<dyn HistorySource>,
    pub trends: tokio::sync::Mutex<trends::Kept>,
    pub costs: costs::Sources,
    pub known_costs: tokio::sync::Mutex<costs::Known>,
    pub last_minutes: tokio::sync::Mutex<Last<Minutes>>,
    pub last_runners: tokio::sync::Mutex<Last<Vec<Runner>>>,
    pub accounts: Arc<Accounts>,
    pub router: Arc<Router>,
    pub settings: Arc<dyn SettingsStore>,
    pub latest: Mutex<Option<Snapshot>>,
    /// What a clicked notification asked to see, until the main window takes it.
    pub asked: Mutex<Option<View>>,
    /// Wakes the check loop early.
    pub wake: Notify,
    /// Until then, check often: GitHub's list lags behind a re-run or cancel.
    pub hurry_until: Mutex<Option<Instant>>,
}

const HURRY: Duration = Duration::from_secs(2 * 60);

impl AppState {
    /// Check now, and keep checking often for a while.
    pub fn hurry(&self) {
        *self.hurry_until.lock().unwrap() = Some(Instant::now() + HURRY);
        self.wake.notify_one();
    }

    /// After an account's sign-in changed: nothing remembered about it still holds.
    async fn changed(&self, account_id: &str) {
        self.router.forget(account_id);
        self.engine.retry(account_id).await;
        self.wake.notify_one();
    }

    fn run(&self, repo: &str, run_id: u64) -> Option<Run> {
        let latest = self.latest.lock().unwrap();
        let found = latest.as_ref()?.runs.iter().find(|v| v.run.id == run_id && v.run.repo == repo)?;
        Some(found.run.clone())
    }

}

/// (job name, failed step, excerpt) for every failed job of a run.
async fn failures_of(source: &dyn RunSource, repo: &str, run_id: u64) -> Result<Vec<(String, Option<String>, String)>, String> {
    let jobs = source.jobs(repo, run_id).await.map_err(refused)?;
    let mut failures = Vec::new();
    let mut kept = false;
    for job in jobs.into_iter().filter(|j| j.failed) {
        let excerpt = match source.job_log(repo, job.id).await {
            Ok(log) => {
                kept = true;
                failed_excerpt(&log, job.failed_step.as_deref())
            }
            Err(ApiError::NotFound | ApiError::Gone) => NO_LOG.into(),
            Err(error) => return Err(refused(error)),
        };
        failures.push((job.name, job.failed_step, excerpt));
    }
    if failures.is_empty() {
        return Err("This run has no failed job.".into());
    }
    if !kept {
        return Err("GitHub no longer keeps the log of this run.".into());
    }
    Ok(failures)
}

fn joined(failures: &[(String, Option<String>, String)]) -> String {
    failures.iter().map(|(job, _, excerpt)| format!("== {job} ==\n{excerpt}")).collect::<Vec<_>>().join("\n\n")
}

/// The clipboard text: the bare error, or the error wrapped in a request for an AI coder.
/// `failures` holds (job name, failed step, excerpt).
pub fn error_text(run: &Run, failures: &[(String, Option<String>, String)], for_ai: bool) -> String {
    if !for_ai {
        return joined(failures);
    }
    let ctx = PromptContext {
        repo: &run.repo,
        branch: &run.branch,
        workflow: &run.workflow,
        step: failures.iter().find_map(|(_, step, _)| step.as_deref()),
        commit: &run.commit_message,
    };
    ai_prompt(&ctx, &joined(failures))
}

const NO_LOG: &str = "No log: the job was skipped, or GitHub no longer keeps it.";
/// More than this would make the screen crawl. Saving keeps everything.
const SHOWN_LINES: usize = 5000;

async fn job_logs(source: &dyn RunSource, repo: &str, run_id: u64) -> Result<Vec<JobLog>, String> {
    let mut logs = Vec::new();
    for job in source.jobs(repo, run_id).await.map_err(refused)? {
        let text = match source.job_log(repo, job.id).await {
            Ok(text) => text,
            Err(ApiError::NotFound | ApiError::Gone) => NO_LOG.into(),
            Err(error) => return Err(refused(error)),
        };
        logs.push(JobLog { name: job.name, text });
    }
    Ok(logs)
}

/// Writes to a new file, numbering it rather than replacing an earlier one.
fn save_new(dir: &Path, repo: &str, workflow: &str, run_id: u64, text: &str) -> std::io::Result<PathBuf> {
    let mut copy = 1;
    loop {
        let path = dir.join(log_file_name(repo, workflow, run_id, copy));
        match OpenOptions::new().write(true).create_new(true).open(&path) {
            Ok(mut file) => return file.write_all(text.as_bytes()).map(|()| path),
            Err(taken) if taken.kind() == ErrorKind::AlreadyExists => copy += 1,
            Err(error) => return Err(error),
        }
    }
}

#[derive(Serialize)]
pub struct ShownLog {
    pub text: String,
    /// Lines left out at the start.
    pub hidden: usize,
}

#[tauri::command]
pub fn links_work() -> bool {
    scheme::opens_this_app()
}

#[tauri::command]
pub fn take_view(state: State<AppState>) -> Option<View> {
    state.asked.lock().unwrap().take()
}

#[tauri::command]
pub async fn run_log(state: State<'_, AppState>, repo: String, run_id: u64) -> Result<ShownLog, String> {
    let logs = job_logs(state.source.as_ref(), &repo, run_id).await?;
    let (text, hidden) = last_lines(&full_text(&logs), SHOWN_LINES);
    Ok(ShownLog { text, hidden })
}

/// Saves the whole log to Downloads and answers with where it went.
#[tauri::command]
pub async fn save_log(app: AppHandle, state: State<'_, AppState>, repo: String, run_id: u64) -> Result<String, String> {
    let workflow = state.run(&repo, run_id).map_or_else(|| "run".to_string(), |run| run.workflow);
    let logs = job_logs(state.source.as_ref(), &repo, run_id).await?;
    let dir = app.path().download_dir().map_err(text_of)?;
    let path = save_new(&dir, &repo, &workflow, run_id, &full_text(&logs)).map_err(text_of)?;
    Ok(path.display().to_string())
}

const NEEDS_CONTENTS: &str = "GitHub refused. The token needs Contents: Read for this repository.";

#[derive(Debug, Serialize)]
pub struct StartableWorkflow {
    pub id: u64,
    pub name: String,
    pub inputs: Vec<Input>,
}

#[derive(Debug, Serialize)]
pub struct Unreadable {
    pub name: String,
    pub reason: String,
    pub url: String,
}

#[derive(Debug, Serialize)]
pub struct Startable {
    pub workflows: Vec<StartableWorkflow>,
    pub unreadable: Vec<Unreadable>,
    /// None when GitHub would not list them.
    pub environments: Option<Vec<String>>,
}

/// Reading files and branches needs a permission the rest of the app does not.
fn refused_contents(error: ApiError) -> String {
    match error {
        ApiError::Forbidden => NEEDS_CONTENTS.into(),
        other => refused(other),
    }
}

async fn targets_of(starter: &dyn WorkflowStarter, repo: &str) -> Result<Branches, String> {
    starter.branches(repo).await.map_err(|error| match error {
        ApiError::NotFound => NEEDS_CONTENTS.into(),
        other => refused_contents(other),
    })
}

async fn startable_on(starter: &dyn WorkflowStarter, repo: &str, branch: &str) -> Result<Startable, String> {
    let mut workflows = Vec::new();
    let mut unreadable = Vec::new();
    for workflow in starter.workflows(repo).await.map_err(refused)? {
        let file = match starter.workflow_file(repo, &workflow.path, branch).await {
            Ok(file) => file,
            // The workflow does not exist on this branch.
            Err(ApiError::NotFound) => continue,
            // These would stop every other file too.
            Err(error @ (ApiError::Forbidden | ApiError::Offline | ApiError::Unauthorized | ApiError::NoToken | ApiError::RateLimited { .. })) => {
                return Err(refused_contents(error));
            }
            Err(error) => {
                unreadable.push(Unreadable { name: workflow.name, reason: refused(error), url: workflow.url });
                continue;
            }
        };
        match dispatch_inputs(&file) {
            Ok(Some(inputs)) => workflows.push(StartableWorkflow { id: workflow.id, name: workflow.name, inputs }),
            Ok(None) => {}
            Err(reason) => unreadable.push(Unreadable { name: workflow.name, reason, url: workflow.url }),
        }
    }
    let needs_environments = workflows.iter().any(|w| w.inputs.iter().any(|i| i.kind == InputKind::Environment));
    let environments = if needs_environments { starter.environments(repo).await.ok() } else { None };
    Ok(Startable { workflows, unreadable, environments })
}

#[tauri::command]
pub async fn run_targets(state: State<'_, AppState>, repo: String) -> Result<Branches, String> {
    targets_of(state.starter.as_ref(), &repo).await
}

#[tauri::command]
pub async fn startable(state: State<'_, AppState>, repo: String, branch: String) -> Result<Startable, String> {
    startable_on(state.starter.as_ref(), &repo, &branch).await
}

#[tauri::command]
pub async fn start_workflow(
    state: State<'_, AppState>,
    repo: String,
    workflow_id: u64,
    branch: String,
    inputs: Vec<(String, String)>,
) -> Result<(), String> {
    state.starter.dispatch(&repo, workflow_id, &branch, &inputs).await.map_err(refused)?;
    state.hurry();
    Ok(())
}

fn text_of(error: impl std::fmt::Display) -> String {
    error.to_string()
}

#[tauri::command]
pub fn get_snapshot(state: State<'_, AppState>) -> Option<Snapshot> {
    state.latest.lock().unwrap().clone()
}

#[tauri::command]
pub fn refresh(state: State<'_, AppState>) {
    state.wake.notify_one();
}

#[tauri::command]
pub async fn rerun(state: State<'_, AppState>, repo: String, run_id: u64, all: bool) -> Result<(), String> {
    let control = state.engine.control();
    let sent = if all { control.rerun_all(&repo, run_id).await } else { control.rerun_failed(&repo, run_id).await };
    state.hurry();
    sent.map_err(refused)
}

#[tauri::command]
pub async fn cancel(state: State<'_, AppState>, repo: String, run_id: u64) -> Result<(), String> {
    let sent = state.engine.control().cancel(&repo, run_id).await;
    state.hurry();
    sent.map_err(refused)
}

#[tauri::command]
pub async fn failed_log(state: State<'_, AppState>, repo: String, run_id: u64) -> Result<String, String> {
    Ok(joined(&failures_of(state.source.as_ref(), &repo, run_id).await?))
}

#[tauri::command]
pub async fn copy_error(
    app: AppHandle,
    state: State<'_, AppState>,
    repo: String,
    run_id: u64,
    for_ai: bool,
) -> Result<(), String> {
    let run = state.run(&repo, run_id).ok_or("That run is no longer in the list.")?;
    let failures = failures_of(state.source.as_ref(), &repo, run_id).await?;
    app.clipboard().write_text(error_text(&run, &failures, for_ai)).map_err(text_of)
}

#[tauri::command]
pub fn dismiss(state: State<'_, AppState>, run_id: u64, attempt: u32) -> Result<(), String> {
    state.settings.update(&mut |s| {
        s.dismissed.insert((run_id, attempt));
    }).map_err(text_of)?;
    state.wake.notify_one();
    Ok(())
}

/// Asks for one notification when this run ends, or takes that back.
#[tauri::command]
pub fn ring_when_done(app: AppHandle, state: State<'_, AppState>, repo: String, run_id: u64, on: bool) -> Result<(), String> {
    state.settings.update(&mut |s| s.bells.set(run_id, &repo, on)).map_err(text_of)?;
    // At once, not after the next round of GitHub answers.
    crate::show(&app, None);
    Ok(())
}

/// Holds notifications back until then; None lets them through again.
#[tauri::command]
pub fn pause_notifications(app: AppHandle, state: State<'_, AppState>, until: Option<DateTime<Utc>>) -> Result<(), String> {
    state.settings.update(&mut |s| s.paused_until = until).map_err(text_of)?;
    // At once, not after the next round of GitHub answers.
    crate::show(&app, None);
    state.wake.notify_one();
    Ok(())
}

/// The open pull requests of the watched repositories.
#[tauri::command]
pub async fn list_pulls(state: State<'_, AppState>) -> Result<Pulls, String> {
    let watched = state.settings.load().watched;
    let mut found = pulls::gather(state.pulls.as_ref(), &watched).await;
    for row in &mut found.rows {
        row.ready = state.ready.is_ready(&row.pull);
        row.waiting = state.merges.is_waiting(&row.pull);
    }
    Ok(found)
}

#[tauri::command]
pub async fn merge_way(state: State<'_, AppState>, repo: String) -> Result<Way, String> {
    state.merging.way(&repo).await
}

#[tauri::command]
pub async fn merge_pull(state: State<'_, AppState>, target: Target, way: Way) -> Result<(), String> {
    // First, so that it is not merged a second time when its checks pass.
    // If that cannot be saved, a later look finds this one merged.
    let _ = state.merges.cancel(&target.repo, target.number);
    let merged = state.merging.merge(&target, way).await;
    // Also when the answer was unclear.
    state.hurry();
    state.merges.follow(&target, merged.map_err(|refusal| refusal.why)?);
    Ok(())
}

#[tauri::command]
pub async fn merge_later(state: State<'_, AppState>, target: Target, way: Way) -> Result<(), String> {
    state.merges.wait_for(target, way).map_err(|error| format!("Could not save this: {error}"))
}

/// False when it was already being merged.
#[tauri::command]
pub async fn cancel_merge(state: State<'_, AppState>, repo: String, number: u64) -> Result<bool, String> {
    state.merges.cancel(&repo, number)
}

#[tauri::command]
pub async fn list_minutes(state: State<'_, AppState>) -> Result<MinutesReport, String> {
    let settings = state.settings.load();
    let now = Utc::now();
    let (accounts, offline) = usage::gather(state.usage.as_ref(), settings.accounts(), now, settings.included_dollars(), &mut *state.last_minutes.lock().await).await;
    Ok(MinutesReport { accounts, included: settings.included_dollars(), read_at: now, offline })
}

#[tauri::command]
pub async fn list_runners(state: State<'_, AppState>) -> Result<RunnerList, String> {
    let settings = state.settings.load();
    let mut last = state.last_runners.lock().await;
    Ok(runners::gather(state.runners.as_ref(), &settings.watched, &settings.owners, Utc::now(), &mut last).await)
}

#[tauri::command]
pub async fn list_trends(state: State<'_, AppState>) -> Result<Trends, String> {
    let settings = state.settings.load();
    // Held while reading, so two presses do not read everything twice.
    let mut kept = state.trends.lock().await;
    let now = Utc::now();
    Ok(trends::trends(trends::histories(state.history.as_ref(), &settings.watched, &settings.owners, now, &mut kept).await, now))
}

#[tauri::command]
pub async fn list_costs(state: State<'_, AppState>) -> Result<Costs, String> {
    let (settings, now) = (state.settings.load(), Utc::now());
    let histories = {
        let mut kept = state.trends.lock().await;
        trends::histories(state.history.as_ref(), &settings.watched, &settings.owners, now, &mut kept).await
    };
    let mut known = state.known_costs.lock().await;
    Ok(costs::gather(&state.costs, histories, (settings.accounts(), &settings.owners), now, &mut known).await)
}

#[tauri::command]
pub async fn list_repos(state: State<'_, AppState>) -> Result<Listing, String> {
    Ok(state.accounts.repos().await)
}

/// The part of the settings the user edits.
#[derive(Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Preferences {
    pub watched: Vec<String>,
    pub mutes: Mutes,
    pub quiet: Option<QuietHours>,
    pub autostart: bool,
    pub theme: Theme,
    /// Which account reads each watched repository.
    pub owners: HashMap<String, String>,
    pub included_dollars: u32,
}

/// The watched repos and who reads each. The screen may be behind an account change, so an
/// owner that no longer exists gives way to the stored one. A repo with neither is kept only if
/// it is still watched: it waits for an account, while a removed account's repos stay removed.
fn owned(
    watched: &[String],
    chosen: &HashMap<String, String>,
    still_watched: &[String],
    stored: &HashMap<String, String>,
    accounts: &[Account],
) -> (Vec<String>, HashMap<String, String>) {
    let exists = |id: &&String| accounts.iter().any(|a| &a.id == *id);
    let owners: HashMap<String, String> = watched
        .iter()
        .filter_map(|repo| {
            let owner = chosen.get(repo).filter(exists).or_else(|| stored.get(repo).filter(exists))?;
            Some((repo.clone(), owner.clone()))
        })
        .collect();
    let kept = watched.iter().filter(|repo| owners.contains_key(*repo) || still_watched.contains(repo)).cloned().collect();
    (kept, owners)
}

#[tauri::command]
pub fn get_settings(app: AppHandle, state: State<'_, AppState>) -> Preferences {
    let s = state.settings.load();
    let included = s.included_dollars();
    Preferences { watched: s.watched, mutes: s.mutes, quiet: s.quiet, autostart: app.autolaunch().is_enabled().unwrap_or(s.autostart), theme: s.theme, owners: s.owners, included_dollars: included }
}

#[tauri::command]
pub fn save_settings(app: AppHandle, state: State<'_, AppState>, preferences: Preferences) -> Result<(), String> {
    let autostart = app.autolaunch();
    if preferences.autostart != autostart.is_enabled().map_err(text_of)? {
        let changed = if preferences.autostart { autostart.enable() } else { autostart.disable() };
        changed.map_err(text_of)?;
    }
    state.settings.update(&mut |s| {
        (s.watched, s.owners) = owned(&preferences.watched, &preferences.owners, &s.watched, &s.owners, s.accounts());
        s.mutes = preferences.mutes.clone();
        s.quiet = preferences.quiet;
        s.autostart = preferences.autostart;
        s.theme = preferences.theme;
        s.included_dollars = Some(preferences.included_dollars);
    }).map_err(text_of)?;
    apply_theme(&app, preferences.theme);
    state.wake.notify_one();
    Ok(())
}

#[derive(Serialize)]
pub struct AccountRow {
    pub id: String,
    pub name: String,
    pub source: &'static str,
}

#[tauri::command]
pub fn list_accounts(state: State<'_, AppState>) -> Vec<AccountRow> {
    let settings = state.settings.load();
    let names = display_names(settings.accounts());
    settings
        .accounts()
        .iter()
        .map(|a| AccountRow {
            id: a.id.clone(),
            name: names[&a.id].clone(),
            source: match a.source {
                Source::Gh { .. } => "gh",
                Source::Token => "token",
            },
        })
        .collect()
}

#[tauri::command]
pub async fn gh_logins(state: State<'_, AppState>) -> Result<Vec<String>, String> {
    Ok(state.accounts.gh_logins())
}

/// With a token: add it. With a user: add that command line login.
#[tauri::command]
pub async fn add_account(state: State<'_, AppState>, token: Option<String>, user: Option<String>) -> Result<(), String> {
    match (token, user) {
        (Some(token), _) => state.accounts.add_token(&token).await?,
        (None, Some(user)) => state.accounts.add_gh(&user).await?,
        (None, None) => return Err("Paste a token.".into()),
    }
    state.wake.notify_one();
    Ok(())
}

#[tauri::command]
pub async fn sign_in_again(state: State<'_, AppState>, id: String, token: Option<String>) -> Result<(), String> {
    state.accounts.sign_in_again(&id, token.as_deref()).await?;
    state.changed(&id).await;
    Ok(())
}

#[tauri::command]
pub async fn remove_account(state: State<'_, AppState>, id: String) -> Result<(), String> {
    let removed = state.accounts.remove(&id).await;
    // Even a removal that failed partway may have changed what the account can do.
    state.changed(&id).await;
    removed
}

/// From the tray popup: show the full window and put the popup away.
#[tauri::command]
pub fn show_main_window(app: AppHandle) {
    if let Some(popup) = app.get_webview_window("tray") {
        let _ = popup.hide();
    }
    show_main(&app);
}

#[tauri::command]
pub fn open_url(app: AppHandle, url: String) -> Result<(), String> {
    if !url.starts_with("https://github.com/") {
        return Err("Only GitHub pages can be opened.".into());
    }
    app.opener().open_url(url, None::<&str>).map_err(text_of)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::ports::{Branches, Workflow};
    use crate::domain::model::Job;
    use crate::domain::model::{sample::run, Conclusion};

    #[test]
    fn copy_error_text_for_two_failed_jobs_contains_both_excerpts() {
        let failures = [
            ("test".to_string(), Some("Run tests".to_string()), "first boom".to_string()),
            ("lint".to_string(), None, "second boom".to_string()),
        ];
        let plain = error_text(&run(1, Conclusion::Failure, 1), &failures, false);
        assert!(plain.contains("first boom") && plain.contains("second boom"));
        assert!(plain.contains("test") && plain.contains("lint"));
        let ai = error_text(&run(1, Conclusion::Failure, 1), &failures, true);
        assert!(ai.starts_with("This GitHub Actions run failed."));
        assert!(ai.contains("first boom") && ai.contains("second boom") && ai.contains("Failed step: Run tests"));
    }

    #[test]
    fn preferences_accept_the_time_inputs_format() {
        let json = r#"{"watched":[],"mutes":{"repos":[],"workflows":[]},"quiet":{"start":"22:00","end":"07:00"},"autostart":false,"theme":"dark","includedDollars":18,"owners":{}}"#;
        let preferences: Preferences = serde_json::from_str(json).unwrap();
        assert!(preferences.quiet.is_some());
    }

    fn accounts(ids: &[&str]) -> Vec<Account> {
        ids.iter().map(|id| Account { id: id.to_string(), login: id.to_string(), source: Source::Token }).collect()
    }

    fn map(pairs: &[(&str, &str)]) -> HashMap<String, String> {
        pairs.iter().map(|(r, a)| (r.to_string(), a.to_string())).collect()
    }

    #[test]
    fn saving_never_brings_back_a_removed_accounts_repos() {
        let screen = ["me/a".to_string(), "work/b".to_string()];
        let (watched, owners) = owned(&screen, &map(&[("me/a", "a1"), ("work/b", "a2")]), &["me/a".to_string()], &map(&[("me/a", "a1")]), &accounts(&["a1"]));
        assert_eq!((watched, owners), (vec!["me/a".to_string()], map(&[("me/a", "a1")])));
    }

    #[test]
    fn saving_keeps_a_repo_that_moved_to_another_account() {
        let screen = ["org/both".to_string()];
        let (watched, owners) = owned(&screen, &map(&[("org/both", "a2")]), &screen, &map(&[("org/both", "a1")]), &accounts(&["a1"]));
        assert_eq!((watched.len(), owners), (1, map(&[("org/both", "a1")])));
    }

    #[test]
    fn saving_keeps_watched_repos_that_have_no_account_yet() {
        let screen = ["me/a".to_string()];
        let (watched, owners) = owned(&screen, &map(&[]), &screen, &map(&[]), &[]);
        assert_eq!((watched.len(), owners.len()), (1, 0));
    }

    use crate::ports::Fetched;
    use async_trait::async_trait;

    /// Three jobs: one with a log, one GitHub no longer keeps, one behind the given error.
    struct Jobs(ApiError);

    #[async_trait]
    impl RunSource for Jobs {
        async fn runs(&self, _: &str) -> Result<Fetched<Vec<Run>>, ApiError> {
            unreachable!()
        }
        async fn run(&self, _: &str, _: u64) -> Result<Run, ApiError> {
            unreachable!()
        }
        async fn jobs(&self, _: &str, _: u64) -> Result<Vec<Job>, ApiError> {
            Ok((1..=3).map(|id| Job { id, name: format!("job {id}"), failed: false, failed_step: None, ran: true }).collect())
        }
        async fn refusal(&self, _: &str, _: u64) -> Result<Option<String>, ApiError> {
            unreachable!()
        }
        async fn job_log(&self, _: &str, job_id: u64) -> Result<String, ApiError> {
            match job_id {
                1 => Ok("fine".into()),
                2 => Err(ApiError::NotFound),
                _ => Err(self.0.clone()),
            }
        }
    }

    #[tokio::test]
    async fn a_missing_log_is_noted_and_the_others_still_load() {
        let logs = job_logs(&Jobs(ApiError::Gone), "me/app", 1).await.unwrap();
        assert_eq!(logs[0].text, "fine");
        assert_eq!((logs[1].text.as_str(), logs[2].text.as_str()), (NO_LOG, NO_LOG));
    }

    #[tokio::test]
    async fn losing_the_connection_fails_the_whole_log() {
        let error = job_logs(&Jobs(ApiError::Offline), "me/app", 1).await.unwrap_err();
        assert_eq!(error, "No connection to GitHub.");
    }

    #[test]
    fn saving_twice_never_overwrites() {
        let dir = tempfile::tempdir().unwrap();
        let first = save_new(dir.path(), "me/app", "CI", 7, "one").unwrap();
        let second = save_new(dir.path(), "me/app", "CI", 7, "two").unwrap();
        assert_eq!(std::fs::read_to_string(&first).unwrap(), "one");
        assert_eq!(std::fs::read_to_string(&second).unwrap(), "two");
        assert!(second.ends_with("app-CI-7 (2).log"));
    }

    /// Workflows 1..: a dispatchable one, a push-only one, one missing on the branch, a broken one.
    struct Starter(ApiError);

    #[async_trait]
    impl WorkflowStarter for Starter {
        async fn workflows(&self, _: &str) -> Result<Vec<Workflow>, ApiError> {
            Ok(["deploy", "ci", "gone", "broken"].iter().zip(1..)
                .map(|(name, id)| Workflow { id, name: name.to_string(), path: name.to_string(), url: format!("u{id}") })
                .collect())
        }
        async fn workflow_file(&self, _: &str, path: &str, _: &str) -> Result<String, ApiError> {
            match path {
                "deploy" => Ok("on:\n  workflow_dispatch:\n    inputs:\n      to:\n        type: environment\n".into()),
                "ci" => Ok("on: push".into()),
                "gone" => Err(ApiError::NotFound),
                _ => Ok("on: [".into()),
            }
        }
        async fn branches(&self, _: &str) -> Result<Branches, ApiError> {
            Err(self.0.clone())
        }
        async fn environments(&self, _: &str) -> Result<Vec<String>, ApiError> {
            Err(self.0.clone())
        }
        async fn dispatch(&self, _: &str, _: u64, _: &str, _: &[(String, String)]) -> Result<(), ApiError> {
            unreachable!()
        }
    }

    #[tokio::test]
    async fn offers_only_workflows_that_can_start_on_the_branch() {
        let got = startable_on(&Starter(ApiError::Forbidden), "me/app", "main").await.unwrap();
        assert_eq!(got.workflows.iter().map(|w| w.name.as_str()).collect::<Vec<_>>(), ["deploy"]);
        assert_eq!(got.unreadable.iter().map(|w| w.name.as_str()).collect::<Vec<_>>(), ["broken"]);
        // A refused list of environments leaves the answer to be typed.
        assert_eq!(got.environments, None);
    }

    #[tokio::test]
    async fn a_token_without_contents_permission_is_told_which_one() {
        let error = targets_of(&Starter(ApiError::Forbidden), "me/app").await.unwrap_err();
        assert_eq!(error, NEEDS_CONTENTS);
    }

    /// Two failed jobs, with these answers for their logs.
    struct Failing([Result<String, ApiError>; 2]);

    #[async_trait]
    impl RunSource for Failing {
        async fn runs(&self, _: &str) -> Result<Fetched<Vec<Run>>, ApiError> {
            unreachable!()
        }
        async fn run(&self, _: &str, _: u64) -> Result<Run, ApiError> {
            unreachable!()
        }
        async fn jobs(&self, _: &str, _: u64) -> Result<Vec<Job>, ApiError> {
            Ok((1..=2).map(|id| Job { id, name: format!("job {id}"), failed: true, failed_step: None, ran: true }).collect())
        }
        async fn refusal(&self, _: &str, _: u64) -> Result<Option<String>, ApiError> {
            unreachable!()
        }
        async fn job_log(&self, _: &str, job_id: u64) -> Result<String, ApiError> {
            self.0[job_id as usize - 1].clone()
        }
    }

    #[tokio::test]
    async fn one_expired_log_does_not_lose_the_others() {
        let got = failures_of(&Failing([Err(ApiError::Gone), Ok("boom".into())]), "me/app", 1).await.unwrap();
        assert_eq!((got[0].2.as_str(), got[1].2.contains("boom")), (NO_LOG, true));
        let none = failures_of(&Failing([Err(ApiError::Gone), Err(ApiError::NotFound)]), "me/app", 1).await.unwrap_err();
        assert_eq!(none, "GitHub no longer keeps the log of this run.");
        let offline = failures_of(&Failing([Ok("boom".into()), Err(ApiError::Offline)]), "me/app", 1).await.unwrap_err();
        assert_eq!(offline, "No connection to GitHub.");
    }

    /// One good workflow and one whose file GitHub cannot serve, or fails with the given error.
    struct Patchy(ApiError);

    #[async_trait]
    impl WorkflowStarter for Patchy {
        async fn workflows(&self, _: &str) -> Result<Vec<Workflow>, ApiError> {
            Ok(["bad", "deploy"].iter().zip(1..)
                .map(|(name, id)| Workflow { id, name: name.to_string(), path: name.to_string(), url: format!("u{id}") })
                .collect())
        }
        async fn workflow_file(&self, _: &str, path: &str, _: &str) -> Result<String, ApiError> {
            if path == "bad" { Err(self.0.clone()) } else { Ok("on: workflow_dispatch".into()) }
        }
        async fn branches(&self, _: &str) -> Result<Branches, ApiError> {
            unreachable!()
        }
        async fn environments(&self, _: &str) -> Result<Vec<String>, ApiError> {
            unreachable!()
        }
        async fn dispatch(&self, _: &str, _: u64, _: &str, _: &[(String, String)]) -> Result<(), ApiError> {
            unreachable!()
        }
    }

    #[tokio::test]
    async fn one_file_github_cannot_serve_leaves_the_other_workflows() {
        let got = startable_on(&Patchy(ApiError::Other("GitHub answered 500".into())), "me/app", "main").await.unwrap();
        assert_eq!((got.workflows.len(), got.unreadable[0].reason.as_str()), (1, "GitHub answered 500"));
        assert!(startable_on(&Patchy(ApiError::Offline), "me/app", "main").await.is_err());
    }
}
