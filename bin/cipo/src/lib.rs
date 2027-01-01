//! The window and its wiring. The `cipo` binary is a thin wrapper, so tests can drive the same code.
//!
//! Data goes round in one direction. A click, a changed file or news from Rex is a [`Message`].
//! `update` changes the model with it, `view` works out what to show from the model, and `window`
//! puts that on the screen. A terminal's pixels and keys don't pass through the model: `terminal`
//! exchanges them with Rex directly.
//!
//! Rex and the terminal are behind the traits in `backend`. With the `native` feature, the default,
//! they're the real ones. Without it, the crate builds for a browser too, and whoever runs the window
//! gives it a stand-in, as the mock in `mock/` does. Desktop notifications go through a [`DesktopNotifier`] the
//! same way: D-Bus with the `native` feature, or what the one who runs the window gives.

mod app;
mod auto_sleep;
mod backend;
#[cfg(feature = "native")]
mod config;
mod desktop_notifications;
mod dragging;
mod edges;
mod editing;
mod keybinds;
mod map_above_notice;
mod model;
mod programs;
mod projects_in_sidebar;
mod search;
#[cfg(feature = "native")]
mod terminal;
mod undo_toast;
mod update;
mod view;
#[cfg(feature = "native")]
mod watch;
mod window;

#[cfg(feature = "native")]
use anyhow::Result;
#[cfg(feature = "native")]
use slint::ComponentHandle;
#[cfg(feature = "native")]
use std::path::PathBuf;

pub use app::{App, Outside, current_app, tell};
pub use backend::{Rex, Screen};
pub use cipo_ui as ui;
#[cfg(feature = "native")]
pub use config::Config;
pub use desktop_notifications::{
    AttentionRequestFromProgram, DesktopNotification, DesktopNotifier,
};
pub use edges::TableMessage;
pub use keybinds::KeybindsForWindow;
pub use map_above_notice::MapAboveNotice;
pub use programs::{ConnectionNews, ConnectionRequest, ObservedActivity, ProgramActivity};
#[cfg(feature = "native")]
pub use programs::{
    agree_on_name, ask_programs, check_message, close_terminal, follow_session, note_turn,
    start_agent, start_terminal, stop,
};
pub use update::{Failed, Message, TextClick};
pub use view::Focus;

/// Opens a project and returns when the window is closed. Agents and terminals keep running.
#[cfg(feature = "native")]
pub fn run(folder: PathBuf) -> Result<()> {
    let config = Config {
        keybinds_config_file: cipo_keybinds::config_file_path(),
        ..Config::new(folder)?
    };
    let app = App::new(config)?;
    app.show_desktop_notifications_on_this_desktop();
    app.keep_watching()?;
    if let Some(file) = config::projects_on_this_computer_file() {
        app.remember_projects_in(file);
    }
    app.window().run()?;
    Ok(())
}
