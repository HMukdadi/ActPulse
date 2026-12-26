use std::time::Duration;
use tauri::AppHandle;
use tauri_plugin_updater::{Update, UpdaterExt};

/// Passed to the app the installer opens again, so that it shows its window.
pub const SHOW: &str = "--show";

/// The newer release, if there is one, giving up after `patience`.
async fn newer(app: &AppHandle, patience: Duration) -> Result<Option<Update>, String> {
    let ask = async { app.updater_builder().timeout(patience).installer_args([SHOW]).build()?.check().await };
    ask.await.map_err(|_| "Could not check for updates. Try again later.".into())
}

#[tauri::command]
pub async fn check_update(app: AppHandle) -> Result<Option<String>, String> {
    Ok(newer(&app, Duration::from_secs(30)).await?.map(|update| update.version))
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
