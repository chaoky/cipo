//! What of a node the copies share: what its file says, and whether it's in the archive. Its version number
//! doesn't count, because each copy counts its own, and what runs a node's program stays on each computer.

use crate::{Edge, Kind, Node, Project, undo::entry::NodeFolder};
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct NodeContentThatSyncs {
    pub kind: Kind,
    pub title: String,
    /// Where its program runs, from the project's folder.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub dir: Option<String>,
    /// A note's text, or an agent's recap.
    #[serde(default)]
    pub text: String,
    /// Going out of it, in their order.
    #[serde(default)]
    pub edges: Vec<Edge>,
    #[serde(default)]
    pub is_archived: bool,
}

impl NodeContentThatSyncs {
    pub(crate) fn of(node: &Node, shelf: NodeFolder) -> Self {
        Self {
            kind: node.kind,
            title: node.title.clone(),
            dir: node.dir.clone(),
            text: node.body.trim().to_owned(),
            edges: node.edges.clone(),
            is_archived: shelf == NodeFolder::Archive,
        }
    }

    /// The node with this content, counting its version on from `version_before`, or from the start for a new one.
    pub(crate) fn as_node(&self, id: &str, version_before: Option<u64>) -> Node {
        Node {
            id: id.into(),
            kind: self.kind,
            title: self.title.clone(),
            dir: self.dir.clone(),
            version: version_before.map_or(1, |version| version + 1),
            edges: self.edges.clone(),
            body: self.text.trim().to_owned(),
        }
    }

    pub(crate) fn shelf(&self) -> NodeFolder {
        if self.is_archived {
            NodeFolder::Archive
        } else {
            NodeFolder::Nodes
        }
    }
}

/// Every node whose file can be read, by ID. A node whose file is broken isn't here: nobody knows what it says.
pub fn content_of_every_node_that_syncs(
    project: &Project,
) -> BTreeMap<String, NodeContentThatSyncs> {
    project
        .shelved()
        .map(|(shelf, node)| (node.id.clone(), NodeContentThatSyncs::of(node, shelf)))
        .collect()
}
