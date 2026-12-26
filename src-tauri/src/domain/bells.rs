//! The runs whose end the user asked to be told of.
use crate::domain::model::{Run, RunStatus};
use serde::{Deserialize, Serialize};
use std::collections::HashMap;

/// Run id to repository. A re-run keeps its id, so a bell follows it.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct Bells(HashMap<u64, String>);

impl Bells {
    pub fn set(&mut self, run: u64, repo: &str, on: bool) {
        if on {
            self.0.insert(run, repo.into());
        } else {
            self.0.remove(&run);
        }
    }

    pub fn has(&self, run: u64) -> bool {
        self.0.contains_key(&run)
    }

    pub fn keep_only(&mut self, watched: &[String]) {
        self.0.retain(|_, repo| watched.contains(repo));
    }

    /// Belled runs of these repositories that `runs` does not contain.
    pub fn unlisted(&self, answered: &[String], runs: &[Run]) -> Vec<(u64, String)> {
        self.0
            .iter()
            .filter(|(id, repo)| answered.contains(repo) && !runs.iter().any(|r| r.id == **id))
            .map(|(id, repo)| (*id, repo.clone()))
            .collect()
    }

    /// The belled runs that have ended.
    pub fn ended<'a>(&self, runs: &'a [Run]) -> Vec<&'a Run> {
        runs.iter().filter(|r| r.status == RunStatus::Completed && self.has(r.id)).collect()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::domain::model::{sample::*, Conclusion::*};

    fn belled(runs: &[u64]) -> Bells {
        let mut bells = Bells::default();
        runs.iter().for_each(|id| bells.set(*id, "me/app", true));
        bells
    }
    fn ids(runs: Vec<&Run>) -> Vec<u64> {
        runs.into_iter().map(|r| r.id).collect()
    }

    #[test]
    fn a_bell_rings_when_its_run_ends() {
        for conclusion in [Success, Failure, TimedOut, Cancelled, Skipped, Other] {
            assert_eq!(ids(belled(&[1]).ended(&[run(1, conclusion, 1), run(2, conclusion, 1)])), [1]);
        }
    }

    #[test]
    fn a_running_attempt_is_waited_for() {
        assert!(belled(&[1]).ended(&[running(1, 5)]).is_empty());
        assert!(belled(&[1]).ended(&[Run { attempt: 2, ..running(1, 5) }]).is_empty());
    }

    #[test]
    fn a_later_attempt_still_rings() {
        assert_eq!(ids(belled(&[1]).ended(&[Run { attempt: 2, ..run(1, Success, 1) }])), [1]);
    }

    #[test]
    fn pressed_again_it_is_off() {
        let mut bells = belled(&[1]);
        assert!(bells.has(1));
        bells.set(1, "me/app", false);
        assert!(!bells.has(1));
    }

    #[test]
    fn an_unwatched_repo_loses_its_bells() {
        let mut bells = belled(&[1]);
        bells.set(2, "me/other", true);
        bells.keep_only(&["me/other".into()]);
        assert_eq!((bells.has(1), bells.has(2)), (false, true));
    }

    #[test]
    fn only_answered_repos_have_unlisted_runs() {
        let mut bells = belled(&[1, 2]);
        bells.set(3, "me/other", true);
        assert_eq!(bells.unlisted(&["me/app".into()], &[running(1, 5)]), [(2, "me/app".to_string())]);
    }
}
