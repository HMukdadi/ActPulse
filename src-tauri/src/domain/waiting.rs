//! A pull request that is to be merged once its checks pass.
use crate::domain::merge::{checked, hurdle, Checked, Hurdle, Target, Way};
use crate::domain::model::Run;
use crate::domain::pulls::{Pull, PullState, ReviewState, Standing};
use chrono::{DateTime, Duration, Utc};
use serde::{Deserialize, Serialize};

/// A computer opened the next morning must not merge.
const LONGEST: Duration = Duration::hours(2);

/// What the user agreed to, and when.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Waiting {
    pub target: Target,
    pub way: Way,
    pub since: DateTime<Utc>,
}

impl Waiting {
    pub fn is_for(&self, repo: &str, number: u64) -> bool {
        self.target.repo == repo && self.target.number == number
    }

    /// Whether this very commit and target branch were agreed to.
    pub fn covers(&self, pull: &Pull) -> bool {
        self.is_for(&pull.repo, pull.number) && self.target.sha == pull.head_sha && self.target.base == pull.base
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Step {
    Merge,
    Wait,
    Stop(Why),
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Why {
    TooLong,
    Hurdle(Hurdle),
}

impl Why {
    pub fn text(self) -> &'static str {
        match self {
            Why::TooLong => "Its checks took longer than 2 hours.",
            Why::Hurdle(hurdle) => hurdle.text(),
        }
    }
}

/// Also when the clock was set back, as the wait could then last for days.
pub fn too_long(waiting: &Waiting, now: DateTime<Utc>) -> bool {
    let waited = now - waiting.since;
    waited >= LONGEST || waited < -Duration::minutes(1)
}

/// `runs`: those of the commit that was agreed to.
pub fn step(target: &Target, state: &PullState, review: ReviewState, runs: &[Run]) -> Step {
    match hurdle(target, state, review, runs) {
        None => Step::Merge,
        Some(Hurdle::NotChecked) if checked(runs) == Checked::NotYet => match state.standing {
            Standing::Conflict => Step::Stop(Why::Hurdle(Hurdle::Conflict)),
            _ => Step::Wait,
        },
        // A rule of the repository may be about a check that still runs.
        Some(Hurdle::StillChecking | Hurdle::NotClean) => Step::Wait,
        Some(hurdle) => Step::Stop(Why::Hurdle(hurdle)),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::domain::model::{sample::*, Conclusion::*};

    fn target() -> Target {
        Target { repo: "me/app".into(), number: 12, sha: "abc".into(), base: "main".into() }
    }
    fn state() -> PullState {
        PullState { open: true, standing: Standing::Clean, head_sha: "abc".into(), base: "main".into() }
    }
    fn of(workflow_id: u64, run: Run) -> Run {
        Run { workflow_id, ..run }
    }
    fn runs(runs: &[Run]) -> Step {
        step(&target(), &state(), ReviewState::NotReviewed, runs)
    }
    fn stop(hurdle: Hurdle) -> Step {
        Step::Stop(Why::Hurdle(hurdle))
    }

    #[test]
    fn every_answer_has_its_step() {
        let passed = [run(1, Success, 5)];
        let with = |state: PullState| step(&target(), &state, ReviewState::NotReviewed, &passed);
        assert_eq!(with(state()), Step::Merge);
        assert_eq!(with(PullState { open: false, head_sha: "new".into(), ..state() }), stop(Hurdle::Closed));
        assert_eq!(with(PullState { head_sha: "new".into(), ..state() }), stop(Hurdle::Changed));
        assert_eq!(with(PullState { base: "release".into(), ..state() }), stop(Hurdle::Changed));
        assert_eq!(with(PullState { standing: Standing::Conflict, ..state() }), stop(Hurdle::Conflict));
        assert_eq!(with(PullState { standing: Standing::Checking, ..state() }), Step::Wait);
        assert_eq!(with(PullState { standing: Standing::Blocked, ..state() }), Step::Wait);
        assert_eq!(step(&target(), &state(), ReviewState::ChangesRequested, &passed), stop(Hurdle::ChangesRequested));
        assert_eq!(runs(&[run(1, Failure, 5)]), stop(Hurdle::NotChecked));
        assert_eq!(runs(&[run(1, Cancelled, 5)]), stop(Hurdle::NotChecked));
        assert_eq!(runs(&[running(1, 5)]), Step::Wait);
        assert_eq!(runs(&[]), Step::Wait);
    }

    #[test]
    fn a_conflict_stops_while_checks_run() {
        let conflict = PullState { standing: Standing::Conflict, ..state() };
        assert_eq!(step(&target(), &conflict, ReviewState::NotReviewed, &[running(1, 5)]), stop(Hurdle::Conflict));
    }

    #[test]
    fn a_failed_check_stops_although_another_runs() {
        assert_eq!(runs(&[of(2, running(2, 5)), run(1, Failure, 5)]), stop(Hurdle::NotChecked));
        // Run again, it may still pass.
        assert_eq!(runs(&[running(2, 1), run(1, Failure, 5)]), Step::Wait);
    }

    #[test]
    fn a_skipped_run_decides_nothing() {
        assert_eq!(runs(&[run(1, Skipped, 5)]), Step::Wait);
        assert_eq!(runs(&[run(2, Skipped, 1), run(1, Failure, 5)]), stop(Hurdle::NotChecked));
    }

    #[test]
    fn two_hours_is_the_limit() {
        let waiting = Waiting { target: target(), way: Way::Squash, since: now() };
        assert!(!too_long(&waiting, now() + Duration::minutes(119)));
        assert!(too_long(&waiting, now() + Duration::minutes(120)));
    }

    #[test]
    fn a_clock_set_back_is_too_long() {
        let waiting = Waiting { target: target(), way: Way::Squash, since: now() };
        assert!(!too_long(&waiting, now() - Duration::seconds(30)));
        assert!(too_long(&waiting, now() - Duration::minutes(2)));
    }
}
