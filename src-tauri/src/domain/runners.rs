//! Self-hosted runners, and noticing when one goes away.
use crate::domain::last::{Last, Old};
use crate::domain::pulls::RepoFailure;
use crate::domain::resting::Resting;
use crate::engine::explain;
use crate::ports::{ApiError, RunnerSource};
use chrono::{DateTime, Utc};
use serde::{Deserialize, Serialize};
use std::collections::{HashMap, HashSet};

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct Runner {
    pub id: u64,
    pub name: String,
    pub os: String,
    pub online: bool,
    pub busy: bool,
}

/// Ids seen online and not yet announced as gone, by repository. Saved, so that a runner
/// which died while the app was closed is still announced.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct RunnerMemory(HashMap<String, HashSet<u64>>);

impl RunnerMemory {
    /// Forgets repositories no longer watched.
    pub fn keep_only(&mut self, repos: &[String]) {
        self.0.retain(|repo, _| repos.contains(repo));
    }

    /// The runners to announce. With `silent` they are kept for a later check.
    pub fn newly_offline<'a>(&mut self, repo: &str, runners: &'a [Runner], silent: bool) -> Vec<&'a Runner> {
        let before = self.0.remove(repo).unwrap_or_default();
        let mut online = HashSet::new();
        let mut gone = Vec::new();
        for runner in runners {
            let was_online = before.contains(&runner.id);
            if runner.online || (was_online && silent) {
                online.insert(runner.id);
            } else if was_online {
                gone.push(runner);
            }
        }
        self.0.insert(repo.to_string(), online);
        gone
    }
}

#[derive(Debug, Serialize)]
pub struct RepoRunners {
    pub repo: String,
    pub runners: Vec<Runner>,
}

#[derive(Debug, Serialize)]
pub struct RunnerList {
    pub repos: Vec<RepoRunners>,
    pub old: Vec<Old>,
    pub failed: Vec<RepoFailure>,
    /// Some could not be asked because there was no connection.
    pub offline: bool,
}

/// Repositories without a runner are left out; one that refuses does not hide the others.
pub async fn gather(
    source: &dyn RunnerSource,
    repos: &[String],
    owners: &HashMap<String, String>,
    now: DateTime<Utc>,
    last: &mut Last<Vec<Runner>>,
) -> RunnerList {
    let mut all = RunnerList { repos: Vec::new(), old: Vec::new(), failed: Vec::new(), offline: false };
    let mut resting = Resting::new(owners);
    last.retain(|repo, _| repos.iter().any(|r| r == repo));
    for repo in repos {
        let read = match resting.why(repo) {
            Some(error) => Err(error),
            None => source.runners(repo).await.inspect_err(|error| resting.note(repo, error)),
        };
        let answer = last.answer(repo, read, now);
        all.offline |= answer.error == Some(ApiError::Offline);
        match (answer.error, answer.from) {
            (Some(error), Some(from)) => all.old.push(Old { repo: repo.clone(), from, reason: reason(error) }),
            (Some(error), None) => all.failed.push(RepoFailure { repo: repo.clone(), reason: reason(error) }),
            (None, _) => {}
        }
        if let Some(runners) = answer.data.filter(|runners| !runners.is_empty()) {
            all.repos.push(RepoRunners { repo: repo.clone(), runners });
        }
    }
    all
}

fn reason(error: ApiError) -> String {
    match error {
        // GitHub answers 404 as well as 403 to a token without the right.
        ApiError::Forbidden | ApiError::NotFound => {
            "GitHub would not show the runners. You need admin rights on the repository; a pasted token also needs Administration: Read-only.".into()
        }
        other => explain(other),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use async_trait::async_trait;

    fn runner(id: u64, online: bool) -> Runner {
        Runner { id, name: format!("box{id}"), os: "Linux".into(), online, busy: false }
    }
    fn told(memory: &mut RunnerMemory, runners: &[Runner], silent: bool) -> Vec<u64> {
        memory.newly_offline("me/app", runners, silent).iter().map(|r| r.id).collect()
    }

    #[test]
    fn announced_once_after_being_online() {
        let mut memory = RunnerMemory::default();
        assert!(told(&mut memory, &[runner(1, true)], false).is_empty());
        assert_eq!(told(&mut memory, &[runner(1, false)], false), [1]);
        assert!(told(&mut memory, &[runner(1, false)], false).is_empty());
    }

    #[test]
    fn offline_at_first_sight_is_not_news() {
        assert!(told(&mut RunnerMemory::default(), &[runner(1, false)], false).is_empty());
    }

    #[test]
    fn a_silent_check_announces_later_if_still_offline() {
        let mut memory = RunnerMemory::default();
        told(&mut memory, &[runner(1, true)], false);
        assert!(told(&mut memory, &[runner(1, false)], true).is_empty());
        assert_eq!(told(&mut memory, &[runner(1, false)], false), [1]);
    }

    #[test]
    fn a_removed_runner_is_not_news() {
        let mut memory = RunnerMemory::default();
        told(&mut memory, &[runner(1, true)], false);
        assert!(told(&mut memory, &[], false).is_empty());
        assert!(told(&mut memory, &[runner(1, false)], false).is_empty());
    }

    struct Fake;
    #[async_trait]
    impl RunnerSource for Fake {
        async fn runners(&self, repo: &str) -> Result<Vec<Runner>, ApiError> {
            match repo {
                "me/own" => Ok(vec![runner(1, true)]),
                "me/none" => Ok(vec![]),
                "me/no" => Err(ApiError::Forbidden),
                "me/away" => Err(ApiError::Offline),
                _ => Err(ApiError::NotFound),
            }
        }
    }

    #[tokio::test]
    async fn a_refused_repo_does_not_hide_the_others() {
        let repos: Vec<String> = ["me/no", "me/none", "me/own", "me/gone"].map(String::from).into();
        let got = gather(&Fake, &repos, &Default::default(), Utc::now(), &mut Last::default()).await;
        assert_eq!(got.repos.iter().map(|r| r.repo.as_str()).collect::<Vec<_>>(), ["me/own"]);
        assert_eq!((got.failed.len(), got.offline), (2, false));
        assert!(got.failed.iter().all(|f| f.reason.contains("admin rights") && f.reason.contains("Administration: Read-only")));
    }

    #[tokio::test]
    async fn runners_stay_without_a_connection() {
        let (then, now) = (Utc::now() - chrono::Duration::hours(1), Utc::now());
        let mut last = Last::default();
        last.answer("me/away", Ok(vec![runner(1, true)]), then);
        let got = gather(&Fake, &["me/away".to_string()], &Default::default(), now, &mut last).await;
        assert_eq!(got.repos[0].runners.len(), 1);
        assert_eq!(got.old, [Old { repo: "me/away".into(), from: then, reason: "No connection to GitHub.".into() }]);
        assert!(got.failed.is_empty() && got.offline);
    }
}
