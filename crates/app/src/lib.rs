//! The window and its wiring. The `teia` binary is a thin wrapper, so tests can drive the same code.
//!
//! Data goes round in one direction. A click, a changed file or news from Rex is a [`Message`].
//! `update` changes the model with it, `view` works out what to show from the model, and `window`
//! puts that on the screen. A terminal's pixels and keys don't pass through the model: `terminal`
//! exchanges them with Rex directly.

mod app;
mod config;
mod model;
mod programs;
mod source;
mod table;
mod terminal;
mod text;
mod typing;
mod update;
mod view;
mod watch;
mod window;

use anyhow::Result;
use slint::ComponentHandle;
use std::path::PathBuf;
use teia_core::Project;

pub use app::App;
pub use config::Config;
pub use programs::{ask_program, check_message, close_terminal, follow_session, start_agent};
pub use table::TableMessage;
pub use teia_ui as ui;
pub use update::{Failed, Message, Place};

/// Opens a project and returns when the window is closed. Agents and terminals keep running.
pub fn run(folder: PathBuf) -> Result<()> {
    let config = Config::new(folder)?;
    let folders = Project::folders(&config.project);
    let app = App::new(config)?;
    let _watcher = watch::watch(&folders, || app::post(App::reload))?;
    app.window().run()?;
    Ok(())
}
