use chrono::{DateTime, NaiveTime, Utc};
use serde::{Deserialize, Serialize};
use std::time::Duration;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct QuietHours {
    pub start: NaiveTime,
    pub end: NaiveTime,
}

pub fn is_quiet(hours: Option<&QuietHours>, at: NaiveTime) -> bool {
    match hours {
        None => false,
        Some(q) if q.start <= q.end => q.start <= at && at < q.end,
        Some(q) => at >= q.start || at < q.end,
    }
}

/// How long from `at`, inside the quiet hours, until they end.
pub fn until_end(hours: &QuietHours, at: NaiveTime) -> Duration {
    let left = (hours.end - at).num_milliseconds().rem_euclid(24 * 3600 * 1000);
    // Rounded up: waking a moment early would still be quiet, and ask to wait no time at all.
    Duration::from_secs((left as u64).div_ceil(1000))
}

/// How much longer notifications are held back, by quiet hours or a pause.
pub fn silence(quiet: Option<&QuietHours>, paused_until: Option<DateTime<Utc>>, now: DateTime<Utc>, local: NaiveTime) -> Option<Duration> {
    let night = quiet.filter(|hours| is_quiet(Some(hours), local)).map(|hours| until_end(hours, local));
    let pause = paused_until.filter(|until| *until > now).map(|until| (until - now).to_std().unwrap_or_default());
    night.max(pause)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn at(h: u32, m: u32) -> NaiveTime {
        NaiveTime::from_hms_opt(h, m, 0).unwrap()
    }

    #[test]
    fn quiet_across_midnight() {
        let q = QuietHours { start: at(22, 0), end: at(7, 0) };
        assert!(is_quiet(Some(&q), at(23, 30)));
        assert!(is_quiet(Some(&q), at(6, 59)));
        assert!(!is_quiet(Some(&q), at(7, 0)));
        assert!(!is_quiet(Some(&q), at(12, 0)));
    }

    #[test]
    fn quiet_within_a_day_and_when_unset() {
        let q = QuietHours { start: at(12, 0), end: at(13, 0) };
        assert!(is_quiet(Some(&q), at(12, 0)));
        assert!(!is_quiet(Some(&q), at(13, 0)));
        assert!(!is_quiet(None, at(12, 0)));
    }

    #[test]
    fn time_left_in_quiet_hours_reaches_across_midnight() {
        let q = QuietHours { start: at(22, 0), end: at(7, 0) };
        assert_eq!(until_end(&q, at(23, 0)).as_secs(), 8 * 3600);
        assert_eq!(until_end(&q, at(6, 30)).as_secs(), 1800);
    }

    #[test]
    fn waiting_out_quiet_hours_never_ends_early() {
        let q = QuietHours { start: at(22, 0), end: at(7, 0) };
        let just_before = NaiveTime::from_hms_milli_opt(6, 59, 59, 500).unwrap();
        assert_eq!(until_end(&q, just_before).as_secs(), 1);
    }
}
