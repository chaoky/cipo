//! How this project and the other copy were when they last agreed, node by node. It's the base of every merge:
//! a node that differs from it here was changed here, and one whose revision there differs was changed there.
//!
//! It only means something on this computer, so it's in `.local/`. Without it, every node is new on both sides,
//! and the first sync only joins them.

use crate::{
    files::{cipo_folder, local_folder, read_bytes, write},
    sync_with_another_copy::NodeContentThatSyncs,
};
use anyhow::{Context, Result};
use serde::{Deserialize, Serialize};
use std::{collections::BTreeMap, path::Path};

pub const LAST_SYNCED_COPIES_FILE_NAME: &str = "last-synced-copies.json";

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct LastSyncedCopies {
    /// Which other copy it was, such as the address of a space. Agreeing with another one starts again.
    pub other_copy_address: String,
    /// By the node's ID.
    pub nodes: BTreeMap<String, LastSyncedNode>,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct LastSyncedNode {
    pub content: NodeContentThatSyncs,
    /// How the other copy names the state it had then, such as a record's CID. Only compared.
    pub revision_in_other_copy: String,
}

impl LastSyncedCopies {
    /// What was agreed with this other copy. Agreements with another one, or none, start empty.
    pub fn read(project: &Path, other_copy_address: &str) -> Result<Self> {
        let path = cipo_folder(project)
            .join(".local")
            .join(LAST_SYNCED_COPIES_FILE_NAME);
        let started_empty = Self {
            other_copy_address: other_copy_address.into(),
            nodes: BTreeMap::new(),
        };
        let Some(bytes) = read_bytes(&path)? else {
            return Ok(started_empty);
        };
        let read: Self = serde_json::from_slice(&bytes).with_context(|| {
            format!(
                "{} isn't what Cipó wrote there. Delete it, and the next sync joins both copies again",
                path.display()
            )
        })?;
        Ok(if read.other_copy_address == other_copy_address {
            read
        } else {
            started_empty
        })
    }

    pub fn save(&self, project: &Path) -> Result<()> {
        let local = local_folder(project)?;
        write(
            &local.join(LAST_SYNCED_COPIES_FILE_NAME),
            &serde_json::to_string_pretty(self)?,
        )
    }
}
