//! What a month of Actions is heading for.
use crate::domain::usage::{is_run_time, UsageItem};
use chrono::{Datelike, Days, Months, NaiveDate};

/// Before this day of the month there is too little to go by.
const FROM_DAY: u32 = 5;
/// Complete days the pace is taken from.
const PACE_DAYS: u32 = 7;

/// Cents by the end of the month: what is spent, and the pace of the last days for the days left,
/// today included. None early in the month, without an allowance and once it is spent.
pub fn forecast(items: &[UsageItem], today: NaiveDate, included: u32) -> Option<u64> {
    let first = today.with_day(1)?;
    let days_left = (first.checked_add_months(Months::new(1))? - today).num_days();
    let complete = today.day() - 1;
    let pace_days = complete.min(PACE_DAYS);
    let pace_from = today.checked_sub_days(Days::new(pace_days.into()))?;

    let (mut spent, mut before_today, mut in_pace) = (0.0, 0.0, 0.0);
    for item in items.iter().filter(|i| is_run_time(i)) {
        let day = item.day?;
        if day < first {
            continue;
        }
        spent += item.gross_amount;
        if day < today {
            before_today += item.gross_amount;
            if day >= pace_from {
                in_pace += item.gross_amount;
            }
        }
    }
    let cents = |dollars: f64| (dollars * 100.0).round() as u64;
    if today.day() < FROM_DAY || cents(spent) >= u64::from(included) * 100 {
        return None;
    }
    let heading = before_today + in_pace / f64::from(pace_days) * days_left as f64;
    Some(cents(heading.max(spent)))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn day(month: u32, day: u32) -> NaiveDate {
        NaiveDate::from_ymd_opt(2026, month, day).unwrap()
    }
    fn spent(on: NaiveDate, dollars: f64) -> UsageItem {
        UsageItem {
            product: "actions".into(), sku: "Actions Linux".into(), unit: "Minutes".into(), day: Some(on),
            quantity: 1.0, gross_amount: dollars, net_amount: 0.0, repo: None,
        }
    }
    /// The same amount on each of these days of November, which has 30.
    fn daily(days: std::ops::RangeInclusive<u32>, dollars: f64) -> Vec<UsageItem> {
        days.map(|d| spent(day(11, d), dollars)).collect()
    }

    #[test]
    fn adds_the_pace_of_the_last_week() {
        assert_eq!(forecast(&daily(1..=10, 1.0), day(11, 11), 40), Some(3000));
    }

    #[test]
    fn a_quiet_start_does_not_hide_a_busy_week() {
        // $7 in the last 7 of 20 days: 10 more days at $1.
        assert_eq!(forecast(&daily(14..=20, 1.0), day(11, 21), 40), Some(1700));
    }

    #[test]
    fn today_is_not_in_the_pace() {
        let mut items = daily(1..=10, 0.1);
        items.push(spent(day(11, 11), 0.5));
        assert_eq!(forecast(&items, day(11, 11), 40), Some(300));
    }

    #[test]
    fn never_less_than_spent() {
        assert_eq!(forecast(&[spent(day(11, 30), 5.0)], day(11, 30), 12), Some(500));
    }

    #[test]
    fn none_before_the_fifth_day() {
        assert_eq!(forecast(&daily(1..=3, 1.0), day(11, 4), 40), None);
        assert!(forecast(&daily(1..=4, 1.0), day(11, 5), 40).is_some());
    }

    #[test]
    fn none_once_it_is_spent_or_without_an_allowance() {
        assert_eq!(forecast(&daily(1..=12, 1.0), day(11, 13), 12), None);
        assert_eq!(forecast(&daily(1..=12, 1.0), day(11, 13), 0), None);
    }

    #[test]
    fn days_of_another_month_and_other_products_do_not_count() {
        let mut items = daily(1..=4, 0.25);
        items.push(spent(day(10, 31), 9.0));
        items.push(UsageItem { unit: "GigabyteHours".into(), ..spent(day(11, 4), 9.0) });
        assert_eq!(forecast(&items, day(11, 5), 12), Some(750));
    }

    #[test]
    fn a_line_without_a_day_gives_none() {
        let mut items = daily(1..=10, 0.1);
        items.push(UsageItem { day: None, ..spent(day(11, 1), 1.0) });
        assert_eq!(forecast(&items, day(11, 11), 12), None);
    }

    #[test]
    fn the_real_november_was_seen_coming() {
        let items: Vec<UsageItem> = (1..).zip([0.37, 0.64, 0.28, 1.06]).map(|(d, dollars)| spent(day(11, d), dollars)).collect();
        let cents = forecast(&items, day(11, 5), 12).unwrap();
        assert!((1758..=1768).contains(&cents), "{cents}");
    }
}
