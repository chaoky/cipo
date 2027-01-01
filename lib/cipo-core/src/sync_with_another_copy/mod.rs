//! Keeps a project's nodes the same as another copy of them, kept somewhere else, such as the records in a space
//! on the user's AT Protocol PDS. Nothing here knows where that copy is or how it's reached: it's handed the nodes
//! as the other copy has them, and answers what to send there and what to take in here.
//!
//! - `node_content`: what of a node the copies share. Programs, pins and places stay on each computer.
//! - `last_synced_copies`: how both copies were when they last agreed, in `.local/`, the base of every merge.
//! - `three_way_merge`: joins what changed on each side since then: lines of text, edges, and the rest.
//! - `sync_plan`: decides, node by node, what goes out, what comes in and what was changed on both sides at once.
//!
//! What comes in is one [`crate::Command::TakeChangesFromAnotherCopy`], so it's one change in the log, which the
//! toast can undo.

mod last_synced_copies;
mod node_content;
mod sync_plan;
mod three_way_merge;

pub use last_synced_copies::{LAST_SYNCED_COPIES_FILE_NAME, LastSyncedCopies, LastSyncedNode};
pub use node_content::{NodeContentThatSyncs, content_of_every_node_that_syncs};
pub use sync_plan::{
    AgreedNode, CONFLICTING_COPY_EDGE_KIND, ChangeGoingOut, ChangeToTakeIn, IncomingNodeChanges,
    NodeAsTheOtherCopyHasIt, NodeChangedOnBothSides, SyncPlan, plan_sync,
};
pub use three_way_merge::{MergedText, merge_lines_of_text};
