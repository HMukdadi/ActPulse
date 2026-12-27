//! Settings kept as a JSON file.
use crate::domain::settings::Settings;
use crate::files::write_whole;
use crate::ports::SettingsStore;
use std::path::PathBuf;
use std::sync::Mutex;

pub struct JsonSettings {
    path: PathBuf,
    writing: Mutex<()>,
    /// The last settings read, for when the file is locked or cannot be opened.
    last: Mutex<Option<Settings>>,
    /// Remembered changes that could not be written yet, with everything else.
    unsaved: Mutex<Option<Settings>>,
}

impl JsonSettings {
    pub fn new(path: PathBuf) -> Self {
        Self { path, writing: Mutex::default(), last: Mutex::default(), unsaved: Mutex::default() }
    }
}

impl JsonSettings {
    fn read(&self) -> std::io::Result<Settings> {
        let bytes = match std::fs::read(&self.path) {
            Ok(bytes) => bytes,
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => return Ok(Settings::default()),
            Err(error) => return Err(error),
        };
        Ok(serde_json::from_slice(&bytes).unwrap_or_else(|_| {
            // Keep the unreadable file so nothing the user set is lost for good.
            let _ = std::fs::copy(&self.path, self.path.with_extension("json.bak"));
            Settings::default()
        }))
    }

    /// `keep`: hold on to the change when it cannot be written.
    fn change(&self, change: &mut dyn FnMut(&mut Settings), keep: bool) -> anyhow::Result<()> {
        let _writing = self.writing.lock().unwrap();
        let unsaved = self.unsaved.lock().unwrap().clone();
        // Never writes over a file it could not read; the change then waits for the next one.
        let (mut settings, blocked) = match self.read() {
            Ok(read) => (unsaved.unwrap_or(read), None),
            Err(error) => match unsaved.or_else(|| self.last.lock().unwrap().clone()) {
                Some(known) => (known, Some(error)),
                None => return Err(error.into()),
            },
        };
        change(&mut settings);
        let written = match blocked {
            Some(error) => Err(error.into()),
            None => self.write(&settings),
        };
        if written.is_ok() {
            *self.unsaved.lock().unwrap() = None;
        } else if keep {
            *self.unsaved.lock().unwrap() = Some(settings.clone());
        }
        if written.is_ok() || keep {
            *self.last.lock().unwrap() = Some(settings);
        }
        written
    }

    fn write(&self, settings: &Settings) -> anyhow::Result<()> {
        Ok(write_whole(&self.path, &serde_json::to_vec_pretty(settings)?)?)
    }
}

impl SettingsStore for JsonSettings {
    fn load(&self) -> Settings {
        if let Some(unsaved) = self.unsaved.lock().unwrap().clone() {
            return unsaved;
        }
        match self.read() {
            Ok(settings) => {
                *self.last.lock().unwrap() = Some(settings.clone());
                settings
            }
            Err(_) => self.last.lock().unwrap().clone().unwrap_or_default(),
        }
    }

    fn update(&self, change: &mut dyn FnMut(&mut Settings)) -> anyhow::Result<()> {
        self.change(change, false)
    }

