//! Adding, removing and carrying over accounts.
use crate::domain::accounts::{default_owner, display_names, Account, RepoAccess, Source};
use crate::engine::refused;
use crate::ports::{AccountApi, ApiError, GhCli, SettingsStore, TokenStore, TokenVault};
use serde::Serialize;
use std::sync::Arc;

#[derive(Debug, Serialize)]
pub struct ListedRepo {
    pub name: String,
    /// The accounts that see it, in the order added.
    pub accounts: Vec<String>,
    pub default: String,
}

#[derive(Debug, Serialize)]
pub struct Failed {
    /// The account's shown name.
    pub account: String,
    pub message: String,
}

#[derive(Debug, Serialize)]
pub struct Listing {
    pub repos: Vec<ListedRepo>,
    pub failed: Vec<Failed>,
}

/// A token not stored yet, so it can be checked before anything changes.
struct Candidate(String);

impl TokenStore for Candidate {
    fn token(&self) -> Option<String> {
        Some(self.0.clone())
    }
    fn save(&self, _: &str) -> anyhow::Result<()> {
        anyhow::bail!("not stored")
    }
    fn clear(&self) -> anyhow::Result<()> {
        Ok(())
    }
}

type Probe = Box<dyn Fn(Arc<dyn TokenStore>) -> Arc<dyn AccountApi> + Send + Sync>;

pub struct Accounts {
    settings: Arc<dyn SettingsStore>,
    vault: Arc<dyn TokenVault>,
    gh: Arc<dyn GhCli>,
    probe: Probe,
}

/// What each account can see, and which could not be asked.
struct Seen {
    listings: Vec<(String, Vec<RepoAccess>)>,
    failed: Vec<(String, ApiError)>,
}

const REFUSED_TOKEN: &str = "GitHub did not accept that token.";

fn refused_gh(user: &str) -> String {
    format!("GitHub did not accept the command line login for {user}.")
}

fn text_of(error: impl std::fmt::Display) -> String {
    error.to_string()
}

impl Accounts {
    pub fn new(settings: Arc<dyn SettingsStore>, vault: Arc<dyn TokenVault>, gh: Arc<dyn GhCli>, probe: Probe) -> Self {
        Self { settings, vault, gh, probe }
    }

    /// The login a token belongs to; `refusal` is said when GitHub rejects it.
    async fn login_of(&self, token: Arc<dyn TokenStore>, refusal: &str) -> Result<String, String> {
        (self.probe)(token).whoami().await.map_err(|error| match error {
            ApiError::Unauthorized | ApiError::NoToken => refusal.to_string(),
            other => refused(other),
        })
    }

    fn account(&self, id: &str) -> Result<Account, String> {
        let settings = self.settings.load();
        settings.accounts().iter().find(|a| a.id == id).cloned().ok_or_else(|| "That account was removed.".into())
    }

    /// Adds an account under a new id and gives it the watched repos that have none, all in one
    /// write. A pasted token is stored first, so no account lacks one. With `migrating`, nothing
    /// happens if an account list appeared meanwhile.
    fn keep(&self, login: String, source: Source, token: Option<&str>, migrating: bool) -> Result<(), String> {
        let mut id = String::new();
        self.settings.update(&mut |s| id = s.new_account_id()).map_err(text_of)?;
        let account = Account { id: id.clone(), login, source };
        let store = self.vault.for_account(&account);
        if let Some(token) = token {
            store.save(token).map_err(text_of)?;
        }
        let mut added = false;
        let written = self.settings.update(&mut |s| {
            if migrating && s.accounts.is_some() {
                return;
            }
            let accounts = s.accounts.get_or_insert_default();
            accounts.push(account.clone());
            let ids: Vec<String> = accounts.iter().map(|a| a.id.clone()).collect();
            for repo in &s.watched {
                if !s.owners.get(repo).is_some_and(|owner| ids.contains(owner)) {
                    s.owners.insert(repo.clone(), id.clone());
                }
            }
            added = true;
        });
        if (written.is_err() || !added) && token.is_some() {
            let _ = store.clear();
        }
        written.map_err(text_of)?;
        if added { Ok(()) } else { Err("An account was added meanwhile.".into()) }
    }

