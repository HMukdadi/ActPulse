//! Shapes of GitHub's JSON, and how they become domain types.
use crate::domain::costs::{JobTime, System};
use crate::domain::accounts::RepoAccess;
use crate::domain::model::{Conclusion, Job, Run, RunStatus};
use crate::domain::pulls::{Pull, PullState, Review, Standing, Verdict};
use crate::domain::runners::Runner;
use crate::domain::usage::UsageItem;
use crate::ports::Workflow;
use chrono::{DateTime, Utc};
use serde::Deserialize;

#[derive(Deserialize)]
pub struct Runs {
    pub workflow_runs: Vec<RunDto>,
}

#[derive(Deserialize)]
pub struct RunDto {
    id: u64,
    run_attempt: Option<u32>,
    name: Option<String>,
    workflow_id: u64,
    head_branch: Option<String>,
    head_sha: Option<String>,
    event: Option<String>,
    status: Option<String>,
    conclusion: Option<String>,
    head_commit: Option<Commit>,
    actor: Option<Actor>,
    html_url: String,
    created_at: DateTime<Utc>,
    run_started_at: Option<DateTime<Utc>>,
    updated_at: DateTime<Utc>,
    repository: Option<FullName>,
    head_repository: Option<FullName>,
}

#[derive(Deserialize)]
struct FullName {
    full_name: String,
}

#[derive(Deserialize)]
struct Commit {
    message: String,
    tree_id: Option<String>,
}

#[derive(Deserialize)]
struct Actor {
    login: String,
}

fn conclusion(value: &str) -> Conclusion {
    match value {
        "success" => Conclusion::Success,
        "failure" | "startup_failure" => Conclusion::Failure,
        "timed_out" => Conclusion::TimedOut,
        "cancelled" => Conclusion::Cancelled,
        "skipped" => Conclusion::Skipped,
        _ => Conclusion::Other,
    }
}

impl RunDto {
    pub fn into_run(self, repo: &str) -> Run {
        let status = match self.status.as_deref() {
            Some("completed") => RunStatus::Completed,
            Some("in_progress") => RunStatus::InProgress,
            Some("waiting") => RunStatus::Waiting,
            _ => RunStatus::Queued,
        };
        let mut branch = self.head_branch.unwrap_or_default();
        // A fork's `main` is not ours, so it must not share our branch's alerts and history.
        if let (Some(base), Some(head)) = (&self.repository, &self.head_repository)
            && base.full_name != head.full_name
            && let Some((owner, _)) = head.full_name.split_once('/')
        {
            branch = format!("{owner}:{branch}");
        }
        let (commit, tree) = self.head_commit.map(|c| (c.message, c.tree_id.unwrap_or_default())).unwrap_or_default();
        Run {
            id: self.id,
            attempt: self.run_attempt.unwrap_or(1),
            repo: repo.to_string(),
            workflow_id: self.workflow_id,
            workflow: self.name.unwrap_or_default(),
            branch,
            head_sha: self.head_sha.unwrap_or_default(),
            tree,
            event: self.event.unwrap_or_default(),
            status,
            conclusion: self.conclusion.as_deref().map(conclusion),
            commit_message: commit.lines().next().unwrap_or_default().to_string(),
            actor: self.actor.map(|a| a.login).unwrap_or_default(),
            url: self.html_url,
            created_at: self.created_at,
            started_at: self.run_started_at.unwrap_or(self.created_at),
            updated_at: self.updated_at,
        }
    }
}

/// What a merge made.
#[derive(Deserialize)]
pub struct Merged {
    pub sha: Option<String>,
}

/// What only the answer about a single pull request has.
#[derive(Deserialize)]
pub struct Mergeable {
    state: String,
    mergeable_state: Option<String>,
    head: Head,
    base: Base,
}

impl From<Mergeable> for PullState {
    fn from(dto: Mergeable) -> Self {
        let standing = match dto.mergeable_state.as_deref() {
            Some("clean") => Standing::Clean,
            Some("unknown") | None => Standing::Checking,
            Some("dirty") => Standing::Conflict,
            Some(_) => Standing::Blocked,
        };
        PullState { open: dto.state == "open", standing, head_sha: dto.head.sha, base: dto.base.name }
    }
}

