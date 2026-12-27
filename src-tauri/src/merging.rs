//! Merges a pull request after looking at it again: GitHub itself would merge one whose tests
//! failed, unless the repository has rules against it.
use crate::domain::merge::{hurdle, Hurdle, Target, Way};
use crate::domain::pulls::review_of;
use crate::engine::explain;
use crate::ports::{ApiError, Merger, PullSource};
use std::sync::Arc;

pub struct Merging {
    pulls: Arc<dyn PullSource>,
    merger: Arc<dyn Merger>,
}

impl Merging {
    pub fn new(pulls: Arc<dyn PullSource>, merger: Arc<dyn Merger>) -> Self {
        Self { pulls, merger }
    }

    pub async fn way(&self, repo: &str) -> Result<Way, String> {
        self.merger.way(repo).await.map_err(explain)
    }

    /// Looks again, and sends the merge at most once.
    pub async fn merge(&self, target: &Target, way: Way) -> Result<(), String> {
        let hurdle = self.hurdle(target).await.map_err(explain)?;
        if let Some(hurdle) = hurdle {
            return Err(hurdle.text().into());
        }
        self.merger.merge(target, way).await.map_err(refused)
    }

    async fn hurdle(&self, target: &Target) -> Result<Option<Hurdle>, ApiError> {
        let runs = self.pulls.runs_of(&target.repo, &target.sha).await?;
        let review = review_of(&self.pulls.reviews(&target.repo, target.number).await?);
        // Last, as it says whether the rest was about the newest commit.
        let state = self.pulls.state(&target.repo, target.number).await?;
        Ok(hurdle(target, &state, review, &runs))
    }
}

fn refused(error: ApiError) -> String {
    match error {
        ApiError::Forbidden => "GitHub refused. To merge, the token needs Contents: Read and write and Pull requests: Read and write.".into(),
        other => explain(other),
    }
}
