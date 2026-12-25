//! What changes nodes: the rules, the change log, undo, and the one place that writes the files.

pub(crate) mod command;
pub(crate) mod edges;
pub(crate) mod entry;
pub(crate) mod log;
pub mod store;
pub(crate) mod undo;
