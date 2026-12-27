//! Sends each repository's requests through the account that reads it.
use crate::domain::accounts::Account;
use crate::domain::costs::JobTime;
use crate::domain::merge::{Target, Way};
use crate::domain::model::{Job, Run};
use crate::domain::pulls::{Pull, PullState, Review};
use crate::domain::runners::Runner;
use crate::domain::trends::History;
use crate::domain::usage::UsageItem;
use crate::ports::{ApiError, Branches, Fetched, Merger, PullSource, HistorySource, JobTimes, RunnerSource, UsageSource, RunControl, RunSource, SettingsStore, Workflow, WorkflowStarter};
use async_trait::async_trait;
use chrono::NaiveDate;
use std::collections::HashMap;
use std::sync::{Arc, Mutex};

pub const NO_ACCOUNT: &str = "No account can see this repository.";

/// Everything one token can do.
pub trait GitHubApi: RunSource + RunControl + WorkflowStarter + PullSource + Merger + UsageSource + RunnerSource + HistorySource + JobTimes {}
impl<T: RunSource + RunControl + WorkflowStarter + PullSource + Merger + UsageSource + RunnerSource + HistorySource + JobTimes> GitHubApi for T {}

type Make = Box<dyn Fn(&Account) -> Arc<dyn GitHubApi> + Send + Sync>;

/// One client per account, so cached answers are never shared between them.
pub struct Router {
    settings: Arc<dyn SettingsStore>,
    make: Make,
    clients: Mutex<HashMap<String, Arc<dyn GitHubApi>>>,
}

impl Router {
    pub fn new(settings: Arc<dyn SettingsStore>, make: Make) -> Self {
        Self { settings, make, clients: Mutex::default() }
    }

    pub fn client(&self, account_id: &str) -> Option<Arc<dyn GitHubApi>> {
        let mut clients = self.clients.lock().unwrap();
        if let Some(client) = clients.get(account_id) {
            return Some(client.clone());
        }
        let settings = self.settings.load();
        let account = settings.accounts().iter().find(|a| a.id == account_id)?;
        let client = (self.make)(account);
        clients.insert(account_id.to_string(), client.clone());
        Some(client)
    }

    /// Drops the account's client, and with it any token or answer it still holds.
    pub fn forget(&self, account_id: &str) {
        self.clients.lock().unwrap().remove(account_id);
    }

    fn of(&self, repo: &str) -> Result<Arc<dyn GitHubApi>, ApiError> {
        let owner = self.settings.load().owners.get(repo).cloned();
        owner.and_then(|id| self.client(&id)).ok_or_else(|| ApiError::Other(NO_ACCOUNT.into()))
    }
}

#[async_trait]
impl UsageSource for Router {
    async fn usage(&self, account: &Account, year: i32, month: u32) -> Result<Vec<UsageItem>, ApiError> {
        let client = self.client(&account.id).ok_or_else(|| ApiError::Other("That account was removed.".into()))?;
        client.usage(account, year, month).await
    }
}

#[async_trait]
impl RunnerSource for Router {
    async fn runners(&self, repo: &str) -> Result<Vec<Runner>, ApiError> {
        self.of(repo)?.runners(repo).await
    }
}

#[async_trait]
impl HistorySource for Router {
    async fn history(&self, repo: &str, since: NaiveDate) -> Result<History, ApiError> {
        self.of(repo)?.history(repo, since).await
    }
}

#[async_trait]
impl JobTimes for Router {
    async fn job_times(&self, repo: &str, run_id: u64) -> Result<Fetched<Vec<JobTime>>, ApiError> {
        self.of(repo)?.job_times(repo, run_id).await
    }
}

#[async_trait]
impl RunSource for Router {
    async fn runs(&self, repo: &str) -> Result<Fetched<Vec<Run>>, ApiError> {
        self.of(repo)?.runs(repo).await
    }
    async fn run(&self, repo: &str, run_id: u64) -> Result<Run, ApiError> {
        self.of(repo)?.run(repo, run_id).await
    }
    async fn jobs(&self, repo: &str, run_id: u64) -> Result<Vec<Job>, ApiError> {
        self.of(repo)?.jobs(repo, run_id).await
    }
    async fn job_log(&self, repo: &str, job_id: u64) -> Result<String, ApiError> {
        self.of(repo)?.job_log(repo, job_id).await
    }
    async fn refusal(&self, repo: &str, job_id: u64) -> Result<Option<String>, ApiError> {
        self.of(repo)?.refusal(repo, job_id).await
    }
}

