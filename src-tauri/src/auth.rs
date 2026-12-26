//! Where the GitHub token comes from. It is never written anywhere but Windows Credential Manager.
use crate::domain::accounts::{Account, Source};
use crate::ports::{ApiError, GhCli, TokenStore, TokenVault};
use serde::Deserialize;
use std::collections::HashMap;
use std::process::{Command, Stdio};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

#[cfg(windows)]
use std::os::windows::process::CommandExt;
#[cfg(windows)]
const CREATE_NO_WINDOW: u32 = 0x0800_0000;

/// `gh`, without a console window flashing up.
fn gh(args: &[&str]) -> Command {
    let mut command = Command::new("gh");
    command.args(args);
    #[cfg(windows)]
    command.creation_flags(CREATE_NO_WINDOW);
    command
}

/// The github.com users, the active one first, in the answer of `gh auth status --json hosts`; None if it cannot be read.
pub fn parse_gh_users(json: &str) -> Option<Vec<String>> {
    #[derive(Deserialize)]
    struct Status {
        hosts: HashMap<String, Vec<User>>,
    }
    #[derive(Deserialize)]
    struct User {
        login: String,
        #[serde(default)]
        active: bool,
    }
    let mut status: Status = serde_json::from_str(json).ok()?;
    let mut users = status.hosts.remove("github.com").unwrap_or_default();
    // The active one first: it is the login version 0.2.0 used.
    users.sort_by_key(|user| !user.active);
    Some(users.into_iter().map(|user| user.login).filter(|login| !login.is_empty()).collect())
}

/// What a command answered.
pub struct Said {
    pub ok: bool,
    pub out: String,
    pub err: String,
}

/// Why a command answered nothing.
pub enum Stall {
    Slow,
    Missing,
}

type Run<'a> = dyn Fn(&[&str]) -> Result<Said, Stall> + 'a;

/// Longer than this and `gh` is stuck; checking must not wait for it.
const PATIENCE: Duration = Duration::from_secs(10);

/// Runs a command with a small output, stopping it when it takes too long.
fn run_limited(mut command: Command, limit: Duration) -> Result<Said, Stall> {
    command.stdin(Stdio::null()).stdout(Stdio::piped()).stderr(Stdio::piped());
    let mut child = command.spawn().map_err(|_| Stall::Missing)?;
    let deadline = Instant::now() + limit;
    while child.try_wait().map_err(|_| Stall::Missing)?.is_none() {
        if Instant::now() >= deadline {
            let _ = child.kill();
            let _ = child.wait();
            return Err(Stall::Slow);
        }
        std::thread::sleep(Duration::from_millis(20));
    }
    let output = child.wait_with_output().map_err(|_| Stall::Missing)?;
    Ok(Said {
        ok: output.status.success(),
        out: String::from_utf8_lossy(&output.stdout).into_owned(),
        err: String::from_utf8_lossy(&output.stderr).into_owned(),
    })
}

fn run_gh(args: &[&str]) -> Result<Said, Stall> {
    run_limited(gh(args), PATIENCE)
}

/// The users in the plain `gh auth status` of versions before 2.81, the active one first.
pub fn parse_gh_text(text: &str) -> Option<Vec<String>> {
    let mut users: Vec<(bool, String)> = Vec::new();
    // Whether the lines below a user still belong to a github.com one.
    let mut ours = false;
    for line in text.lines() {
        let named = ["to github.com account ", "to github.com as "]
            .iter()
            .find_map(|mark| line.split_once(mark))
            .and_then(|(_, rest)| rest.split_whitespace().next());
        if let Some(name) = named {
            users.push((false, name.to_string()));
            ours = true;
        } else if line.contains("Logged in to") || line.contains("log in to") {
            ours = false;
        } else if ours && line.trim() == "- Active account: true"
            && let Some(last) = users.last_mut()
        {
            last.0 = true;
        }
    }
    if users.is_empty() {
        return text.contains("not logged into any").then(Vec::new);
    }
    users.sort_by_key(|(active, _)| !active);
    Some(users.into_iter().map(|(_, name)| name).collect())
}

fn users_from(run: &Run) -> Option<Vec<String>> {
    // The exit status is ignored: it fails when any login has expired, but still lists them.
    let json = run(&["auth", "status", "--json", "hosts"]).ok()?;
    if let Some(users) = parse_gh_users(&json.out) {
        return Some(users);
    }
    if !json.err.contains("unknown flag") {
        return None;
    }
    let text = run(&["auth", "status"]).ok()?;
    parse_gh_text(&format!("{}\n{}", text.out, text.err))
}

