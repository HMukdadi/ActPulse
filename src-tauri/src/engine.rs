//! One check of GitHub: fetch, decide what needs attention, alert, and say when to check again.
use crate::domain::accounts::{display_names, Account};
use crate::domain::alerts::plan_alerts;
use crate::domain::bells::Bells;
use crate::domain::attention::{carried, failing_streak, needs_you, Streak};
use crate::domain::link::Link;
use crate::domain::model::{Run, RunKey, RunStatus};
use crate::domain::quiet::silence;
use crate::github::router::NO_ACCOUNT;
use crate::notices::{self, notice};
use crate::domain::schedule::next_delay;
use crate::domain::settings::Settings;
use crate::domain::slow::{prune, slow_runs, untold};
use crate::ports::{ApiError, Clock, Notice, Notifier, RunControl, RunSource, SettingsStore};
use chrono::{DateTime, Utc};
use serde::Serialize;
use std::cmp::Reverse;
use std::collections::{HashMap, HashSet};
use std::sync::Arc;
use std::time::Duration;
use tokio::sync::Mutex;

#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(tag = "kind", rename_all = "camelCase")]
pub enum Connection {
    Ok,
    SignedOut,
    NoRepos,
    Offline,
}

/// Why one account's repositories are not being checked.
#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(tag = "kind", rename_all = "camelCase")]
pub enum Problem {
    SignIn,
    RateLimited { until: DateTime<Utc> },
}

#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct SnapshotAccount {
    pub id: String,
    pub name: String,
    pub problem: Option<Problem>,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct RunView {
    pub run: Run,
    pub needs_you: bool,
    pub streak: Streak,
    pub failed_step: Option<String>,
    /// The user asked to be told when it ends.
    pub belled: bool,
    /// It takes much longer than usual.
    pub slow: bool,
}

#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct RepoError {
    pub repo: String,
    pub message: String,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Snapshot {
    pub runs: Vec<RunView>,
    pub connection: Connection,
    pub repo_errors: Vec<RepoError>,
    pub accounts: Vec<SnapshotAccount>,
    /// Which account reads each repository.
    pub owners: HashMap<String, String>,
    pub updated_at: DateTime<Utc>,
    /// Set while the user has paused notifications.
    pub paused_until: Option<DateTime<Utc>>,
}

/// What the last successful checks returned, kept for offline and failed repos.
#[derive(Default)]
struct Cache {
    runs: HashMap<String, Vec<Run>>,
    /// Failing step of each run that needs you, so it is asked for only once.
    steps: HashMap<RunKey, Option<String>>,
    health: HashMap<String, Health>,
    /// Why a repository did not answer, kept while its account is resting.
    errors: HashMap<String, String>,
    /// Runs that took too long when their repository last answered.
    slow: HashMap<String, HashSet<RunKey>>,
    /// When each run was last seen waiting for approval.
    waited: HashMap<RunKey, DateTime<Utc>>,
}

/// How checking one account is going.
#[derive(Default)]
struct Health {
    problem: Option<Problem>,
    /// GitHub refused the token, which only a new sign-in can change.
    refused: bool,
    /// Its request quota is spent or nearly so.
    not_before: Option<DateTime<Utc>>,
    /// Its next turn at its own pace; a check someone asked for does not wait for it.
    next_due: Option<DateTime<Utc>>,
    told_signed_out: bool,
}

/// What one account answered during a check.
#[derive(Default)]
struct Answered {
    /// Fewest requests left, with the reset time that goes with it.
    quota: Option<(u32, DateTime<Utc>)>,
    failed: bool,
    asked: bool,
}

impl Snapshot {
    /// Shows which unfinished runs have a bell.
    pub fn mark_bells(&mut self, bells: &Bells) {
        for view in &mut self.runs {
            view.belled = view.run.status != RunStatus::Completed && bells.has(view.run.id);
        }
    }

    /// Accounts that read a watched repository and are being checked.
    pub fn healthy(&self) -> Vec<String> {
        self.accounts
            .iter()
            .filter(|a| a.problem.is_none() && self.owners.values().any(|owner| owner == &a.id))
            .map(|a| a.id.clone())
            .collect()
    }

    /// False when nothing is being watched although something should be.
    pub fn watching(&self) -> bool {
        // Errors and not one run to show: nothing was actually looked at.
        let blind = self.runs.is_empty() && !self.repo_errors.is_empty();
        !blind && self.connection != Connection::SignedOut && (self.owners.is_empty() || !self.healthy().is_empty())
    }
}