    pub async fn add_token(&self, token: &str) -> Result<(), String> {
        let token = token.trim();
        let login = self.login_of(Arc::new(Candidate(token.into())), REFUSED_TOKEN).await?;
        self.keep(login, Source::Token, Some(token), false)
    }

    pub async fn add_gh(&self, user: &str) -> Result<(), String> {
        let source = Source::Gh { user: user.into() };
        if self.settings.load().accounts().iter().any(|a| a.source == source) {
            return Err(format!("{user} is already added."));
        }
        let wanted = Account { id: String::new(), login: user.into(), source: source.clone() };
        let login = self.login_of(self.vault.for_account(&wanted), &refused_gh(user)).await?;
        self.keep(login, source, None, false)
    }

    /// Replaces one account's token. Another user's token is refused, so repos keep their account.
    pub async fn sign_in_again(&self, id: &str, token: Option<&str>) -> Result<(), String> {
        let account = self.account(id)?;
        let store = self.vault.for_account(&account);
        match (&account.source, token.map(str::trim)) {
            (Source::Gh { user }, _) => self.login_of(store, &refused_gh(user)).await.map(drop),
            (Source::Token, Some(token)) if !token.is_empty() => {
                let login = self.login_of(Arc::new(Candidate(token.into())), REFUSED_TOKEN).await?;
                if !account.login.is_empty() && login != account.login {
                    return Err(format!("That token belongs to {login}, not {}.", account.login));
                }
                store.save(token).map_err(text_of)?;
                if let Err(removed) = self.account(id) {
                    let _ = store.clear();
                    return Err(removed);
                }
                self.set_login(id, &login);
                Ok(())
            }
            (Source::Token, _) => Err("Paste a token.".into()),
        }
    }

    async fn seen(&self, accounts: &[Account]) -> Seen {
        let mut seen = Seen { listings: Vec::new(), failed: Vec::new() };
        for account in accounts {
            match (self.probe)(self.vault.for_account(account)).repo_access().await {
                Ok(repos) => seen.listings.push((account.id.clone(), repos)),
                Err(error) => seen.failed.push((account.id.clone(), error)),
            }
        }
        seen
    }

    /// Its watched repos move to an account that can see them. When one could not be asked,
    /// they are kept under it, so a network blip never drops a repo.
    pub async fn remove(&self, id: &str) -> Result<(), String> {
        let account = self.account(id)?;
        let others: Vec<Account> = self.settings.load().accounts().iter().filter(|a| a.id != id).cloned().collect();
        let seen = self.seen(&others).await;
        // First, so that a token is never left behind without an account to remove it from.
        self.vault
            .for_account(&account)
            .clear()
            .map_err(|_| "Windows would not delete the saved token, so the account was kept. Try again.")?;
        self.settings
            .update(&mut |s| {
                s.accounts.get_or_insert_default().retain(|a| a.id != id);
                let orphans: Vec<String> = s.watched.iter().filter(|r| s.owners.get(*r).map(String::as_str) == Some(id)).cloned().collect();
                for repo in orphans {
                    let next = default_owner(&seen.listings, &repo).or_else(|| seen.failed.first().map(|f| f.0.clone()));
                    match next {
                        Some(next) => drop(s.owners.insert(repo, next)),
                        None => {
                            s.owners.remove(&repo);
                            s.watched.retain(|r| *r != repo);
                        }
                    }
                }
            })
            .map_err(text_of)
    }

    /// Command line logins not added yet.
    pub fn gh_logins(&self) -> Vec<String> {
        let added = self.settings.load();
        let mut users = self.gh.users().unwrap_or_default();
        users.retain(|user| !added.accounts().iter().any(|a| matches!(&a.source, Source::Gh { user: u } if u == user)));
        users
    }

