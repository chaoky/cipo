//! Nodes, the files they live in, and where they go in the tree and on the map. Knows nothing of Rex,
//! Claude or the UI.

pub mod clock;
mod command;
mod edges;
mod files;
mod fs;
mod map;
mod mistake;
mod pins;
mod programs;
mod project;
mod search;
mod settings;
pub mod store;
mod undo;

pub use command::{
    Action, Actor, Command, Detail, Edit, Effect, Link, NewEdge, NewNode, Now, Other, Program,
    Programs, Refusal, Source, Verb, Way, available, fork,
};
pub use edges::kinds::{Hue, Look, Pattern, is_same_kind, label, renamed};
pub use edges::moves::{EdgeMove, Moved};
pub use edges::offers::offers;
pub use files::map_above;
pub use map::graph::{Collapsed, Graph};
pub use map::layout;
pub use pins::Pin;
pub use programs::local::{Local, Running, Terminal, write_local};
pub use programs::locks;
pub use programs::names::{Names, agree, session_name, title_in};
pub use programs::talk::{Talk, Talks, talk};
pub use project::node::{Edge, Kind, Node, Version, plain};
pub use project::{DEFAULT_EDGE, Flaw, Project};
pub use search::{Query, SearchText};
pub use settings::{Chosen, Settings};
pub use store::{Done, Loaded};
pub use undo::Undoable;
pub use undo::entry::Place;

/// The files in memory that stand in for a disk where there is none, such as in a browser.
#[cfg(not(unix))]
pub use fs::memory;
