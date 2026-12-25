use anyhow::Result;
use notify::{Event, RecommendedWatcher, RecursiveMode, Watcher};
use std::{
    path::Path,
    sync::mpsc,
    thread,
    time::{Duration, Instant},
};

/// Without a change for this long, a burst of them is over.
const SETTLE: Duration = Duration::from_millis(50);
/// A longer one isn't waited for.
const LONGEST: Duration = Duration::from_secs(1);

/// Calls `changed` when a file in the folder changes that `matters`, for as long as the watcher is kept. Editors
/// and Claude's tools change the nodes too.
pub(crate) fn watch(
    folder: &Path,
    mode: RecursiveMode,
    matters: impl Fn(&Path) -> bool + Send + 'static,
    changed: impl Fn() + Send + 'static,
) -> Result<RecommendedWatcher> {
    let (sender, changes) = mpsc::channel();
    let mut watcher = notify::recommended_watcher(move |event: notify::Result<Event>| {
        let matters = |event: Event| {
            // Without a path, anything can have changed.
            let is_ours = event.paths.is_empty() || event.paths.iter().any(|path| matters(path));
            !event.kind.is_access() && is_ours
        };
        if event.is_ok_and(matters) {
            let _ = sender.send(());
        }
    })?;
    watcher.watch(folder, mode)?;
    thread::spawn(move || {
        while changes.recv().is_ok() {
            let start = Instant::now();
            while start.elapsed() < LONGEST && changes.recv_timeout(SETTLE).is_ok() {}
            changed();
        }
    });
    Ok(watcher)
}
