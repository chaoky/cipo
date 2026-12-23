//! A client for Rex, which keeps shells and agents running while teia is closed.
//!
//! [`Client`] is one control connection: requests, answers and events, all JSON. A terminal's output
//! comes over a second connection, a [`Stream`], as bytes for the `term` crate.

mod client;
pub mod input;
mod stream;
mod terminal;
#[cfg(feature = "testing")]
pub mod testing;

pub use client::{Client, Events, socket_path};
pub use stream::Stream;
pub use terminal::{Block, Size, Spawn, Status, block_event};

/// Rex's name for a block that runs a program in a terminal.
pub const TERMINAL: &str = "com.superlogical.terminal.shell";
