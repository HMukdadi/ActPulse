//! The GitHub logins the app watches with, and which one reads which repository.
use serde::{Deserialize, Serialize};
use std::collections::HashMap;

/// Where an account's token comes from.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "camelCase")]
pub enum Source {
    /// The GitHub command line, pinned to one of its users.
    Gh { user: String },
    /// A token the user pasted, kept in Credential Manager.
    Token,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Account {
    /// Never reused, so a stored token cannot be picked up by a later account.
    pub id: String,
    /// GitHub's name for the user. Only a label; empty until GitHub could be asked.
    pub login: String,
    pub source: Source,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RepoAccess {
    pub repo: String,
    pub can_write: bool,
}

/// Account id to the name shown for it.
pub fn display_names(accounts: &[Account]) -> HashMap<String, String> {
    let mut seen: HashMap<&str, u32> = HashMap::new();
    accounts
        .iter()
        .map(|account| {
            let login = if account.login.is_empty() { "GitHub" } else { &account.login };
            let count = seen.entry(login).or_default();
            *count += 1;
            let name = if *count == 1 { login.to_string() } else { format!("{login} ({count})") };
            (account.id.clone(), name)
        })
        .collect()
}

/// The account that reads a repository unless the user picks another: the first that may
/// re-run and cancel there, else the first that sees it. `listings` is in the order added.
pub fn default_owner(listings: &[(String, Vec<RepoAccess>)], repo: &str) -> Option<String> {
    let find = |writing: bool| {
        listings
            .iter()
            .find(|(_, repos)| repos.iter().any(|r| r.repo == repo && (r.can_write || !writing)))
            .map(|(id, _)| id.clone())
    };
    find(true).or_else(|| find(false))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::domain::settings::Settings;

    fn account(id: &str, login: &str) -> Account {
        Account { id: id.into(), login: login.into(), source: Source::Token }
    }

    fn access(repo: &str, can_write: bool) -> RepoAccess {
        RepoAccess { repo: repo.into(), can_write }
    }

    #[test]
    fn same_login_twice_is_numbered() {
        let names = display_names(&[account("a1", "work"), account("a2", "work"), account("a3", "")]);
        assert_eq!((names["a1"].as_str(), names["a2"].as_str(), names["a3"].as_str()), ("work", "work (2)", "GitHub"));
    }

    #[test]
    fn a_writer_wins_over_a_reader() {
        let listings = vec![
            ("a1".to_string(), vec![access("org/shared", false), access("org/both", true)]),
            ("a2".to_string(), vec![access("org/shared", true), access("org/both", true)]),
        ];
        assert_eq!(default_owner(&listings, "org/shared").as_deref(), Some("a2"));
        assert_eq!(default_owner(&listings, "org/both").as_deref(), Some("a1"));
        assert_eq!(default_owner(&listings, "org/unknown"), None);
    }

    #[test]
    fn ids_are_never_reused() {
        let mut settings = Settings::default();
        assert_eq!(settings.new_account_id(), "a1");
        settings.accounts = Some(Vec::new());
        assert_eq!(settings.new_account_id(), "a2");
    }

    #[test]
    fn settings_from_0_2_0_have_no_account_list() {
        let old: Settings = serde_json::from_str(r#"{"watched":["me/a"]}"#).unwrap();
        assert_eq!(old.accounts, None);
        let emptied = Settings { accounts: Some(Vec::new()), ..old };
        let again: Settings = serde_json::from_str(&serde_json::to_string(&emptied).unwrap()).unwrap();
        assert_eq!(again.accounts, Some(Vec::new()));
    }
}
