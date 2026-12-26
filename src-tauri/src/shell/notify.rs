//! Windows notifications. Each carries links that Windows opens itself, so a click still
//! works from the notification list and after ActPulse has closed. Where Windows has no app
//! for these links, ActPulse listens for the click instead.
use crate::domain::link::Link;
use crate::domain::model::RunKey;
use crate::ports::{Notice, Notifier, SettingsStore};
use crate::shell::scheme;
use std::collections::VecDeque;
use std::sync::{Arc, Mutex};
use windows::core::{IInspectable, Interface, Ref, HSTRING};
use windows::Data::Xml::Dom::XmlDocument;
use windows::Foundation::TypedEventHandler;
use windows::UI::Notifications::{ToastActivatedEventArgs, ToastNotification, ToastNotificationManager};

type OnClick = Arc<dyn Fn(Link) + Send + Sync>;

/// As many as could still be on screen.
const LISTENED: usize = 10;

pub struct ToastNotifier {
    app_id: String,
    settings: Arc<dyn SettingsStore>,
    on_click: OnClick,
    /// The newest notifications the app listens to; dropping one could end its listening.
    shown: Mutex<VecDeque<ToastNotification>>,
}

impl ToastNotifier {
    /// `on_click` is called only for clicks that Windows cannot deliver itself.
    pub fn new(app_id: String, settings: Arc<dyn SettingsStore>, on_click: OnClick) -> Self {
        Self { app_id, settings, on_click, shown: Mutex::default() }
    }

    fn show(&self, xml: &str, clicks: Clicks) -> windows::core::Result<()> {
        let document = XmlDocument::new()?;
        document.LoadXml(&HSTRING::from(xml))?;
        let toast = ToastNotification::CreateToastNotification(&document)?;
        if clicks == Clicks::App {
            self.listen(&toast)?;
        }
        ToastNotificationManager::CreateToastNotifierWithId(&HSTRING::from(&self.app_id))?.Show(&toast)
    }

    fn listen(&self, toast: &ToastNotification) -> windows::core::Result<()> {
        let on_click = self.on_click.clone();
        toast.Activated(&TypedEventHandler::new(move |_, args: Ref<IInspectable>| {
            let link = args.ok()?.cast::<ToastActivatedEventArgs>()?.Arguments()?.to_string();
            on_click(Link::parse(&link).unwrap_or(Link::Open));
            Ok(())
        }))?;
        let mut shown = self.shown.lock().unwrap();
        shown.push_back(toast.clone());
        if shown.len() > LISTENED {
            shown.pop_front();
        }
        Ok(())
    }
}

impl Notifier for ToastNotifier {
    fn notify(&self, notice: Notice) {
        let rerun = notice.rerun.as_ref().and_then(|(repo, run)| rerun_link(self.settings.as_ref(), repo, *run));
        // A toast that cannot be shown must not stop the check; the tray count still changes.
        let clicks = if scheme::opens_this_app() { Clicks::Windows } else { Clicks::App };
        let _ = self.show(&toast_xml(&notice, rerun.as_ref(), clicks), clicks);
    }
}

/// None, and so no button, when the code cannot be made or saved: it would not work.
fn rerun_link(settings: &dyn SettingsStore, repo: &str, run: RunKey) -> Option<Link> {
    let mut random = [0; 16];
    getrandom::fill(&mut random).ok()?;
    let code: String = random.iter().map(|byte| format!("{byte:02x}")).collect();
    settings.update(&mut |s| s.rerun_codes.give(run, code.clone())).ok()?;
    Some(Link::Rerun { repo: repo.into(), run, code })
}

/// Whether a re-run link came from a button of ours that was not used before.
pub fn spend_code(settings: &dyn SettingsStore, run: RunKey, code: &str) -> bool {
    let mut ours = false;
    // A code that cannot be crossed off could be used again, so it does not count.
    settings.update(&mut |s| ours = s.rerun_codes.take(run, code)).is_ok() && ours
}

