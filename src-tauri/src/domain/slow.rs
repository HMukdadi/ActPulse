//! Which unfinished runs take much longer than their workflow usually does.
use crate::domain::alerts::Mutes;
use crate::domain::model::{Conclusion, Run, RunKey, RunStatus};
use chrono::{DateTime, Duration, Utc};
use std::collections::{HashMap, HashSet};

/// Fewer passed runs than this say little about what is usual.
const ENOUGH: usize = 3;

#[derive(Debug, Clone, PartialEq)]
pub struct Slow {
    pub run: Run,
    pub so_far: Duration,
    pub usual: Option<Duration>,
}

/// The median time of the workflow's passed runs. Re-runs may repeat only the failed jobs, so
/// they are left out.
pub fn usual(runs: &[Run], workflow_id: u64) -> Option<Duration> {
    let mut took: Vec<Duration> = runs
        .iter()
        .filter(|r| r.workflow_id == workflow_id && r.attempt == 1 && r.conclusion == Some(Conclusion::Success))
        .map(|r| (r.updated_at - r.started_at).max(Duration::zero()))
        .collect();
    took.sort_unstable();
    let middle = took.len() / 2;
    match took.len() {
        n if n < ENOUGH => None,
        n if n % 2 == 0 => Some((took[middle - 1] + took[middle]) / 2),
        _ => Some(took[middle]),
    }
}

pub fn limit(usual: Option<Duration>) -> Duration {
    usual.map_or(Duration::hours(1), |usual| (usual * 2).max(usual + Duration::minutes(10)))
}

/// Unfinished runs over their limit. `waited` says when a run was last seen waiting for
/// approval; the time before that does not count.
pub fn slow_runs(runs: &[Run], waited: &HashMap<RunKey, DateTime<Utc>>, now: DateTime<Utc>) -> Vec<Slow> {
    runs.iter()
        .filter(|r| matches!(r.status, RunStatus::Queued | RunStatus::InProgress))
        .filter_map(|run| {
            let since = waited.get(&run.key()).map_or(run.started_at, |at| run.started_at.max(*at));
            let (so_far, usual) = (now - since, usual(runs, run.workflow_id));
            (so_far > limit(usual)).then(|| Slow { run: run.clone(), so_far, usual })
        })
        .collect()
}

/// Those to tell now. Muted ones, and all while `quiet`, stay untold for a later check.
/// Runs that queue up behind one already told of are noted but not told: the cause is the same.
pub fn untold(slow: Vec<Slow>, told: &mut HashSet<(String, RunKey)>, mutes: &Mutes, quiet: bool) -> Vec<Slow> {
    let queued = |s: &Slow| s.run.status == RunStatus::Queued;
    let stuck: HashSet<String> = slow
        .iter()
        .filter(|s| queued(s) && told.contains(&(s.run.repo.clone(), s.run.key())))
        .map(|s| s.run.repo.clone())
        .collect();
    slow.into_iter()
        .filter(|s| !quiet && !mutes.repos.contains(&s.run.repo) && !mutes.workflows.contains(&s.run.workflow_id))
        .filter(|s| told.insert((s.run.repo.clone(), s.run.key())))
        .filter(|s| !(queued(s) && stuck.contains(&s.run.repo)))
        .collect()
}

