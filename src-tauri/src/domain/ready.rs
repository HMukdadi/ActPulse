//! Which open pull requests can be merged now, and which of those are news.
use crate::domain::alerts::Mutes;
use crate::domain::model::{Run, RunStatus};
use crate::domain::pulls::Pull;
use std::collections::HashSet;

/// Repository, number and newest commit: a new commit makes it another matter.
pub type PullKey = (String, u64, String);

pub fn key(pull: &Pull) -> PullKey {
    (pull.repo.clone(), pull.number, pull.head_sha.clone())
}

/// At least one run of its commit passed, and none is unfinished.
pub fn checked(runs: &[Run]) -> bool {
    runs.iter().all(|r| r.status == RunStatus::Completed) && runs.iter().any(|r| r.failed() == Some(false))
}

/// Those to tell now. Muted ones, and all while `quiet`, stay untold for a later check.
pub fn untold(ready: &[Pull], told: &mut HashSet<PullKey>, mutes: &Mutes, quiet: bool) -> Vec<Pull> {
    ready.iter().filter(|p| !quiet && !mutes.repos.contains(&p.repo)).filter(|p| told.insert(key(p))).cloned().collect()
}

/// Forgets pull requests that are closed or have a newer commit, in repositories that gave their
/// whole list, and unwatched repositories.
pub fn prune(told: &mut HashSet<PullKey>, watched: &[String], whole: &[String], open: &[Pull]) {
    let open: HashSet<PullKey> = open.iter().map(key).collect();
    told.retain(|key| watched.contains(&key.0) && (!whole.contains(&key.0) || open.contains(key)));
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::domain::model::{sample::*, Conclusion::*};

    fn pull(repo: &str, number: u64, sha: &str) -> Pull {
        Pull {
            repo: repo.into(), number, title: "Add login".into(), author: "sam".into(), draft: false,
            head_sha: sha.into(), base: "main".into(), url: String::new(), updated_at: now(),
        }
    }
    fn numbers(pulls: Vec<Pull>) -> Vec<u64> {
        pulls.into_iter().map(|p| p.number).collect()
    }

    #[test]
    fn a_commit_without_a_passed_run_is_not_checked() {
        assert!(!checked(&[]));
        assert!(!checked(&[run(1, Skipped, 1)]));
        assert!(checked(&[run(1, Skipped, 1), run(2, Success, 1)]));
    }

    #[test]
    fn an_unfinished_run_is_waited_for() {
        assert!(!checked(&[run(1, Success, 1), running(2, 1)]));
    }

    #[test]
    fn told_once_per_commit() {
        let mut told = HashSet::new();
        let mut tell = |sha| numbers(untold(&[pull("me/a", 1, sha)], &mut told, &Mutes::default(), false));
        assert_eq!((tell("one"), tell("one"), tell("two")), (vec![1], vec![], vec![1]));
    }

    #[test]
    fn muted_or_quiet_ones_stay_untold() {
        let mut told = HashSet::new();
        let muted = Mutes { repos: HashSet::from(["me/a".to_string()]), workflows: HashSet::new() };
        let both = [pull("me/a", 1, "x"), pull("me/b", 2, "x")];
        assert!(untold(&both, &mut told, &muted, true).is_empty());
        assert_eq!(numbers(untold(&both, &mut told, &muted, false)), [2]);
        assert_eq!(numbers(untold(&both, &mut told, &Mutes::default(), false)), [1]);
    }

    #[test]
    fn only_what_is_known_to_be_over_is_forgotten() {
        let all = [pull("me/a", 1, "x"), pull("me/a", 2, "old"), pull("me/silent", 3, "x"), pull("me/gone", 4, "x")];
        let mut told: HashSet<PullKey> = all.iter().map(key).collect();
        let names = |names: &[&str]| names.iter().map(|n| n.to_string()).collect::<Vec<_>>();
        prune(&mut told, &names(&["me/a", "me/silent"]), &names(&["me/a"]), &[pull("me/a", 1, "x"), pull("me/a", 2, "new")]);
        assert_eq!(told, HashSet::from([key(&all[0]), key(&all[2])]));
    }
}
