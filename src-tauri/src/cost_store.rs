//! The minutes of this month's runs, kept as a JSON file. Losing it only means reading them again.
use crate::domain::costs::Spent;
use crate::domain::model::RunKey;
use crate::files::write_whole;
use crate::ports::CostStore;
use std::path::PathBuf;

pub struct JsonCosts(pub PathBuf);

impl CostStore for JsonCosts {
    fn load(&self) -> Vec<(RunKey, Spent)> {
        std::fs::read(&self.0).ok().and_then(|bytes| serde_json::from_slice(&bytes).ok()).unwrap_or_default()
    }

    fn save(&self, all: &[(RunKey, Spent)]) {
        if let Ok(bytes) = serde_json::to_vec(all) {
            let _ = write_whole(&self.0, &bytes);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::domain::costs::System;

    #[test]
    fn what_is_saved_is_read_again() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("sub").join("costs.json");
        let all = [((7, 2), Spent::from([(System::Linux, 3), (System::Mac, 1)])), ((8, 1), Spent::new())];
        JsonCosts(path.clone()).save(&all);
        assert_eq!(JsonCosts(path).load(), all);
    }

    #[test]
    fn a_broken_file_is_an_empty_one() {
        let path = tempfile::tempdir().unwrap().path().join("costs.json");
        let store = JsonCosts(path.clone());
        assert!(store.load().is_empty());
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        std::fs::write(&path, "{ half").unwrap();
        assert!(store.load().is_empty());
        store.save(&[((7, 1), Spent::new())]);
        assert_eq!(store.load().len(), 1);
        std::fs::remove_dir_all(path.parent().unwrap()).unwrap();
    }
}
