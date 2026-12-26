use std::time::Duration;

const RUNNING: Duration = Duration::from_secs(15);
const IDLE: Duration = Duration::from_secs(60);

pub fn next_delay(any_running: bool, remaining: u32, until_reset: Duration) -> Duration {
    let base = if any_running { RUNNING } else { IDLE };
    match remaining {
        0..100 => until_reset.max(IDLE),
        100..500 => base * 2,
        _ => base,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const HOUR: Duration = Duration::from_secs(3600);
    fn secs(s: u64) -> Duration {
        Duration::from_secs(s)
    }

    #[test]
    fn delay_15s_running_60s_idle() {
        assert_eq!(next_delay(true, 5000, HOUR), secs(15));
        assert_eq!(next_delay(false, 5000, HOUR), secs(60));
    }

    #[test]
    fn delay_doubles_below_500_remaining() {
        assert_eq!(next_delay(true, 499, HOUR), secs(30));
        assert_eq!(next_delay(false, 499, HOUR), secs(120));
    }

    #[test]
    fn delay_waits_for_reset_below_100() {
        assert_eq!(next_delay(true, 99, secs(900)), secs(900));
        assert_eq!(next_delay(false, 99, secs(5)), secs(60));
    }
}