    pub async fn repos(&self) -> Listing {
        let settings = self.settings.load();
        let names = display_names(settings.accounts());
        let seen = self.seen(settings.accounts()).await;
        let mut all: Vec<&String> = seen.listings.iter().flat_map(|(_, repos)| repos.iter().map(|r| &r.repo)).collect();
        all.sort();
        all.dedup();
        let repos = all
            .into_iter()
            .map(|name| ListedRepo {
                name: name.clone(),
                accounts: seen.listings.iter().filter(|(_, repos)| repos.iter().any(|r| &r.repo == name)).map(|(id, _)| id.clone()).collect(),
                default: default_owner(&seen.listings, name).unwrap_or_default(),
            })
            .collect();
        let failed = seen
            .failed
            .into_iter()
            .map(|(id, error)| Failed { account: names.get(&id).cloned().unwrap_or_default(), message: refused(error) })
            .collect();
        Listing { repos, failed }
    }

    /// Turns the single login of 0.2.0 into the first account. Writes the list only once the
    /// answer is known, so it is tried again when the old token or `gh` cannot be read.
    pub async fn migrate(&self) {
        let settings = self.settings.load();
        if settings.accounts.is_some() {
            return;
        }
        if settings.signed_out {
            let _ = self.vault.legacy().clear();
            let _ = self.settings.update(&mut |s| {
                s.accounts.get_or_insert_default();
            });
            return;
        }
        let Ok(old) = self.vault.legacy_token() else { return };
        if let Some(token) = old {
            let legacy = self.vault.legacy();
            let login = (self.probe)(legacy.clone()).whoami().await.unwrap_or_default();
            // The old entry goes only once the new one is written.
            if self.keep(login, Source::Token, Some(&token), true).is_ok() {
                let _ = legacy.clear();
            }
        } else if let Some(user) = self.gh.users().and_then(|users| users.into_iter().next()) {
            let _ = self.keep(user.clone(), Source::Gh { user }, None, true);
        }
    }

    fn set_login(&self, id: &str, login: &str) {
        let _ = self.settings.update(&mut |s| {
            for found in s.accounts.get_or_insert_default().iter_mut().filter(|a| a.id == id) {
                found.login = login.to_string();
            }
        });
    }

