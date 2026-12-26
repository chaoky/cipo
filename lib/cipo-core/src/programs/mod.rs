//! What runs for a node on this computer: its terminal and Claude session, who may start or close it, and
//! what's left of its conversation.

pub(crate) mod conversation_state;
pub(crate) mod local;
pub mod locks;
pub(crate) mod names;