fn token_from(run: &Run, user: &str) -> Result<Option<String>, Stall> {
    let base = ["auth", "token", "--hostname", "github.com"];
    let mut said = run(&[&base[..], &["--user", user]].concat())?;
    // Versions that do not know the flag hold one login only. Any other failure must not
    // be answered with whoever happens to be signed in.
    if !said.ok && said.err.contains("unknown flag: --user") {
        said = run(&base)?;
    }
    Ok(said.ok.then(|| said.out.trim().to_string()).filter(|token| !token.is_empty()))
}

/// The installed GitHub command line.
pub struct SystemGh;

impl GhCli for SystemGh {
    fn users(&self) -> Option<Vec<String>> {
        users_from(&run_gh)
    }
}

/// Credential Manager for pasted tokens, `gh` for its own users.
pub struct SystemVault;

impl TokenVault for SystemVault {
    fn for_account(&self, account: &Account) -> Arc<dyn TokenStore> {
        match &account.source {
            Source::Gh { user } => Arc::new(GhCliToken::for_user(user.clone())),
            Source::Token => Arc::new(CredentialToken::for_account(&account.id)),
        }
    }

    fn legacy(&self) -> Arc<dyn TokenStore> {
        Arc::new(CredentialToken::legacy())
    }

    fn legacy_token(&self) -> anyhow::Result<Option<String>> {
        match CredentialToken::legacy().entry().and_then(|e| e.get_password()) {
            Ok(token) => Ok(Some(token)),
            Err(keyring::Error::NoEntry) => Ok(None),
            Err(error) => Err(error.into()),
        }
    }
}

/// The login of the GitHub command line, asked for on demand.
pub struct GhCliToken {
    user: String,
    /// Held in memory briefly so `gh` is not started for every request.
    recent: Mutex<Option<(Instant, String)>>,
    /// When `gh` was last too slow to say, with no earlier token to fall back on.
    stalled: Mutex<Option<Instant>>,
}

const RECENT: Duration = Duration::from_secs(60);

/// How long a `gh` that gave nothing is left alone, so one check waits for it only once.
const PAUSE: Duration = Duration::from_secs(30);

impl GhCliToken {
    pub fn for_user(user: String) -> Self {
        Self { user, recent: Mutex::default(), stalled: Mutex::default() }
    }

    fn token_using(&self, run: &Run) -> Option<String> {
        let mut recent = self.recent.lock().unwrap();
        if let Some((at, token)) = recent.as_ref()
            && at.elapsed() < RECENT
        {
            return Some(token.clone());
        }
        let mut stalled = self.stalled.lock().unwrap();
        if stalled.is_some_and(|at| at.elapsed() < PAUSE) {
            return None;
        }
        let said = token_from(run, &self.user);
        *stalled = (matches!(said, Err(Stall::Slow)) && recent.is_none()).then(Instant::now);
        match said {
            Ok(Some(token)) => {
                *recent = Some((Instant::now(), token.clone()));
                Some(token)
            }
            // A stuck `gh` says nothing about the login, so the last token stands.
            // It counts as just asked, so the next requests do not wait for it too.
            Err(Stall::Slow) => recent.as_mut().map(|(at, token)| {
                *at = Instant::now();
                token.clone()
            }),
            Ok(None) | Err(Stall::Missing) => None,
        }
    }
}

impl TokenStore for GhCliToken {
    fn token(&self) -> Option<String> {
        self.token_using(&run_gh)
    }

    fn why_none(&self) -> ApiError {
        match *self.stalled.lock().unwrap() {
            Some(_) => ApiError::Other("The GitHub command line is not answering yet.".into()),
            None => ApiError::NoToken,
        }
    }

    fn save(&self, _token: &str) -> anyhow::Result<()> {
        anyhow::bail!("the gh login is read-only")
    }

    fn clear(&self) -> anyhow::Result<()> {
        *self.recent.lock().unwrap() = None;
        *self.stalled.lock().unwrap() = None;
        Ok(())
    }
}

/// A pasted token, kept in Windows Credential Manager.
pub struct CredentialToken {
    name: String,
}

impl CredentialToken {
    /// The single token of version 0.2.0.
    pub fn legacy() -> Self {
        Self { name: "github-token".into() }
    }

    pub fn for_account(id: &str) -> Self {
        Self { name: format!("account-{id}") }
    }

    fn entry(&self) -> keyring::Result<keyring::Entry> {
        keyring::Entry::new("com.actionsmonitor.app", &self.name)
    }
}

impl TokenStore for CredentialToken {
    fn token(&self) -> Option<String> {
        self.entry().and_then(|e| e.get_password()).ok()
    }

    fn save(&self, token: &str) -> anyhow::Result<()> {
        Ok(self.entry()?.set_password(token)?)
    }

