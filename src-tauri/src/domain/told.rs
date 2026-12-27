//! Words that wait for quiet hours or a pause to end.
use crate::domain::model::RunKey;
use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Told {
    pub title: String,
    pub body: String,
    /// What a click opens; the pull requests when there is none.
    pub run: Option<RunKey>,
}
