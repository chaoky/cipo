use anyhow::Result;
use notify::{Event, RecommendedWatcher, RecursiveMode, Watcher};
use std::{path::PathBuf, sync::mpsc, thread, time::Duration};

/// Long enough for a burst of changes to become one.
const SETTLE: Duration = Duration::from_millis(50);

/// Calls `changed` when a file in one of the folders changes, for as long as the watcher is kept. Editors
/// and Claude's tools change the nodes too.
pub fn watch(
    folders: &[PathBuf],
    changed: impl Fn() + Send + 'static,
) -> Result<RecommendedWatcher> {
    let (sender, changes) = mpsc::channel();
    let mut watcher = notify::recommended_watcher(move |event: notify::Result<Event>| {
        if event.is_ok_and(|event| !event.kind.is_access()) {
            let _ = sender.send(());
        }
    })?;
    for folder in folders {
        watcher.watch(folder, RecursiveMode::NonRecursive)?;
    }
    thread::spawn(move || {
        while changes.recv().is_ok() {
            thread::sleep(SETTLE);
            changes.try_iter().for_each(drop);
            changed();
        }
    });
    Ok(watcher)
}