pub struct Engine {
    source: Arc<dyn RunSource>,
    control: Arc<dyn RunControl>,
    clock: Arc<dyn Clock>,
    notifier: Arc<dyn Notifier>,
    settings: Arc<dyn SettingsStore>,
    /// Also keeps two checks from running at once and alerting twice.
    cache: Mutex<Cache>,
}

struct Fetch {
    connection: Connection,
    fresh: Vec<Run>,
    /// Repos that answered, including ones with no runs yet.
    answered: Vec<String>,
    accounts: HashMap<String, Answered>,
}

impl Engine {
    pub fn new(
        source: Arc<dyn RunSource>,
        control: Arc<dyn RunControl>,
        clock: Arc<dyn Clock>,
        notifier: Arc<dyn Notifier>,
        settings: Arc<dyn SettingsStore>,
    ) -> Self {
        Self { source, control, clock, notifier, settings, cache: Mutex::default() }
    }

    /// Re-running and cancelling, for the commands.
    pub fn control(&self) -> &dyn RunControl {
        self.control.as_ref()
    }

    /// Forgets what went wrong with an account, after its sign-in changed.
    pub async fn retry(&self, account_id: &str) {
        self.cache.lock().await.health.remove(account_id);
    }

    /// A check someone asked for: every account that is not waiting out a limit is asked.
    pub async fn sync(&self) -> (Snapshot, Duration) {
        self.complete(true).await
    }

    /// A check the clock asked for: only the accounts whose turn it is.
    pub async fn tick(&self) -> (Snapshot, Duration) {
        self.complete(false).await
    }

    async fn complete(&self, forced: bool) -> (Snapshot, Duration) {
        let (mut snapshot, delay) = self.check(forced).await;
        self.add_failed_steps(&mut snapshot).await;
        (snapshot, delay)
    }

    /// One check, with the failing steps already known; `add_failed_steps` looks up the rest.
    pub async fn check(&self, forced: bool) -> (Snapshot, Duration) {
        let mut cache = self.cache.lock().await;
        let settings = self.settings.load();
        let watched = &settings.watched;
        let accounts = settings.accounts();
        cache.runs.retain(|repo, _| watched.contains(repo));
        cache.errors.retain(|repo, _| watched.contains(repo));
        cache.slow.retain(|repo, _| watched.contains(repo));
        cache.health.retain(|id, _| accounts.iter().any(|a| &a.id == id));

        if accounts.is_empty() {
            *cache = Cache::default();
            // Not carried over from 0.2.0 yet, which can succeed on a later try.
            let delay = if settings.accounts.is_none() { next_delay(false, u32::MAX, Duration::ZERO) } else { Duration::MAX };
            return (self.snapshot(Connection::SignedOut, &cache), delay);
        }

        let fetch = self.fetch(forced, watched, &settings.owners, accounts, &mut cache).await;
        self.tell_signed_out(accounts, &mut cache);
        let told = self.ring(watched, &fetch).await;
        self.alert(watched, &fetch, &told);
        self.tell_slow(watched, &fetch, &mut cache);
        let delay = self.delay(watched, &settings.owners, &fetch, &mut cache);
        (self.snapshot(fetch.connection, &cache), delay)
    }

