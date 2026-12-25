//! Nodes, the files they live in, and where they go in the tree and on the map. Knows nothing of Rex,
//! Claude or the UI.

mod change;
pub mod clock;
mod files;
mod project;

pub use change::command::{
    Action, Actor, Command, Detail, Edit, Effect, Link, NewEdge, NewNode, Now, Other, Program,
    Programs, Refusal, Source, Verb, Way, allowed, available,
};
pub use change::entry::Place;
pub use change::store;
pub use change::undo::Undoable;
pub use files::local::{Local, Running, Terminal, write_local};
pub use files::locks;
pub use files::settings::Settings;
pub use project::graph::{Collapsed, Graph, Tree};
pub use project::kinds::{Hue, Look, Pattern, is_same_kind, label, renamed};
pub use project::layout;
pub use project::node::{Edge, Kind, Node, Version, plain};
pub use project::offers::offers;
pub use project::search::{Query, SearchText};
pub use project::talk::{Talk, Talks, talk};
pub use project::{DEFAULT_EDGE, Flaw, Project};
pub use store::{Done, Loaded};
