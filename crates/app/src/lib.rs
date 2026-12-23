//! The window and its wiring. The `teia` binary is a thin wrapper, so tests can drive the same code.

mod backend;
mod keys;
mod state;
mod terminal;
mod text;

use anyhow::Result;
use notify::{RecursiveMode, Watcher};
use slint::ComponentHandle;
use std::path::PathBuf;
use teia_core::Project;

pub use backend::Config;
pub use state::App;
pub use teia_ui as ui;

/// Opens a project and returns when the window is closed. Agents and terminals keep running.
pub fn run(folder: PathBuf) -> Result<()> {
    let config = Config::new(folder)?;
    let nodes = Project::nodes_folder(&config.project);
    let app = App::new(config)?;

    // Editors and Claude's tools change the files too. A burst of changes is one reload.
    let (changed, changes) = std::sync::mpsc::channel();
    let mut watcher = notify::recommended_watcher(move |event: notify::Result<notify::Event>| {
        if event.is_ok_and(|e| !e.kind.is_access()) {
            let _ = changed.send(());
        }
    })?;
    watcher.watch(&nodes, RecursiveMode::NonRecursive)?;
    std::thread::spawn(move || {
        while changes.recv().is_ok() {
            std::thread::sleep(std::time::Duration::from_millis(50));
            while changes.try_recv().is_ok() {}
            if slint::invoke_from_event_loop(state::reload).is_err() {
                break;
            }
        }
    });

    app.window().run()?;
    Ok(())
}
