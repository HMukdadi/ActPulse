use chrono::{DateTime, Utc};
use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum RunStatus {
    Queued,
    /// Held until someone approves it.
    Waiting,
    InProgress,
    Completed,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum Conclusion {
    Success,
    Failure,
    TimedOut,
    Cancelled,
    Skipped,
    Other,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Run {
    pub id: u64,
    pub attempt: u32,
    /// owner/name
    pub repo: String,
    pub workflow_id: u64,
    pub workflow: String,
    pub branch: String,
    /// The commit it ran on.
    pub head_sha: String,
    /// The files of that commit: two commits with the same files share it. Empty when unknown.
    #[serde(skip)]
    pub tree: String,
    /// What started it, such as `push` or `pull_request`.
    pub event: String,
    pub status: RunStatus,
    pub conclusion: Option<Conclusion>,
    pub commit_message: String,
    pub actor: String,
    pub url: String,
    pub created_at: DateTime<Utc>,
    /// When the latest attempt began; a re-run starts later than the run was created.
    pub started_at: DateTime<Utc>,
    pub updated_at: DateTime<Utc>,
}

/// (run id, attempt): a re-run keeps its id, so the attempt tells them apart.
pub type RunKey = (u64, u32);

impl Run {
    pub fn key(&self) -> RunKey {
        (self.id, self.attempt)
    }

    /// Some(true) for a failure, Some(false) for a pass, None when it decides nothing.
    pub fn failed(&self) -> Option<bool> {
        match (self.status, self.conclusion) {
            (RunStatus::Completed, Some(Conclusion::Failure | Conclusion::TimedOut)) => Some(true),
            (RunStatus::Completed, Some(Conclusion::Success)) => Some(false),
            _ => None,
        }
    }
}

#[cfg(test)]
pub mod sample {
    use super::*;
    use chrono::{Duration, TimeZone};

    pub fn now() -> DateTime<Utc> {
        Utc.with_ymd_and_hms(2026, 12, 22, 12, 0, 0).unwrap()
    }

    /// A completed run of workflow 1 on main, `mins_ago` minutes before `now()`.
    pub fn run(id: u64, conclusion: Conclusion, mins_ago: i64) -> Run {
        let at = now() - Duration::minutes(mins_ago);
        Run {
            id,
            attempt: 1,
            repo: "me/app".into(),
            workflow_id: 1,
            workflow: "CI".into(),
            branch: "main".into(),
            head_sha: String::new(),
            tree: String::new(),
            event: "push".into(),
            status: RunStatus::Completed,
            conclusion: Some(conclusion),
            commit_message: "msg".into(),
            actor: "me".into(),
            url: format!("https://github.com/me/app/actions/runs/{id}"),
            created_at: at,
            started_at: at,
            updated_at: at,
        }
    }

    pub fn running(id: u64, mins_ago: i64) -> Run {
        Run { status: RunStatus::InProgress, conclusion: None, ..run(id, Conclusion::Other, mins_ago) }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Job {
    pub id: u64,
    pub name: String,
    pub failed: bool,
    pub failed_step: Option<String>,
    /// A machine took it, or it got as far as a first step.
    pub ran: bool,
}