    /// Asks again for logins that could not be read, only of accounts that are answering.
    pub async fn fill_logins(&self, answering: &[String]) {
        let settings = self.settings.load();
        for account in settings.accounts().iter().filter(|a| a.login.is_empty() && answering.contains(&a.id)) {
            if let Ok(login) = (self.probe)(self.vault.for_account(account)).whoami().await {
                self.set_login(&account.id, &login);
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use async_trait::async_trait;
    use crate::domain::settings::Settings;
    use crate::settings::JsonSettings;
    use std::collections::HashMap;
    use std::sync::Mutex;

    #[derive(Default)]
    struct Token(Mutex<Option<String>>, Mutex<bool>);
    impl TokenStore for Token {
        fn token(&self) -> Option<String> { self.0.lock().unwrap().clone() }
        fn save(&self, token: &str) -> anyhow::Result<()> {
            *self.0.lock().unwrap() = Some(token.into());
            Ok(())
        }
        fn clear(&self) -> anyhow::Result<()> {
            anyhow::ensure!(!*self.1.lock().unwrap(), "Windows would not delete it");
            *self.0.lock().unwrap() = None;
            Ok(())
        }
    }

    /// Pasted tokens live in `slots`; a gh user's token is `gh-<user>`.
    #[derive(Default)]
    struct Vault {
        slots: Mutex<HashMap<String, Arc<Token>>>,
        legacy: Arc<Token>,
        unreadable: Mutex<bool>,
    }
    impl Vault {
        fn slot(&self, id: &str) -> Arc<Token> {
            self.slots.lock().unwrap().entry(id.into()).or_default().clone()
        }
    }
    impl TokenVault for Vault {
        fn for_account(&self, account: &Account) -> Arc<dyn TokenStore> {
            match &account.source {
                Source::Gh { user } => Arc::new(Token(Mutex::new(Some(format!("gh-{user}"))), Mutex::default())),
                Source::Token => self.slot(&account.id),
            }
        }
        fn legacy(&self) -> Arc<dyn TokenStore> { self.legacy.clone() }
        fn legacy_token(&self) -> anyhow::Result<Option<String>> {
            anyhow::ensure!(!*self.unreadable.lock().unwrap(), "locked");
            Ok(self.legacy.token())
        }
    }

    type Answer = (Result<String, ApiError>, Result<Vec<RepoAccess>, ApiError>);

    /// What GitHub says for each token; an unknown token is refused.
    #[derive(Default)]
    struct GitHub(Mutex<HashMap<String, Answer>>, Mutex<Option<Hook>>);
    type Hook = Box<dyn FnOnce() + Send>;
    struct Probe(Arc<GitHub>, Arc<dyn TokenStore>);
    #[async_trait]
    impl AccountApi for Probe {
        async fn whoami(&self) -> Result<String, ApiError> {
            let token = self.1.token().ok_or(ApiError::NoToken)?;
            if let Some(meanwhile) = self.0.1.lock().unwrap().take() {
                meanwhile();
            }
            self.0.0.lock().unwrap().get(&token).map_or(Err(ApiError::Unauthorized), |a| a.0.clone())
        }
        async fn repo_access(&self) -> Result<Vec<RepoAccess>, ApiError> {
            let token = self.1.token().ok_or(ApiError::NoToken)?;
            self.0.0.lock().unwrap().get(&token).map_or(Err(ApiError::Unauthorized), |a| a.1.clone())
        }
    }

    struct Gh(Mutex<Option<Vec<String>>>);
    impl GhCli for Gh {
        fn users(&self) -> Option<Vec<String>> { self.0.lock().unwrap().clone() }
    }

    struct World {
        accounts: Accounts,
        settings: Arc<JsonSettings>,
        vault: Arc<Vault>,
        github: Arc<GitHub>,
        gh: Arc<Gh>,
        _dir: tempfile::TempDir,
    }

    impl World {
        /// `repos`: (name, may write).
        fn knows(&self, token: &str, login: &str, repos: &[(&str, bool)]) {
            let repos = repos.iter().map(|(r, w)| RepoAccess { repo: (*r).into(), can_write: *w }).collect();
            self.github.0.lock().unwrap().insert(token.into(), (Ok(login.into()), Ok(repos)));
        }
        fn fails(&self, token: &str, error: ApiError) {
            self.github.0.lock().unwrap().insert(token.into(), (Err(error.clone()), Err(error)));
        }
        fn watch(&self, pairs: &[(&str, &str)]) {
            self.settings.update(&mut |s| {
                s.watched = pairs.iter().map(|p| p.0.to_string()).collect();
                s.owners = pairs.iter().filter(|p| !p.1.is_empty()).map(|p| (p.0.into(), p.1.into())).collect();
            }).unwrap();
        }
        fn now(&self) -> Settings { self.settings.load() }
    }

    fn world() -> World {
        let dir = tempfile::tempdir().unwrap();
        let settings = Arc::new(JsonSettings::new(dir.path().join("settings.json")));
        let (vault, github, gh) = (Arc::new(Vault::default()), Arc::new(GitHub::default()), Arc::new(Gh(Mutex::new(Some(Vec::new())))));
        let remote = github.clone();
        let accounts = Accounts::new(settings.clone(), vault.clone(), gh.clone(), Box::new(move |token| {
            Arc::new(Probe(remote.clone(), token)) as Arc<dyn AccountApi>
        }));
        World { accounts, settings, vault, github, gh, _dir: dir }
    }

    #[tokio::test]
    async fn adding_stores_the_token_under_a_new_account() {
        let w = world();
        w.knows("t1", "me", &[]);
        w.accounts.add_token(" t1 ").await.unwrap();
        let account = w.now().accounts()[0].clone();
        assert_eq!((account.login.as_str(), account.source), ("me", Source::Token));
        assert_eq!(w.vault.slot(&account.id).token().as_deref(), Some("t1"));
    }

    #[tokio::test]
    async fn the_settings_file_never_holds_a_token() {
        let w = world();
        w.knows("secret-token", "me", &[]);
        w.accounts.add_token("secret-token").await.unwrap();
        let file = std::fs::read_to_string(w._dir.path().join("settings.json")).unwrap();
        assert!(!file.contains("secret"), "{file}");
    }

    #[tokio::test]
    async fn a_refused_token_changes_nothing() {
        let w = world();
        let error = w.accounts.add_token("bad").await.unwrap_err();
        assert_eq!(error, "GitHub did not accept that token.");
        assert_eq!(w.now().accounts, None);
        assert!(w.vault.slots.lock().unwrap().is_empty());
    }

    #[tokio::test]
    async fn two_tokens_with_one_login_are_two_accounts() {
        let w = world();
        w.knows("t1", "me", &[]);
        w.knows("t2", "me", &[]);
        w.accounts.add_token("t1").await.unwrap();
        w.accounts.add_token("t2").await.unwrap();
        assert_eq!(w.now().accounts().len(), 2);
    }

    #[tokio::test]
    async fn a_gh_login_is_added_once() {
        let w = world();
        w.knows("gh-work", "work", &[]);
        *w.gh.0.lock().unwrap() = Some(vec!["work".into(), "me".into()]);
        w.accounts.add_gh("work").await.unwrap();
        assert!(w.accounts.add_gh("work").await.is_err());
        assert_eq!(w.accounts.gh_logins(), ["me"]);
        assert!(w.accounts.add_gh("me").await.unwrap_err().contains("command line login for me"));
    }

    #[tokio::test]
    async fn sign_in_again_with_another_login_is_refused() {
        let w = world();
        w.knows("old", "me", &[]);
        w.knows("other", "work", &[]);
        w.knows("new", "me", &[]);
        w.accounts.add_token("old").await.unwrap();
        let id = w.now().accounts()[0].id.clone();
        assert!(w.accounts.sign_in_again(&id, Some("other")).await.is_err());
        assert_eq!(w.vault.slot(&id).token().as_deref(), Some("old"));
        w.accounts.sign_in_again(&id, Some("new")).await.unwrap();
        assert_eq!(w.vault.slot(&id).token().as_deref(), Some("new"));
    }

    async fn two_accounts(w: &World, first: &[(&str, bool)], second: &[(&str, bool)]) -> (String, String) {
        w.knows("t1", "me", first);
        w.knows("t2", "work", second);
        w.accounts.add_token("t1").await.unwrap();
        w.accounts.add_token("t2").await.unwrap();
        let ids: Vec<String> = w.now().accounts().iter().map(|a| a.id.clone()).collect();
        (ids[0].clone(), ids[1].clone())
    }

    #[tokio::test]
    async fn removing_moves_a_shared_repo_and_drops_the_rest() {
        let w = world();
        let (first, second) = two_accounts(&w, &[("me/a", true), ("org/both", true)], &[("org/both", true)]).await;
        w.watch(&[("me/a", &first), ("org/both", &first)]);
        w.accounts.remove(&first).await.unwrap();
        assert_eq!(w.now().watched, ["org/both"]);
        assert_eq!(w.now().owners["org/both"], second);
        assert_eq!(w.now().owners.len(), 1);
        assert_eq!(w.vault.slot(&first).token(), None);
    }

    #[tokio::test]
    async fn a_listing_failure_never_drops_a_repo() {
        let w = world();
        let (first, second) = two_accounts(&w, &[("org/both", true)], &[("org/both", true)]).await;
        w.watch(&[("org/both", &first)]);
        w.fails("t2", ApiError::Offline);
        w.accounts.remove(&first).await.unwrap();
        assert_eq!(w.now().watched, ["org/both"]);
        assert_eq!(w.now().owners["org/both"], second);
    }

    #[tokio::test]
    async fn removing_the_last_account_leaves_an_empty_list() {
        let w = world();
        w.knows("t1", "me", &[("me/a", true)]);
        w.accounts.add_token("t1").await.unwrap();
        let id = w.now().accounts()[0].id.clone();
        w.watch(&[("me/a", &id)]);
        w.accounts.remove(&id).await.unwrap();
        assert_eq!((w.now().accounts, w.now().watched.len()), (Some(Vec::new()), 0));
    }

    #[tokio::test]
    async fn a_repo_both_see_is_listed_once_with_the_writer_as_default() {
        let w = world();
        let (first, second) = two_accounts(&w, &[("org/both", false)], &[("org/both", true), ("work/b", true)]).await;
        let listing = w.accounts.repos().await;
        assert_eq!(listing.repos.len(), 2);
        assert_eq!((listing.repos[0].name.as_str(), &listing.repos[0].default), ("org/both", &second));
        assert_eq!(listing.repos[0].accounts, [first, second.clone()]);
        assert!(listing.failed.is_empty());
    }

    #[tokio::test]
    async fn one_failed_listing_still_shows_the_others() {
        let w = world();
        two_accounts(&w, &[("me/a", true)], &[("work/b", true)]).await;
        w.fails("t2", ApiError::Offline);
        let listing = w.accounts.repos().await;
        assert_eq!(listing.repos.len(), 1);
        assert_eq!((listing.failed[0].account.as_str(), listing.failed[0].message.as_str()), ("work", "No connection to GitHub."));
    }

    #[tokio::test]
    async fn migration_with_a_pasted_token() {
        let w = world();
        w.vault.legacy.save("pasted").unwrap();
        w.knows("pasted", "me", &[]);
        w.watch(&[("me/a", "")]);
        w.accounts.migrate().await;
        let account = w.now().accounts()[0].clone();
        assert_eq!((account.login.as_str(), account.source.clone()), ("me", Source::Token));
        assert_eq!(w.now().owners["me/a"], account.id);
        assert_eq!(w.vault.slot(&account.id).token().as_deref(), Some("pasted"));
        assert_eq!(w.vault.legacy.token(), None);
    }

    #[tokio::test]
    async fn migration_with_gh() {
        let w = world();
        *w.gh.0.lock().unwrap() = Some(vec!["me".into(), "work".into()]);
        w.watch(&[("me/a", "")]);
        w.accounts.migrate().await;
        w.accounts.migrate().await;
        assert_eq!(w.now().accounts().len(), 1);
        assert_eq!(w.now().accounts()[0].source, Source::Gh { user: "me".into() });
        assert_eq!(w.now().owners["me/a"], w.now().accounts()[0].id);
    }

    #[tokio::test]
    async fn migration_when_signed_out() {
        let w = world();
        *w.gh.0.lock().unwrap() = Some(vec!["me".into()]);
        w.settings.update(&mut |s| s.signed_out = true).unwrap();
        w.accounts.migrate().await;
        assert_eq!(w.now().accounts, Some(Vec::new()));
    }

    #[tokio::test]
    async fn migration_offline_keeps_the_login() {
        let w = world();
        w.vault.legacy.save("pasted").unwrap();
        w.fails("pasted", ApiError::Offline);
        w.accounts.migrate().await;
        assert_eq!(w.now().accounts()[0].login, "");
        w.knows("pasted", "me", &[]);
        let id = w.now().accounts()[0].id.clone();
        w.accounts.fill_logins(std::slice::from_ref(&id)).await;
        assert_eq!(w.now().accounts()[0].login, "me");
    }

    #[tokio::test]
    async fn migration_waits_when_gh_cannot_answer() {
        let w = world();
        w.watch(&[("me/a", "")]);
        for users in [None, Some(Vec::new())] {
            *w.gh.0.lock().unwrap() = users;
            w.accounts.migrate().await;
            assert_eq!((w.now().accounts, w.now().watched.len()), (None, 1));
        }
    }

    #[tokio::test]
    async fn signing_in_after_a_signed_out_upgrade_watches_again() {
        let w = world();
        w.settings.update(&mut |s| s.signed_out = true).unwrap();
        w.watch(&[("me/a", "")]);
        w.accounts.migrate().await;
        w.knows("t1", "me", &[]);
        w.accounts.add_token("t1").await.unwrap();
        assert_eq!(w.now().owners["me/a"], w.now().accounts()[0].id);
    }

    #[tokio::test]
    async fn pasting_a_token_when_gh_cannot_answer_keeps_the_repos() {
        let w = world();
        *w.gh.0.lock().unwrap() = None;
        w.watch(&[("me/a", "")]);
        w.accounts.migrate().await;
        w.knows("t1", "me", &[]);
        w.accounts.add_token("t1").await.unwrap();
        assert_eq!(w.now().owners["me/a"], w.now().accounts()[0].id);
    }

    #[tokio::test]
    async fn an_account_added_while_migrating_wins() {
        let w = world();
        w.vault.legacy.save("pasted").unwrap();
        w.knows("pasted", "me", &[]);
        let settings = w.settings.clone();
        *w.github.1.lock().unwrap() = Some(Box::new(move || {
            let quick = Account { id: "a9".into(), login: "quick".into(), source: Source::Token };
            settings.update(&mut |s| s.accounts = Some(vec![quick.clone()])).unwrap();
        }));
        w.accounts.migrate().await;
        assert_eq!(w.now().accounts().len(), 1);
        assert_eq!(w.vault.legacy.token().as_deref(), Some("pasted"));
        assert!(w.vault.slots.lock().unwrap().values().all(|slot| slot.token().is_none()));
    }

    #[tokio::test]
    async fn an_unreadable_old_token_is_waited_for_not_replaced_by_gh() {
        let w = world();
        *w.vault.unreadable.lock().unwrap() = true;
        *w.gh.0.lock().unwrap() = Some(vec!["me".into()]);
        w.accounts.migrate().await;
        assert_eq!(w.now().accounts, None);
    }

    #[tokio::test]
    async fn signing_in_again_fills_a_missing_login() {
        let w = world();
        w.vault.legacy.save("expired").unwrap();
        w.accounts.migrate().await;
        let id = w.now().accounts()[0].id.clone();
        w.knows("new", "me", &[]);
        w.accounts.sign_in_again(&id, Some("new")).await.unwrap();
        assert_eq!(w.now().accounts()[0].login, "me");
    }

    #[tokio::test]
    async fn an_account_stays_when_its_token_cannot_be_deleted() {
        let w = world();
        w.knows("t1", "me", &[]);
        w.accounts.add_token("t1").await.unwrap();
        let id = w.now().accounts()[0].id.clone();
        *w.vault.slot(&id).1.lock().unwrap() = true;
        assert!(w.accounts.remove(&id).await.is_err());
        assert_eq!(w.now().accounts().len(), 1);
    }

    #[tokio::test]
    async fn signing_in_again_to_an_account_removed_meanwhile_leaves_no_token() {
        let w = world();
        w.knows("t1", "me", &[]);
        w.knows("t2", "me", &[]);
        w.accounts.add_token("t1").await.unwrap();
        let id = w.now().accounts()[0].id.clone();
        let settings = w.settings.clone();
        *w.github.1.lock().unwrap() = Some(Box::new(move || {
            settings.update(&mut |s| s.accounts = Some(Vec::new())).unwrap();
        }));
        assert!(w.accounts.sign_in_again(&id, Some("t2")).await.is_err());
        assert_ne!(w.vault.slot(&id).token().as_deref(), Some("t2"));
    }
}
