//! Pinned nodes lead the tree, for every kind of edge, newest first, flat and apart from the rest, which doesn't
//! show them again. A pin only means something to whoever set it, so it's kept in `.local/`.

use crate::{Graph, LocalRunningState};
use serde::{Deserialize, Serialize};
use std::collections::HashSet;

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
    /// With the pinned nodes in this order, apart from the rest: the roots, the loose nodes and what's inside them
    /// are worked out without them, so a node that only a pinned one led to is a root now.
    pub fn pinned(self, order: &[&str]) -> Self {
        let every_node = self.in_order();
        let find = |id: &&str| every_node.iter().copied().find(|node| node.id == *id);
        let pinned: Vec<_> = order.iter().filter_map(find).collect();
        let left_out: HashSet<&str> = pinned.iter().map(|node| &node.id[..]).collect();
        let mut graph = self.without_nodes(&left_out);
        graph.pinned = pinned;
        graph
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::map::graph::tests::project;

    #[test]
    fn pinned_rows_lead_newest_first_apart_from_the_rest_and_a_new_one_goes_with_its_first_edit() {
        let project = project(&[("a", "b"), ("b", ""), ("c", "d"), ("d", ""), ("e", "")]);
        let mut local = LocalRunningState::default();
        local.pin("c", 1, false);
        local.pin("e", 2, true);
        local.pin("b", 3, false);
        fn ids(nodes: &[&crate::Node]) -> Vec<String> {
            nodes.iter().map(|node| node.id.clone()).collect()
        }
        let graph = Graph::new(&project, "leads to").pinned(&local.pinned());
        assert_eq!(
            ids(&graph.pinned),
            ["b", "e", "c"],
            "b leaves a, and is pinned flat"
        );
        assert!(
            graph.roots.is_empty(),
            "a leads to nothing else, and d had only c"
        );
        assert_eq!(ids(&graph.loose), ["a", "d"]);
        assert_eq!(
            graph.way_to("b", &Default::default()).map(|way| ids(&way)),
            Some(vec!["b".into()])
        );

        local.used("e");
        local.used("c");
        assert_eq!(local.pinned(), ["b", "c"], "only a new node's pin goes");
        local.pin("c", 9, true);
        assert!(!local.pins[0].new, "the user's pin stays");
        local.unpin("c");
        assert_eq!(local.pinned(), ["b"]);
    }
}
