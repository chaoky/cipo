//! Nodes, the files they live in, and where they go in the tree and on the map. Knows nothing of Rex,
//! Claude or the UI.

mod files;
pub mod layout;
mod local;
mod node;
mod project;

pub use local::{Local, Running, Terminal};
pub use node::{Edge, Kind, Node, Summary};
pub use project::{NewNode, Project};
