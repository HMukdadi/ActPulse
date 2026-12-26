//! Settings kept as a JSON file.
use crate::domain::settings::Settings;
use crate::ports::SettingsStore;
use std::path::PathBuf;
use std::sync::Mutex;

pub struct JsonSettings {
    path: PathBuf,
    writing: Mutex<()>,
    /// The last settings read, for when the file is locked or cannot be opened.
    last: Mutex<Settings>,
}

impl JsonSettings {
    pub fn new(path: PathBuf) -> Self {
        Self { path, writing: Mutex::default(), last: Mutex::default() }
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
}

impl SettingsStore for JsonSettings {
    fn load(&self) -> Settings {
        match self.read() {
            Ok(settings) => {
                *self.last.lock().unwrap() = settings.clone();
                settings
            }
            Err(_) => self.last.lock().unwrap().clone(),
        }
    }

    fn update(&self, change: &mut dyn FnMut(&mut Settings)) -> anyhow::Result<()> {
        let _writing = self.writing.lock().unwrap();
        // Never writes over a file it could not read.
        let mut settings = self.read()?;
        change(&mut settings);
        if let Some(dir) = self.path.parent() {
            std::fs::create_dir_all(dir)?;
        }
        // Write beside the file, then swap, so a crash cannot leave half a file.
        let temp = self.path.with_extension("json.tmp");
        std::fs::write(&temp, serde_json::to_vec_pretty(&settings)?)?;
        std::fs::rename(temp, &self.path)?;
        *self.last.lock().unwrap() = settings;
        Ok(())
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
