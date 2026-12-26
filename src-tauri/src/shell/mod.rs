//! Adapters for the desktop: clock, notifications, tray and windows.
pub mod links;
pub mod notify;
pub mod scheme;
pub mod tray;
pub mod updates;
pub mod window;

use crate::ports::Clock;
use chrono::{DateTime, Local, NaiveTime, Utc};

pub struct SystemClock;

impl Clock for SystemClock {
    fn now(&self) -> DateTime<Utc> {
        Utc::now()
    }

    fn local_time(&self) -> NaiveTime {
        Local::now().time()
    }
}
