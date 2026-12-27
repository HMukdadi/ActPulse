//! Whether a pull request may be merged now, and how.
use crate::domain::model::{Conclusion, Run, RunStatus};
use crate::domain::pulls::{PullState, ReviewState};
use serde::{Deserialize, Serialize};
use std::collections::HashMap;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum Way {
    /// As one commit.
    Squash,
    Merge,
    Rebase,
}

/// What the user was shown, and agreed to merge.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
pub struct Target {
    /// owner/name
    pub repo: String,
    pub number: u64,
    pub sha: String,
    /// The branch it goes into.
    pub base: String,
}

/// What stands in the way of merging.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Hurdle {
    Changed,
    NotClean,
    ChangesRequested,
    NotChecked,
}

impl Hurdle {
    pub fn text(self) -> &'static str {
        match self {
            Hurdle::Changed => "It has changed since. Look at it again before merging.",
            Hurdle::NotClean => "GitHub says it cannot be merged now.",
            Hurdle::ChangesRequested => "Someone asked for changes.",
            Hurdle::NotChecked => "Its checks have not all passed.",
        }
    }
}

/// The first way the repository allows. GitHub tells only those who may merge.
pub fn way(squash: Option<bool>, merge: Option<bool>, rebase: Option<bool>) -> Way {
    match (squash, merge, rebase) {
        (Some(false), Some(true), _) => Way::Merge,
        (Some(false), _, Some(true)) => Way::Rebase,
        _ => Way::Squash,
    }
}

/// `runs`: those of the commit that was shown.
pub fn hurdle(target: &Target, state: &PullState, review: ReviewState, runs: &[Run]) -> Option<Hurdle> {
    if state.head_sha != target.sha || state.base != target.base {
        Some(Hurdle::Changed)
    } else if !state.clean {
        Some(Hurdle::NotClean)
    } else if review == ReviewState::ChangesRequested {
        Some(Hurdle::ChangesRequested)
    } else if !passed(runs) {
        Some(Hurdle::NotChecked)
    } else {
        None
    }
}

/// The latest run of each workflow and trigger passed, and there is one. A skipped run checked
/// nothing, so it does not replace one that did.
fn passed(runs: &[Run]) -> bool {
    let mut latest: HashMap<(u64, &str), &Run> = HashMap::new();
    for run in runs.iter().filter(|r| r.conclusion != Some(Conclusion::Skipped)) {
        let kept = latest.entry((run.workflow_id, &run.event)).or_insert(run);
        if (run.started_at, run.id) > (kept.started_at, kept.id) {
            *kept = run;
        }
    }
    let passed = |run: &&Run| run.status == RunStatus::Completed && run.conclusion == Some(Conclusion::Success);
    !latest.is_empty() && latest.values().all(passed)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::domain::model::{sample::*, Conclusion::*};

    fn target() -> Target {
        Target { repo: "me/app".into(), number: 12, sha: "abc".into(), base: "main".into() }
    }
    fn state() -> PullState {
        PullState { clean: true, head_sha: "abc".into(), base: "main".into() }
    }
    fn with(state: PullState, review: ReviewState, runs: &[Run]) -> Option<Hurdle> {
        hurdle(&target(), &state, review, runs)
    }
    fn runs(runs: &[Run]) -> Option<Hurdle> {
        with(state(), ReviewState::NotReviewed, runs)
    }
    fn of(workflow_id: u64, run: Run) -> Run {
        Run { workflow_id, ..run }
    }

    #[test]
    fn a_ready_one_has_no_hurdle() {
        assert_eq!(with(state(), ReviewState::Approved, &[run(1, Success, 5), of(2, run(2, Skipped, 5))]), None);
    }

    #[test]
    fn another_commit_or_branch_is_a_change() {
        let passed = [run(1, Success, 5)];
        let commit = PullState { head_sha: "new".into(), ..state() };
        let branch = PullState { base: "release".into(), ..state() };
        for state in [commit, branch] {
            assert_eq!(with(state, ReviewState::Approved, &passed), Some(Hurdle::Changed));
        }
    }

    #[test]
    fn each_reason_is_named() {
        let passed = [run(1, Success, 5)];
        assert_eq!(with(PullState { clean: false, ..state() }, ReviewState::Approved, &passed), Some(Hurdle::NotClean));
        assert_eq!(with(state(), ReviewState::ChangesRequested, &passed), Some(Hurdle::ChangesRequested));
    }

    #[test]
    fn one_run_that_did_not_pass_is_enough_to_refuse() {
        for other in [run(2, Failure, 5), run(2, TimedOut, 5), run(2, Cancelled, 5), run(2, Other, 5), running(2, 5)] {
            assert_eq!(runs(&[run(1, Success, 5), of(2, other)]), Some(Hurdle::NotChecked));
        }
    }

    #[test]
    fn a_later_run_of_the_same_check_replaces_an_earlier_one() {
        assert_eq!(runs(&[run(1, Failure, 9), run(2, Success, 5)]), None);
        assert_eq!(runs(&[run(1, Success, 9), run(2, Failure, 5)]), Some(Hurdle::NotChecked));
        // One for the push and one for the pull request are two checks.
        let pull_request = Run { event: "pull_request".into(), ..run(1, Failure, 9) };
        assert_eq!(runs(&[pull_request, run(2, Success, 5)]), Some(Hurdle::NotChecked));
    }

    #[test]
    fn a_later_skipped_run_does_not_hide_a_failed_one() {
        assert_eq!(runs(&[run(1, Failure, 9), run(2, Skipped, 5), of(2, run(3, Success, 5))]), Some(Hurdle::NotChecked));
        assert_eq!(runs(&[run(1, Success, 9), run(2, Skipped, 5)]), None);
    }

    #[test]
    fn no_run_is_not_checked() {
        assert_eq!(runs(&[]), Some(Hurdle::NotChecked));
        assert_eq!(runs(&[run(1, Skipped, 5)]), Some(Hurdle::NotChecked));
    }

    #[test]
    fn the_first_allowed_way_is_taken() {
        assert_eq!(way(Some(true), Some(true), Some(true)), Way::Squash);
        assert_eq!(way(Some(false), Some(true), Some(true)), Way::Merge);
        assert_eq!(way(Some(false), Some(false), Some(true)), Way::Rebase);
        assert_eq!(way(None, None, None), Way::Squash);
    }
}
