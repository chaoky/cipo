//! A client for Rex, which keeps shells and agents running while Cipó is closed.
//!
//! [`Client`] is one control connection: requests, answers and [`Event`]s. A terminal's output comes
//! over a second connection, a [`TerminalOutputStream`], as bytes for the `terminal-renderer` crate. Rex speaks JSON, and that
//! stays in here.
//!
//! Without the `client` feature only the types are here: what the window and a stand-in for Rex agree
//! on, with no connection and no async runtime, so that they build for a browser too.

// Without a connection, the parts that turn the types into JSON go unused.
#![cfg_attr(not(feature = "client"), allow(dead_code))]

#[cfg(feature = "client")]
mod client;
mod event;
mod input;
mod spawn;
#[cfg(feature = "client")]
mod stream;
mod terminal;
#[cfg(feature = "testing")]
pub mod testing;

#[cfg(feature = "client")]
pub use client::{Client, Events, socket_path};
pub use event::{Event, ProgramClipboardCopy};
pub use input::{Action, Button, CellPosition, Input, Key, Modifiers, Mouse};
pub use spawn::{ProgramToRun, Rgb, SpawnRequest, Theme};
#[cfg(feature = "client")]
pub use stream::TerminalOutputStream;
pub use terminal::{Activity, Block, LARGEST_PROGRAM_CLIPBOARD_COPY_BYTES, Session, Size, Status};