/// Who acts on a click.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Clicks {
    /// Windows opens the link, now or later, and starts the app if it has to.
    Windows,
    /// The app hears of it, only while it runs and the notification is on screen.
    App,
}

fn toast_xml(notice: &Notice, rerun: Option<&Link>, clicks: Clicks) -> String {
    let activation = match clicks {
        Clicks::Windows => "protocol",
        Clicks::App => "foreground",
    };
    let button = rerun.map(|link| {
        format!(r#"<actions><action content="Re-run failed jobs" activationType="{activation}" arguments="{link}"/></actions>"#)
    });
    format!(
        r#"<toast activationType="{activation}" launch="{}"><visual><binding template="ToastGeneric"><text>{}</text><text>{}</text></binding></visual><audio silent="true"/>{}</toast>"#,
        notice.open,
        escaped(&notice.title),
        escaped(&notice.body),
        button.unwrap_or_default(),
    )
}

/// Windows refuses a notification that is too large, and shows only a few lines anyway.
const LONGEST: usize = 200;

/// Text for between two tags. Drops what XML cannot hold at all, which would lose the whole toast.
fn escaped(text: &str) -> String {
    let mut kept = text.chars().filter(|c| !c.is_control() && !matches!(c, '\u{fffe}' | '\u{ffff}'));
    let mut short: String = kept.by_ref().take(LONGEST).collect();
    if kept.next().is_some() {
        short.push('…');
    }
    short.replace('&', "&amp;").replace('<', "&lt;").replace('>', "&gt;")
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::settings::JsonSettings;

    fn notice(title: &str, body: &str) -> Notice {
        Notice { title: title.into(), body: body.into(), open: Link::Run((7, 2)), rerun: None }
    }

    /// Windows' own reader, so a notification it would refuse fails here.
    fn read(xml: &str) -> XmlDocument {
        let document = XmlDocument::new().unwrap();
        document.LoadXml(&HSTRING::from(xml)).unwrap();
        document
    }

    fn texts(document: &XmlDocument, path: &str) -> Vec<String> {
        let nodes = document.SelectNodes(&HSTRING::from(path)).unwrap();
        (0..nodes.Length().unwrap()).map(|i| nodes.Item(i).unwrap().InnerText().unwrap().to_string()).collect()
    }

    #[test]
    fn a_toast_opens_its_link() {
        let document = read(&toast_xml(&notice("CI failed", "main: fix"), None, Clicks::Windows));
        assert_eq!(texts(&document, "/toast/@activationType"), ["protocol"]);
        assert_eq!(texts(&document, "/toast/@launch"), ["actpulse://run/7/2"]);
        assert_eq!(texts(&document, "//text"), ["CI failed", "main: fix"]);
        assert!(texts(&document, "//action").is_empty());
    }

    #[test]
    fn the_button_opens_the_rerun_link() {
        let rerun = Link::Rerun { repo: "me/app".into(), run: (7, 2), code: "0af9".into() };
        let document = read(&toast_xml(&notice("CI failed", "main: fix"), Some(&rerun), Clicks::Windows));
        assert_eq!(texts(&document, "//action/@content"), ["Re-run failed jobs"]);
        assert_eq!(texts(&document, "//action/@activationType"), ["protocol"]);
        assert_eq!(texts(&document, "//action/@arguments"), ["actpulse://rerun/me/app/7/2/0af9"]);
    }

    #[test]
    fn the_app_hears_the_clicks_that_windows_cannot_deliver() {
        let rerun = Link::Rerun { repo: "me/app".into(), run: (7, 2), code: "0af9".into() };
        let document = read(&toast_xml(&notice("CI failed", "main: fix"), Some(&rerun), Clicks::App));
        assert_eq!(texts(&document, "/toast/@activationType"), ["foreground"]);
        assert_eq!(texts(&document, "/toast/@launch"), ["actpulse://run/7/2"]);
        assert_eq!(texts(&document, "//action/@activationType"), ["foreground"]);
        assert_eq!(texts(&document, "//action/@arguments"), ["actpulse://rerun/me/app/7/2/0af9"]);
    }

    /// Needs a person: `cargo test a_click_is_heard -- --ignored --nocapture`, then click the
    /// notification. It stays on screen, and its button starts nothing.
    #[test]
    #[ignore]
    fn a_click_is_heard() {
        let folder = tempfile::tempdir().unwrap();
        let settings = Arc::new(JsonSettings::new(folder.path().join("settings.json")));
        let (send, heard) = std::sync::mpsc::channel();
        let send = Mutex::new(send);
        let on_click = Arc::new(move |link| send.lock().unwrap().send(link).unwrap());
        let notifier = ToastNotifier::new("com.actionsmonitor.app".into(), settings, on_click);
        let rerun = Link::Rerun { repo: "me/app".into(), run: (7, 2), code: "0af9".into() };
        let xml = toast_xml(&notice("PLEASE CLICK ME", "Click this text while it is on screen."), Some(&rerun), Clicks::App);
        notifier.show(&xml.replace("<toast ", r#"<toast scenario="reminder" "#), Clicks::App).unwrap();
        let closed = TypedEventHandler::new(|_, args: Ref<windows::UI::Notifications::ToastDismissedEventArgs>| {
            println!("closed: {:?}", args.ok()?.Reason()?);
            Ok(())
        });
        notifier.shown.lock().unwrap()[0].Dismissed(&closed).unwrap();
        let link = heard.recv_timeout(std::time::Duration::from_secs(9 * 60)).expect("no click was heard");
        println!("heard: {link}");
        assert!([Link::Run((7, 2)), rerun].contains(&link));
    }

    #[test]
    fn any_text_can_be_shown() {
        let document = read(&toast_xml(&notice("a & b <c> \"d\" 'e'", "x\u{1b}[31m\u{0}y\u{ffff}z ✓"), None, Clicks::Windows));
        assert_eq!(texts(&document, "//text"), ["a & b <c> \"d\" 'e'", "x[31myz ✓"]);
    }

    #[test]
    fn a_very_long_commit_message_is_cut() {
        let document = read(&toast_xml(&notice("CI failed", &"é".repeat(5000)), None, Clicks::Windows));
        assert_eq!(texts(&document, "//text")[1], format!("{}…", "é".repeat(200)));
    }

    #[test]
    fn a_toast_makes_no_sound() {
        let document = read(&toast_xml(&notice("CI failed", "main: fix"), None, Clicks::Windows));
        assert_eq!(texts(&document, "/toast/audio/@silent"), ["true"]);
    }

    #[test]
    fn each_button_gets_a_new_code_that_is_saved() {
        let folder = tempfile::tempdir().unwrap();
        let settings = JsonSettings::new(folder.path().join("settings.json"));
        let code = |link| match link {
            Some(Link::Rerun { code, .. }) => code,
            other => panic!("{other:?}"),
        };
        let first = code(rerun_link(&settings, "me/app", (7, 2)));
        let second = code(rerun_link(&settings, "me/app", (7, 2)));
        assert_eq!(first.len(), 32);
        assert_ne!(first, second);
        assert!(settings.load().rerun_codes.take((7, 2), &first));
    }

    #[test]
    fn only_an_unused_code_of_ours_is_accepted() {
        let folder = tempfile::tempdir().unwrap();
        let settings = JsonSettings::new(folder.path().join("settings.json"));
        let Some(Link::Rerun { run, code, .. }) = rerun_link(&settings, "me/app", (7, 2)) else { panic!() };
        assert!(!spend_code(&settings, run, "guess"));
        assert!(spend_code(&settings, run, &code));
        assert!(!spend_code(&settings, run, &code));
    }

    #[test]
    fn no_button_when_the_code_cannot_be_saved() {
        let folder = tempfile::tempdir().unwrap();
        // A folder where the file should be cannot be written to.
        let settings = JsonSettings::new(folder.path().to_path_buf());
        assert_eq!(rerun_link(&settings, "me/app", (7, 2)), None);
    }
}