    fn clear(&self) -> anyhow::Result<()> {
        match self.entry().and_then(|e| e.delete_credential()) {
            Ok(()) | Err(keyring::Error::NoEntry) => Ok(()),
            Err(error) => Err(error.into()),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn gh_users_are_listed_in_order_even_when_one_has_expired() {
        let json = r#"{"hosts":{"github.com":[{"state":"success","login":"me"},{"state":"error","login":"work"},{"state":"success","login":"now","active":true}],
            "ghe.example.com":[{"state":"success","login":"other"}]}}"#;
        assert_eq!(parse_gh_users(json), Some(vec!["now".to_string(), "me".to_string(), "work".to_string()]));
    }

    #[test]
    fn unreadable_gh_output_lists_nobody() {
        assert_eq!(parse_gh_users("not json"), None);
        assert_eq!(parse_gh_users(r#"{"hosts":{}}"#), Some(Vec::new()));
    }

    fn said(ok: bool, out: &str, err: &str) -> Result<Said, Stall> {
        Ok(Said { ok, out: out.into(), err: err.into() })
    }

    #[test]
    fn older_gh_users_are_read_from_its_text() {
        let newer = "github.com\n  \u{2713} Logged in to github.com account me (keyring)\n  - Active account: false\n  X Failed to log in to github.com account work (keyring)\n  - Active account: true\nghe.example.com\n  Logged in to ghe.example.com account other (keyring)\n";
        assert_eq!(parse_gh_text(newer), Some(vec!["work".to_string(), "me".to_string()]));
        let older = "github.com\n  \u{2713} Logged in to github.com as me (C:\\hosts.yml)\n";
        assert_eq!(parse_gh_text(older), Some(vec!["me".to_string()]));
        assert_eq!(parse_gh_text("You are not logged into any GitHub hosts. Run gh auth login to authenticate."), Some(Vec::new()));
        assert_eq!(parse_gh_text("something else"), None);
    }

    #[test]
    fn users_fall_back_to_the_text_when_gh_has_no_json() {
        let run = |args: &[&str]| {
            if args.contains(&"--json") {
                said(false, "", "unknown flag: --json")
            } else {
                said(true, "", "Logged in to github.com as me (x)")
            }
        };
        assert_eq!(users_from(&run), Some(vec!["me".to_string()]));
    }

    #[test]
    fn the_token_is_asked_without_a_user_only_when_gh_does_not_know_the_flag() {
        let old = |args: &[&str]| {
            if args.contains(&"--user") { said(false, "", "unknown flag: --user") } else { said(true, "t\n", "") }
        };
        assert!(matches!(token_from(&old, "me"), Ok(Some(token)) if token == "t"));
        let gone = |args: &[&str]| {
            if args.contains(&"--user") { said(false, "", "no oauth token found") } else { said(true, "another", "") }
        };
        assert!(matches!(token_from(&gone, "me"), Ok(None)));
        assert!(matches!(token_from(&|_: &[&str]| Err(Stall::Slow), "me"), Err(Stall::Slow)));
    }

    #[cfg(windows)]
    #[test]
    fn a_command_that_takes_too_long_is_stopped() {
        let mut slow = Command::new("ping");
        slow.args(["-n", "30", "127.0.0.1"]);
        let started = Instant::now();
        assert!(matches!(run_limited(slow, Duration::from_millis(300)), Err(Stall::Slow)));
        assert!(started.elapsed() < Duration::from_secs(5));
    }

    #[test]
    fn a_stuck_gh_is_not_waited_for_again_on_every_request() {
        let gh = GhCliToken::for_user("me".into());
        let long_ago = Instant::now().checked_sub(RECENT * 2).unwrap();
        *gh.recent.lock().unwrap() = Some((long_ago, "held".into()));
        let asked = std::cell::Cell::new(0);
        let stuck = |_: &[&str]| {
            asked.set(asked.get() + 1);
            Err(Stall::Slow)
        };
        assert_eq!(gh.token_using(&stuck).as_deref(), Some("held"));
        assert_eq!(gh.token_using(&stuck).as_deref(), Some("held"));
        assert_eq!(asked.get(), 1);
    }

    #[test]
    fn a_stuck_gh_with_nothing_held_is_not_a_sign_out() {
        let gh = GhCliToken::for_user("me".into());
        let asked = std::cell::Cell::new(0);
        let stuck = |_: &[&str]| {
            asked.set(asked.get() + 1);
            Err(Stall::Slow)
        };
        assert_eq!(gh.token_using(&stuck), None);
        assert!(matches!(gh.why_none(), ApiError::Other(_)));
        // The other repositories of the same check do not wait for it again.
        assert_eq!(gh.token_using(&stuck), None);
        assert_eq!(asked.get(), 1);

        *gh.stalled.lock().unwrap() = Instant::now().checked_sub(PAUSE * 2);
        let signed_out = |_: &[&str]| Ok(Said { ok: false, out: String::new(), err: "no oauth token".into() });
        assert_eq!(gh.token_using(&signed_out), None);
        assert_eq!(gh.why_none(), ApiError::NoToken);
    }
}
