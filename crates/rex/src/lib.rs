//! A client for Rex, which keeps shells and agents running while teia is closed.
//!
//! [`Client`] is one control connection: requests, answers and [`Event`]s. A terminal's output comes
//! over a second connection, a [`Stream`], as bytes for the `term` crate. Rex speaks JSON, and that
//! stays in here.

mod client;
mod event;
mod input;
mod spawn;
mod stream;
mod terminal;
#[cfg(feature = "testing")]
pub mod testing;

pub use client::{Client, Events, socket_path};
pub use event::Event;
pub use input::{Action, Button, Input, Key, Mods, Mouse, Place};
pub use spawn::{Program, Rgb, Spawn, Theme};
pub use stream::Stream;
pub use terminal::{Activity, Block, Output, Session, Size, Status};
