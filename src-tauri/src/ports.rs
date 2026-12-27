//! Everything the app needs from the outside world.
use crate::domain::accounts::{Account, RepoAccess};
use crate::domain::costs::{JobTime, Spent};
use crate::domain::link::Link;
use crate::domain::merge::{Target, Way};
use crate::domain::model::{Job, Run, RunKey};
use crate::domain::pulls::{Pull, PullState, Review};
use crate::domain::runners::Runner;
use crate::domain::usage::UsageItem;
use crate::domain::settings::Settings;
use crate::domain::trends::History;
use async_trait::async_trait;
use chrono::{DateTime, NaiveDate, NaiveTime, Utc};
use serde::Serialize;
use std::sync::Arc;

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ApiError {
    /// GitHub refused the token.
    Unauthorized,
    /// There is no token to send, so nothing was asked.
    NoToken,
    RateLimited { reset: DateTime<Utc> },
    Forbidden,
    NotFound,
    /// GitHub had it once and no longer keeps it.
    Gone,
    Offline,
    /// A merge was sent, and may have happened.
    Unclear,
    Other(String),
}

#[derive(Debug)]
pub struct Fetched<T> {
    pub data: T,
    pub remaining: u32,
    pub reset: DateTime<Utc>,
}

#[async_trait]
pub trait RunSource: Send + Sync {
    async fn runs(&self, repo: &str) -> Result<Fetched<Vec<Run>>, ApiError>;
    async fn run(&self, repo: &str, run_id: u64) -> Result<Run, ApiError>;
    async fn jobs(&self, repo: &str, run_id: u64) -> Result<Vec<Job>, ApiError>;
    async fn job_log(&self, repo: &str, job_id: u64) -> Result<String, ApiError>;
    /// What GitHub says about a job it did not start.
    async fn refusal(&self, repo: &str, job_id: u64) -> Result<Option<String>, ApiError>;
}

#[async_trait]
pub trait RunControl: Send + Sync {
    async fn rerun_failed(&self, repo: &str, run_id: u64) -> Result<(), ApiError>;
    async fn rerun_all(&self, repo: &str, run_id: u64) -> Result<(), ApiError>;
    async fn cancel(&self, repo: &str, run_id: u64) -> Result<(), ApiError>;
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Workflow {
    pub id: u64,
    pub name: String,
    /// The file, under .github/
    pub path: String,
    pub url: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct Branches {
    pub default: String,
    pub names: Vec<String>,
}

/// What starting a workflow by hand needs from GitHub.
#[async_trait]
pub trait WorkflowStarter: Send + Sync {
    /// The active workflows that have a file.
    async fn workflows(&self, repo: &str) -> Result<Vec<Workflow>, ApiError>;
    async fn workflow_file(&self, repo: &str, path: &str, branch: &str) -> Result<String, ApiError>;
    async fn branches(&self, repo: &str) -> Result<Branches, ApiError>;
    async fn environments(&self, repo: &str) -> Result<Vec<String>, ApiError>;
    async fn dispatch(&self, repo: &str, workflow_id: u64, branch: &str, inputs: &[(String, String)]) -> Result<(), ApiError>;
}

/// Open pull requests. Nothing here changes them.
#[async_trait]
pub trait PullSource: Send + Sync {
    async fn open_pulls(&self, repo: &str) -> Result<Vec<Pull>, ApiError>;
    /// Oldest first.
    async fn reviews(&self, repo: &str, number: u64) -> Result<Vec<Review>, ApiError>;
    async fn state(&self, repo: &str, number: u64) -> Result<PullState, ApiError>;
    /// The runs of one commit.
    async fn runs_of(&self, repo: &str, sha: &str) -> Result<Vec<Run>, ApiError>;
}

/// Merges a pull request, whatever its checks say: `Merging` looks at those first.
#[async_trait]
pub trait Merger: Send + Sync {
    /// The way the repository merges.
    async fn way(&self, repo: &str) -> Result<Way, ApiError>;
    /// Refused when its newest commit is another one. Gives the commit it made, if GitHub names it.
    async fn merge(&self, target: &Target, way: Way) -> Result<Option<String>, ApiError>;
}

/// What GitHub bills an account for.
#[async_trait]
pub trait UsageSource: Send + Sync {
    /// The billing lines of one month, for the account's own repositories.
    async fn usage(&self, account: &Account, year: i32, month: u32) -> Result<Vec<UsageItem>, ApiError>;
}

/// A repository's own build machines.
#[async_trait]
pub trait RunnerSource: Send + Sync {
    async fn runners(&self, repo: &str) -> Result<Vec<Runner>, ApiError>;
}

/// A repository's past runs.
#[async_trait]
pub trait HistorySource: Send + Sync {
    /// Runs created on that day or later, newest first.
    async fn history(&self, repo: &str, since: NaiveDate) -> Result<History, ApiError>;
}

/// How long jobs took.
#[async_trait]
pub trait JobTimes: Send + Sync {
    /// Those of every attempt of a run that a machine took.
    async fn job_times(&self, repo: &str, run_id: u64) -> Result<Fetched<Vec<JobTime>>, ApiError>;
}

/// Keeps the minutes of runs, so that they are read once.
pub trait CostStore: Send + Sync {
    fn load(&self) -> Vec<(RunKey, Spent)>;
    fn save(&self, all: &[(RunKey, Spent)]);
}

/// What one token says about itself.
#[async_trait]
pub trait AccountApi: Send + Sync {
    async fn whoami(&self) -> Result<String, ApiError>;
    /// Every repository the token can see.
    async fn repo_access(&self) -> Result<Vec<RepoAccess>, ApiError>;
}

/// The GitHub command line's logins.
pub trait GhCli: Send + Sync {
    /// None when it could not be asked.
    fn users(&self) -> Option<Vec<String>>;
}

/// Where each account's token is kept.
pub trait TokenVault: Send + Sync {
    fn for_account(&self, account: &Account) -> Arc<dyn TokenStore>;
    /// The single token of version 0.2.0.
    fn legacy(&self) -> Arc<dyn TokenStore>;
    /// That token. None only when there is none; an error when it could not be read.
    fn legacy_token(&self) -> anyhow::Result<Option<String>>;
}

pub trait Clock: Send + Sync {
    fn now(&self) -> DateTime<Utc>;
    fn local_time(&self) -> NaiveTime;
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Notice {
    pub title: String,
    pub body: String,
    /// Where a click leads.
    pub open: Link,
    /// The repo and run to offer a Re-run button for.
    pub rerun: Option<(String, RunKey)>,
}

pub trait Notifier: Send + Sync {
    fn notify(&self, notice: Notice);
}

pub trait TokenStore: Send + Sync {
    fn token(&self) -> Option<String>;
    /// What to report when there was no token. Only a definite answer means signed out.
    fn why_none(&self) -> ApiError {
        ApiError::NoToken
    }
    fn save(&self, token: &str) -> anyhow::Result<()>;
    fn clear(&self) -> anyhow::Result<()>;
}

pub trait SettingsStore: Send + Sync {
    fn load(&self) -> Settings;
    /// Reads, changes and writes in one step, so concurrent changes are not lost.
    fn update(&self, change: &mut dyn FnMut(&mut Settings)) -> anyhow::Result<()>;
    /// For what must hold at once: kept in memory if it cannot be written. True when it was written.
    fn remember(&self, change: &mut dyn FnMut(&mut Settings)) -> bool {
        self.update(change).is_ok()
    }
}