#[derive(Deserialize)]
pub struct PullDto {
    number: u64,
    title: String,
    draft: Option<bool>,
    user: Option<Actor>,
    head: Head,
    base: Base,
    html_url: String,
    updated_at: DateTime<Utc>,
}

#[derive(Deserialize)]
struct Head {
    sha: String,
}

#[derive(Deserialize)]
struct Base {
    #[serde(rename = "ref")]
    name: String,
}

impl PullDto {
    pub fn into_pull(self, repo: &str) -> Pull {
        Pull {
            repo: repo.to_string(),
            number: self.number,
            title: self.title,
            author: self.user.map(|u| u.login).unwrap_or_default(),
            draft: self.draft.unwrap_or(false),
            head_sha: self.head.sha,
            base: self.base.name,
            url: self.html_url,
            updated_at: self.updated_at,
        }
    }
}

#[derive(Deserialize)]
pub struct ReviewDto {
    state: String,
    /// Missing when the account is gone.
    user: Option<Actor>,
}

impl From<ReviewDto> for Review {
    fn from(dto: ReviewDto) -> Self {
        let verdict = match dto.state.as_str() {
            "APPROVED" => Verdict::Approved,
            "CHANGES_REQUESTED" => Verdict::ChangesRequested,
            "DISMISSED" => Verdict::Dismissed,
            _ => Verdict::Comment,
        };
        Review { reviewer: dto.user.map(|u| u.login).unwrap_or_default(), verdict }
    }
}

#[derive(Deserialize)]
pub struct UsageReport {
    #[serde(rename = "usageItems", default)]
    pub items: Vec<UsageLine>,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct UsageLine {
    #[serde(default)]
    date: String,
    product: String,
    sku: String,
    unit_type: String,
    quantity: f64,
    gross_amount: f64,
    #[serde(default)]
    net_amount: f64,
    repository_name: Option<String>,
}

impl From<UsageLine> for UsageItem {
    fn from(line: UsageLine) -> UsageItem {
        UsageItem { product: line.product, sku: line.sku, day: line.date.get(..10).and_then(|day| day.parse().ok()), unit: line.unit_type, quantity: line.quantity, gross_amount: line.gross_amount, net_amount: line.net_amount, repo: line.repository_name }
    }
}

#[derive(Deserialize)]
pub struct Runners {
    pub runners: Vec<RunnerDto>,
}

#[derive(Deserialize)]
pub struct RunnerDto {
    id: u64,
    name: String,
    os: String,
    status: String,
    #[serde(default)]
    busy: bool,
}

impl From<RunnerDto> for Runner {
    fn from(r: RunnerDto) -> Runner {
        Runner { id: r.id, name: r.name, os: r.os, online: r.status == "online", busy: r.busy }
    }
}

/// What GitHub says when it refuses a request.
#[derive(Deserialize)]
pub struct Failure {
    pub message: String,
}

#[derive(Deserialize)]
pub struct Repo {
    pub full_name: String,
    permissions: Option<Permissions>,
}

#[derive(Deserialize)]
struct Permissions {
    #[serde(default)]
    push: bool,
}

#[derive(Deserialize)]
pub struct User {
    pub login: String,
}

impl From<Repo> for RepoAccess {
    fn from(repo: Repo) -> RepoAccess {
        let can_write = repo.permissions.is_some_and(|p| p.push);
        RepoAccess { repo: repo.full_name, can_write }
    }
}

#[derive(Deserialize)]
pub struct RepoDetails {
    pub default_branch: String,
    pub allow_squash_merge: Option<bool>,
    pub allow_merge_commit: Option<bool>,
    pub allow_rebase_merge: Option<bool>,
}

#[derive(Deserialize)]
pub struct Branch {
    pub name: String,
}

#[derive(Deserialize)]
pub struct Environments {
    pub environments: Vec<Named>,
}

#[derive(Deserialize)]
pub struct Named {
    pub name: String,
}

#[derive(Deserialize)]
pub struct Workflows {
    pub workflows: Vec<WorkflowDto>,
}

#[derive(Deserialize)]
pub struct WorkflowDto {
    id: u64,
    name: String,
    path: String,
    state: String,
    html_url: String,
}

impl WorkflowDto {
    /// GitHub also lists built-in workflows, which have no file to read.
    pub fn has_a_file(&self) -> bool {
        self.state == "active" && self.path.starts_with(".github/")
    }
}

impl From<WorkflowDto> for Workflow {
    fn from(w: WorkflowDto) -> Workflow {
        Workflow { id: w.id, name: w.name, path: w.path, url: w.html_url }
    }
}

#[derive(Deserialize)]
pub struct Jobs {
    pub jobs: Vec<JobDto>,
}

#[derive(Deserialize)]
pub struct JobDto {
    id: u64,
    name: String,
    conclusion: Option<String>,
    /// 0 or missing until a machine took the job.
    runner_id: Option<u64>,
    #[serde(default)]
    steps: Vec<Step>,
    #[serde(default)]
    labels: Vec<String>,
    runner_group_name: Option<String>,
    started_at: Option<DateTime<Utc>>,
    completed_at: Option<DateTime<Utc>>,
}

impl JobDto {
    /// The same for a job listed again, as it was, with a later attempt.
    pub fn mark(&self) -> (String, Option<DateTime<Utc>>, Option<DateTime<Utc>>) {
        (self.name.clone(), self.started_at, self.completed_at)
    }

