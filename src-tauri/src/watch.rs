//! The slower checks behind Insights: runners that went away and minutes running out.
use crate::domain::accounts::Account;
use crate::domain::link::Link;
use crate::domain::quiet::silence;
use crate::domain::resting::Resting;
use crate::domain::settings::{Settings, Warned};
use crate::domain::usage::{due_warning, summarize};
use crate::ports::{ApiError, Clock, Notice, Notifier, RunnerSource, SettingsStore, UsageSource};
use chrono::Datelike;
use std::sync::Arc;
use std::time::Duration;

/// How long the next allowance check waits after one that got no answer, and after one that did.
const SOON: Duration = Duration::from_secs(5 * 60);
const LATER: Duration = Duration::from_secs(60 * 60);

pub struct Watch {
    usage: Arc<dyn UsageSource>,
    runners: Arc<dyn RunnerSource>,
    clock: Arc<dyn Clock>,
    notifier: Arc<dyn Notifier>,
    settings: Arc<dyn SettingsStore>,
}

impl Watch {
    pub fn new(
        usage: Arc<dyn UsageSource>,
        runners: Arc<dyn RunnerSource>,
        clock: Arc<dyn Clock>,
        notifier: Arc<dyn Notifier>,
        settings: Arc<dyn SettingsStore>,
    ) -> Self {
        Self { usage, runners, clock, notifier, settings }
    }

    fn silent(&self, settings: &Settings) -> bool {
        silence(settings.quiet.as_ref(), settings.paused_until, self.clock.now(), self.clock.local_time()).is_some()
    }

    fn tell(&self, title: String, body: String) {
        self.notifier.notify(Notice { title, body, open: Link::Insights, rerun: None });
    }

    pub async fn check_runners(&self) {
        let settings = self.settings.load();
        let silent = self.silent(&settings);
        let mut memory = settings.runners_online.clone();
        memory.keep_only(&settings.watched);
        let mut resting = Resting::new(&settings.owners);
        for repo in &settings.watched {
            if resting.why(repo).is_some() {
                continue;
            }
            // A request that failed says nothing about the runners.
            let Ok(runners) = self.runners.runners(repo).await.inspect_err(|error| resting.note(repo, error)) else {
                continue;
            };
            for runner in memory.newly_offline(repo, &runners, silent) {
                self.tell(format!("{} is offline", runner.name), format!("Self-hosted runner of {repo}."));
            }
        }
        if memory != settings.runners_online {
            // If this cannot be saved, the worst case is one repeated notice after a restart.
            let _ = self.settings.update(&mut |s| s.runners_online = memory.clone());
        }
    }

    /// Warns when an allowance runs low. Returns how long to wait before the next check: a
    /// short while, unless GitHub answered for every account.
    pub async fn check_minutes(&self) -> Duration {
        let settings = self.settings.load();
        let now = self.clock.now();
        if self.silent(&settings) {
            return SOON;
        }
        let known = |a: &&Account| !a.login.is_empty();
        let mut next = if !settings.accounts().is_empty() && settings.accounts().iter().all(|a| known(&a)) { LATER } else { SOON };
        let month = format!("{}-{:02}", now.year(), now.month());
        let included = settings.included_dollars();
        let mut limited = None;
        for account in settings.accounts().iter().filter(known) {
            let items = match self.usage.usage(account, now.year(), now.month()).await {
                Ok(items) => items,
                // Only the user can put a refusal right, so asking sooner would not help.
                Err(ApiError::Forbidden | ApiError::NotFound | ApiError::Unauthorized) => continue,
                Err(ApiError::RateLimited { reset }) => {
                    // This PC's clock may be wrong, and GitHub's limits last an hour at most.
                    limited = limited.max(Some((reset - now).to_std().unwrap_or_default().clamp(SOON, LATER)));
                    continue;
                }
                Err(_) => {
                    next = SOON;
                    continue;
                }
            };
            let used = summarize(&items).used_cents;
            let warned = settings
                .usage_warned
                .get(&account.id)
                .filter(|w| w.month == month && w.included == included)
                .map_or(0, |w| w.level);
            let Some(level) = due_warning(used, included, warned) else { continue };
            self.tell(
                format!("{level}% of your Actions allowance used"),
                format!("{}: ${}.{:02} of ${included} this month.", account.login, used / 100, used % 100),
            );
            let given = Warned { month: month.clone(), level, included };
            // If this cannot be saved, the worst case is one repeated warning.
            let _ = self.settings.update(&mut |s| {
                s.usage_warned.insert(account.id.clone(), given.clone());
            });
        }
        limited.unwrap_or(next)
    }
}
