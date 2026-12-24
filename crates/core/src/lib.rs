//! Nodes, the files they live in, and where they go in the tree and on the map. Knows nothing of Rex,
//! Claude or the UI.

mod files;
mod graph;
pub mod layout;
mod local;
mod node;
mod project;
mod settings;

pub use graph::{Collapsed, Graph, Tree};
pub use local::{Local, Running, Terminal, write_local};
pub use node::{Edge, Kind, Node};
pub use project::{DEFAULT_EDGE, NewNode, Project, Source};
pub use settings::Settings;
