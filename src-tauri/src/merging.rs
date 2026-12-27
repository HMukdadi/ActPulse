//! Merges a pull request after looking at it again: GitHub itself would merge one whose tests
//! failed, unless the repository has rules against it.
use crate::domain::merge::{hurdle, Target, Way};
use crate::domain::model::Run;
use crate::domain::pulls::{review_of, PullState, ReviewState};
use crate::domain::waiting::{step, Step};
use crate::engine::explain;
use crate::ports::{ApiError, Merger, PullSource};
use std::sync::Arc;
use tokio::sync::{Mutex, MutexGuard};

/// Why GitHub did not merge, or perhaps did.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct NotMerged {
    pub why: String,
    /// GitHub gave no clear answer.
    pub unclear: bool,
}

pub struct Merging {
    pulls: Arc<dyn PullSource>,
    merger: Arc<dyn Merger>,
    /// So that a merge is over before the look of another one.
    one: Mutex<()>,
}

/// Looking and merging, while nothing else is merged.
pub struct Turn<'a> {
    merging: &'a Merging,
    _one: MutexGuard<'a, ()>,
}

impl Merging {
    pub fn new(pulls: Arc<dyn PullSource>, merger: Arc<dyn Merger>) -> Self {
        Self { pulls, merger, one: Mutex::default() }
    }

    pub async fn way(&self, repo: &str) -> Result<Way, String> {
        self.merger.way(repo).await.map_err(explain)
    }

    /// Looks again, and sends the merge at most once.
    pub async fn merge(&self, target: &Target, way: Way) -> Result<Option<String>, NotMerged> {
        let turn = self.turn().await;
        let (state, review, runs) = self.read(target).await.map_err(|error| NotMerged { why: explain(error), unclear: false })?;
        if let Some(hurdle) = hurdle(target, &state, review, &runs) {
            return Err(NotMerged { why: hurdle.text().into(), unclear: false });
        }
        turn.send(target, way).await
    }

    /// Waits until no merge is under way.
    pub async fn turn(&self) -> Turn<'_> {
        Turn { merging: self, _one: self.one.lock().await }
    }

    async fn read(&self, target: &Target) -> Result<(PullState, ReviewState, Vec<Run>), ApiError> {
        let runs = self.pulls.runs_of(&target.repo, &target.sha).await?;
        let review = review_of(&self.pulls.reviews(&target.repo, target.number).await?);
        // Last, as it says whether the rest was about the newest commit.
        let state = self.pulls.state(&target.repo, target.number).await?;
        Ok((state, review, runs))
    }
}

impl Turn<'_> {
    /// What to do now with one that is to be merged once its checks pass.
    pub async fn look(&self, target: &Target) -> Result<Step, ApiError> {
        let (state, review, runs) = self.merging.read(target).await?;
        Ok(step(target, &state, review, &runs))
    }

    /// Only right after a look that said to merge.
    pub async fn send(self, target: &Target, way: Way) -> Result<Option<String>, NotMerged> {
        self.merging.merger.merge(target, way).await.map_err(refused)
    }
}

fn refused(error: ApiError) -> NotMerged {
    let unclear = error == ApiError::Unclear;
    let why = match error {
        ApiError::Forbidden => "GitHub refused. To merge, the token needs Contents: Read and write and Pull requests: Read and write.".into(),
        other => explain(other),
    };
    NotMerged { why, unclear }
}
