//! Open pull requests, and what their checks and reviews add up to.
use crate::engine::explain;
use crate::ports::{ApiError, PullSource};
use chrono::{DateTime, Utc};
use serde::Serialize;
use std::collections::HashMap;

/// Most pull requests read for one repository. A list this long may leave some out.
pub const LISTED: usize = 50;

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Pull {
    /// owner/name
    pub repo: String,
    pub number: u64,
    pub title: String,
    pub author: String,
    pub draft: bool,
    /// The commit the checks ran on.
    pub head_sha: String,
    /// The branch it goes into.
    pub base: String,
    pub url: String,
    pub updated_at: DateTime<Utc>,
}

/// Whether GitHub would merge it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Standing {
    /// Nothing is in the way.
    Clean,
    /// GitHub is still working it out.
    Checking,
    Conflict,
    /// Anything else, such as a rule of the repository.
    Blocked,
}

/// What GitHub says about one pull request now.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PullState {
    /// Neither closed nor merged.
    pub open: bool,
    pub standing: Standing,
    pub head_sha: String,
    pub base: String,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Verdict {
    Approved,
    ChangesRequested,
    /// Taken back by someone with the right to.
    Dismissed,
    Comment,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Review {
    pub reviewer: String,
    pub verdict: Verdict,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub enum ReviewState {
    Approved,
    ChangesRequested,
    NotReviewed,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct PullRow {
    #[serde(flatten)]
    pub pull: Pull,
    pub review: ReviewState,
    /// It could be merged at the last look.
    pub ready: bool,
    /// It gets merged once its checks pass.
    pub waiting: bool,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct RepoFailure {
    pub repo: String,
    pub reason: String,
}

#[derive(Debug, Serialize)]
pub struct Pulls {
    pub rows: Vec<PullRow>,
    pub failed: Vec<RepoFailure>,
}

/// Each reviewer's last decision counts; one request for changes outweighs the approvals.
pub fn review_of(reviews: &[Review]) -> ReviewState {
    let mut stands: HashMap<&str, Verdict> = HashMap::new();
    for review in reviews.iter().filter(|r| r.verdict != Verdict::Comment) {
        stands.insert(&review.reviewer, review.verdict);
    }
    if stands.values().any(|v| *v == Verdict::ChangesRequested) {
        ReviewState::ChangesRequested
    } else if stands.values().any(|v| *v == Verdict::Approved) {
        ReviewState::Approved
    } else {
        ReviewState::NotReviewed
    }
}

fn reason(error: ApiError) -> String {
    match error {
        ApiError::Forbidden => "The token needs Pull requests: Read-only.".into(),
        ApiError::Unauthorized | ApiError::NoToken => "Sign in again.".into(),
        ApiError::RateLimited { .. } => "GitHub's request limit is used up for now.".into(),
        ApiError::NotFound | ApiError::Gone => "GitHub could not find it.".into(),
        ApiError::Offline => "GitHub could not be reached.".into(),
        other => explain(other),
    }
}

async fn rows_of(source: &dyn PullSource, repo: &str) -> Result<Vec<PullRow>, ApiError> {
    let mut rows = Vec::new();
    for pull in source.open_pulls(repo).await? {
        let review = review_of(&source.reviews(repo, pull.number).await?);
        rows.push(PullRow { review, ready: false, waiting: false, pull });
    }
    Ok(rows)
}

/// Every repository's open pull requests, newest first. One that refuses does not hide the others.
pub async fn gather(source: &dyn PullSource, repos: &[String]) -> Pulls {
    let mut all = Pulls { rows: Vec::new(), failed: Vec::new() };
    for repo in repos {
        match rows_of(source, repo).await {
            Ok(rows) => all.rows.extend(rows),
            Err(error) => all.failed.push(RepoFailure { repo: repo.clone(), reason: reason(error) }),
        }
    }
    all.rows.sort_by_key(|row| std::cmp::Reverse(row.pull.updated_at));
    all
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::domain::model::sample::now;
    use async_trait::async_trait;

    fn reviews(all: &[(&str, Verdict)]) -> ReviewState {
        review_of(&all.iter().map(|(who, v)| Review { reviewer: who.to_string(), verdict: *v }).collect::<Vec<_>>())
    }

    #[test]
    fn a_request_for_changes_wins() {
        assert_eq!(reviews(&[("a", Verdict::Approved), ("b", Verdict::ChangesRequested)]), ReviewState::ChangesRequested);
    }
    #[test]
    fn a_later_approval_replaces_it() {
        assert_eq!(reviews(&[("a", Verdict::ChangesRequested), ("a", Verdict::Approved)]), ReviewState::Approved);
    }
    #[test]
    fn a_comment_does_not_replace_an_approval() {
        assert_eq!(reviews(&[("a", Verdict::Approved), ("a", Verdict::Comment)]), ReviewState::Approved);
    }
    #[test]
    fn a_dismissed_approval_is_not_reviewed() {
        assert_eq!(reviews(&[("a", Verdict::Approved), ("a", Verdict::Dismissed)]), ReviewState::NotReviewed);
    }

    struct Fake;
    #[async_trait]
    impl PullSource for Fake {
        async fn open_pulls(&self, repo: &str) -> Result<Vec<Pull>, ApiError> {
            if repo == "me/locked" {
                return Err(ApiError::Forbidden);
            }
            let hour = if repo == "me/old" { 1 } else { 2 };
            Ok(vec![Pull {
                repo: repo.into(), number: 1, title: "t".into(), author: "a".into(), draft: false, head_sha: "abc".into(), base: "main".into(),
                url: String::new(), updated_at: now() + chrono::Duration::hours(hour),
            }])
        }
        async fn reviews(&self, _: &str, _: u64) -> Result<Vec<Review>, ApiError> {
            Ok(Vec::new())
        }
        async fn state(&self, _: &str, _: u64) -> Result<PullState, ApiError> {
            unreachable!()
        }
        async fn runs_of(&self, _: &str, _: &str) -> Result<Vec<crate::domain::model::Run>, ApiError> {
            unreachable!()
        }
    }

    #[tokio::test]
    async fn lists_newest_first_across_repositories() {
        let got = gather(&Fake, &["me/old".into(), "me/new".into()]).await;
        assert_eq!(got.rows.iter().map(|r| r.pull.repo.as_str()).collect::<Vec<_>>(), ["me/new", "me/old"]);
    }
    #[tokio::test]
    async fn one_refused_repository_does_not_hide_the_others() {
        let got = gather(&Fake, &["me/locked".into(), "me/new".into()]).await;
        assert_eq!(got.rows.len(), 1);
        assert_eq!(got.failed, [RepoFailure { repo: "me/locked".into(), reason: "The token needs Pull requests: Read-only.".into() }]);
    }
}
