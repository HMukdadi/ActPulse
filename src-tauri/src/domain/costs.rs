//! What each workflow costs this month, worked out from how long its jobs took.
use crate::domain::accounts::Account;
use crate::domain::last::{Last, Old};
use crate::domain::model::{Conclusion, Run, RunKey, RunStatus};
use crate::domain::pulls::RepoFailure;
use crate::domain::resting::Resting;
use crate::domain::trends::{Histories, Partial};
use crate::domain::usage::{is_run_time, unread, UsageItem};
use crate::ports::{ApiError, CostStore, JobTimes, UsageSource};
use chrono::{DateTime, Datelike, Utc};
use serde::{Deserialize, Serialize};
use std::cmp::Reverse;
use std::collections::{HashMap, HashSet};
use std::sync::Arc;
use tokio::task::JoinSet;

/// Most runs whose jobs are read in one round.
const ROUND: usize = 400;
/// Requests under way at the same time.
const AT_ONCE: usize = 6;
/// Requests of an account left for the rest of the app.
const SPARE: u32 = 1000;

/// What a job runs on. GitHub's prices differ by it.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum System {
    Linux,
    Windows,
    Mac,
    Other,
}

impl System {
    /// By the names a job asked for, such as `ubuntu-latest`.
    pub fn of(labels: &[String]) -> System {
        labels.iter().map(|label| System::named(label)).find(|system| *system != System::Other).unwrap_or(System::Other)
    }

    fn named(text: &str) -> System {
        let text = text.to_lowercase();
        let has = |part| text.contains(part);
        if has("ubuntu") || has("linux") {
            System::Linux
        } else if has("windows") {
            System::Windows
        } else if has("macos") {
            System::Mac
        } else {
            System::Other
        }
    }
}

/// How long a job took, and where.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct JobTime {
    pub secs: i64,
    pub system: System,
    /// On the user's own machine.
    pub own: bool,
}

/// Minutes GitHub bills, by system.
pub type Spent = HashMap<System, u32>;

/// Each job counts by itself, rounded up to a minute, as GitHub bills it.
pub fn spent(jobs: &[JobTime]) -> Spent {
    let mut minutes = Spent::new();
    for job in jobs.iter().filter(|j| !j.own && j.secs > 0) {
        *minutes.entry(job.system).or_default() += (job.secs as u32).div_ceil(60);
    }
    minutes
}

/// Dollars a minute.
#[derive(Debug, Clone, PartialEq)]
pub struct Rates {
    by: HashMap<System, f64>,
    average: f64,
}

/// What GitHub billed for a repository's minutes. None when it billed nothing.
pub fn rates(items: &[UsageItem], repo: &str) -> Option<Rates> {
    let mut sums: HashMap<System, (f64, f64)> = HashMap::new();
    let theirs = |item: &&UsageItem| item.repo.as_deref().is_some_and(|name| name_of(name) == name_of(repo));
    for item in items.iter().filter(|i| is_run_time(i)).filter(theirs) {
        let sum = sums.entry(System::named(&item.sku)).or_default();
        sum.0 += item.gross_amount;
        sum.1 += item.quantity;
    }
    sums.retain(|_, (dollars, minutes)| *dollars > 0.0 && *minutes > 0.0);
    let (dollars, minutes) = sums.values().fold((0.0, 0.0), |all, sum| (all.0 + sum.0, all.1 + sum.1));
    let by = sums.into_iter().map(|(system, (dollars, minutes))| (system, dollars / minutes)).collect();
    (minutes > 0.0).then(|| Rates { by, average: dollars / minutes })
}

impl Rates {
    fn cents(&self, spent: &Spent) -> u64 {
        let dollars: f64 = spent.iter().map(|(system, minutes)| f64::from(*minutes) * self.by.get(system).unwrap_or(&self.average)).sum();
        (dollars * 100.0).round() as u64
    }
}

/// Without its owner. GitHub's billing gives only this.
fn name_of(repo: &str) -> &str {
    repo.rsplit('/').next().unwrap_or(repo)
}

