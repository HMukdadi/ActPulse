use actions_monitor_lib::domain::merge::{Target, Way};
use actions_monitor_lib::domain::model::*;
use actions_monitor_lib::domain::pulls::{Pull, PullState, Review, Standing, Verdict};
use actions_monitor_lib::merging::Merging;
use actions_monitor_lib::ports::*;
use async_trait::async_trait;
use chrono::Utc;
use std::sync::{Arc, Mutex};

/// A pull request that can be merged, until a test changes it.
struct GitHub {
    state: Result<PullState, ApiError>,
    reviews: Result<Vec<Review>, ApiError>,
    runs: Result<Vec<Run>, ApiError>,
    answer: Result<Option<String>, ApiError>,
    merged: Mutex<Vec<(Target, Way)>>,
}

fn run(conclusion: Option<Conclusion>) -> Run {
    Run {
        id: 1, attempt: 1, repo: "me/app".into(), workflow_id: 1, workflow: "CI".into(), branch: "dev".into(), head_sha: "abc".into(), tree: String::new(),
        event: "push".into(), status: if conclusion.is_some() { RunStatus::Completed } else { RunStatus::InProgress }, conclusion,
        commit_message: String::new(), actor: String::new(), url: String::new(), created_at: Utc::now(), started_at: Utc::now(), updated_at: Utc::now(),
    }
}

fn state() -> PullState {
    PullState { open: true, standing: Standing::Clean, head_sha: "abc".into(), base: "main".into() }
}

fn ready() -> GitHub {
    GitHub { state: Ok(state()), reviews: Ok(vec![]), runs: Ok(vec![run(Some(Conclusion::Success))]), answer: Ok(Some("made".into())), merged: Mutex::default() }
}

#[async_trait]
impl PullSource for GitHub {
    async fn open_pulls(&self, _: &str) -> Result<Vec<Pull>, ApiError> { unreachable!() }
    async fn reviews(&self, _: &str, _: u64) -> Result<Vec<Review>, ApiError> { self.reviews.clone() }
    async fn state(&self, _: &str, _: u64) -> Result<PullState, ApiError> {
        let merged = !self.merged.lock().unwrap().is_empty();
        tokio::task::yield_now().await;
        self.state.clone().map(|state| PullState { open: state.open && !merged, ..state })
    }
    async fn runs_of(&self, _: &str, sha: &str) -> Result<Vec<Run>, ApiError> {
        assert_eq!(sha, "abc");
        self.runs.clone()
    }
}

#[async_trait]
impl Merger for GitHub {
    async fn way(&self, _: &str) -> Result<Way, ApiError> { Ok(Way::Squash) }
    async fn merge(&self, target: &Target, way: Way) -> Result<Option<String>, ApiError> {
        self.merged.lock().unwrap().push((target.clone(), way));
        self.answer.clone()
    }
}

fn target() -> Target {
    Target { repo: "me/app".into(), number: 12, sha: "abc".into(), base: "main".into() }
}

/// The answer, and what was sent.
async fn merge(github: GitHub) -> (Result<Option<String>, String>, Vec<(Target, Way)>) {
    let github = Arc::new(github);
    let got = Merging::new(github.clone(), github.clone()).merge(&target(), Way::Squash).await.map_err(|e| e.why);
    let sent = github.merged.lock().unwrap().clone();
    (got, sent)
}

#[tokio::test]
async fn merges_once_when_all_is_well() {
    assert_eq!(merge(ready()).await, (Ok(Some("made".into())), vec![(target(), Way::Squash)]));
}

#[tokio::test]
async fn two_at_once_send_one() {
    let github = Arc::new(ready());
    let merging = Merging::new(github.clone(), github.clone());
    let target = target();
    let (one, two) = tokio::join!(merging.merge(&target, Way::Squash), merging.merge(&target, Way::Squash));
    assert!(one.is_ok());
    assert_eq!(two.unwrap_err().why, "It was closed or merged on GitHub.");
    assert_eq!(github.merged.lock().unwrap().len(), 1);
}

#[tokio::test]
async fn never_merges_past_a_hurdle() {
    let changed = "It has changed since. Look at it again before merging.";
    let unchecked = "Its checks have not all passed.";
    let asked = vec![Review { reviewer: "ann".into(), verdict: Verdict::ChangesRequested }];
    let cases = [
        (GitHub { state: Ok(PullState { head_sha: "new".into(), ..state() }), ..ready() }, changed),
        (GitHub { state: Ok(PullState { base: "release".into(), ..state() }), ..ready() }, changed),
        (GitHub { state: Ok(PullState { open: false, ..state() }), ..ready() }, "It was closed or merged on GitHub."),
        (GitHub { state: Ok(PullState { standing: Standing::Blocked, ..state() }), ..ready() }, "GitHub says it cannot be merged now."),
        (GitHub { state: Ok(PullState { standing: Standing::Conflict, ..state() }), ..ready() }, "It has a conflict."),
        (GitHub { state: Ok(PullState { standing: Standing::Checking, ..state() }), ..ready() }, "GitHub is still checking it. Try again in a moment."),
        (GitHub { reviews: Ok(asked), ..ready() }, "Someone asked for changes."),
        (GitHub { runs: Ok(vec![run(Some(Conclusion::Failure))]), ..ready() }, unchecked),
        (GitHub { runs: Ok(vec![run(None)]), ..ready() }, unchecked),
        (GitHub { runs: Ok(vec![]), ..ready() }, unchecked),
    ];
    for (github, why) in cases {
        assert_eq!(merge(github).await, (Err(why.to_string()), vec![]));
    }
}

#[tokio::test]
async fn an_unreadable_check_does_not_merge() {
    let cases = [
        GitHub { state: Err(ApiError::Offline), ..ready() },
        GitHub { reviews: Err(ApiError::Offline), ..ready() },
        GitHub { runs: Err(ApiError::Offline), ..ready() },
    ];
    for github in cases {
        assert_eq!(merge(github).await, (Err("No connection to GitHub.".into()), vec![]));
    }
}

#[tokio::test]
async fn a_missing_permission_is_named() {
    let (got, _) = merge(GitHub { answer: Err(ApiError::Forbidden), ..ready() }).await;
    assert_eq!(got, Err("GitHub refused. To merge, the token needs Contents: Read and write and Pull requests: Read and write.".into()));
}
