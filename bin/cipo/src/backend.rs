//! What the window needs from Rex and the programs it runs, as two traits. `programs` and `terminal`
//! are the real ones. A stand-in can take their place, as the browser mock does, and then the window
//! runs without Rex, Claude Code or a shell.

use crate::{programs::Ask, view::Focus};
use slint::{
    Image, ModelRc,
    language::{KeyEvent, PointerEvent, PointerScrollEvent},
};
use std::collections::BTreeSet;

/// Rex, and what it runs. What comes of an ask arrives later as `News`, through [`crate::tell`].
pub trait Rex {
    fn ask(&self, ask: Ask);
    /// The IDs of Claude Code's conversations, so that an agent only resumes one that's there.
    fn transcripts(&self) -> BTreeSet<String>;
}

/// The terminal in Focus: rows of pixels out, keys and the mouse in.
pub trait Screen {
    /// One picture per row, in physical pixels.
    fn rows(&self) -> ModelRc<Image>;
    /// Shows the terminal that's in Focus, or leaves when there is none.
    fn follow(&self, focus: Option<&Focus>);
    /// Physical pixels, and the scale.
    fn resized(&self, area: (f32, f32), scale: f32);
    fn focus(&self, focused: bool);
    fn key(&self, event: &KeyEvent, down: bool);
    fn mouse(&self, event: &PointerEvent, at: (f32, f32));
    fn wheel(&self, event: &PointerScrollEvent, at: (f32, f32));
}
