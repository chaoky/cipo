//! Nodes, the files they live in, and where they go in the tree and on the map. Knows nothing of Rex,
//! Claude or the UI.

pub mod clock;
mod command;
mod comments;
mod computer;
mod edges;
mod entry;
mod files;
mod graph;
mod header;
mod kinds;
pub mod layout;
mod local;
pub mod locks;
mod log;
mod mistake;
mod node;
mod offers;
pub mod output;
mod project;
mod search;
mod sections;
mod settings;
pub mod store;
mod talk;
mod undo;

pub use command::{
    Action, Actor, Command, Covered, Detail, Edit, Effect, Link, NewEdge, NewNode, NewSummary, Now,
    Other, Program, Programs, Refusal, Source, Verb, Way, allowed, available,
};
pub use graph::{Collapsed, Graph, Tree};
pub use kinds::{Hue, Look, Pattern, is_same_kind, label, renamed};
pub use local::{Local, Running, Summary, Terminal, write_local};
pub use node::{Edge, Kind, Node, Version, plain};
pub use offers::offers;
pub use project::{DEFAULT_EDGE, Project};
pub use search::{Query, SearchText};
pub use settings::Settings;
pub use store::{Done, Loaded};
pub use talk::{Talk, Talks, talk};
pub use undo::Undoable;
