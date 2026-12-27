//! How often each workflow fails and how long it takes, now and before.
use crate::domain::last::{Last, Old};
use crate::domain::model::Run;
use crate::domain::pulls::RepoFailure;
use crate::domain::resting::Resting;
use crate::engine::explain;
use crate::ports::{ApiError, HistorySource};
use chrono::{DateTime, Duration, Utc};
use serde::Serialize;
use std::cmp::{Ordering, Reverse};
use std::collections::HashMap;

/// How far back trends look.
pub const DAYS: i64 = 30;

/// Reading a history takes many requests, so it serves for this long.
const KEPT_MINUTES: i64 = 15;

/// The histories read last, by repository.
pub type Kept = Last<History>;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct History {
    pub runs: Vec<Run>,
    /// There was more than could be read.
    pub capped: bool,
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Figures {
    pub runs: u32,
    /// Percent; None when nothing passed or failed.
    pub failure_rate: Option<u8>,
    pub median_secs: Option<u64>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct Trend {
    pub repo: String,
    pub workflow: String,
    pub all: Figures,
    /// The last 7 days.
    pub recent: Figures,
    pub earlier: Figures,
}

#[derive(Debug, Clone, Serialize)]
pub struct Partial {
    pub repo: String,
    pub from: DateTime<Utc>,
}

#[derive(Debug, Clone, Serialize)]
pub struct Trends {
    pub rows: Vec<Trend>,
    pub partial: Vec<Partial>,
    pub old: Vec<Old>,
    pub failed: Vec<RepoFailure>,
    /// Some could not be asked because there was no connection.
    pub offline: bool,
}

/// One row per workflow, the most failing first.
pub fn trends_of(repo: &str, runs: &[Run], now: DateTime<Utc>) -> Vec<Trend> {
    let week = now - Duration::days(7);
    let mut workflows: HashMap<u64, Vec<&Run>> = HashMap::new();
    for run in runs {
        workflows.entry(run.workflow_id).or_default().push(run);
    }
    let mut rows: Vec<Trend> = workflows
        .into_values()
        .map(|mut group| {
            // The newest run has the workflow's current name.
            group.sort_by_key(|r| Reverse(r.created_at));
            let (recent, earlier): (Vec<&Run>, Vec<&Run>) = group.iter().copied().partition(|r| r.created_at >= week);
            Trend {
                repo: repo.into(),
                workflow: group[0].workflow.clone(),
                all: figures(&group),
                recent: figures(&recent),
                earlier: figures(&earlier),
            }
        })
        .collect();
    rows.sort_by(worst_first);
    rows
}

fn worst_first(a: &Trend, b: &Trend) -> Ordering {
    b.all.failure_rate.cmp(&a.all.failure_rate).then_with(|| (&a.repo, &a.workflow).cmp(&(&b.repo, &b.workflow)))
}

fn figures(runs: &[&Run]) -> Figures {
    // Passed or failed; cancelled, skipped and running runs say nothing either way.
    let judged: Vec<(&&Run, bool)> = runs.iter().filter_map(|r| r.failed().map(|failed| (r, failed))).collect();
    let failed = judged.iter().filter(|(_, failed)| *failed).count();
    let mut secs: Vec<u64> = judged.iter().map(|(r, _)| (r.updated_at - r.started_at).num_seconds().max(0) as u64).collect();
    secs.sort_unstable();
    let middle = secs.len() / 2;
    let median_secs = match secs.len() {
        0 => None,
        n if n % 2 == 0 => Some((secs[middle - 1] + secs[middle]) / 2),
        _ => Some(secs[middle]),
    };
    Figures {
        runs: runs.len() as u32,
        failure_rate: (!judged.is_empty()).then(|| ((failed * 100 + judged.len() / 2) / judged.len()) as u8),
        median_secs,
    }
}

/// Every repository's past runs, as far as they could be read.
pub struct Histories {
    pub found: Vec<(String, History)>,
    pub old: Vec<Old>,
    pub failed: Vec<RepoFailure>,
    /// Some could not be asked because there was no connection.
    pub offline: bool,
}

impl Histories {
    /// Where the histories begin that had more runs than could be read.
    pub fn partial(&self) -> Vec<Partial> {
        let start = |(repo, history): &(String, History)| {
            let from = history.runs.iter().map(|r| r.created_at).min().filter(|_| history.capped)?;
            Some(Partial { repo: repo.clone(), from })
        };
        self.found.iter().filter_map(start).collect()
    }
}

/// Every repository's trends.
pub fn trends(histories: Histories, now: DateTime<Utc>) -> Trends {
    let mut rows: Vec<Trend> = histories.found.iter().flat_map(|(repo, history)| trends_of(repo, &history.runs, now)).collect();
    rows.sort_by(worst_first);
    Trends { rows, partial: histories.partial(), old: histories.old, failed: histories.failed, offline: histories.offline }
}

/// Reads the histories that are not fresh. One that refuses does not hide the others.
pub async fn histories(
    source: &dyn HistorySource,
    repos: &[String],
    owners: &HashMap<String, String>,
    now: DateTime<Utc>,
    kept: &mut Kept,
) -> Histories {
    let since = (now - Duration::days(DAYS)).date_naive();
    let mut all = Histories { found: Vec::new(), old: Vec::new(), failed: Vec::new(), offline: false };
    let mut resting = Resting::new(owners);
    kept.retain(|repo, _| repos.iter().any(|r| r == repo));
    for repo in repos {
        let history = match kept.fresh(repo, now, Duration::minutes(KEPT_MINUTES)) {
            Some(history) => Some(history),
            None => {
                let read = match resting.why(repo) {
                    Some(error) => Err(error),
                    None => source.history(repo, since).await.inspect_err(|error| resting.note(repo, error)),
                };
                let answer = kept.answer(repo, read, now);
                all.offline |= answer.error == Some(ApiError::Offline);
                match (answer.error, answer.from) {
                    (Some(error), Some(from)) => all.old.push(Old { repo: repo.clone(), from, reason: explain(error) }),
                    (Some(error), None) => all.failed.push(RepoFailure { repo: repo.clone(), reason: explain(error) }),
                    (None, _) => {}
                }
                answer.data
            }
        };
        all.found.extend(history.map(|history| (repo.clone(), history)));
    }
    all
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::domain::model::{sample::run, sample::running, Conclusion, Conclusion::*};
    use async_trait::async_trait;
    use chrono::NaiveDate;

    fn made(id: u64, conclusion: Conclusion, days_ago: i64, secs: i64) -> Run {
        let at = Utc::now() - Duration::days(days_ago);
        Run { created_at: at, started_at: at, updated_at: at + Duration::seconds(secs), ..run(id, conclusion, 0) }
    }

    #[test]
    fn cancelled_and_skipped_do_not_count_as_failures() {
        let runs = [made(1, Failure, 1, 60), made(2, Success, 1, 60), made(3, Cancelled, 1, 60), made(4, Skipped, 1, 60)];
        let row = &trends_of("me/app", &runs, Utc::now())[0];
        assert_eq!((row.all.runs, row.all.failure_rate), (4, Some(50)));
    }

    #[test]
    fn running_runs_have_no_duration() {
        let row = &trends_of("me/app", &[running(1, 5)], Utc::now())[0];
        assert_eq!((row.all.median_secs, row.all.failure_rate), (None, None));
    }

    #[test]
    fn the_median_ignores_one_stuck_run() {
        let runs = [made(1, Success, 1, 60), made(2, Success, 1, 70), made(3, TimedOut, 1, 9000)];
        assert_eq!(trends_of("me/app", &runs, Utc::now())[0].all.median_secs, Some(70));
    }

    #[test]
    fn last_week_is_compared_with_before() {
        let runs = [made(1, Failure, 2, 100), made(2, Success, 20, 40), made(3, Success, 21, 60)];
        let row = &trends_of("me/app", &runs, Utc::now())[0];
        assert_eq!((row.recent.failure_rate, row.recent.median_secs), (Some(100), Some(100)));
        assert_eq!((row.earlier.failure_rate, row.earlier.median_secs), (Some(0), Some(50)));
    }

    #[test]
    fn the_most_failing_workflow_is_first() {
        let fine = Run { workflow_id: 2, workflow: "Lint".into(), ..made(1, Success, 1, 1) };
        let rows = trends_of("me/app", &[fine, made(2, Failure, 1, 1)], Utc::now());
        assert_eq!(rows.iter().map(|r| r.all.failure_rate).collect::<Vec<_>>(), [Some(100), Some(0)]);
    }

    async fn gather(source: &Counting, repos: &[String], owners: &HashMap<String, String>, now: DateTime<Utc>, kept: &mut Kept) -> Trends {
        trends(histories(source, repos, owners, now, kept).await, now)
    }

    #[derive(Default)]
    struct Counting(std::sync::Mutex<Vec<String>>, std::sync::atomic::AtomicBool);
    #[async_trait]
    impl HistorySource for Counting {
        async fn history(&self, repo: &str, _: NaiveDate) -> Result<History, ApiError> {
            self.0.lock().unwrap().push(repo.into());
            if self.1.load(std::sync::atomic::Ordering::Relaxed) {
                return Err(ApiError::Offline);
            }
            match repo {
                "me/no" => Err(ApiError::NotFound),
                "me/limited" => Err(ApiError::RateLimited { reset: Utc::now() }),
                _ => Ok(History { runs: vec![made(1, Success, 9, 1), made(2, Success, 3, 1)], capped: repo == "me/busy" }),
            }
        }
    }

    #[tokio::test]
    async fn a_capped_history_says_where_it_starts() {
        let repos: Vec<String> = ["me/no", "me/busy", "me/app"].map(String::from).into();
        let got = gather(&Counting::default(), &repos, &Default::default(), Utc::now(), &mut Kept::default()).await;
        assert_eq!(got.rows.len(), 2);
        assert_eq!(got.partial.len(), 1);
        assert_eq!(got.partial[0].repo, "me/busy");
        assert!(got.partial[0].from < Utc::now() - Duration::days(8));
        assert_eq!(got.failed[0].repo, "me/no");
    }

    #[tokio::test]
    async fn a_failing_repository_does_not_make_the_others_be_read_again() {
        let repos: Vec<String> = ["me/no", "me/app"].map(String::from).into();
        let (source, mut kept, now) = (Counting::default(), Kept::default(), Utc::now());
        gather(&source, &repos, &Default::default(), now, &mut kept).await;
        let again = gather(&source, &repos, &Default::default(), now + Duration::minutes(5), &mut kept).await;
        assert_eq!(*source.0.lock().unwrap(), ["me/no", "me/app", "me/no"]);
        assert_eq!(again.rows.len(), 1);
        gather(&source, &repos, &Default::default(), now + Duration::minutes(16), &mut kept).await;
        assert_eq!(source.0.lock().unwrap().iter().filter(|r| *r == "me/app").count(), 2);
    }

    #[tokio::test]
    async fn a_rate_limited_account_is_asked_once() {
        let repos: Vec<String> = ["me/limited", "me/app", "work/x"].map(String::from).into();
        let owners = [("me/limited", "a1"), ("me/app", "a1"), ("work/x", "a2")].map(|(r, a)| (r.to_string(), a.to_string())).into();
        let source = Counting::default();
        let got = gather(&source, &repos, &owners, Utc::now(), &mut Kept::default()).await;
        assert_eq!(*source.0.lock().unwrap(), ["me/limited", "work/x"]);
        assert_eq!((got.failed.len(), got.offline), (2, false));
    }

    #[tokio::test]
    async fn trends_stay_without_a_connection() {
        let repos = ["me/app".to_string()];
        let (source, mut kept, then) = (Counting::default(), Kept::default(), Utc::now());
        gather(&source, &repos, &Default::default(), then, &mut kept).await;
        source.1.store(true, std::sync::atomic::Ordering::Relaxed);
        let got = gather(&source, &repos, &Default::default(), then + Duration::hours(2), &mut kept).await;
        assert_eq!(source.0.lock().unwrap().len(), 2);
        assert_eq!(got.rows.len(), 1);
        assert_eq!((got.old[0].from, got.old[0].reason.as_str()), (then, "No connection to GitHub."));
        assert!(got.failed.is_empty() && got.offline);
    }
}