    async fn fetch(&self, forced: bool, watched: &[String], owners: &HashMap<String, String>, accounts: &[Account], cache: &mut Cache) -> Fetch {
        let now = self.clock.now();
        let mut fetch = Fetch {
            connection: if watched.is_empty() { Connection::NoRepos } else { Connection::Ok },
            fresh: Vec::new(),
            answered: Vec::new(),
            accounts: HashMap::new(),
        };
        for repo in watched {
            let Some(owner) = owners.get(repo).filter(|id| accounts.iter().any(|a| &&a.id == id)) else {
                continue;
            };
            let health = cache.health.entry(owner.clone()).or_default();
            let waiting = health.refused || health.not_before.is_some_and(|at| at > now);
            // A limit that has passed is no longer worth telling.
            if !waiting && matches!(health.problem, Some(Problem::RateLimited { .. })) {
                health.problem = None;
            }
            let answered = fetch.accounts.entry(owner.clone()).or_default();
            let resting = !forced && health.next_due.is_some_and(|at| at > now);
            if waiting || resting || answered.failed {
                continue;
            }
            answered.asked = true;
            match self.source.runs(repo).await {
                Ok(answer) => {
                    health.problem = None;
                    health.told_signed_out = false;
                    health.not_before = None;
                    if answered.quota.is_none_or(|(remaining, _)| answer.remaining < remaining) {
                        answered.quota = Some((answer.remaining, answer.reset));
                    }
                    cache.errors.remove(repo);
                    fetch.fresh.extend(answer.data.iter().cloned());
                    fetch.answered.push(repo.clone());
                    let mut runs = answer.data;
                    if let Some(previous) = cache.runs.get(repo) {
                        runs.extend(carried(previous, &runs, now));
                    }
                    cache.runs.insert(repo.clone(), runs);
                }
                // These affect every repo of the account, so asking about the rest is pointless.
                Err(error @ (ApiError::Unauthorized | ApiError::NoToken)) => {
                    answered.failed = true;
                    health.refused = error == ApiError::Unauthorized;
                    health.problem = Some(Problem::SignIn);
                }
                Err(ApiError::RateLimited { reset }) => {
                    answered.failed = true;
                    health.not_before = Some(reset);
                    health.problem = Some(Problem::RateLimited { until: reset });
                }
                Err(ApiError::Offline) => {
                    fetch.connection = Connection::Offline;
                    break;
                }
                Err(error) => {
                    cache.errors.insert(repo.clone(), explain(error));
                }
            }
        }
        fetch
    }

    /// Looks up the failing step of runs that need you. True when any name was added.
    pub async fn add_failed_steps(&self, snapshot: &mut Snapshot) -> bool {
        let mut cache = self.cache.lock().await;
        let mut added = false;
        for view in snapshot.runs.iter_mut().filter(|v| v.needs_you) {
            let key = view.run.key();
            let troubled = snapshot
                .owners
                .get(&view.run.repo)
                .and_then(|id| cache.health.get(id))
                .is_some_and(|health| health.problem.is_some());
            if cache.steps.contains_key(&key) || troubled || snapshot.connection != Connection::Ok {
                continue;
            }
            if let Ok(jobs) = self.source.jobs(&view.run.repo, view.run.id).await {
                view.failed_step = jobs.into_iter().find_map(|j| j.failed_step);
                added |= view.failed_step.is_some();
                cache.steps.insert(key, view.failed_step.clone());
            }
        }
        added
    }

    /// Watching stopped without the user asking, which they would otherwise not notice.
    fn tell_signed_out(&self, accounts: &[Account], cache: &mut Cache) {
        let quiet = self.silence(&self.settings.load()).is_some();
        let names = display_names(accounts);
        for account in accounts {
            let Some(health) = cache.health.get_mut(&account.id) else { continue };
            if quiet || health.told_signed_out || health.problem != Some(Problem::SignIn) {
                continue;
            }
            health.told_signed_out = true;
            self.notifier.notify(Notice {
                title: format!("{}: signed out of GitHub", names[&account.id]),
                body: "Its repositories are not being watched. Open ActPulse to sign in again.".into(),
                open: Link::Open,
                rerun: None,
            });
        }
    }

    /// Tells of the belled runs that ended, and returns them so that they are not told of twice.
    async fn ring(&self, watched: &[String], fetch: &Fetch) -> HashSet<RunKey> {
        let settings = self.settings.load();
        if self.silence(&settings).is_some() {
            return HashSet::new();
        }
        let mut bells = settings.bells.clone();
        bells.keep_only(watched);
        let mut done: Vec<Run> = bells.ended(&fetch.fresh).into_iter().cloned().collect();
        let mut gone = Vec::new();
        // GitHub lists only the newest runs, and this one may have ended while the PC was off.
        for (id, repo) in bells.unlisted(&fetch.answered, &fetch.fresh) {
            match self.source.run(&repo, id).await {
                Ok(run) if run.status == RunStatus::Completed => done.push(run),
                Err(ApiError::NotFound | ApiError::Gone) => gone.push(id),
                Ok(_) | Err(_) => {}
            }
        }
        if !done.is_empty() || !gone.is_empty() || bells != settings.bells {
            let dealt_with: Vec<u64> = done.iter().map(|r| r.id).chain(gone).collect();
            // Only these: another bell may have been pressed meanwhile. If this cannot be saved,
            // the worst case is a repeated notification.
            let _ = self.settings.update(&mut |s| {
                s.bells.keep_only(&s.watched);
                dealt_with.iter().for_each(|id| s.bells.set(*id, "", false));
            });
        }
        done.iter().for_each(|run| self.notifier.notify(notices::ended(run)));
        done.iter().map(Run::key).collect()
    }

