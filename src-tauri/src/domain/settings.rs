use super::accounts::Account;
use super::alerts::{AlertLedger, Mutes};
use super::bells::Bells;
use super::link::Codes;
use super::model::RunKey;
use super::quiet::QuietHours;
use super::ready::PullKey;
use super::runners::RunnerMemory;
use super::through::Followed;
use super::told::Told;
use super::waiting::Waiting;
use chrono::{DateTime, Utc};
use serde::{Deserialize, Serialize};
use std::collections::{HashMap, HashSet};

/// The app's colours: what Windows uses, or one the user picked.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum Theme {
    #[default]
    System,
    Light,
    Dark,
}

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct Settings {
    pub watched: Vec<String>,
    pub mutes: Mutes,
    pub quiet: Option<QuietHours>,
    pub autostart: bool,
    pub theme: Theme,
    /// Set from the side bar: no notifications before then.
    pub paused_until: Option<DateTime<Utc>>,
    pub dismissed: HashSet<RunKey>,
    pub ledger: AlertLedger,
    pub signed_out: bool,
    /// None before the first start of 0.3.0, so an emptied list is not filled again.
    pub accounts: Option<Vec<Account>>,
    /// Which account reads each watched repository.
    pub owners: HashMap<String, String>,
    pub next_account: u32,
    /// Dollars a month the plan includes; GitHub does not say, so the user does.
    pub included_dollars: Option<u32>,
    /// The allowance warnings already given, by account id.
    pub usage_warned: HashMap<String, Warned>,
    /// The same for the forecast, which has no levels.
    pub forecast_warned: HashMap<String, Warned>,
    /// Pull requests told of as ready to merge.
    pub told_ready: HashSet<PullKey>,
    pub runners_online: RunnerMemory,
    /// What a Re-run button needs to work, so that a web page cannot press it.
    pub rerun_codes: Codes,
    /// Runs whose end is to be told.
    pub bells: Bells,
    /// Pull requests to merge once their checks pass.
    pub waiting: Vec<Waiting>,
    /// Merges whose end is to be told.
    pub followed: Vec<Followed>,
    /// Notifications held back until quiet hours or a pause end, oldest first.
    pub untold: Vec<Told>,
    /// The version whose news was seen last.
    pub seen_version: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Warned {
    /// Such as 2026-12.
    pub month: String,
    pub level: u8,
    pub included: u32,
}

/// GitHub Free.
const INCLUDED_DOLLARS: u32 = 12;

impl Settings {
    pub fn included_dollars(&self) -> u32 {
        self.included_dollars.unwrap_or(INCLUDED_DOLLARS)
    }

    pub fn new_account_id(&mut self) -> String {
        self.next_account += 1;
        format!("a{}", self.next_account)
    }

    /// Nothing has ever been set up here.
    pub fn is_new(&self) -> bool {
        self.accounts.is_none() && self.watched.is_empty()
    }

    pub fn accounts(&self) -> &[Account] {
        self.accounts.as_deref().unwrap_or_default()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn settings_saved_before_themes_follow_the_system() {
        let old: Settings = serde_json::from_str(r#"{"watched":["me/a"]}"#).unwrap();
        assert_eq!(old.theme, Theme::System);
        assert_eq!(serde_json::to_string(&Theme::Light).unwrap(), r#""light""#);
        assert_eq!(old.included_dollars(), 12);
        assert_eq!(old.bells, Bells::default());
    }

    #[test]
    fn only_a_first_start_is_new() {
        assert!(Settings::default().is_new());
        assert!(!Settings { accounts: Some(vec![]), ..Settings::default() }.is_new());
        assert!(!Settings { watched: vec!["me/a".into()], ..Settings::default() }.is_new());
    }

    #[test]
    fn an_agreement_to_merge_survives_a_restart() {
        use crate::domain::merge::{Target, Way};
        let old: Settings = serde_json::from_str(r#"{"watched":["me/a"],"bells":{}}"#).unwrap();
        assert!(old.waiting.is_empty() && old.followed.is_empty() && old.untold.is_empty());
        let target = Target { repo: "me/a".into(), number: 12, sha: "abc".into(), base: "main".into() };
        let new = Settings { waiting: vec![Waiting { target, way: Way::Squash, since: DateTime::UNIX_EPOCH }], ..old };
        assert_eq!(serde_json::from_str::<Settings>(&serde_json::to_string(&new).unwrap()).unwrap(), new);
    }
}