    fn remember(&self, change: &mut dyn FnMut(&mut Settings)) -> bool {
        self.change(change, true).is_ok()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn store() -> (tempfile::TempDir, JsonSettings) {
        let dir = tempfile::tempdir().unwrap();
        let store = JsonSettings::new(dir.path().join("sub").join("settings.json"));
        (dir, store)
    }

    #[test]
    fn settings_roundtrip() {
        let (_dir, store) = store();
        store.update(&mut |s| s.watched = vec!["me/app".into()]).unwrap();
        store.update(&mut |s| { s.autostart = true; s.dismissed.insert((1, 2)); }).unwrap();
        let loaded = store.load();
        assert_eq!(loaded.watched, ["me/app"]);
        assert!(loaded.autostart && loaded.dismissed.contains(&(1, 2)));
    }

    #[test]
    fn missing_or_corrupt_file_gives_defaults_and_keeps_a_backup() {
        let (dir, store) = store();
        assert_eq!(store.load(), Settings::default());
        std::fs::create_dir_all(dir.path().join("sub")).unwrap();
        std::fs::write(dir.path().join("sub/settings.json"), "not json").unwrap();
        assert_eq!(store.load(), Settings::default());
        assert_eq!(std::fs::read_to_string(dir.path().join("sub/settings.json.bak")).unwrap(), "not json");
    }

    #[test]
    fn a_file_that_cannot_be_read_is_kept_and_not_written_over() {
        let (dir, store) = store();
        store.update(&mut |s| s.watched = vec!["me/app".into()]).unwrap();
        assert_eq!(store.load().watched, ["me/app"]);
        // A folder in its place cannot be read, the way a locked file cannot.
        let path = dir.path().join("sub").join("settings.json");
        std::fs::remove_file(&path).unwrap();
        std::fs::create_dir(&path).unwrap();
        assert_eq!(store.load().watched, ["me/app"]);
        assert!(store.update(&mut |s| s.autostart = true).is_err());
        assert!(path.is_dir() && !store.load().autostart);
    }

    #[test]
    fn what_was_told_is_kept_while_the_file_cannot_be_read() {
        let (dir, store) = store();
        store.update(&mut |s| s.watched = vec!["me/app".into()]).unwrap();
        store.load();
        let path = dir.path().join("sub").join("settings.json");
        let aside = path.with_extension("aside");
        std::fs::rename(&path, &aside).unwrap();
        std::fs::create_dir(&path).unwrap();
        store.remember(&mut |s| s.next_account = 7);
        assert_eq!((store.load().next_account, store.load().watched), (7, vec!["me/app".to_string()]));
        std::fs::remove_dir(&path).unwrap();
        std::fs::rename(&aside, &path).unwrap();
        store.remember(&mut |s| s.signed_out = true);
        let again = JsonSettings::new(path).load();
        assert_eq!((again.next_account, again.signed_out, again.watched), (7, true, vec!["me/app".to_string()]));
    }

    #[test]
    fn nothing_is_kept_on_top_of_a_file_never_read() {
        let (dir, store) = store();
        let path = dir.path().join("sub").join("settings.json");
        std::fs::create_dir_all(&path).unwrap();
        store.remember(&mut |s| s.next_account = 7);
        std::fs::remove_dir(&path).unwrap();
        std::fs::write(&path, serde_json::to_vec(&Settings { watched: vec!["me/app".into()], ..Settings::default() }).unwrap()).unwrap();
        assert_eq!((store.load().next_account, store.load().watched), (Settings::default().next_account, vec!["me/app".to_string()]));
    }

    /// A folder where the new file is first written stops every write.
    fn blocked(dir: &tempfile::TempDir) -> PathBuf {
        let temp = dir.path().join("sub").join("settings.json.tmp");
        std::fs::create_dir(&temp).unwrap();
        temp
    }

    #[test]
    fn what_is_remembered_survives_a_failed_write() {
        let (dir, store) = store();
        store.update(&mut |s| s.watched = vec!["me/app".into()]).unwrap();
        let block = blocked(&dir);
        assert!(!store.remember(&mut |s| s.next_account = 7));
        store.remember(&mut |s| s.signed_out = true);
        assert_eq!((store.load().next_account, store.load().signed_out), (7, true));
        // Written with the next change that can be.
        std::fs::remove_dir(block).unwrap();
        store.update(&mut |s| s.autostart = true).unwrap();
        let again = JsonSettings::new(dir.path().join("sub").join("settings.json")).load();
        assert_eq!((again.next_account, again.autostart, again.watched), (7, true, vec!["me/app".to_string()]));
    }

    #[test]
    fn a_failed_update_changes_nothing() {
        let (dir, store) = store();
        store.update(&mut |s| s.watched = vec!["me/app".into()]).unwrap();
        blocked(&dir);
        assert!(store.update(&mut |s| s.autostart = true).is_err());
        assert!(!store.load().autostart);
    }

    #[test]
    fn a_file_that_is_not_text_is_backed_up_and_stays_writable() {
        let (dir, store) = store();
        let path = dir.path().join("sub").join("settings.json");
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        std::fs::write(&path, [0xff, 0xfe, 0x00]).unwrap();
        store.update(&mut |s| s.autostart = true).unwrap();
        assert!(store.load().autostart && path.with_extension("json.bak").exists());
    }
}