    /// Notes which runs take too long, and tells of each once.
    fn tell_slow(&self, watched: &[String], fetch: &Fetch, cache: &mut Cache) {
        let now = self.clock.now();
        // After a day the wait makes no difference: the run is slow either way.
        cache.waited.retain(|_, at| now - *at < chrono::Duration::days(1));
        cache.waited.extend(fetch.fresh.iter().filter(|r| r.status == RunStatus::Waiting).map(|r| (r.key(), now)));

        let slow = slow_runs(&fetch.fresh, &cache.waited, now);
        for repo in &fetch.answered {
            let theirs = slow.iter().filter(|s| &s.run.repo == repo).map(|s| s.run.key()).collect();
            cache.slow.insert(repo.clone(), theirs);
        }
        let settings = self.settings.load();
        let mut told = settings.ledger.told_slow.clone();
        prune(&mut told, watched, &fetch.answered, &fetch.fresh);
        let new = untold(slow, &mut told, &settings.mutes, self.silence(&settings).is_some());
        if told != settings.ledger.told_slow {
            // If this cannot be saved, the worst case is one repeated notification after a restart.
            let _ = self.settings.update(&mut |s| s.ledger.told_slow = told.clone());
        }
        if let Some(notice) = notices::slow(&new) {
            self.notifier.notify(notice);
        }
    }

    /// `told`: runs already announced by their bell.
    fn alert(&self, watched: &[String], fetch: &Fetch, told: &HashSet<RunKey>) {
        let fresh = &fetch.fresh;
        let settings = self.settings.load();
        let mut ledger = settings.ledger.clone();
        ledger.synced.retain(|repo| watched.contains(repo));
        let quiet = self.silence(&settings).is_some();

        let (known, new): (Vec<Run>, Vec<Run>) =
            fresh.iter().cloned().partition(|r| ledger.synced.contains(&r.repo));
        let (_, ledger_after_new) = plan_alerts(&ledger, &new, &settings.mutes, quiet, true, told);
        let (alerts, mut next) = plan_alerts(&ledger_after_new, &known, &settings.mutes, quiet, false, told);
        next.synced.extend(fetch.answered.iter().cloned());

        if next != settings.ledger {
            // If this cannot be saved, the worst case is one repeated alert after a restart.
            let _ = self.settings.update(&mut |s| s.ledger = next.clone());
        }
        for alert in alerts {
            if let Some(notice) = notice(alert, fresh) {
                self.notifier.notify(notice);
            }
        }
    }

    /// How much longer notifications are held back, by quiet hours or a pause.
    fn silence(&self, settings: &Settings) -> Option<Duration> {
        silence(settings.quiet.as_ref(), settings.paused_until, self.clock.now(), self.clock.local_time())
    }

    fn pause(&self, settings: &Settings) -> Option<DateTime<Utc>> {
        settings.paused_until.filter(|until| *until > self.clock.now())
    }

    /// The soonest any account is worth asking again.
    fn delay(&self, watched: &[String], owners: &HashMap<String, String>, fetch: &Fetch, cache: &mut Cache) -> Duration {
        let now = self.clock.now();
        let until = |time: DateTime<Utc>| (time - now).to_std().unwrap_or_default();
        let mut shortest = Duration::MAX;
        for (id, health) in cache.health.iter_mut() {
            let asked = fetch.accounts.get(id).is_some_and(|a| a.asked);
            let theirs = watched.iter().filter(|repo| owners.get(*repo) == Some(id));
            if health.refused || theirs.clone().next().is_none() {
                continue;
            }
            let running = theirs.filter_map(|repo| cache.runs.get(repo)).flatten().any(|r| r.status != RunStatus::Completed);
            let wait = match (health.not_before.filter(|at| *at > now), fetch.accounts.get(id).and_then(|a| a.quota)) {
                (Some(at), _) => next_delay(false, 0, until(at)),
                // Not its turn: it keeps the one it already has.
                (None, _) if !asked && health.next_due.is_some_and(|at| at > now) => health.next_due.map(until).unwrap_or_default(),
                (None, Some((remaining, reset))) => {
                    let wait = next_delay(running, remaining, until(reset));
                    // Nearly spent: leave this account alone until then, whatever the others do.
                    if remaining < 100 {
                        let until = chrono::Duration::from_std(wait).ok().map(|w| now + w);
                        health.not_before = until;
                        health.problem = until.map(|until| Problem::RateLimited { until });
                    }
                    wait
                }
                (None, None) => next_delay(running, u32::MAX, Duration::ZERO),
            };
            // With no connection nobody has had their turn.
            if asked && fetch.connection != Connection::Offline {
                health.next_due = chrono::Duration::from_std(wait).ok().map(|w| now + w);
            }
            shortest = shortest.min(wait);
        }
        // A sign-out kept back by quiet hours or a pause is told when they end.
        let untold = cache.health.values().any(|h| h.problem == Some(Problem::SignIn) && !h.told_signed_out);
        if untold && let Some(left) = self.silence(&self.settings.load()) {
            shortest = shortest.min(left);
        }
        shortest
    }

