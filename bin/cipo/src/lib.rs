//! The window and its wiring. The `cipo` binary is a thin wrapper, so tests can drive the same code.
//!
//! Data goes round in one direction. A click, a changed file or news from Rex is a [`Message`].
//! `update` changes the model with it, `view` works out what to show from the model, and `window`
//! puts that on the screen. A terminal's pixels and keys don't pass through the model: `terminal`
//! exchanges them with Rex directly.

mod app;
mod config;
mod dozing;
mod dragging;
mod edges;
mod editing;
mod model;
mod programs;
mod search;
mod terminal;
mod undo;
mod update;
mod view;
mod watch;
mod window;

use anyhow::Result;
use slint::ComponentHandle;
use std::path::PathBuf;

pub use app::App;
pub use cipo_ui as ui;
pub use config::Config;
pub use edges::TableMessage;
pub use programs::{
    agree_on_name, ask_programs, check_message, close_terminal, follow_session, note_turn,
    start_agent, start_terminal, stop,
};
pub use update::{Failed, Message, Place};

/// Opens a project and returns when the window is closed. Agents and terminals keep running.
pub fn run(folder: PathBuf) -> Result<()> {
    let app = App::new(Config::new(folder)?)?;
    let _watching = app.watch()?;
    app.window().run()?;
    Ok(())
}