#[async_trait]
impl RunControl for Router {
    async fn rerun_failed(&self, repo: &str, run_id: u64) -> Result<(), ApiError> {
        self.of(repo)?.rerun_failed(repo, run_id).await
    }
    async fn rerun_all(&self, repo: &str, run_id: u64) -> Result<(), ApiError> {
        self.of(repo)?.rerun_all(repo, run_id).await
    }
    async fn cancel(&self, repo: &str, run_id: u64) -> Result<(), ApiError> {
        self.of(repo)?.cancel(repo, run_id).await
    }
}

#[async_trait]
impl PullSource for Router {
    async fn open_pulls(&self, repo: &str) -> Result<Vec<Pull>, ApiError> {
        self.of(repo)?.open_pulls(repo).await
    }
    async fn reviews(&self, repo: &str, number: u64) -> Result<Vec<Review>, ApiError> {
        self.of(repo)?.reviews(repo, number).await
    }
    async fn state(&self, repo: &str, number: u64) -> Result<PullState, ApiError> {
        self.of(repo)?.state(repo, number).await
    }
    async fn runs_of(&self, repo: &str, sha: &str) -> Result<Vec<Run>, ApiError> {
        self.of(repo)?.runs_of(repo, sha).await
    }
}

#[async_trait]
impl Merger for Router {
    async fn way(&self, repo: &str) -> Result<Way, ApiError> {
        self.of(repo)?.way(repo).await
    }
    async fn merge(&self, target: &Target, way: Way) -> Result<Option<String>, ApiError> {
        self.of(&target.repo)?.merge(target, way).await
    }
}

