use super::model::{Run, RunKey, RunStatus};
use chrono::{DateTime, Duration, Utc};
use std::cmp::Reverse;
use std::collections::{HashMap, HashSet};

#[derive(Debug, Clone, Copy, PartialEq, Eq, serde::Serialize)]
pub struct Streak {
    pub count: u32,
    pub capped: bool,
}

const KEEP_DAYS: i64 = 7;

/// Runs that can decide a branch's state, grouped by (repo, workflow, branch), newest first.
/// A re-run without a result stays in, so that an older run cannot speak for the branch.
pub(super) fn decisive(runs: &[Run]) -> HashMap<(&str, u64, &str), Vec<&Run>> {
    let mut groups: HashMap<_, Vec<&Run>> = HashMap::new();
    for run in runs.iter().filter(|r| r.failed().is_some() || r.attempt > 1) {
        groups.entry((run.repo.as_str(), run.workflow_id, run.branch.as_str())).or_default().push(run);
    }
    for group in groups.values_mut() {
        group.sort_by_key(|r| Reverse((r.created_at, r.id)));
    }
    groups
}

/// A cancelled re-run of a failure fixed nothing, so it counts as that failure.
fn is_failing(run: &Run, failed_before: &HashSet<RunKey>) -> bool {
    run.failed().unwrap_or_else(|| {
        run.status == RunStatus::Completed && (1..run.attempt).any(|a| failed_before.contains(&(run.id, a)))
    })
}

pub fn needs_you(
    runs: &[Run],
    failed_before: &HashSet<RunKey>,
    dismissed: &HashSet<RunKey>,
    now: DateTime<Utc>,
) -> Vec<RunKey> {
    let mut latest: Vec<&Run> = decisive(runs)
        .into_values()
        .map(|group| group[0])
        .filter(|r| is_failing(r, failed_before))
        .filter(|r| !dismissed.contains(&r.key()))
        .filter(|r| now - r.updated_at <= Duration::days(KEEP_DAYS))
        .collect();
    latest.sort_by_key(|r| Reverse((r.created_at, r.id)));
    latest.into_iter().map(Run::key).collect()
}

/// GitHub returns only the newest runs, so a failing branch can drop out of the answer while it
/// is still broken. Returns the earlier runs of such branches, to be kept alongside the new ones.
pub fn carried(previous: &[Run], fetched: &[Run], now: DateTime<Utc>) -> Vec<Run> {
    // Only a run that decides something speaks for its branch; a cancelled one does not.
    let listed: HashSet<(u64, &str)> = decisive(fetched).into_keys().map(|(_, workflow, branch)| (workflow, branch)).collect();
    decisive(previous)
        .into_values()
        .filter(|runs| runs[0].failed() == Some(true) && now - runs[0].updated_at <= Duration::days(KEEP_DAYS))
        .filter(|runs| !listed.contains(&(runs[0].workflow_id, runs[0].branch.as_str())))
        .flatten()
        .cloned()
        .collect()
}

pub fn failing_streak(runs: &[Run], repo: &str, workflow_id: u64, branch: &str) -> Streak {
    let groups = decisive(runs);
    let group = groups.get(&(repo, workflow_id, branch)).map(Vec::as_slice).unwrap_or_default();
    let results: Vec<bool> = group.iter().filter_map(|r| r.failed()).collect();
    let count = results.iter().take_while(|failed| **failed).count();
    Streak { count: count as u32, capped: count > 0 && count == results.len() }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::domain::model::{sample::*, Conclusion::*};

    fn keys(runs: &[Run]) -> Vec<RunKey> {
        needs_you(runs, &HashSet::new(), &HashSet::new(), now())
    }

    #[test]
    fn latest_failure_needs_you() {
        assert_eq!(keys(&[run(1, Failure, 5)]), vec![(1, 1)]);
    }

    #[test]
    fn later_pass_clears_it() {
        assert!(keys(&[run(2, Success, 1), run(1, Failure, 5)]).is_empty());
    }

    #[test]
    fn timed_out_counts() {
        assert_eq!(keys(&[run(1, TimedOut, 5)]), vec![(1, 1)]);
    }

    #[test]
    fn cancelled_and_skipped_are_ignored() {
        assert!(keys(&[run(1, Cancelled, 5), run(2, Skipped, 4)]).is_empty());
        assert_eq!(keys(&[run(3, Cancelled, 1), run(2, Skipped, 2), run(1, Failure, 5)]), vec![(1, 1)]);
    }

    #[test]
    fn other_branches_are_separate() {
        let other = Run { branch: "dev".into(), ..run(2, Success, 1) };
        assert_eq!(keys(&[other, run(1, Failure, 5)]), vec![(1, 1)]);
    }

    #[test]
    fn dismissed_is_hidden() {
        let dismissed = HashSet::from([(1, 1)]);
        assert!(needs_you(&[run(1, Failure, 5)], &HashSet::new(), &dismissed, now()).is_empty());
    }

    #[test]
    fn older_than_7_days_drops() {
        assert!(keys(&[run(1, Failure, 7 * 24 * 60 + 1)]).is_empty());
    }

    #[test]
    fn running_rerun_keeps_previous_failure() {
        assert_eq!(keys(&[running(2, 1), run(1, Failure, 5)]), vec![(1, 1)]);
    }

    #[test]
    fn streak_counts_consecutive_failures() {
        let runs = [run(4, Failure, 1), run(3, Cancelled, 2), run(2, Failure, 3), run(1, Success, 4)];
        assert_eq!(failing_streak(&runs, "me/app", 1, "main"), Streak { count: 2, capped: false });
    }

    #[test]
    fn streak_is_capped_when_no_pass_in_history() {
        let runs = [run(2, Failure, 1), run(1, Failure, 3)];
        assert_eq!(failing_streak(&runs, "me/app", 1, "main"), Streak { count: 2, capped: true });
    }

    fn rerun_of(id: u64, mins_ago: i64) -> Run {
        Run { attempt: 2, ..running(id, mins_ago) }
    }

    #[test]
    fn a_rerun_in_progress_does_not_bring_back_an_older_run() {
        assert!(keys(&[rerun_of(2, 1), run(1, Failure, 60)]).is_empty());
    }

    #[test]
    fn a_cancelled_rerun_of_a_failure_still_needs_you() {
        let cancelled = Run { attempt: 2, ..run(2, Cancelled, 1) };
        let runs = [cancelled, run(1, Success, 60)];
        let failed_before = HashSet::from([(2, 1)]);
        assert_eq!(needs_you(&runs, &failed_before, &HashSet::new(), now()), vec![(2, 2)]);
        assert!(keys(&runs).is_empty());
    }

    #[test]
    fn a_cancelled_run_does_not_drop_a_carried_failure() {
        let previous = [run(1, Failure, 30)];
        assert_eq!(carried(&previous, &[run(2, Cancelled, 1)], now()).len(), 1);
        assert!(carried(&previous, &[run(2, Success, 1)], now()).is_empty());
    }
}
