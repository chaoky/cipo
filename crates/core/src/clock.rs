use std::time::{Duration, SystemTime, UNIX_EPOCH};

/// Since 1970.
pub fn milliseconds() -> u64 {
    since().as_millis() as u64
}

/// Since 1970.
pub fn seconds() -> u64 {
    since().as_secs()
}

fn since() -> Duration {
    let since = SystemTime::now().duration_since(UNIX_EPOCH);
    since.unwrap_or_default()
}