#[async_trait]
impl WorkflowStarter for Router {
    async fn workflows(&self, repo: &str) -> Result<Vec<Workflow>, ApiError> {
        self.of(repo)?.workflows(repo).await
    }
    async fn workflow_file(&self, repo: &str, path: &str, branch: &str) -> Result<String, ApiError> {
        self.of(repo)?.workflow_file(repo, path, branch).await
    }
    async fn branches(&self, repo: &str) -> Result<Branches, ApiError> {
        self.of(repo)?.branches(repo).await
    }
    async fn environments(&self, repo: &str) -> Result<Vec<String>, ApiError> {
        self.of(repo)?.environments(repo).await
    }
    async fn dispatch(&self, repo: &str, workflow_id: u64, branch: &str, inputs: &[(String, String)]) -> Result<(), ApiError> {
        self.of(repo)?.dispatch(repo, workflow_id, branch, inputs).await
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::domain::accounts::Source;
    use crate::domain::settings::Settings;
    use crate::settings::JsonSettings;

    /// Records which account was asked what.
    struct Fake {
        id: String,
        asked: Arc<Mutex<Vec<String>>>,
    }

    impl Fake {
        fn note(&self, what: &str, repo: &str) {
            self.asked.lock().unwrap().push(format!("{} {what} {repo}", self.id));
        }
    }

    #[async_trait]
    impl RunSource for Fake {
        async fn runs(&self, repo: &str) -> Result<Fetched<Vec<Run>>, ApiError> {
            self.note("runs", repo);
            Err(ApiError::NotFound)
        }
        async fn run(&self, _: &str, _: u64) -> Result<Run, ApiError> { Err(ApiError::NotFound) }
        async fn jobs(&self, _: &str, _: u64) -> Result<Vec<Job>, ApiError> { Ok(vec![]) }
        async fn job_log(&self, _: &str, _: u64) -> Result<String, ApiError> { Ok(String::new()) }
        async fn refusal(&self, _: &str, _: u64) -> Result<Option<String>, ApiError> { Ok(None) }
    }

    #[async_trait]
    impl RunControl for Fake {
        async fn rerun_failed(&self, repo: &str, _: u64) -> Result<(), ApiError> { self.note("rerun", repo); Ok(()) }
        async fn rerun_all(&self, _: &str, _: u64) -> Result<(), ApiError> { Ok(()) }
        async fn cancel(&self, _: &str, _: u64) -> Result<(), ApiError> { Ok(()) }
    }

    #[async_trait]
    impl PullSource for Fake {
        async fn open_pulls(&self, repo: &str) -> Result<Vec<Pull>, ApiError> { self.note("pulls", repo); Ok(vec![]) }
        async fn reviews(&self, _: &str, _: u64) -> Result<Vec<Review>, ApiError> { Ok(vec![]) }
        async fn state(&self, _: &str, _: u64) -> Result<PullState, ApiError> { Err(ApiError::NotFound) }
        async fn runs_of(&self, _: &str, _: &str) -> Result<Vec<Run>, ApiError> { Ok(vec![]) }
    }

    #[async_trait]
    impl Merger for Fake {
        async fn way(&self, _: &str) -> Result<Way, ApiError> { Ok(Way::Squash) }
        async fn merge(&self, target: &Target, _: Way) -> Result<Option<String>, ApiError> { self.note("merge", &target.repo); Ok(None) }
    }

    #[async_trait]
    impl UsageSource for Fake {
        async fn usage(&self, account: &Account, _: i32, _: u32) -> Result<Vec<UsageItem>, ApiError> { self.note("usage", &account.id); Ok(vec![]) }
    }

    #[async_trait]
    impl RunnerSource for Fake {
        async fn runners(&self, _: &str) -> Result<Vec<Runner>, ApiError> { Ok(vec![]) }
    }

    #[async_trait]
    impl HistorySource for Fake {
        async fn history(&self, _: &str, _: NaiveDate) -> Result<History, ApiError> { Ok(History { runs: vec![], capped: false }) }
    }

    #[async_trait]
    impl JobTimes for Fake {
        async fn job_times(&self, _: &str, _: u64) -> Result<Fetched<Vec<JobTime>>, ApiError> { Err(ApiError::NotFound) }
    }

    #[async_trait]
    impl WorkflowStarter for Fake {
        async fn workflows(&self, _: &str) -> Result<Vec<Workflow>, ApiError> { Ok(vec![]) }
        async fn workflow_file(&self, _: &str, _: &str, _: &str) -> Result<String, ApiError> { Ok(String::new()) }
        async fn branches(&self, _: &str) -> Result<Branches, ApiError> { Err(ApiError::NotFound) }
        async fn environments(&self, _: &str) -> Result<Vec<String>, ApiError> { Ok(vec![]) }
        async fn dispatch(&self, repo: &str, _: u64, _: &str, _: &[(String, String)]) -> Result<(), ApiError> {
            self.note("dispatch", repo);
            Ok(())
        }
    }

    struct World {
        router: Router,
        asked: Arc<Mutex<Vec<String>>>,
        built: Arc<Mutex<Vec<String>>>,
        _dir: tempfile::TempDir,
    }

    fn world() -> World {
        let dir = tempfile::tempdir().unwrap();
        let settings = Arc::new(JsonSettings::new(dir.path().join("settings.json")));
        settings.update(&mut |s: &mut Settings| {
            s.accounts = Some(["a1", "a2"].map(|id| Account { id: id.into(), login: id.into(), source: Source::Token }).into());
            s.owners = [("me/a", "a1"), ("work/b", "a2"), ("old/c", "gone")].map(|(r, a)| (r.into(), a.into())).into();
        }).unwrap();
        let (asked, built) = (Arc::new(Mutex::new(Vec::new())), Arc::new(Mutex::new(Vec::new())));
        let (log, made) = (asked.clone(), built.clone());
        let router = Router::new(settings, Box::new(move |account: &Account| {
            made.lock().unwrap().push(account.id.clone());
            Arc::new(Fake { id: account.id.clone(), asked: log.clone() }) as Arc<dyn GitHubApi>
        }));
        World { router, asked, built, _dir: dir }
    }

    #[tokio::test]
    async fn each_repo_goes_to_its_account() {
        let w = world();
        let _ = w.router.runs("me/a").await;
        w.router.rerun_failed("work/b", 1).await.unwrap();
        w.router.dispatch("work/b", 1, "main", &[]).await.unwrap();
        let target = Target { repo: "work/b".into(), number: 1, sha: "abc".into(), base: "main".into() };
        w.router.merge(&target, Way::Squash).await.unwrap();
        let second = Account { id: "a2".into(), login: "a2".into(), source: Source::Token };
        w.router.usage(&second, 2026, 12).await.unwrap();
        assert_eq!(*w.asked.lock().unwrap(), ["a1 runs me/a", "a2 rerun work/b", "a2 dispatch work/b", "a2 merge work/b", "a2 usage a2"]);
    }

    #[tokio::test]
    async fn a_repo_without_an_account_says_so() {
        let w = world();
        for repo in ["nobody/x", "old/c"] {
            assert_eq!(w.router.cancel(repo, 1).await, Err(ApiError::Other(NO_ACCOUNT.into())));
        }
    }

    #[tokio::test]
    async fn a_forgotten_client_is_built_again() {
        let w = world();
        w.router.client("a1").unwrap();
        w.router.client("a1").unwrap();
        w.router.forget("a1");
        w.router.client("a1").unwrap();
        assert_eq!(*w.built.lock().unwrap(), ["a1", "a1"]);
        assert!(w.router.client("gone").is_none());
    }
}
