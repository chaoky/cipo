use std::time::Duration;
#[cfg(unix)]
use std::time::{SystemTime, UNIX_EPOCH};

/// Since 1970.
pub fn seconds() -> u64 {
    since().as_secs()
}

/// Since 1970.
pub(crate) fn nanoseconds() -> u64 {
    since().as_nanos() as u64
}

#[cfg(unix)]
fn since() -> Duration {
    let since = SystemTime::now().duration_since(UNIX_EPOCH);
    since.unwrap_or_default()
}

#[cfg(not(unix))]
thread_local! {
    static SOURCE: std::cell::Cell<fn() -> Duration> = const { std::cell::Cell::new(Duration::default) };
}

/// Where the time comes from where `SystemTime` has none, as in a browser. Each call must give a later time
/// than the one before, because changes are told apart by theirs.
#[cfg(not(unix))]
pub fn set_source(source: fn() -> Duration) {
    SOURCE.with(|current| current.set(source));
}

#[cfg(not(unix))]
fn since() -> Duration {
    SOURCE.with(|source| source.get()())
}
