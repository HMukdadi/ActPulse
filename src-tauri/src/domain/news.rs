//! Whether to show what an update changed.
use serde::Serialize;

/// The app was updated since the user last saw what is new.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct Updated {
    /// None when that version did not note itself, as those before 0.11.0.
    pub from: Option<String>,
}

/// `seen`: the version whose news was seen last. The first start of all notes its own.
pub fn updated(seen: Option<&str>, current: &str) -> Option<Updated> {
    (seen != Some(current)).then(|| Updated { from: seen.map(str::to_string) })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn an_update_from_a_version_that_noted_nothing() {
        assert_eq!(updated(None, "0.11.0"), Some(Updated { from: None }));
    }

    #[test]
    fn the_same_version_is_no_news() {
        assert_eq!(updated(Some("0.11.0"), "0.11.0"), None);
        assert_eq!(updated(Some("0.11.0"), "0.12.0"), Some(Updated { from: Some("0.11.0".into()) }));
    }
}
