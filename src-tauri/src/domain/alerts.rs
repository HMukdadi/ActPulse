use super::attention::decisive;
use super::model::{Run, RunKey};
use serde::{Deserialize, Serialize};
use crate::domain::refused::Refusing;
use std::collections::HashSet;

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct Mutes {
    pub repos: HashSet<String>,
    pub workflows: HashSet<u64>,
}

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct AlertLedger {
    /// Repos checked at least once; a repo's first check never alerts.
    pub synced: HashSet<String>,
    pub notified_failures: HashSet<RunKey>,
    pub failing: HashSet<(String, u64, String)>,
    /// Unfinished runs already reported as taking too long, with their repo.
    pub told_slow: HashSet<(String, RunKey)>,
    pub refusing: Refusing,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Alert {
    Failed(RunKey),
    Recovered(RunKey),
    Recoveries { count: u32 },
    Summary { failed: u32 },
}

/// Failures that would alert now: the newest result of their branch, not told of before.
pub fn newly_failed(ledger: &AlertLedger, runs: &[Run], mutes: &Mutes) -> Vec<Run> {
    decisive(runs)
        .into_values()
        .map(|group| group[0])
        .filter(|r| r.failed() == Some(true) && !ledger.notified_failures.contains(&r.key()))
        .filter(|r| ledger.synced.contains(&r.repo) && !mutes.repos.contains(&r.repo) && !mutes.workflows.contains(&r.workflow_id))
        .cloned()
        .collect()
}

/// Keeps the ledger from growing forever; run ids only ever increase.
const REMEMBERED: usize = 500;

/// `runs` may be partial: groups absent from it keep their previous state. The runs in `told` were
/// announced another way: they are recorded without an alert.
pub fn plan_alerts(
    ledger: &AlertLedger,
    runs: &[Run],
    mutes: &Mutes,
    quiet: bool,
    first_sync: bool,
    told: &HashSet<RunKey>,
) -> (Vec<Alert>, AlertLedger) {
    let mut next = ledger.clone();
    let mut failed = Vec::new();
    let mut recovered = Vec::new();

    for ((repo, workflow_id, branch), group) in decisive(runs) {
        let latest = group[0];
        let id = (repo.to_string(), workflow_id, branch.to_string());
        let silent = first_sync || quiet || mutes.repos.contains(repo) || mutes.workflows.contains(&workflow_id) || told.contains(&latest.key());
        match latest.failed() {
            Some(true) => {
                next.failing.insert(id);
                if next.notified_failures.insert(latest.key()) && !silent {
                    failed.push(latest.key());
                }
            }
            Some(false) if next.failing.remove(&id) && !silent => recovered.push(latest.key()),
            // A pass with nothing to recover from, or a re-run without a result.
            _ => {}
        }
    }

    if next.notified_failures.len() > REMEMBERED {
        // Never forget a run that is still listed, or it would alert again at every check.
        let listed: HashSet<u64> = runs.iter().map(|r| r.id).collect();
        let (keep, mut old): (Vec<RunKey>, Vec<RunKey>) =
            next.notified_failures.drain().partition(|key| listed.contains(&key.0));
        old.sort_unstable_by(|a, b| b.cmp(a));
        old.truncate(REMEMBERED.saturating_sub(keep.len()));
        next.notified_failures = keep.into_iter().chain(old).collect();
    }

    failed.sort_unstable();
    recovered.sort_unstable();
    let mut alerts: Vec<Alert> = match failed.len() {
        0 => Vec::new(),
        1 => vec![Alert::Failed(failed[0])],
        n => vec![Alert::Summary { failed: n as u32 }],
    };
    alerts.extend(match recovered.len() {
        0 => None,
        1 => Some(Alert::Recovered(recovered[0])),
        n => Some(Alert::Recoveries { count: n as u32 }),
    });
    (alerts, next)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::domain::model::{sample::*, Conclusion::*};

    fn plan(ledger: &AlertLedger, runs: &[Run]) -> (Vec<Alert>, AlertLedger) {
        plan_alerts(ledger, runs, &Mutes::default(), false, false, &HashSet::new())
    }

    #[test]
    fn failure_notifies_once_across_polls() {
        let runs = [run(1, Failure, 1)];
        let (first, ledger) = plan(&AlertLedger::default(), &runs);
        assert_eq!(first, vec![Alert::Failed((1, 1))]);
        assert!(plan(&ledger, &runs).0.is_empty());
    }

    #[test]
    fn rerun_failing_again_notifies() {
        let (_, ledger) = plan(&AlertLedger::default(), &[run(1, Failure, 1)]);
        let again = Run { attempt: 2, ..run(1, Failure, 1) };
        assert_eq!(plan(&ledger, &[again]).0, vec![Alert::Failed((1, 2))]);
    }

    #[test]
    fn recovery_notifies() {
        let (_, ledger) = plan(&AlertLedger::default(), &[run(1, Failure, 5)]);
        let (alerts, ledger) = plan(&ledger, &[run(2, Success, 1), run(1, Failure, 5)]);
        assert_eq!(alerts, vec![Alert::Recovered((2, 1))]);
        assert!(ledger.failing.is_empty());
    }

    #[test]
    fn a_repo_that_failed_to_load_keeps_its_state() {
        let (_, ledger) = plan(&AlertLedger::default(), &[run(1, Failure, 5)]);
        let (_, ledger) = plan(&ledger, &[]);
        assert_eq!(plan(&ledger, &[run(2, Success, 1)]).0, vec![Alert::Recovered((2, 1))]);
    }

    #[test]
    fn a_run_told_by_its_bell_is_recorded_without_an_alert() {
        let told = |id| HashSet::from([(id, 1)]);
        let failure = [run(1, Failure, 5)];
        let (alerts, ledger) = plan_alerts(&AlertLedger::default(), &failure, &Mutes::default(), false, false, &told(1));
        assert!(alerts.is_empty() && plan(&ledger, &failure).0.is_empty());
        let fixed = [run(2, Success, 1), run(1, Failure, 5)];
        let (alerts, ledger) = plan_alerts(&ledger, &fixed, &Mutes::default(), false, false, &told(2));
        assert!(alerts.is_empty() && plan(&ledger, &fixed).0.is_empty());
    }

    #[test]
    fn first_sync_is_silent_but_recorded() {
        let runs = [run(1, Failure, 1)];
        let (alerts, ledger) = plan_alerts(&AlertLedger::default(), &runs, &Mutes::default(), false, true, &HashSet::new());
        assert!(alerts.is_empty());
        assert!(plan(&ledger, &runs).0.is_empty());
    }

    #[test]
    fn two_or_more_new_failures_become_one_summary() {
        let other = Run { branch: "dev".into(), ..run(2, Failure, 1) };
        let (alerts, _) = plan(&AlertLedger::default(), &[run(1, Failure, 2), other]);
        assert_eq!(alerts, vec![Alert::Summary { failed: 2 }]);
    }

    #[test]
    fn muted_or_quiet_records_without_alerting() {
        let runs = [run(1, Failure, 1)];
        let muted_repo = Mutes { repos: HashSet::from(["me/app".to_string()]), ..Default::default() };
        let muted_flow = Mutes { workflows: HashSet::from([1]), ..Default::default() };
        for (mutes, quiet) in [(muted_repo, false), (muted_flow, false), (Mutes::default(), true)] {
            let (alerts, ledger) = plan_alerts(&AlertLedger::default(), &runs, &mutes, quiet, false, &HashSet::new());
            assert!(alerts.is_empty());
            assert!(plan(&ledger, &runs).0.is_empty());
        }
    }

    #[test]
    fn a_rerun_in_progress_never_announces_a_recovery() {
        let older_pass = run(1, Success, 60);
        let (_, ledger) = plan(&AlertLedger::default(), &[run(2, Failure, 5), older_pass.clone()]);
        let rerun = Run { attempt: 2, ..running(2, 5) };
        let (alerts, ledger) = plan(&ledger, &[rerun, older_pass.clone()]);
        assert!(alerts.is_empty(), "{alerts:?}");
        let cancelled = Run { attempt: 2, ..run(2, Cancelled, 5) };
        let (alerts, ledger) = plan(&ledger, &[cancelled, older_pass.clone()]);
        assert!(alerts.is_empty(), "{alerts:?}");
        let passed = Run { attempt: 3, ..run(2, Success, 5) };
        assert_eq!(plan(&ledger, &[passed, older_pass]).0, vec![Alert::Recovered((2, 3))]);
    }

    #[test]
    fn a_long_history_never_makes_an_old_failure_repeat() {
        let mut ledger = AlertLedger::default();
        ledger.notified_failures.extend((1000..1600).map(|id| (id, 1)));
        let old = [run(1, Failure, 5)];
        let (_, ledger) = plan(&ledger, &old);
        assert!(plan(&ledger, &old).0.is_empty());
    }

    #[test]
    fn several_recoveries_make_one_alert() {
        let other = |id, conclusion, ago| Run { branch: "dev".into(), ..run(id, conclusion, ago) };
        let (_, ledger) = plan(&AlertLedger::default(), &[run(1, Failure, 9), other(2, Failure, 9)]);
        let (alerts, _) = plan(&ledger, &[run(3, Success, 1), other(4, Success, 1)]);
        assert_eq!(alerts, vec![Alert::Recoveries { count: 2 }]);
    }
}