fn add(total: &mut Spent, more: &Spent) {
    for (system, minutes) in more {
        *total.entry(*system).or_default() += minutes;
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct Cost {
    pub repo: String,
    pub workflow: String,
    pub runs: u32,
    pub minutes: u32,
    /// None when the price is not known.
    pub cents: Option<u64>,
}

/// Runs that tested files which had passed before.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize)]
pub struct Again {
    pub runs: u32,
    pub minutes: u32,
    pub cents: Option<u64>,
}

impl Again {
    /// Without a price for every part there is none for the whole.
    fn and(self, more: Again) -> Again {
        match (self.runs, more.runs) {
            (0, _) => more,
            (_, 0) => self,
            _ => Again {
                runs: self.runs + more.runs,
                minutes: self.minutes + more.minutes,
                cents: self.cents.zip(more.cents).map(|(a, b)| a + b),
            },
        }
    }
}

/// Runs for a push or a pull request whose workflow had passed on the same files before they began.
pub fn again(runs: &[Run]) -> Vec<RunKey> {
    let mut passed: HashMap<(u64, &str), DateTime<Utc>> = HashMap::new();
    for run in runs.iter().filter(|r| r.failed() == Some(false) && !r.tree.is_empty()) {
        let first = passed.entry((run.workflow_id, &run.tree)).or_insert(run.updated_at);
        *first = run.updated_at.min(*first);
    }
    runs.iter()
        .filter(|r| matches!(r.event.as_str(), "push" | "pull_request"))
        .filter(|r| passed.get(&(r.workflow_id, r.tree.as_str())).is_some_and(|at| *at < r.started_at))
        .map(Run::key)
        .collect()
}

/// One row for each workflow that used GitHub's machines, the dearest first.
pub fn costs_of(repo: &str, runs: &[Run], spent: &HashMap<RunKey, Spent>, rates: Option<&Rates>) -> (Vec<Cost>, Again) {
    let cents = |spent: &Spent| rates.map(|r| r.cents(spent));
    let mut workflows: HashMap<u64, (&Run, u32, Spent)> = HashMap::new();
    for run in runs {
        let Some(minutes) = spent.get(&run.key()).filter(|s| !s.is_empty()) else { continue };
        let (newest, count, total) = workflows.entry(run.workflow_id).or_insert((run, 0, Spent::new()));
        // The newest run has the workflow's current name.
        if run.created_at > newest.created_at {
            *newest = run;
        }
        *count += 1;
        add(total, minutes);
    }
    let mut rows: Vec<Cost> = workflows
        .into_values()
        .map(|(newest, runs, total)| Cost {
            repo: repo.into(),
            workflow: newest.workflow.clone(),
            runs,
            minutes: total.values().sum(),
            cents: cents(&total),
        })
        .filter(|cost| cost.minutes > 0)
        .collect();
    sort(&mut rows);

    let mut total = Spent::new();
    let twice: Vec<&Spent> = again(runs).iter().filter_map(|key| spent.get(key)).filter(|s| !s.is_empty()).collect();
    twice.iter().for_each(|s| add(&mut total, s));
    let runs = twice.len() as u32;
    (rows, Again { runs, minutes: total.values().sum(), cents: cents(&total).filter(|_| runs > 0) })
}

/// Those without a price are last.
fn sort(rows: &mut [Cost]) {
    rows.sort_by(|a, b| (b.cents, b.minutes).cmp(&(a.cents, a.minutes)).then_with(|| (&a.repo, &a.workflow).cmp(&(&b.repo, &b.workflow))));
}

#[derive(Debug, Serialize)]
pub struct Costs {
    /// The dearest first.
    pub rows: Vec<Cost>,
    pub again: Again,
    /// Ended runs whose jobs have not been read.
    pub uncounted: u32,
    /// Why GitHub's prices are missing.
    pub unpriced: Option<String>,
    pub partial: Vec<Partial>,
    pub old: Vec<Old>,
    pub failed: Vec<RepoFailure>,
    /// Some could not be asked because there was no connection.
    pub offline: bool,
}

/// What earlier rounds read.
#[derive(Default)]
pub struct Known {
    /// None until the store has been read.
    spent: Option<HashMap<RunKey, Spent>>,
    billed: Last<Vec<UsageItem>>,
}

/// Where the figures come from.
pub struct Sources {
    pub jobs: Arc<dyn JobTimes>,
    pub usage: Arc<dyn UsageSource>,
    pub store: Arc<dyn CostStore>,
}

/// This month's costs. `accounts`: with which of them reads each repository.
pub async fn gather(sources: &Sources, histories: Histories, accounts: (&[Account], &HashMap<String, String>), now: DateTime<Utc>, known: &mut Known) -> Costs {
    let this_month = |at: DateTime<Utc>| (at.year(), at.month()) == (now.year(), now.month());
    let partial = histories.partial().into_iter().filter(|p| this_month(p.from)).collect();
    let Histories { mut found, old, failed, mut offline } = histories;
    found.iter_mut().for_each(|(_, history)| history.runs.retain(|r| this_month(r.created_at)));

    let spent = known.spent.get_or_insert_with(|| sources.store.load().into_iter().collect());
    let before = spent.clone();
    // A repository that did not answer may still have them.
    if failed.is_empty() {
        let listed: HashSet<RunKey> = found.iter().flat_map(|(_, history)| &history.runs).map(Run::key).collect();
        spent.retain(|key, _| listed.contains(key));
    }
    let mut waiting: Vec<Run> = found.iter().flat_map(|(_, history)| &history.runs).filter(|r| costs_time(r) && !spent.contains_key(&r.key())).cloned().collect();
    waiting.sort_by_key(|r| Reverse((r.created_at, r.id)));
    let missing = waiting.len();
    waiting.truncate(ROUND);
    let (read, lost) = read_jobs(&sources.jobs, waiting, accounts.1).await;
    offline |= lost;
    let uncounted = (missing - read.len()) as u32;
    spent.extend(read);
    if *spent != before {
        let mut all: Vec<(RunKey, Spent)> = spent.iter().map(|(key, minutes)| (*key, minutes.clone())).collect();
        all.sort_by_key(|(key, _)| *key);
        sources.store.save(&all);
    }

    known.billed.retain(|_, at| this_month(at));
    let mut billed: HashMap<&str, Option<Vec<UsageItem>>> = HashMap::new();
    let (mut rows, mut twice, mut unpriced) = (Vec::new(), Again::default(), None);
    for (repo, history) in &found {
        // GitHub tells an account only about its own repositories.
        let payer = accounts.0.iter().find(|a| repo.split('/').next().is_some_and(|owner| owner.eq_ignore_ascii_case(&a.login)));
        if let Some(payer) = payer && !billed.contains_key(payer.id.as_str()) {
            let answer = known.billed.answer(&payer.id, sources.usage.usage(payer, now.year(), now.month()).await, now);
            if answer.data.is_none() {
                unpriced = unpriced.or(answer.error.map(|error| unread(error, payer)));
            }
            billed.insert(&payer.id, answer.data);
        }
        let rates = payer.and_then(|payer| rates(billed[payer.id.as_str()].as_deref()?, repo));
        let (theirs, again) = costs_of(repo, &history.runs, spent, rates.as_ref());
        rows.extend(theirs);
        twice = twice.and(again);
    }
    sort(&mut rows);
    Costs { rows, again: twice, uncounted, unpriced, partial, old, failed, offline }
}

/// Whether its jobs can have taken time, and will take no more.
fn costs_time(run: &Run) -> bool {
    run.status == RunStatus::Completed && run.conclusion != Some(Conclusion::Skipped)
}

/// The minutes of those that could be read, and whether the connection was lost.
async fn read_jobs(jobs: &Arc<dyn JobTimes>, runs: Vec<Run>, owners: &HashMap<String, String>) -> (Vec<(RunKey, Spent)>, bool) {
    let mut resting = Resting::new(owners);
    let (mut read, mut lost) = (Vec::new(), false);
    let mut waiting = runs.into_iter();
    let mut under_way = JoinSet::new();
    loop {
        while under_way.len() < AT_ONCE
            && let Some(run) = waiting.find(|r| resting.why(&r.repo).is_none())
        {
            let jobs = jobs.clone();
            under_way.spawn(async move { (jobs.job_times(&run.repo, run.id).await, run) });
        }
        let Some(ended) = under_way.join_next().await else { return (read, lost) };
        match ended {
            Ok((Ok(times), run)) => {
                read.push((run.key(), spent(&times.data)));
                if times.remaining < SPARE {
                    resting.note(&run.repo, &ApiError::RateLimited { reset: times.reset });
                }
            }
            Ok((Err(error), run)) => {
                lost |= error == ApiError::Offline;
                resting.note(&run.repo, &error);
            }
            // It counts as not read.
            Err(_) => {}
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::domain::accounts::Source;
    use crate::domain::model::{sample::{now, run, running}, Conclusion::*};
    use crate::domain::trends::History;
    use crate::ports::Fetched;
    use async_trait::async_trait;
    use chrono::Duration;
    use std::sync::Mutex;

    fn job(secs: i64) -> JobTime {
        JobTime { secs, system: System::Linux, own: false }
    }
    fn billed(sku: &str, minutes: f64, dollars: f64) -> UsageItem {
        UsageItem {
            product: "actions".into(), sku: sku.into(), day: None, unit: "Minutes".into(), quantity: minutes,
            gross_amount: dollars, net_amount: 0.0, repo: Some("app".into()),
        }
    }
    fn linux(minutes: u32) -> Spent {
        Spent::from([(System::Linux, minutes)])
    }
    fn keyed(all: &[(u64, u32)]) -> HashMap<RunKey, Spent> {
        all.iter().map(|(id, minutes)| ((*id, 1), linux(*minutes))).collect()
    }

    #[test]
    fn every_started_minute_counts() {
        assert_eq!(spent(&[job(61), job(1), JobTime { system: System::Windows, ..job(60) }]), Spent::from([(System::Linux, 3), (System::Windows, 1)]));
    }

    #[test]
    fn own_runners_and_unstarted_jobs_are_free() {
        assert_eq!(spent(&[JobTime { own: true, ..job(600) }, job(0), job(-5)]), Spent::new());
    }

    #[test]
    fn knows_the_system_by_its_label() {
        for (label, system) in [("ubuntu-latest", System::Linux), ("windows-2025", System::Windows), ("macos-15", System::Mac), ("my-big-one", System::Other)] {
            assert_eq!(System::of(&[label.into()]), system, "{label}");
        }
    }

    #[test]
    fn the_price_is_what_github_billed() {
        let items = [billed("Actions Linux", 100.0, 0.6), billed("Actions Linux", 100.0, 1.0), billed("Actions Windows", 10.0, 0.1)];
        let rates = rates(&items, "me/app").unwrap();
        let (rows, _) = costs_of("me/app", &[run(1, Success, 5)], &HashMap::from([((1, 1), Spent::from([(System::Linux, 100), (System::Windows, 100)]))]), Some(&rates));
        assert_eq!(rows[0].cents, Some(180));
    }

    #[test]
    fn an_unbilled_system_uses_the_average() {
        let rates = rates(&[billed("Actions Linux", 100.0, 0.6)], "me/app").unwrap();
        let (rows, _) = costs_of("me/app", &[run(1, Success, 5)], &HashMap::from([((1, 1), Spent::from([(System::Mac, 50)]))]), Some(&rates));
        assert_eq!(rows[0].cents, Some(30));
    }

    #[test]
    fn nothing_billed_gives_no_dollars() {
        let storage = UsageItem { unit: "GigabyteHours".into(), ..billed("Actions storage", 5.0, 1.0) };
        assert_eq!(rates(&[storage, billed("Actions Linux", 0.0, 0.0)], "me/app"), None);
        assert_eq!(rates(&[billed("Actions Linux", 9.0, 1.0)], "me/other"), None);
        let (rows, _) = costs_of("me/app", &[run(1, Success, 5)], &keyed(&[(1, 7)]), None);
        assert_eq!((rows[0].minutes, rows[0].cents), (7, None));
    }

    #[test]
    fn the_dearest_workflow_is_first() {
        let deploy = |id| Run { workflow_id: 2, workflow: "Deploy".into(), ..run(id, Success, 3) };
        let runs = [run(1, Success, 5), deploy(2), deploy(3), Run { workflow_id: 3, ..run(4, Success, 1) }];
        let (rows, _) = costs_of("me/app", &runs, &keyed(&[(1, 5), (2, 4), (3, 4), (4, 0)]), None);
        assert_eq!(rows.iter().map(|r| (r.workflow.as_str(), r.runs, r.minutes)).collect::<Vec<_>>(), [("Deploy", 2, 8), ("CI", 1, 5)]);
    }

    fn tested(id: u64, mins_ago: i64) -> Run {
        Run { tree: "t1".into(), ..run(id, Success, mins_ago) }
    }

    #[test]
    fn the_same_files_passed_before_are_tested_again() {
        let pull_request = Run { event: "pull_request".into(), branch: "dev".into(), ..tested(1, 20) };
        let runs = [tested(2, 5), pull_request];
        assert_eq!(again(&runs), [(2, 1)]);
        let (_, twice) = costs_of("me/app", &runs, &keyed(&[(1, 9), (2, 8)]), None);
        assert_eq!(twice, Again { runs: 1, minutes: 8, cents: None });
    }

    #[test]
    fn a_failed_or_later_or_other_workflows_pass_does_not_count() {
        let failed = Run { conclusion: Some(Failure), ..tested(1, 20) };
        let other = Run { workflow_id: 2, ..tested(1, 20) };
        let still_running = Run { updated_at: now(), ..tested(1, 20) };
        for earlier in [failed, other, still_running] {
            assert!(again(&[tested(2, 5), earlier]).is_empty());
        }
    }

    #[test]
    fn deployments_and_schedules_are_not_tests() {
        for event in ["workflow_run", "schedule", "workflow_dispatch"] {
            assert!(again(&[Run { event: event.into(), ..tested(2, 5) }, tested(1, 20)]).is_empty());
        }
    }

    #[test]
    fn an_empty_tree_matches_nothing() {
        assert!(again(&[run(2, Success, 5), run(1, Success, 20)]).is_empty());
    }

    /// Every run's one job took two minutes, but for the refused ones.
    #[derive(Default)]
    struct GitHub {
        asked: Mutex<Vec<u64>>,
        refusing: Mutex<HashMap<u64, ApiError>>,
        billing: Mutex<Option<ApiError>>,
        /// Requests left; many unless named.
        left: HashMap<&'static str, u32>,
    }
    #[async_trait]
    impl JobTimes for GitHub {
        async fn job_times(&self, repo: &str, run_id: u64) -> Result<Fetched<Vec<JobTime>>, ApiError> {
            self.asked.lock().unwrap().push(run_id);
            self.refusing.lock().unwrap().get(&run_id).cloned().map_or(Ok(()), Err)?;
            Ok(Fetched { data: vec![job(120)], remaining: self.left.get(repo).copied().unwrap_or(5000), reset: now() })
        }
    }
    #[async_trait]
    impl UsageSource for GitHub {
        async fn usage(&self, _: &Account, _: i32, _: u32) -> Result<Vec<UsageItem>, ApiError> {
            self.billing.lock().unwrap().clone().map_or(Ok(vec![billed("Actions Linux", 100.0, 1.0)]), Err)
        }
    }
    #[derive(Default)]
    struct Memory(Mutex<Vec<(RunKey, Spent)>>);
    impl CostStore for Memory {
        fn load(&self) -> Vec<(RunKey, Spent)> { self.0.lock().unwrap().clone() }
        fn save(&self, all: &[(RunKey, Spent)]) { *self.0.lock().unwrap() = all.to_vec() }
    }

    struct World {
        github: Arc<GitHub>,
        store: Arc<Memory>,
        known: Known,
        at: DateTime<Utc>,
    }
    impl World {
        fn new(github: GitHub) -> World {
            World { github: Arc::new(github), store: Arc::default(), known: Known::default(), at: now() }
        }
        async fn gather_of(&mut self, repo: &str, runs: &[Run]) -> Costs {
            let sources = Sources { jobs: self.github.clone(), usage: self.github.clone(), store: self.store.clone() };
            let histories = Histories { found: vec![(repo.into(), History { runs: runs.to_vec(), capped: false })], old: vec![], failed: vec![], offline: false };
            let me = [Account { id: "a1".into(), login: "Me".into(), source: Source::Token }];
            let owners = HashMap::from([(repo.to_string(), "a1".to_string())]);
            gather(&sources, histories, (&me, &owners), self.at, &mut self.known).await
        }
        async fn gather(&mut self, runs: &[Run]) -> Costs {
            self.gather_of("me/app", runs).await
        }
        fn asked(&self) -> Vec<u64> {
            let mut asked = std::mem::take(&mut *self.github.asked.lock().unwrap());
            asked.sort_unstable();
            asked
        }
    }

    #[tokio::test]
    async fn each_attempt_is_read_once() {
        let mut w = World::new(GitHub::default());
        let costs = w.gather(&[run(1, Success, 5), run(2, Success, 9)]).await;
        assert_eq!((costs.rows[0].runs, costs.rows[0].minutes, costs.rows[0].cents, costs.uncounted), (2, 4, Some(4), 0));
        assert_eq!(w.asked(), [1, 2]);
        w.gather(&[run(1, Success, 5), run(2, Success, 9)]).await;
        assert!(w.asked().is_empty());
        w.gather(&[run(1, Success, 5), Run { attempt: 2, ..run(2, Success, 9) }]).await;
        assert_eq!(w.asked(), [2]);
    }

    #[tokio::test]
    async fn kept_after_a_restart() {
        let mut w = World::new(GitHub::default());
        w.gather(&[run(1, Success, 5)]).await;
        w.asked();
        w.known = Known::default();
        assert_eq!(w.gather(&[run(1, Success, 5)]).await.rows[0].minutes, 2);
        assert!(w.asked().is_empty());
    }

    #[tokio::test]
    async fn a_new_month_starts_empty() {
        let mut w = World::new(GitHub::default());
        w.gather(&[run(1, Success, 5)]).await;
        w.at = "2027-01-01T00:05:00Z".parse().unwrap();
        w.asked();
        let costs = w.gather(&[run(1, Success, 5)]).await;
        assert!(costs.rows.is_empty() && costs.uncounted == 0 && w.asked().is_empty());
        assert!(w.store.load().is_empty());
    }

    #[tokio::test]
    async fn skipped_and_unfinished_runs_are_not_asked_for() {
        let mut w = World::new(GitHub::default());
        let costs = w.gather(&[run(1, Skipped, 5), running(2, 5), run(3, Cancelled, 5)]).await;
        assert_eq!((w.asked(), costs.uncounted), (vec![3], 0));
    }

    #[tokio::test]
    async fn at_most_400_at_a_time_newest_first() {
        let mut w = World::new(GitHub::default());
        let runs: Vec<Run> = (1..=450).map(|id| run(id, Success, 1000 - id as i64)).collect();
        let costs = w.gather(&runs).await;
        assert_eq!(costs.uncounted, 50);
        assert_eq!(w.asked(), (51..=450).collect::<Vec<_>>());
        assert_eq!(w.gather(&runs).await.uncounted, 0);
    }

    #[tokio::test]
    async fn an_unreadable_run_is_uncounted_and_asked_again() {
        let mut w = World::new(GitHub::default());
        w.github.refusing.lock().unwrap().insert(1, ApiError::Other("GitHub answered 502".into()));
        let costs = w.gather(&[run(1, Success, 5), run(2, Success, 9)]).await;
        assert_eq!((costs.uncounted, costs.rows[0].minutes), (1, 2));
        w.asked();
        w.github.refusing.lock().unwrap().clear();
        assert_eq!(w.gather(&[run(1, Success, 5), run(2, Success, 9)]).await.uncounted, 0);
        assert_eq!(w.asked(), [1]);
    }

    #[tokio::test]
    async fn a_spent_request_limit_stops_the_round() {
        let mut w = World::new(GitHub::default());
        w.github.refusing.lock().unwrap().extend((1..=100).map(|id| (id, ApiError::RateLimited { reset: now() })));
        let costs = w.gather(&(1..=100).map(|id| run(id, Success, 5)).collect::<Vec<_>>()).await;
        assert_eq!(costs.uncounted, 100);
        assert!(w.asked().len() <= AT_ONCE);
    }

    #[tokio::test]
    async fn leaves_requests_for_the_rest_of_the_app() {
        let runs: Vec<Run> = (1..=100).map(|id| run(id, Success, 5)).collect();
        for (left, most) in [(999, AT_ONCE), (1000, 100)] {
            let mut w = World::new(GitHub { left: HashMap::from([("me/app", left)]), ..GitHub::default() });
            let costs = w.gather(&runs).await;
            let read = w.asked().len();
            assert!(read <= most && read + costs.uncounted as usize == 100, "{left}: {read}");
        }
    }

    #[tokio::test]
    async fn one_accounts_limit_does_not_stop_another() {
        let github: Arc<dyn JobTimes> = Arc::new(GitHub { left: HashMap::from([("me/app", 10)]), ..GitHub::default() });
        let owners = HashMap::from([("me/app".to_string(), "a1".to_string()), ("work/app".to_string(), "a2".to_string())]);
        let runs = (1..=100).map(|id| Run { repo: if id % 2 == 0 { "me/app" } else { "work/app" }.into(), ..run(id, Success, 5) }).collect();
        let (read, _) = read_jobs(&github, runs, &owners).await;
        assert_eq!(read.iter().filter(|((id, _), _)| id % 2 == 1).count(), 50);
        assert!(read.len() < 100);
    }

    #[tokio::test]
    async fn no_price_gives_minutes_only() {
        let mut w = World::new(GitHub { billing: Mutex::new(Some(ApiError::Forbidden)), ..GitHub::default() });
        let costs = w.gather(&[run(1, Success, 5)]).await;
        assert_eq!(costs.rows[0].cents, None);
        assert_eq!(costs.unpriced.as_deref(), Some("Billing needs the token permission \"Plan: Read-only\"."));
        // Billed to somebody else, although one of the user's own has the same name.
        let mut w = World::new(GitHub::default());
        let costs = w.gather_of("work/app", &[run(1, Success, 5)]).await;
        assert_eq!((costs.rows[0].cents, costs.unpriced), (None, None));
    }

    #[tokio::test]
    async fn a_kept_price_needs_no_reason() {
        let mut w = World::new(GitHub::default());
        w.gather(&[run(1, Success, 5)]).await;
        *w.github.billing.lock().unwrap() = Some(ApiError::Offline);
        let costs = w.gather(&[run(1, Success, 5)]).await;
        assert_eq!((costs.rows[0].cents, costs.unpriced), (Some(2), None));
    }

    #[tokio::test]
    async fn a_history_cut_off_within_the_month_says_so() {
        let mut w = World::new(GitHub::default());
        let sources = Sources { jobs: w.github.clone(), usage: w.github.clone(), store: w.store.clone() };
        let capped = |mins_ago| vec![("me/app".to_string(), History { runs: vec![run(1, Success, mins_ago)], capped: true })];
        for (mins_ago, parts) in [(60, 1), (60 * 24 * 25, 0)] {
            let histories = Histories { found: capped(mins_ago), old: vec![], failed: vec![], offline: false };
            assert_eq!(gather(&sources, histories, (&[], &HashMap::new()), now(), &mut w.known).await.partial.len(), parts);
        }
    }

    #[tokio::test]
    async fn a_repository_that_does_not_answer_loses_nothing() {
        let mut w = World::new(GitHub::default());
        w.gather(&[run(1, Success, 5)]).await;
        let sources = Sources { jobs: w.github.clone(), usage: w.github.clone(), store: w.store.clone() };
        let failed = vec![RepoFailure { repo: "me/app".into(), reason: "No connection to GitHub.".into() }];
        let histories = Histories { found: vec![], old: vec![], failed, offline: true };
        let costs = gather(&sources, histories, (&[], &HashMap::new()), now() + Duration::minutes(1), &mut w.known).await;
        assert_eq!((costs.failed.len(), costs.offline, w.store.load().len()), (1, true, 1));
    }
}
