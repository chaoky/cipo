//! Pinned nodes lead the tree, for every kind of edge, newest first. Only the order of rows changes. A pin
//! only means something to whoever set it, so it's kept in `.local/`.

use crate::{Graph, LocalRunningState, Node};
use serde::{Deserialize, Serialize};

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Pin {
    pub node: String,
    /// When it was set, in seconds since 1970.
    pub at: u64,
    /// It came with `New node`, and goes with the node's first edit: its text, a message or a command.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub new: bool,
}

impl LocalRunningState {
    /// Pins a node, or keeps the pin it has. One that the user sets stays until removed.
    pub fn pin(&mut self, node: &str, at: u64, new: bool) {
        match self.pins.iter_mut().find(|pin| pin.node == node) {
            Some(pin) => pin.new &= new,
            None => self.pins.push(Pin {
                node: node.into(),
                at,
                new,
            }),
        }
    }

    pub fn unpin(&mut self, node: &str) {
        self.pins.retain(|pin| pin.node != node);
    }

    /// The node has been used, so a pin that only came with `New node` has done its job.
    pub fn used(&mut self, node: &str) {
        self.pins.retain(|pin| pin.node != node || !pin.new);
    }

    /// Its pin only came with `New node`.
    pub fn is_new_pin(&self, node: &str) -> bool {
        self.pins.iter().any(|pin| pin.node == node && pin.new)
    }

    pub fn is_pinned(&self, node: &str) -> bool {
        self.pins.iter().any(|pin| pin.node == node)
    }

    /// Newest first.
    pub fn pinned(&self) -> Vec<&str> {
        let mut pins: Vec<_> = self.pins.iter().collect();
        pins.sort_by_key(|pin| std::cmp::Reverse(pin.at));
        pins.into_iter().map(|pin| &pin.node[..]).collect()
    }
}

impl<'a> Graph<'a> {
    /// With pinned top-level nodes first, in this order, and everything inside them. A pinned node inside
    /// another keeps its place, so nothing looks incomplete. A pinned node without edges goes up too.
    pub fn pinned(mut self, order: &[&str]) -> Self {
        let place = |node: &&Node| order.iter().position(|id| *id == node.id);
        let (mut up, rest): (Vec<_>, Vec<_>) =
            self.roots.into_iter().partition(|n| place(n).is_some());
        let (loose_up, loose): (Vec<_>, Vec<_>) =
            self.loose.into_iter().partition(|n| place(n).is_some());
        up.extend(loose_up);
        up.sort_by_key(|node| place(node));
        self.roots = up.into_iter().chain(rest).collect();
        self.loose = loose;
        self
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::map::graph::tests::project;

    #[test]
    fn pinned_rows_lead_newest_first_and_a_new_one_goes_with_its_first_edit() {
        let project = project(&[("a", "b"), ("b", ""), ("c", "d"), ("d", ""), ("e", "")]);
        let mut local = LocalRunningState::default();
        local.pin("c", 1, false);
        local.pin("e", 2, true);
        local.pin("b", 3, false);
        fn ids(graph: &Graph) -> (Vec<String>, Vec<String>) {
            let all = |nodes: &[&Node]| nodes.iter().map(|node| node.id.clone()).collect();
            (all(&graph.roots), all(&graph.loose))
        }
        let graph = Graph::new(&project, "leads to").pinned(&local.pinned());
        assert_eq!(ids(&graph).0, ["e", "c", "a"], "b is inside a");
        assert!(ids(&graph).1.is_empty());

        local.used("e");
        local.used("c");
        assert_eq!(local.pinned(), ["b", "c"], "only a new node's pin goes");
        local.pin("c", 9, true);
        assert!(!local.pins[0].new, "the user's pin stays");
        local.unpin("c");
        assert_eq!(local.pinned(), ["b"]);
    }
}
