//! One record per node, keyed by the node's ID. It holds what the copies share (`NodeContentThatSyncs`) in
//! fields of their own rather than the file's text, so that other AT Protocol apps, and a lexicon, can read it.
//! The file's TOML comments stay on each computer.

use crate::NODE_RECORD_COLLECTION;
use cipo_core::{Edge, Kind, sync_with_another_copy::NodeContentThatSyncs};
use serde::{Deserialize, Serialize};

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct NodeRecord {
    #[serde(rename = "$type")]
    pub record_type: String,
    /// `note`, `agent` or `terminal`.
    pub kind: Kind,
    pub title: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub dir: Option<String>,
    /// Markdown: a note's text, or an agent's recap.
    #[serde(default)]
    pub text: String,
    #[serde(default)]
    pub edges: Vec<NodeRecordEdge>,
    #[serde(default)]
    pub archived: bool,
}

/// An edge going out of the node, to the node with this record key.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct NodeRecordEdge {
    pub to: String,
    pub kind: String,
}

/// Why a record in the space isn't read as a node. It's left alone on both sides until it can be.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct RecordThatIsNoNode {
    pub record_key: String,
    pub reason: String,
}

impl NodeRecord {
    pub fn of(content: &NodeContentThatSyncs) -> Self {
        Self {
            record_type: NODE_RECORD_COLLECTION.into(),
            kind: content.kind,
            title: content.title.clone(),
            dir: content.dir.clone(),
            text: content.text.clone(),
            edges: content
                .edges
                .iter()
                .map(|edge| NodeRecordEdge {
                    to: edge.to.clone(),
                    kind: edge.kind.clone(),
                })
                .collect(),
            archived: content.is_archived,
        }
    }

    pub fn content(&self) -> NodeContentThatSyncs {
        NodeContentThatSyncs {
            kind: self.kind,
            title: self.title.clone(),
            dir: self.dir.clone(),
            text: self.text.trim().to_owned(),
            edges: self
                .edges
                .iter()
                .map(|edge| Edge {
                    to: edge.to.clone(),
                    kind: edge.kind.clone(),
                })
                .collect(),
            is_archived: self.archived,
        }
    }

    /// A record as the PDS gave it. Fields that a later Cipó adds are ignored, and its key has to be usable as the
    /// name of a node's file.
    pub fn read(record_key: &str, value: &serde_json::Value) -> Result<Self, RecordThatIsNoNode> {
        let no_node = |reason: String| RecordThatIsNoNode {
            record_key: record_key.into(),
            reason,
        };
        if !is_usable_as_node_id(record_key) {
            return Err(no_node("its key can't be the name of a node's file".into()));
        }
        let record: Self = serde_json::from_value(value.clone())
            .map_err(|error| no_node(format!("it isn't a node that Cipó can read: {error}")))?;
        if record.record_type != NODE_RECORD_COLLECTION {
            return Err(no_node(format!("its type is {}", record.record_type)));
        }
        if record.title.trim().is_empty() || record.title.contains('\n') {
            return Err(no_node("its title isn't one line of text".into()));
        }
        Ok(record)
    }
}

/// Node IDs are file names in `.cipo/nodes`, so only letters, digits, `-` and `_`.
fn is_usable_as_node_id(key: &str) -> bool {
    !key.is_empty()
        && key.len() <= 128
        && key
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || c == '-' || c == '_')
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn a_node_becomes_a_record_and_back() {
        let content = NodeContentThatSyncs {
            kind: Kind::Note,
            title: "Plan".into(),
            dir: None,
            text: "- one".into(),
            edges: vec![Edge {
                to: "c81e".into(),
                kind: "branches".into(),
            }],
            is_archived: false,
        };
        let record = NodeRecord::of(&content);
        let value = serde_json::to_value(&record).unwrap();
        assert_eq!(
            value,
            json!({
                "$type": "io.github.chaoky.cipo.node",
                "kind": "note",
                "title": "Plan",
                "text": "- one",
                "edges": [{ "to": "c81e", "kind": "branches" }],
                "archived": false,
            })
        );
        assert_eq!(NodeRecord::read("7f3a", &value).unwrap().content(), content);
    }

    #[test]
    fn a_record_that_is_no_node_says_why() {
        let other = json!({ "$type": "app.example.thing", "kind": "note", "title": "x" });
        assert!(
            NodeRecord::read("7f3a", &other)
                .unwrap_err()
                .reason
                .contains("app.example.thing")
        );
        let node = json!({ "$type": "io.github.chaoky.cipo.node", "kind": "note", "title": "x" });
        assert!(NodeRecord::read("../x", &node).is_err());
        let later = json!({ "$type": "io.github.chaoky.cipo.node", "kind": "note", "title": "x", "color": "red" });
        assert_eq!(NodeRecord::read("7f3a", &later).unwrap().title, "x");
        let unknown_kind =
            json!({ "$type": "io.github.chaoky.cipo.node", "kind": "board", "title": "x" });
        assert!(NodeRecord::read("7f3a", &unknown_kind).is_err());
    }
}
