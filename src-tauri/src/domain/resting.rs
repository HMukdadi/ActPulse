//! Within one round of requests, leaves an account alone once GitHub has turned it away.
use crate::ports::ApiError;
use std::collections::HashMap;

pub struct Resting<'a> {
    /// Which account reads each repository.
    owners: &'a HashMap<String, String>,
    turned_away: HashMap<&'a str, ApiError>,
    offline: bool,
}

impl<'a> Resting<'a> {
    pub fn new(owners: &'a HashMap<String, String>) -> Self {
        Self { owners, turned_away: HashMap::new(), offline: false }
    }

    /// Why this repository need not be asked about.
    pub fn why(&self, repo: &str) -> Option<ApiError> {
        if self.offline {
            return Some(ApiError::Offline);
        }
        self.turned_away.get(self.owners.get(repo)?.as_str()).cloned()
    }

    /// Takes note of an error that would meet the account's other repositories too.
    pub fn note(&mut self, repo: &str, error: &ApiError) {
        match error {
            ApiError::Offline => self.offline = true,
            ApiError::Unauthorized | ApiError::NoToken | ApiError::RateLimited { .. } => {
                if let Some(owner) = self.owners.get(repo) {
                    self.turned_away.insert(owner, error.clone());
                }
            }
            _ => {}
        }
    }
}
