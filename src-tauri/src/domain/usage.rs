//! This month's Actions minutes and what they cost, added up from GitHub's billing lines.
use crate::domain::accounts::{display_names, Account, Source};
use crate::domain::forecast::forecast;
use crate::domain::last::Last;
use crate::engine::explain;
use crate::ports::{ApiError, UsageSource};
use chrono::{DateTime, Datelike, NaiveDate, Utc};
use serde::Serialize;
use std::collections::HashMap;

#[derive(Debug, Clone, PartialEq)]
pub struct UsageItem {
    pub product: String,
    pub sku: String,
    /// In UTC, as GitHub bills.
    pub day: Option<NaiveDate>,
    pub unit: String,
    pub quantity: f64,
    /// Dollars before the allowance is taken off.
    pub gross_amount: f64,
    pub net_amount: f64,
    pub repo: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct Share {
    pub name: String,
    pub minutes: u64,
}

#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Minutes {
    pub total: u64,
    /// What the allowance is spent on: GitHub includes an amount of money, not of minutes.
    pub used_cents: u64,
    /// Dollars charged beyond what the plan includes.
    pub billed: f64,
    pub by_runner: Vec<Share>,
    pub by_repo: Vec<Share>,
}

fn shares(sums: HashMap<&str, f64>) -> Vec<Share> {
    let mut all: Vec<Share> = sums.into_iter().map(|(name, sum)| Share { name: name.into(), minutes: sum.round() as u64 }).collect();
    all.sort_by(|a, b| b.minutes.cmp(&a.minutes).then_with(|| a.name.cmp(&b.name)));
    all
}

/// Storage and other products are no minutes.
pub fn is_run_time(item: &UsageItem) -> bool {
    item.product.eq_ignore_ascii_case("actions") && item.unit.eq_ignore_ascii_case("minutes")
}

pub fn summarize(items: &[UsageItem]) -> Minutes {
    let (mut total, mut used, mut billed) = (0.0, 0.0, 0.0);
    let (mut runners, mut repos) = (HashMap::new(), HashMap::new());
    for item in items.iter().filter(|i| is_run_time(i)) {
        total += item.quantity;
        used += item.gross_amount;
        billed += item.net_amount;
        *runners.entry(item.sku.strip_prefix("Actions ").unwrap_or(&item.sku)).or_insert(0.0) += item.quantity;
        if let Some(repo) = &item.repo {
            *repos.entry(repo.as_str()).or_insert(0.0) += item.quantity;
        }
    }
    Minutes { total: total.round() as u64, used_cents: (used * 100.0).round() as u64, billed, by_runner: shares(runners), by_repo: shares(repos) }
}

/// The level (80 or 100) newly reached; None when `included`, in dollars, is 0 or `warned` covers it.
pub fn due_warning(used_cents: u64, included: u32, warned: u8) -> Option<u8> {
    if included == 0 {
        return None;
    }
    // Cents over dollars is already a percentage.
    let percent = used_cents / u64::from(included);
    let level = [100u8, 80].into_iter().find(|level| percent >= u64::from(*level))?;
    (level > warned).then_some(level)
}

pub fn permission_hint(source: &Source) -> String {
    match source {
        // `gh` adds a permission to its active account only, so it is made active first.
        Source::Gh { user } => format!("Billing needs one more permission. Run: gh auth switch --user {user}, then: gh auth refresh -h github.com -s user"),
        Source::Token => "Billing needs the token permission \"Plan: Read-only\".".into(),
    }
}

