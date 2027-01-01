//! A terminal's screen. Rex runs the program, `ghostty-vt` keeps the screen's state from Rex's
//! stream, and this crate draws it.
//!
//! `ghostty-vt`'s objects can't leave their thread, so [`TerminalThread`] owns one. Commands go in, and
//! finished pixels come out through the callback.

mod links;
mod queue;
mod render;
mod screen;
mod search;
mod selection;
mod stream;
mod worker;

pub use links::Link;
pub use render::{Renderer, SelectionAndMatchMarks, installed_font};
pub use screen::{Event, Frame, TerminalThread};
