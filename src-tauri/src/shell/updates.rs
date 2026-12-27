use crate::commands::AppState;
use crate::domain::news::{updated, Updated};
use crate::ports::SettingsStore;
use serde::Serialize;
use std::time::Duration;
use tauri::{AppHandle, State};
use tauri_plugin_updater::{Update, UpdaterExt};

/// Passed to the app the installer opens again, so that it shows its window.
pub const SHOW: &str = "--show";

/// The newer release, if there is one, giving up after `patience`.
async fn newer(app: &AppHandle, patience: Duration) -> Result<Option<Update>, String> {
    let ask = async { app.updater_builder().timeout(patience).installer_args([SHOW]).build()?.check().await };
    ask.await.map_err(|_| "Could not check for updates. Try again later.".into())
}

#[derive(Serialize)]
pub struct Newer {
    version: String,
    /// What it changes, one line each.
    notes: String,
}

#[tauri::command]
pub async fn check_update(app: AppHandle) -> Result<Option<Newer>, String> {
    let update = newer(&app, Duration::from_secs(30)).await?;
    Ok(update.map(|u| Newer { version: u.version, notes: u.body.unwrap_or_default() }))
}

fn current(app: &AppHandle) -> String {
    app.package_info().version.to_string()
}

#[tauri::command]
pub fn updated_from(app: AppHandle, state: State<'_, AppState>) -> Option<Updated> {
    updated(state.settings.load().seen_version.as_deref(), &current(&app))
}

#[tauri::command]
pub fn news_seen(app: AppHandle, state: State<'_, AppState>) {
    note_version(&app, state.settings.as_ref());
}

/// From now on, nothing in this version is news.
pub fn note_version(app: &AppHandle, settings: &dyn SettingsStore) {
    let version = current(app);
    settings.remember(&mut |s| s.seen_version = Some(version.clone()));
}

/// Downloads the newer release, checks its signature and installs it. On Windows the
/// installer closes the app and opens it again.
#[tauri::command]
pub async fn install_update(app: AppHandle) -> Result<(), String> {
    // The limit covers the download too.
    let Some(update) = newer(&app, Duration::from_secs(600)).await? else { return Ok(()) };
    update
        .download_and_install(|_, _| {}, || {})
        .await
        .map_err(|_| "The update could not be installed. Try again.")?;
    app.restart()
}
