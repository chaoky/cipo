use anyhow::Result;
use notify::{Event, RecommendedWatcher, RecursiveMode, Watcher};
use std::{
    path::{Path, PathBuf},
    sync::mpsc,
    thread,
    time::Duration,
};

/// Long enough for a burst of changes to become one.
const SETTLE: Duration = Duration::from_millis(50);

/// Calls `changed` when a file that `matters` in one of the folders changes, for as long as the watcher is kept. Editors
/// and Claude's tools change the nodes too.
pub fn watch(
    folders: &[PathBuf],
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