/// Forgets the runs of answered repositories that are no longer under way, and unwatched repositories.
pub fn prune(told: &mut HashSet<(String, RunKey)>, watched: &[String], answered: &[String], runs: &[Run]) {
    let under_way = |key: &RunKey| runs.iter().any(|r| r.key() == *key && r.status != RunStatus::Completed);
    told.retain(|(repo, key)| watched.contains(repo) && (!answered.contains(repo) || under_way(key)));
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::domain::model::{sample::*, Conclusion::*};

    fn took(id: u64, conclusion: Conclusion, secs: i64) -> Run {
        let done = run(id, conclusion, 600);
        Run { updated_at: done.started_at + Duration::seconds(secs), ..done }
    }
    /// Three passes of 5 minutes, so the limit is 15.
    fn with_history(run: Run) -> Vec<Run> {
        vec![run, took(91, Success, 300), took(92, Success, 300), took(93, Success, 300)]
    }
    fn slow(runs: &[Run]) -> Vec<Slow> {
        slow_runs(runs, &HashMap::new(), now())
    }

    #[test]
    fn the_limit_fits_the_workflow() {
        let secs = |usual| limit(usual).num_seconds();
        for (usual, expected) in [(559, 1159), (17, 617), (1200, 2400)] {
            assert_eq!(secs(Some(Duration::seconds(usual))), expected);
        }
        assert_eq!(secs(None), 3600);
    }

    #[test]
    fn reruns_failures_and_other_workflows_do_not_count() {
        let mut runs = vec![took(1, Success, 100), took(2, Success, 300), took(3, Success, 200)];
        runs.push(Run { attempt: 2, ..took(4, Success, 9000) });
        runs.push(took(5, Failure, 9000));
        runs.push(Run { workflow_id: 2, ..took(6, Success, 9000) });
        runs.push(running(7, 90));
        assert_eq!(usual(&runs, 1), Some(Duration::seconds(200)));
        runs.push(took(8, Success, 400));
        assert_eq!(usual(&runs, 1), Some(Duration::seconds(250)));
    }

    #[test]
    fn two_passes_are_too_few() {
        assert_eq!(usual(&[took(1, Success, 100), took(2, Success, 100)], 1), None);
    }

    #[test]
    fn exactly_at_the_limit_is_not_slow() {
        assert!(slow(&with_history(running(1, 15))).is_empty());
        let found = slow(&with_history(running(1, 16)));
        assert_eq!(found.len(), 1);
        assert_eq!((found[0].so_far, found[0].usual), (Duration::minutes(16), Some(Duration::minutes(5))));
        let queued = Run { status: RunStatus::Queued, ..running(1, 16) };
        assert_eq!(slow(&with_history(queued)).len(), 1);
    }

    #[test]
    fn waiting_for_approval_is_never_slow() {
        assert!(slow(&[Run { status: RunStatus::Waiting, ..running(1, 900) }]).is_empty());
    }

    #[test]
    fn time_spent_waiting_does_not_count() {
        let runs = with_history(running(1, 100));
        let waited = |mins| HashMap::from([((1, 1), now() - Duration::minutes(mins))]);
        assert!(slow_runs(&runs, &waited(10), now()).is_empty());
        assert_eq!(slow_runs(&runs, &waited(20), now())[0].so_far, Duration::minutes(20));
    }

    #[test]
    fn told_once_per_attempt() {
        let (mut told, mutes) = (HashSet::new(), Mutes::default());
        let first = slow(&[running(1, 90)]);
        assert_eq!(untold(first.clone(), &mut told, &mutes, false).len(), 1);
        assert!(untold(first, &mut told, &mutes, false).is_empty());
        let again = slow(&[Run { attempt: 2, ..running(1, 90) }]);
        assert_eq!(untold(again, &mut told, &mutes, false).len(), 1);
    }

    #[test]
    fn muted_or_quiet_is_not_recorded() {
        let mut told = HashSet::new();
        let found = slow(&[running(1, 90)]);
        let repo = Mutes { repos: HashSet::from(["me/app".into()]), ..Default::default() };
        let workflow = Mutes { workflows: HashSet::from([1]), ..Default::default() };
        for (mutes, quiet) in [(repo, false), (workflow, false), (Mutes::default(), true)] {
            assert!(untold(found.clone(), &mut told, &mutes, quiet).is_empty());
        }
        assert!(told.is_empty());
    }

    #[test]
    fn a_finished_run_is_forgotten() {
        let key = |repo: &str, id| (repo.to_string(), (id, 1));
        let mut told = HashSet::from([key("me/app", 1), key("me/app", 2), key("me/silent", 3), key("me/gone", 4)]);
        let watched = ["me/app", "me/silent"].map(String::from);
        prune(&mut told, &watched, &watched[..1], &[running(1, 90), run(2, Success, 1)]);
        assert_eq!(told, HashSet::from([key("me/app", 1), key("me/silent", 3)]));
    }
}
