use std::time::{Duration, SystemTime, UNIX_EPOCH};

/// Since 1970.
pub fn seconds() -> u64 {
    since().as_secs()
}

/// Since 1970.
pub(crate) fn nanoseconds() -> u64 {
    since().as_nanos() as u64
}

fn since() -> Duration {
    let since = SystemTime::now().duration_since(UNIX_EPOCH);
    since.unwrap_or_default()
}
