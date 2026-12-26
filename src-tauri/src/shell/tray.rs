use super::window::show_main;
use tauri::image::Image;
use tauri::menu::{Menu, MenuItem};
use tauri::tray::{MouseButton, MouseButtonState, TrayIconBuilder, TrayIconEvent};
use std::sync::Mutex;
use std::time::{Duration, Instant};
use tauri::{AppHandle, Manager};
use tauri_plugin_positioner::{Position, WindowExt};

const ID: &str = "main-tray";

pub fn tray_icon_name(count: usize, watching: bool) -> &'static str {
    if !watching {
        return "off";
    }
    ["0", "1", "2", "3", "4", "5", "6", "7", "8", "9"].get(count).copied().unwrap_or("9plus")
}

fn icon(count: usize, watching: bool) -> tauri::Result<Image<'static>> {
    macro_rules! icons {
        ($($name:literal)*) => {
            match tray_icon_name(count, watching) {
                $($name => include_bytes!(concat!("../../icons/tray/", $name, ".png")).as_slice(),)*
                _ => include_bytes!("../../icons/tray/9plus.png").as_slice(),
            }
        };
    }
    Image::from_bytes(icons!("off" "0" "1" "2" "3" "4" "5" "6" "7" "8" "9"))
}

pub fn create(app: &AppHandle) -> tauri::Result<()> {
    let open = MenuItem::with_id(app, "open", "Open", true, None::<&str>)?;
    let quit = MenuItem::with_id(app, "quit", "Quit", true, None::<&str>)?;
    TrayIconBuilder::with_id(ID)
        .icon(icon(0, true)?)
        .tooltip("ActPulse")
        .menu(&Menu::with_items(app, &[&open, &quit])?)
        .show_menu_on_left_click(false)
        .on_menu_event(|app, event| match event.id.as_ref() {
            "open" => show_main(app),
            "quit" => app.exit(0),
            _ => {}
        })
        .on_tray_icon_event(|tray, event| {
            let app = tray.app_handle();
            tauri_plugin_positioner::on_tray_event(app, &event);
            if let TrayIconEvent::Click { button: MouseButton::Left, button_state: MouseButtonState::Up, .. } = event {
                toggle_popup(app);
            }
        })
        .build(app)?;
    Ok(())
}

/// When losing focus last put the popup away.
static BLURRED: Mutex<Option<Instant>> = Mutex::new(None);

pub fn note_blur() {
    *BLURRED.lock().unwrap() = Some(Instant::now());
}

/// Pressing the tray icon takes the popup's focus first, so a click right after that was
/// meant to close it.
fn should_open(since_blur: Option<Duration>) -> bool {
    since_blur.is_none_or(|passed| passed > Duration::from_millis(400))
}

fn toggle_popup(app: &AppHandle) {
    let Some(popup) = app.get_webview_window("tray") else { return };
    if popup.is_visible().unwrap_or(false) {
        let _ = popup.hide();
    } else if should_open(BLURRED.lock().unwrap().map(|at| at.elapsed())) {
        let _ = popup.move_window_constrained(Position::TrayCenter);
        let _ = popup.show();
        let _ = popup.set_focus();
    }
}

pub fn set_count(app: &AppHandle, count: usize, watching: bool) {
    if let Some(tray) = app.tray_by_id(ID) {
        if let Ok(image) = icon(count, watching) {
            let _ = tray.set_icon(Some(image));
        }
        let tooltip = match count {
            _ if !watching => "ActPulse: signed out, not watching".to_string(),
            0 => "ActPulse: nothing needs you".to_string(),
            1 => "ActPulse: 1 run needs you".to_string(),
            n => format!("ActPulse: {n} runs need you"),
        };
        let _ = tray.set_tooltip(Some(tooltip));
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn tray_icon_name_shows_the_count_up_to_nine() {
        assert_eq!((tray_icon_name(0, true), tray_icon_name(3, true), tray_icon_name(9, true), tray_icon_name(12, true)), ("0", "3", "9", "9plus"));
        assert_eq!(tray_icon_name(0, false), "off");
    }

    #[test]
    fn a_click_that_just_closed_the_popup_does_not_reopen_it() {
        let ago = |ms| Some(Duration::from_millis(ms));
        assert!(should_open(None));
        assert!(!should_open(ago(100)));
        assert!(should_open(ago(800)));
    }
}