/// Why an account's billing could not be read.
pub fn unread(error: ApiError, account: &Account) -> String {
    match error {
        // GitHub answers 404 as well as 403 to a token without the right.
        ApiError::Forbidden | ApiError::NotFound => permission_hint(&account.source),
        other => explain(other),
    }
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct AccountMinutes {
    pub name: String,
    pub minutes: Option<Minutes>,
    /// When the minutes were read, if they are not from now.
    pub from: Option<DateTime<Utc>>,
    /// What the month is heading for. Not given for old figures.
    pub forecast_cents: Option<u64>,
    pub problem: Option<String>,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct MinutesReport {
    pub accounts: Vec<AccountMinutes>,
    /// Dollars a month.
    pub included: u32,
    pub read_at: DateTime<Utc>,
    /// Some could not be asked because there was no connection.
    pub offline: bool,
}

/// Each account's month so far, and whether there was no connection for some. One that cannot be
/// read does not hide the others.
pub async fn gather(source: &dyn UsageSource, accounts: &[Account], now: DateTime<Utc>, included: u32, last: &mut Last<Minutes>) -> (Vec<AccountMinutes>, bool) {
    let names = display_names(accounts);
    let month = |at: DateTime<Utc>| (at.year(), at.month());
    last.retain(|id, at| month(at) == month(now) && accounts.iter().any(|a| a.id == id));
    let mut all = Vec::new();
    let mut offline = false;
    for account in accounts {
        let name = names[&account.id].clone();
        if account.login.is_empty() {
            let problem = Some("GitHub has not said which user this is yet.".to_string());
            all.push(AccountMinutes { name, minutes: None, from: None, forecast_cents: None, problem });
            continue;
        }
        let items = source.usage(account, now.year(), now.month()).await;
        let forecast_cents = items.as_ref().ok().and_then(|items| forecast(items, now.date_naive(), included));
        let read = items.map(|items| summarize(&items));
        let answer = last.answer(&account.id, read, now);
        offline |= answer.error == Some(ApiError::Offline);
        let problem = answer.error.map(|error| unread(error, account));
        all.push(AccountMinutes { name, minutes: answer.data, from: answer.from, forecast_cents, problem });
    }
    (all, offline)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn item(product: &str, sku: &str, unit: &str, quantity: f64, repo: &str) -> UsageItem {
        UsageItem { product: product.into(), sku: sku.into(), day: chrono::NaiveDate::from_ymd_opt(2026, 12, 20), unit: unit.into(), quantity, gross_amount: quantity * 0.006, net_amount: 0.0, repo: Some(repo.into()) }
    }
    fn share(name: &str, minutes: u64) -> Share {
        Share { name: name.into(), minutes }
    }

    #[test]
    fn storage_and_other_products_are_not_minutes() {
        let got = summarize(&[
            item("actions", "Actions Linux", "Minutes", 1203.0, "my-app"),
            item("Actions", "Actions storage", "GigabyteHours", 0.3, "my-app"),
            item("copilot", "Copilot", "Minutes", 9.0, "my-app"),
        ]);
        assert_eq!((got.total, got.used_cents), (1203, 722));
        assert_eq!(got.by_runner, [share("Linux", 1203)]);
    }

    #[test]
    fn shares_are_summed_and_largest_first() {
        let paid = UsageItem { net_amount: 1.5, ..item("actions", "Actions Windows", "Minutes", 30.0, "b") };
        let got = summarize(&[
            item("actions", "Actions Linux", "Minutes", 4.0, "a"),
            item("actions", "Actions Linux", "Minutes", 6.0, "a"),
            paid,
        ]);
        assert_eq!(got.by_repo, [share("b", 30), share("a", 10)]);
        assert_eq!(got.by_runner, [share("Windows", 30), share("Linux", 10)]);
        assert_eq!(got.billed, 1.5);
    }

    #[test]
    fn the_cost_of_many_lines_does_not_lose_a_cent() {
        let day = item("actions", "Actions Linux", "Minutes", 1.0, "a");
        assert_eq!(summarize(&vec![day; 2000]).used_cents, 1200);
    }

    #[test]
    fn warns_once_at_each_level() {
        assert_eq!(due_warning(959, 12, 0), None);
        assert_eq!(due_warning(960, 12, 0), Some(80));
        assert_eq!(due_warning(1100, 12, 80), None);
        assert_eq!(due_warning(1200, 12, 80), Some(100));
        assert_eq!(due_warning(1500, 12, 100), None);
        assert_eq!(due_warning(5, 0, 0), None);
    }

    #[test]
    fn the_hint_fits_the_sign_in() {
        assert!(permission_hint(&Source::Gh { user: "me".into() }).contains("gh auth switch --user me"));
        assert!(permission_hint(&Source::Gh { user: "me".into() }).contains("gh auth refresh -h github.com -s user"));
        assert!(permission_hint(&Source::Token).contains("Plan: Read-only"));
    }

    #[derive(Default)]
    struct Fake {
        offline: bool,
    }
    #[async_trait::async_trait]
    impl UsageSource for Fake {
        async fn usage(&self, account: &Account, year: i32, month: u32) -> Result<Vec<UsageItem>, ApiError> {
            assert!([(2026, 12), (2027, 1)].contains(&(year, month)));
            if self.offline {
                return Err(ApiError::Offline);
            }
            match account.login.as_str() {
                "me" => Ok(vec![item("actions", "Actions Linux", "Minutes", 5.0, "a")]),
                _ => Err(ApiError::NotFound),
            }
        }
    }

    fn account(id: &str, login: &str) -> Account {
        Account { id: id.into(), login: login.into(), source: Source::Gh { user: login.into() } }
    }

    #[tokio::test]
    async fn an_account_that_cannot_be_read_says_why() {
        let now = "2026-12-23T10:00:00Z".parse().unwrap();
        let (got, no_connection) = gather(&Fake::default(), &[account("a1", "me"), account("a2", "work"), account("a3", "")], now, 12, &mut Last::default()).await;
        assert!(!no_connection);
        assert_eq!(got[0].minutes.as_ref().unwrap().total, 5);
        // 3 cents in the last 7 days, and 9 days left.
        assert_eq!((got[0].forecast_cents, got[1].forecast_cents), (Some(7), None));
        assert!(got[1].problem.as_ref().unwrap().contains("gh auth refresh"));
        assert_eq!(got[2].problem.as_deref(), Some("GitHub has not said which user this is yet."));
    }

    #[tokio::test]
    async fn usage_stays_without_a_connection_until_the_month_ends() {
        let day = |text: &str| -> DateTime<Utc> { text.parse().unwrap() };
        let (mut last, me) = (Last::default(), [account("a1", "me")]);
        gather(&Fake::default(), &me, day("2026-12-31T23:00:00Z"), 12, &mut last).await;
        let offline = Fake { offline: true };
        let (later, no_connection) = gather(&offline, &me, day("2026-12-31T23:30:00Z"), 12, &mut last).await;
        assert_eq!(later[0].minutes.as_ref().unwrap().total, 5);
        assert!(no_connection && later[0].forecast_cents.is_none());
        assert_eq!(later[0].from, Some(day("2026-12-31T23:00:00Z")));
        assert_eq!(later[0].problem.as_deref(), Some("No connection to GitHub."));
        // Another month: December is not shown as January.
        let (january, _) = gather(&offline, &me, day("2027-01-01T00:30:00Z"), 12, &mut last).await;
        assert!(january[0].minutes.is_none() && january[0].from.is_none());
    }
}
