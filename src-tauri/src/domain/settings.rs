use super::accounts::Account;
use super::alerts::{AlertLedger, Mutes};
use super::bells::Bells;
use super::link::Codes;
use super::model::RunKey;
use super::quiet::QuietHours;
use super::ready::PullKey;
use super::runners::RunnerMemory;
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
}
