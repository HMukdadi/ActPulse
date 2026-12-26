//! The last good answers, shown again while GitHub cannot give a new one.
use crate::ports::ApiError;
use chrono::{DateTime, Duration, Utc};
use serde::Serialize;
use std::collections::HashMap;

pub struct Last<T>(HashMap<String, (DateTime<Utc>, T)>);

impl<T> Default for Last<T> {
    fn default() -> Self {
        Self(HashMap::new())
    }
}

#[derive(Debug, PartialEq)]
pub struct Answer<T> {
    pub data: Option<T>,
    /// When the data was read, if it is not from now.
    pub from: Option<DateTime<Utc>>,
    pub error: Option<ApiError>,
}

/// A repository whose figures are not from now.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct Old {
    pub repo: String,
    pub from: DateTime<Utc>,
    pub reason: String,
}

impl<T: Clone> Last<T> {
    /// Keeps a good answer, and gives the last one when GitHub could not be asked. A refusal
    /// forgets it: old figures would hide what the user has to put right.
    pub fn answer(&mut self, key: &str, got: Result<T, ApiError>, now: DateTime<Utc>) -> Answer<T> {
        match got {
            Ok(data) => {
                self.0.insert(key.into(), (now, data.clone()));
                Answer { data: Some(data), from: None, error: None }
            }
            Err(error) => {
                if !matches!(error, ApiError::Offline | ApiError::RateLimited { .. } | ApiError::Other(_)) {
                    self.0.remove(key);
                }
                let (from, data) = self.0.get(key).cloned().unzip();
                Answer { data, from, error: Some(error) }
            }
        }
    }

    /// The answer kept for this key, if it is younger than `age`.
    pub fn fresh(&self, key: &str, now: DateTime<Utc>, age: Duration) -> Option<T> {
        self.0.get(key).filter(|(at, _)| now - *at < age).map(|(_, data)| data.clone())
    }

    /// Forgets every answer that `keep` refuses, by its key and when it was read.
    pub fn retain(&mut self, keep: impl Fn(&str, DateTime<Utc>) -> bool) {
        self.0.retain(|key, (at, _)| keep(key, *at));
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn at(minute: u32) -> DateTime<Utc> {
        format!("2026-12-25T14:{minute:02}:00Z").parse().unwrap()
    }

    #[test]
    fn a_lost_connection_keeps_the_figures_and_their_time() {
        let mut last = Last::default();
        assert_eq!(last.answer("a", Ok(7), at(5)), Answer { data: Some(7), from: None, error: None });
        for error in [ApiError::Offline, ApiError::RateLimited { reset: at(9) }, ApiError::Other("502".into())] {
            let got = last.answer("a", Err(error.clone()), at(6));
            assert_eq!(got, Answer { data: Some(7), from: Some(at(5)), error: Some(error) });
        }
    }

    #[test]
    fn a_refusal_forgets_them() {
        for error in [ApiError::Unauthorized, ApiError::NoToken, ApiError::Forbidden, ApiError::NotFound, ApiError::Gone] {
            let mut last = Last::default();
            last.answer("a", Ok(7), at(5));
            assert_eq!(last.answer("a", Err(error), at(6)).data, None);
            assert_eq!(last.answer("a", Err(ApiError::Offline), at(7)).data, None);
        }
    }

    #[test]
    fn nothing_kept_gives_only_the_error() {
        let got = Last::<u8>::default().answer("a", Err(ApiError::Offline), at(5));
        assert_eq!(got, Answer { data: None, from: None, error: Some(ApiError::Offline) });
    }

    #[test]
    fn only_a_young_answer_is_fresh() {
        let mut last = Last::default();
        last.answer("a", Ok(7), at(5));
        assert_eq!(last.fresh("a", at(9), Duration::minutes(5)), Some(7));
        assert_eq!(last.fresh("a", at(10), Duration::minutes(5)), None);
    }

    #[test]
    fn what_is_no_longer_wanted_is_forgotten() {
        let mut last = Last::default();
        last.answer("a", Ok(7), at(5));
        last.answer("b", Ok(8), at(5));
        last.retain(|key, _| key == "b");
        assert_eq!(last.answer("a", Err(ApiError::Offline), at(6)).data, None);
        assert_eq!(last.answer("b", Err(ApiError::Offline), at(6)).data, Some(8));
    }
}
