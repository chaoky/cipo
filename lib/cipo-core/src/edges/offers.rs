//! Which nodes a new edge could lead to, or come from.

use crate::{EdgeDirection, Graph, Node, Project, map::graph::Tree};
use std::collections::{HashMap, HashSet};

/// How soon a node is offered.
#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
enum Rank {
    /// It leads to others already, by the same kind.
    Leads,
    /// It shares a source with the node.
    Sibling,
    SameLevel,
    Rest,
}

/// In the order of the tree, the nearest ones first. Without a kind, there can't be an edge already.
pub fn offers<'a>(
    project: &'a Project,
    followed: &str,
    node: &str,
    way: EdgeDirection,
    kind: Option<&str>,
) -> Vec<&'a Node> {
    let graph = Graph::new(project, followed);
    let siblings = siblings(project, followed, node);
    let levels = levels(&graph);
    let taken = taken(project, node, way, kind);
    let leads = |other: &Node| {
        let mut edges = other.edges.iter();
        way == EdgeDirection::In && edges.any(|edge| Some(&edge.kind[..]) == kind)
    };
    let rank = |other: &Node| match () {
        () if leads(other) => Rank::Leads,
        () if siblings.contains(&other.id[..]) => Rank::Sibling,
        () if levels.get(&other.id[..]) == levels.get(node) => Rank::SameLevel,
        () => Rank::Rest,
    };
    let nodes = graph.in_order().into_iter();
    let mut nodes: Vec<_> = nodes
        .filter(|other| other.id != node && !taken.contains(&other.id[..]))
        .collect();
    nodes.sort_by_cached_key(|other| rank(other));
    nodes
}

fn siblings<'a>(project: &'a Project, followed: &str, node: &str) -> HashSet<&'a str> {
    let targets = |source: &'a Node| {
        let edges = source.edges.iter();
        edges
            .filter(|edge| edge.kind == followed)
            .map(|edge| &edge.to[..])
    };
    let sources = project.nodes.iter();
    let sources = sources.filter(|source| targets(source).any(|target| target == node));
    sources.flat_map(targets).collect()
}

/// Steps from a root. Loose nodes have none, and so are on a level of their own.
fn levels<'a>(graph: &Graph<'a>) -> HashMap<&'a str, usize> {
    fn below<'a>(tree: &Tree<'a>, depth: usize) -> Vec<(&'a str, usize)> {
        let inside = tree
            .children
            .iter()
            .flat_map(|child| below(child, depth + 1));
        std::iter::once((&tree.node.id[..], depth))
            .chain(inside)
            .collect()
    }
    let trees = graph.trees(&Default::default());
    trees.iter().flat_map(|tree| below(tree, 0)).collect()
}

/// The nodes that have this edge already.
fn taken<'a>(
    project: &'a Project,
    node: &'a str,
    way: EdgeDirection,
    kind: Option<&str>,
) -> HashSet<&'a str> {
    match way {
        EdgeDirection::Out => {
            let edges = project.get(node).into_iter().flat_map(|node| &node.edges);
            let same = edges.filter(|edge| Some(&edge.kind[..]) == kind);
            same.map(|edge| &edge.to[..]).collect()
        }
        EdgeDirection::In => {
            let edges = project.incoming(node);
            let same = edges.filter(|(_, edge)| Some(&edge.kind[..]) == kind);
            same.map(|(source, _)| &source.id[..]).collect()
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::map::graph::tests::project;

    fn ids(project: &Project, node: &str, way: EdgeDirection, kind: Option<&str>) -> String {
        let nodes = offers(project, "leads to", node, way, kind);
        nodes.iter().map(|node| &node.id[..]).collect()
    }

    /// `r` leads to `a`, `b` and `c`, `s` to `b` and `d`, and `x` and `y` are loose.
    fn sample() -> Project {
        project(&[
            ("r", "a b c"),
            ("s", "b d"),
            ("a", "e y:needs"),
            ("b", ""),
            ("c", "b:needs"),
            ("d", ""),
            ("e", ""),
            ("x", ""),
            ("y", ""),
        ])
    }

    #[test]
    fn the_nearest_come_first() {
        let project = sample();
        assert_eq!(ids(&project, "a", EdgeDirection::Out, None), "bcdresxy");
        assert_eq!(
            ids(&project, "b", EdgeDirection::Out, None),
            "acdresxy",
            "two sources"
        );
        assert_eq!(ids(&project, "x", EdgeDirection::Out, None), "yraebcsd");
        assert_eq!(ids(&project, "r", EdgeDirection::Out, None), "saebcdxy");
    }

    #[test]
    fn what_has_the_edge_is_left_out() {
        let project = sample();
        let needs = Some("needs");
        assert_eq!(ids(&project, "a", EdgeDirection::Out, needs), "bcdresx");
        assert_eq!(
            ids(&project, "a", EdgeDirection::Out, Some("leads to")),
            "bcdrsxy"
        );
        // Those that need something already come first, but `c` needs this one.
        assert_eq!(ids(&project, "b", EdgeDirection::In, needs), "adresxy");
        assert_eq!(ids(&project, "y", EdgeDirection::In, needs), "cxrebsd");
    }

    #[test]
    fn a_loop_is_no_trouble() {
        let project = project(&[("a", "b"), ("b", "a c"), ("c", "")]);
        assert_eq!(
            ids(&project, "a", EdgeDirection::Out, Some("leads to")),
            "c"
        );
        assert_eq!(ids(&project, "a", EdgeDirection::In, Some("leads to")), "c");
    }
}