    fn snapshot(&self, connection: Connection, cache: &Cache) -> Snapshot {
        let now = self.clock.now();
        let mut runs: Vec<Run> = cache.runs.values().flatten().cloned().collect();
        runs.sort_by_key(|r| Reverse((r.created_at, r.id)));
        let settings = self.settings.load();
        let attention: HashSet<RunKey> =
            needs_you(&runs, &settings.ledger.notified_failures, &settings.dismissed, now).into_iter().collect();
        let is_slow = |run: &Run| cache.slow.get(&run.repo).is_some_and(|slow| slow.contains(&run.key()));
        let views = runs
            .iter()
            .map(|run| {
                let needs_you = attention.contains(&run.key());
                let streak = if needs_you {
                    failing_streak(&runs, &run.repo, run.workflow_id, &run.branch)
                } else {
                    Streak { count: 0, capped: false }
                };
                let failed_step = cache.steps.get(&run.key()).filter(|_| needs_you).cloned().flatten();
                RunView { run: run.clone(), needs_you, streak, failed_step, belled: false, slow: is_slow(run) }
            })
            .collect();
        let names = display_names(settings.accounts());
        let accounts = settings
            .accounts()
            .iter()
            .map(|account| SnapshotAccount {
                id: account.id.clone(),
                name: names[&account.id].clone(),
                problem: cache.health.get(&account.id).and_then(|health| health.problem.clone()),
            })
            .collect();
        let known = |id: &String| settings.accounts().iter().any(|a| &a.id == id);
        let repo_errors = settings
            .watched
            .iter()
            .filter_map(|repo| {
                let message = match settings.owners.get(repo).filter(|id| known(id)) {
                    Some(_) => cache.errors.get(repo)?.clone(),
                    None if settings.accounts().is_empty() => return None,
                    None => NO_ACCOUNT.into(),
                };
                Some(RepoError { repo: repo.clone(), message })
            })
            .collect();
        let mut snapshot =
            Snapshot { runs: views, connection, repo_errors, accounts, owners: settings.owners.clone(), updated_at: now, paused_until: self.pause(&settings) };
        snapshot.mark_bells(&settings.bells);
        snapshot
    }
}

/// Why GitHub did not do what was asked.
pub fn refused(error: ApiError) -> String {
    match error {
        ApiError::Forbidden => "GitHub refused. The token needs Actions: Read and write for this repository.".into(),
        other => explain(other),
    }
}

/// Why GitHub did not answer a question.
pub fn explain(error: ApiError) -> String {
    match error {
        ApiError::Unauthorized | ApiError::NoToken => "You are signed out. Sign in again.".into(),
        ApiError::RateLimited { .. } => "GitHub's request limit is reached. Try again in a few minutes.".into(),
        ApiError::Forbidden => "Access refused. The token needs permission to read Actions here.".into(),
        ApiError::NotFound => "Not found. Check that the repository exists and your token can see it.".into(),
        ApiError::Gone => "GitHub no longer keeps this.".into(),
        ApiError::Offline => "No connection to GitHub.".into(),
        ApiError::Other(message) => message,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_error_reads_as_a_sentence() {
        let all = [
            ApiError::Unauthorized, ApiError::NoToken, ApiError::RateLimited { reset: DateTime::UNIX_EPOCH },
            ApiError::Forbidden, ApiError::NotFound, ApiError::Gone, ApiError::Offline,
        ];
        for error in all {
            let said = explain(error.clone());
            assert!(said.ends_with('.') && said.contains(' '), "{error:?} reads as {said}");
        }
    }
}
