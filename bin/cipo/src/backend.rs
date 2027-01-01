//! What the window needs from Rex and the programs it runs, and from the sync with the user's PDS, as traits. `programs` and `terminal`
//! are the real ones. A stand-in can take their place, as the browser mock does, and then the window
//! runs without Rex, Claude Code or a shell.

use crate::{programs::ConnectionRequest, view::Focus};
use slint::{
    Image, ModelRc,
    language::{KeyEvent, PointerEvent, PointerScrollEvent},
};
use std::{collections::BTreeSet, path::Path};

/// Rex, and what it runs. What comes of an ask arrives later as `ConnectionNews`, through [`crate::tell`].
pub trait Rex {
    fn ask(&self, ask: ConnectionRequest);
    /// The IDs of Claude Code's conversations, so that an agent only resumes one that's there.
    fn transcript_ids(&self) -> BTreeSet<String>;
    /// Makes a git worktree for the node `id` from the repo that `dir` is in, and returns its folder as
    /// it's written in the node: from the project's folder.
    fn worktree(&self, project: &Path, dir: &Path, id: &str) -> anyhow::Result<String>;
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
    /// Text that an input method or a dead key put together, such as 日本 or ç, which no single key typed.
    fn text_from_input_method(&self, text: &str);
    fn mouse(&self, event: &PointerEvent, at: (f32, f32));
    fn wheel(&self, event: &PointerScrollEvent, at: (f32, f32));
    /// Opens a link of the list that Ctrl+Shift+O shows, by its number there, counted from 1.
    fn open_link(&self, number: usize);
    /// Selects the next older or newer match of the terminal's search, as Enter and Shift+Enter do.
    fn go_to_terminal_search_match(&self, older: bool);
}

/// The sync of the open project with its space on the user's AT Protocol PDS. What comes of it arrives later as
/// `NoteSyncNews`, through [`crate::tell_note_sync`].
pub trait NoteSyncWithPds {
    /// How often the project syncs by itself, or `None` when `config.lua` names no space for it.
    fn schedule(&self) -> Option<crate::note_sync::NoteSyncSchedule>;
    /// Starts one sync. The window never asks for a second before the first has said it's finished.
    fn sync_now(&self);
}

/// For a project that doesn't sync, as in tests.
pub struct NoSyncWithPds;

impl NoteSyncWithPds for NoSyncWithPds {
    fn schedule(&self) -> Option<crate::note_sync::NoteSyncSchedule> {
        None
    }

    fn sync_now(&self) {}
}