    /// None when no machine took it, or it has not ended.
    pub fn time(&self) -> Option<JobTime> {
        self.runner_id.filter(|id| *id != 0)?;
        // GitHub's machines are never in "Default", where a user's own are unless they are moved.
        let own = self.labels.iter().any(|l| l.eq_ignore_ascii_case("self-hosted")) || self.runner_group_name.as_deref() == Some("Default");
        Some(JobTime { secs: (self.completed_at? - self.started_at?).num_seconds(), system: System::of(&self.labels), own })
    }
}

#[derive(Deserialize)]
struct Step {
    name: String,
    conclusion: Option<String>,
}

#[derive(Deserialize)]
pub struct Annotation {
    annotation_level: Option<String>,
    message: Option<String>,
}

impl Annotation {
    pub fn failure(self) -> Option<String> {
        self.message.filter(|_| self.annotation_level.as_deref() == Some("failure"))
    }
}

fn is_failure(value: Option<&str>) -> bool {
    matches!(value.map(conclusion), Some(Conclusion::Failure | Conclusion::TimedOut))
}

impl From<JobDto> for Job {
    fn from(job: JobDto) -> Job {
        Job {
            id: job.id,
            failed: is_failure(job.conclusion.as_deref()),
            ran: !job.steps.is_empty() || job.runner_id.unwrap_or_default() != 0,
            failed_step: job.steps.into_iter().find(|s| is_failure(s.conclusion.as_deref())).map(|s| s.name),
            name: job.name,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn run(extra: &str) -> Run {
        let json = format!(
            r#"{{"id":1,"workflow_id":2,"head_branch":"main","html_url":"u","created_at":"2026-12-22T10:00:00Z","updated_at":"2026-12-22T11:00:00Z"{extra}}}"#
        );
        serde_json::from_str::<RunDto>(&json).unwrap().into_run("me/new-name")
    }

    #[test]
    fn a_rerun_counts_from_when_it_started_again() {
        assert_eq!(run("").started_at, run("").created_at);
        let again = run(r#","run_started_at":"2026-12-22T10:30:00Z""#);
        assert_eq!(again.started_at.to_rfc3339(), "2026-12-22T10:30:00+00:00");
    }

    #[test]
    fn a_run_waiting_for_approval_is_not_queued() {
        let status = |name: &str| run(&format!(r#","status":"{name}""#)).status;
        assert_eq!(status("waiting"), RunStatus::Waiting);
        for name in ["queued", "pending", "requested"] {
            assert_eq!(status(name), RunStatus::Queued);
        }
    }

    #[test]
    fn a_forks_branch_names_its_owner() {
        let repos = |head: &str| format!(r#","repository":{{"full_name":"me/app"}},"head_repository":{head}"#);
        assert_eq!(run(&repos(r#"{"full_name":"sam/app"}"#)).branch, "sam:main");
        // The watched name may be an old one; only the two names in the answer are compared.
        assert_eq!(run(&repos(r#"{"full_name":"me/app"}"#)).branch, "main");
        assert_eq!(run(&repos("null")).branch, "main");
    }
}
