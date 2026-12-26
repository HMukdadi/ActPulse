//! The `actpulse://` links that notifications carry. Any web page can open one too, so a link
//! that changes something needs a code that only the notification has.
use super::model::RunKey;
use serde::{Deserialize, Serialize};
use std::collections::VecDeque;
use std::fmt;

const SCHEME: &str = "actpulse:";
const CODES_KEPT: usize = 50;

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Link {
    Open,
    Insights,
    Pulls,
    Run(RunKey),
    Rerun { repo: String, run: RunKey, code: String },
}

impl Link {
    /// None for anything `Display` would not have written.
    pub fn parse(text: &str) -> Option<Link> {
        let rest = text.strip_prefix(SCHEME)?.strip_prefix("//")?;
        // Windows may add a slash to a link that has no path.
        let parts: Vec<&str> = rest.strip_suffix('/').unwrap_or(rest).split('/').collect();
        Some(match parts[..] {
            ["open"] => Link::Open,
            ["insights"] => Link::Insights,
            ["pulls"] => Link::Pulls,
            ["run", id, attempt] => Link::Run(run_key(id, attempt)?),
            ["rerun", owner, name, id, attempt, code] if is_name(owner) && is_name(name) && !code.is_empty() => {
                Link::Rerun { repo: format!("{owner}/{name}"), run: run_key(id, attempt)?, code: code.into() }
            }
            _ => return None,
        })
    }
}

fn run_key(id: &str, attempt: &str) -> Option<RunKey> {
    Some((id.parse().ok()?, attempt.parse().ok()?))
}

/// What GitHub allows in an owner or repository name. The name becomes part of a request.
fn is_name(text: &str) -> bool {
    !matches!(text, "" | "." | "..") && text.chars().all(|c| c.is_ascii_alphanumeric() || "-_.".contains(c))
}

impl fmt::Display for Link {
    fn fmt(&self, f: &mut fmt::Formatter) -> fmt::Result {
        write!(f, "{SCHEME}//")?;
        match self {
            Link::Open => write!(f, "open"),
            Link::Insights => write!(f, "insights"),
            Link::Pulls => write!(f, "pulls"),
            Link::Run((id, attempt)) => write!(f, "run/{id}/{attempt}"),
            Link::Rerun { repo, run: (id, attempt), code } => write!(f, "rerun/{repo}/{id}/{attempt}/{code}"),
        }
    }
}

/// The link the app was opened with. One that cannot be read still opens the app.
pub fn in_args(args: &[String]) -> Option<Link> {
    let link = args.iter().find(|a| a.starts_with(SCHEME))?;
    Some(Link::parse(link).unwrap_or(Link::Open))
}

/// The codes of the re-run buttons not used yet, oldest first.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Codes(VecDeque<(RunKey, String)>);

impl Codes {
    pub fn give(&mut self, run: RunKey, code: String) {
        self.0.push_back((run, code));
        while self.0.len() > CODES_KEPT {
            self.0.pop_front();
        }
    }

    /// Whether this code was given for this run. It works once.
    pub fn take(&mut self, run: RunKey, code: &str) -> bool {
        let found = self.0.iter().position(|(r, c)| *r == run && c == code);
        found.and_then(|at| self.0.remove(at)).is_some()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::domain::settings::Settings;

    fn rerun(repo: &str) -> Link {
        Link::Rerun { repo: repo.into(), run: (7, 2), code: "0af9".into() }
    }

    #[test]
    fn every_link_reads_back() {
        for (link, text) in [
            (Link::Open, "actpulse://open"),
            (Link::Insights, "actpulse://insights"),
            (Link::Pulls, "actpulse://pulls"),
            (Link::Run((123, 2)), "actpulse://run/123/2"),
            (rerun("Me-1/my_app.js"), "actpulse://rerun/Me-1/my_app.js/7/2/0af9"),
        ] {
            assert_eq!(link.to_string(), text);
            assert_eq!(Link::parse(text), Some(link));
        }
    }

    #[test]
    fn a_slash_added_by_windows_changes_nothing() {
        assert_eq!(Link::parse("actpulse://insights/"), Some(Link::Insights));
        assert_eq!(Link::parse("actpulse://run/1/2/"), Some(Link::Run((1, 2))));
    }

    #[test]
    fn other_schemes_and_broken_links_are_not_links() {
        for text in [
            "https://x",
            "actpulse://",
            "actpulse://run/abc/1",
            "actpulse://run/1",
            "actpulse://run/1/2/3",
            "actpulse://rerun/me/app/1/1",
            "actpulse://rerun/me/app/1/1/",
            "actpulse://delete/1/1",
        ] {
            assert_eq!(Link::parse(text), None, "{text}");
        }
    }

    #[test]
    fn a_repo_with_odd_characters_is_refused() {
        for repo in ["me/a?b", "me/a%2Fb", "me/a b", "me/..", "./app", "/app", "me/é"] {
            assert_eq!(Link::parse(&format!("actpulse://rerun/{repo}/7/2/0af9")), None, "{repo}");
        }
    }

    #[test]
    fn an_unreadable_link_still_opens_the_app() {
        let args = |list: &[&str]| list.iter().map(|a| a.to_string()).collect::<Vec<_>>();
        assert_eq!(in_args(&args(&["app", "actpulse://run/x"])), Some(Link::Open));
        assert_eq!(in_args(&args(&["app", "actpulse://run/1/1"])), Some(Link::Run((1, 1))));
        assert_eq!(in_args(&args(&["app", "--tray"])), None);
    }

    #[test]
    fn a_code_works_once() {
        let mut codes = Codes::default();
        codes.give((1, 1), "aa".into());
        assert!(codes.take((1, 1), "aa"));
        assert!(!codes.take((1, 1), "aa"));
    }

    #[test]
    fn a_code_of_another_run_does_not_work() {
        let mut codes = Codes::default();
        codes.give((1, 1), "aa".into());
        assert!(!codes.take((2, 1), "aa"));
        assert!(!codes.take((1, 1), "bb"));
        assert!(codes.take((1, 1), "aa"));
    }

    #[test]
    fn only_the_newest_fifty_codes_are_kept() {
        let mut codes = Codes::default();
        for id in 0..51 {
            codes.give((id, 1), "aa".into());
        }
        assert!(!codes.take((0, 1), "aa"));
        assert!(codes.take((1, 1), "aa"));
        assert!(codes.take((50, 1), "aa"));
    }

    #[test]
    fn codes_survive_a_restart_and_older_settings_have_none() {
        let old: Settings = serde_json::from_str(r#"{"watched":["me/a"]}"#).unwrap();
        assert_eq!(old.rerun_codes, Codes::default());
        let mut settings = old;
        settings.rerun_codes.give((1, 1), "aa".into());
        let saved = serde_json::to_string(&settings).unwrap();
        let mut read: Settings = serde_json::from_str(&saved).unwrap();
        assert!(read.rerun_codes.take((1, 1), "aa"));
    }
}
