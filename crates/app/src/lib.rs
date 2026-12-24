//! The window and its wiring. The `teia` binary is a thin wrapper, so tests can drive the same code.
//!
//! Data goes round in one direction. A click, a changed file or news from Rex is a [`Message`].
//! `update` changes the model with it, `view` works out what to show from the model, and `window`
//! puts that on the screen. A terminal's pixels and keys don't pass through the model: `terminal`
//! exchanges them with Rex directly.

mod app;
mod config;
mod model;
mod notice;
mod programs;
mod search;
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
use std::path::{Path, PathBuf};
use teia_core::{Local, Project};

pub use app::App;
pub use config::Config;
pub use programs::{
    REPLAY, SUMMARISE, ask_program, check_message, close_terminal, follow_session, note_turn,
    read_output, replay, save_output, start_agent, start_terminal, stop, summarise,
};
pub use table::TableMessage;
pub use teia_core::store::Try;
pub use teia_ui as ui;
pub use update::{Failed, Message, Place};

/// Opens a project and returns when the window is closed. Agents and terminals keep running.
pub fn run(folder: PathBuf) -> Result<()> {
    let config = Config::new(folder)?;
    let folders = Project::folders(&config.project);
    let local = Local::folder(&config.project)?;
    let app = App::new(config)?;
    let _nodes = watch::watch(&folders, |_| true, || app::post(App::reload))?;
    // Summaries and turns are noted there, by other programs.
    let is_running = |file: &Path| file.ends_with(Local::FILE);
    let _local = watch::watch(&[local], is_running, || app::post(App::reload_local))?;
    app.window().run()?;
    app.save_output();
    Ok(())
}
