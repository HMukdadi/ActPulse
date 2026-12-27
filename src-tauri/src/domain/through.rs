//! Whether everything a merge started has ended.
use crate::domain::model::{Conclusion, Run, RunKey, RunStatus};
use chrono::{DateTime, Duration, Utc};
use serde::{Deserialize, Serialize};
use std::collections::HashMap;

/// A deployment often starts only when the tests have ended, seconds later.
const SETTLED: Duration = Duration::minutes(3);
/// By then a merge has started whatever it starts.
const STARTED: Duration = Duration::minutes(10);
const LONGEST: Duration = Duration::hours(6);
/// Longer, as a computer that slept has no connection at first.
const UNANSWERED: Duration = Duration::hours(24);

/// A merge made here.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Followed {
    /// owner/name
    pub repo: String,
    pub number: u64,
    /// The commit the merge made.
    pub sha: String,
    pub since: DateTime<Utc>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Progress {
    Going,
    Through(Summary),
    /// It started nothing to tell of, or never ends.
    Forget,
}

/// The latest result of each workflow, by name.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Summary {
    pub passed: Vec<String>,
    pub failed: Vec<String>,
    pub newest: RunKey,
}

/// Whether to give up on a GitHub that does not answer.
pub fn unanswered(followed: &Followed, now: DateTime<Utc>) -> bool {
    now - followed.since >= UNANSWERED
}

/// `runs`: those of the commit the merge made.
pub fn progress(followed: &Followed, runs: &[Run], now: DateTime<Utc>) -> Progress {
    let age = now - followed.since;
    let Some(last) = runs.iter().map(|r| r.updated_at).max() else {
        return if age < STARTED { Progress::Going } else { Progress::Forget };
    };
    if runs.iter().any(|r| r.status != RunStatus::Completed) || now - last < SETTLED {
        return if age >= LONGEST { Progress::Forget } else { Progress::Going };
    }
    let mut latest: HashMap<u64, &Run> = HashMap::new();
    for run in runs.iter().filter(|r| r.conclusion != Some(Conclusion::Skipped)) {
        let kept = latest.entry(run.workflow_id).or_insert(run);
        if order(run) > order(kept) {
            *kept = run;
        }
    }
    let Some(newest) = latest.values().max_by_key(|r| order(r)).map(|r| r.key()) else { return Progress::Forget };
    let (passed, failed) = latest.values().partition(|r| r.conclusion == Some(Conclusion::Success));
    Progress::Through(Summary { passed: names(passed), failed: names(failed), newest })
}

fn order(run: &Run) -> (DateTime<Utc>, u64) {
    (run.started_at, run.id)
}

/// A to Z.
fn names(runs: Vec<&Run>) -> Vec<String> {
    let mut names: Vec<String> = runs.into_iter().map(|r| r.workflow.clone()).collect();
    names.sort();
    names
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::domain::model::{sample, Conclusion::*};

    const CI: u64 = 1;
    const DEPLOY: u64 = 2;

    fn merged() -> Followed {
        Followed { repo: "me/app".into(), number: 12, sha: "abc".into(), since: sample::now() }
    }
    /// Seconds after the merge.
    fn at(secs: i64) -> DateTime<Utc> {
        sample::now() + Duration::seconds(secs)
    }
    /// One that ended at `end`, or runs still.
    fn run(id: u64, workflow_id: u64, start: i64, end: Option<(i64, Conclusion)>) -> Run {
        let run = match end {
            Some((_, conclusion)) => sample::run(id, conclusion, 0),
            None => sample::running(id, 0),
        };
        let workflow = if workflow_id == CI { "CI" } else { "Deploy to VPS" }.into();
        Run { workflow_id, workflow, created_at: at(start), started_at: at(start), updated_at: at(end.map_or(start, |(end, _)| end)), ..run }
    }
    fn seen(runs: &[Run], secs: i64) -> Progress {
        progress(&merged(), runs, at(secs))
    }
    fn through(passed: &[&str], failed: &[&str], newest: u64) -> Progress {
        let names = |all: &[&str]| all.iter().map(|n| n.to_string()).collect();
        Progress::Through(Summary { passed: names(passed), failed: names(failed), newest: (newest, 1) })
    }

    #[test]
    fn waits_for_the_deployment_after_ci() {
        let quick = run(1, DEPLOY, 2, Some((20, Success)));
        let ci = run(2, CI, 2, Some((600, Success)));
        assert_eq!(seen(&[quick.clone(), run(2, CI, 2, None)], 500), Progress::Going);
        assert_eq!(seen(&[quick.clone(), ci.clone()], 660), Progress::Going);
        assert_eq!(seen(&[quick.clone(), ci.clone(), run(3, DEPLOY, 602, None)], 661), Progress::Going);
        let all = [quick, ci, run(3, DEPLOY, 602, Some((670, Success)))];
        assert_eq!(seen(&all, 670 + 179), Progress::Going);
        assert_eq!(seen(&all, 670 + 180), through(&["CI", "Deploy to VPS"], &[], 3));
    }

    #[test]
    fn the_quick_deploy_alone_is_not_the_end() {
        assert_eq!(seen(&[run(1, DEPLOY, 2, Some((20, Success)))], 80), Progress::Going);
    }

    #[test]
    fn the_latest_result_of_a_workflow_counts() {
        let runs = [run(1, DEPLOY, 2, Some((20, Success))), run(2, CI, 2, Some((600, Success))), run(3, DEPLOY, 602, Some((670, Failure)))];
        assert_eq!(seen(&runs, 900), through(&["CI"], &["Deploy to VPS"], 3));
    }

    #[test]
    fn a_cancelled_one_counts_as_failed() {
        assert_eq!(seen(&[run(1, CI, 2, Some((60, Cancelled)))], 300), through(&[], &["CI"], 1));
    }

    #[test]
    fn skipped_ones_are_left_out() {
        let skipped = run(3, DEPLOY, 602, Some((603, Skipped)));
        assert_eq!(seen(&[run(2, CI, 2, Some((600, Success))), skipped.clone()], 900), through(&["CI"], &[], 2));
        assert_eq!(seen(&[skipped], 900), Progress::Forget);
    }

    #[test]
    fn nothing_started_is_forgotten_after_ten_minutes() {
        assert_eq!(seen(&[], 599), Progress::Going);
        assert_eq!(seen(&[], 600), Progress::Forget);
    }

    #[test]
    fn an_endless_run_is_forgotten_after_six_hours() {
        let endless = [run(1, CI, 2, None)];
        assert_eq!(seen(&endless, 6 * 3600 - 1), Progress::Going);
        assert_eq!(seen(&endless, 6 * 3600), Progress::Forget);
        // The computer slept, and it is over.
        assert_eq!(seen(&[run(1, CI, 2, Some((60, Success)))], 9 * 3600), through(&["CI"], &[], 1));
    }
}
