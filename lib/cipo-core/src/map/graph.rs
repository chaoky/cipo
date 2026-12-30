//! The nodes as one kind of edge connects them. Each kind has roots of its own.

use crate::{Node, Project};
use std::collections::{HashMap, HashSet, VecDeque};

/// Nodes that don't show what's inside them.
pub type Collapsed = HashSet<String>;

pub struct Graph<'a> {
    targets: HashMap<&'a str, Vec<&'a Node>>,
    /// Where to start so as to reach every node with an edge.
    pub roots: Vec<&'a Node>,
    /// Nodes without an edge of this kind.
    pub loose: Vec<&'a Node>,
    /// Pinned nodes, newest first, which the tree shows flat above everything else. They're left out of the
    /// roots, the loose nodes and every other node's targets, so nothing else shows them.
    pub pinned: Vec<&'a Node>,
}

/// A node with the nodes placed under it.
pub(crate) struct Tree<'a> {
    pub node: &'a Node,
    pub children: Vec<Tree<'a>>,
}

impl<'a> Graph<'a> {
    /// Of the nodes that aren't archived.
    pub fn new(project: &'a Project, kind: &str) -> Self {
        let targets = |node| targets(project, node, kind, |to| project.get(to));
        Self::of(project.nodes.iter().collect(), targets)
    }

    /// Of the archived nodes, and of the others that an edge ties to one of them.
    pub fn archive(project: &'a Project, kind: &str) -> Self {
        let archived: HashSet<_> = project.archived.iter().map(|node| &node.id[..]).collect();
        let targets = |node: &'a Node| {
            let from_archive = archived.contains(&node.id[..]);
            let is_shown = |to: &str| from_archive || archived.contains(to);
            targets(project, node, kind, |to| {
                project.node(to).filter(|_| is_shown(to))
            })
        };
        let graph = Self::of(project.all().collect(), targets);
        let is_archived = |node: &&Node| archived.contains(&node.id[..]);
        let loose = graph.loose.iter().copied().filter(is_archived).collect();
        Self { loose, ..graph }
    }

    fn of(nodes: Vec<&'a Node>, targets: impl Fn(&'a Node) -> Vec<&'a Node>) -> Self {
        let own = nodes.iter().map(|node| (&node.id[..], targets(node)));
        let targets: HashMap<_, _> = own.filter(|(_, targets)| !targets.is_empty()).collect();
        let entered: HashSet<_> = targets.values().flatten().map(|n| &n.id[..]).collect();
        let (tied, loose) = nodes
            .into_iter()
            .partition(|n| targets.contains_key(&n.id[..]) || entered.contains(&n.id[..]));
        let mut graph = Self {
            targets,
            roots: vec![],
            loose,
            pinned: vec![],
        };
        graph.roots = graph.starts(tied, &entered);
        graph
    }

    /// The same nodes without some of them, and without the edges that lead to those.
    pub(crate) fn without_nodes(self, left_out: &HashSet<&str>) -> Self {
        let kept = self
            .in_order()
            .into_iter()
            .filter(|node| !left_out.contains(&node.id[..]));
        let all_targets = self.targets;
        let targets = |node: &'a Node| {
            let own = all_targets.get(&node.id[..]).into_iter().flatten();
            own.copied()
                .filter(|target| !left_out.contains(&target.id[..]))
                .collect()
        };
        Self::of(kept.collect(), targets)
    }

    /// The nodes that no edge leads to. Where edges only go round, the first node of the loop.
    fn starts(&self, tied: Vec<&'a Node>, entered: &HashSet<&str>) -> Vec<&'a Node> {
        let (looped, free): (Vec<_>, Vec<_>) = tied
            .into_iter()
            .partition(|node| entered.contains(&node.id[..]));
        let mut reached = HashSet::new();
        free.into_iter()
            .chain(looped)
            .filter(|node| {
                let is_new = !reached.contains(&node.id[..]);
                if is_new {
                    self.reach(node, &mut reached);
                }
                is_new
            })
            .collect()
    }

    fn reach(&self, from: &'a Node, reached: &mut HashSet<&'a str>) {
        if reached.insert(&from.id) {
            self.targets(from)
                .iter()
                .for_each(|node| self.reach(node, reached));
        }
    }

    /// Where a node's edges go, in the order they're in its file.
    pub(crate) fn targets(&self, node: &Node) -> &[&'a Node] {
        self.targets.get(&node.id[..]).map_or(&[], Vec::as_slice)
    }

    pub(crate) fn open_targets(&self, node: &Node, collapsed: &Collapsed) -> &[&'a Node] {
        if collapsed.contains(&node.id) {
            &[]
        } else {
            self.targets(node)
        }
    }

    /// Everything a node leads to, at any distance.
    pub fn inside(&self, node: &'a Node) -> HashSet<&'a str> {
        let mut reached = HashSet::new();
        self.reach(node, &mut reached);
        reached.remove(&node.id[..]);
        reached
    }

    /// A tree for each root, with every node in one place only: the first that leads to it.
    pub(crate) fn trees(&self, collapsed: &Collapsed) -> Vec<Tree<'a>> {
        let mut placed = self.roots.iter().map(|root| &root.id[..]).collect();
        self.roots
            .iter()
            .map(|root| self.tree(root, collapsed, &mut placed))
            .collect()
    }

    fn tree(
        &self,
        node: &'a Node,
        collapsed: &Collapsed,
        placed: &mut HashSet<&'a str>,
    ) -> Tree<'a> {
        // All of them at once, so that a node stays next to its siblings.
        let own: Vec<_> = self
            .open_targets(node, collapsed)
            .iter()
            .filter(|target| placed.insert(&target.id))
            .collect();
        let children = own
            .into_iter()
            .map(|child| self.tree(child, collapsed, placed))
            .collect();
        Tree { node, children }
    }

    /// Every node once, from top to bottom.
    pub fn in_order(&self) -> Vec<&'a Node> {
        let trees = self.trees(&Collapsed::new());
        let mut nodes = self.pinned.clone();
        nodes.extend(trees.iter().flat_map(Tree::nodes));
        nodes.extend(&self.loose);
        nodes
    }

    /// The nodes on the shortest way from a root to a node, without going through collapsed ones.
    pub fn way_to(&self, id: &str, collapsed: &Collapsed) -> Option<Vec<&'a Node>> {
        if let Some(pinned) = self.pinned.iter().find(|node| node.id == id) {
            return Some(vec![*pinned]);
        }
        let mut ways: VecDeque<_> = self.roots.iter().map(|root| vec![*root]).collect();
        let mut seen: HashSet<_> = self.roots.iter().map(|root| &root.id[..]).collect();
        while let Some(way) = ways.pop_front() {
            let last = way[way.len() - 1];
            if last.id == id {
                return Some(way);
            }
            let next = self.open_targets(last, collapsed).iter();
            ways.extend(
                next.filter(|node| seen.insert(&node.id))
                    .map(|node| [&way[..], &[*node]].concat()),
            );
        }
        None
    }
}

impl<'a> Tree<'a> {
    fn nodes(&self) -> Vec<&'a Node> {
        let below = self.children.iter().flat_map(Self::nodes);
        std::iter::once(self.node).chain(below).collect()
    }
}

fn targets<'a>(
    project: &'a Project,
    node: &'a Node,
    kind: &str,
    find: impl Fn(&'a str) -> Option<&'a Node>,
) -> Vec<&'a Node> {
    project
        .edges_of(node)
        .filter(|edge| edge.kind == kind)
        .filter_map(|edge| find(&edge.to))
        .collect()
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;
    use crate::{Edge, Kind, Settings};
    use std::path::PathBuf;

    /// Nodes named by letters, and where their edges go. A word after `:` is another kind.
    pub(crate) fn project(nodes: &[(&str, &str)]) -> Project {
        let edges = |targets: &str| {
            let edge = |target: &str| {
                let (to, kind) = target.split_once(':').unwrap_or((target, "leads to"));
                Edge {
                    to: to.into(),
                    kind: kind.into(),
                }
            };
            targets.split_whitespace().map(edge).collect()
        };
        let node = |(id, targets): &(&str, &str)| Node {
            id: id.to_string(),
            kind: Kind::Note,
            title: id.to_string(),
            dir: None,
            version: 1,
            edges: edges(targets),
            body: String::new(),
        };
        Project {
            folder: PathBuf::new(),
            settings: Settings::default(),
            settings_problem: None,
            broken: vec![],
            archived: vec![],
            nodes: nodes.iter().map(node).collect(),
        }
    }

    fn ids<'a>(nodes: impl IntoIterator<Item = &'a &'a Node>) -> String {
        nodes.into_iter().map(|node| &node.id[..]).collect()
    }

    #[test]
    fn each_kind_has_its_own_roots() {
        let project = project(&[("a", "b c"), ("b", ""), ("c", "a:needs"), ("d", "b")]);
        let leads = Graph::new(&project, "leads to");
        assert_eq!(
            (ids(&leads.roots), ids(&leads.loose)),
            ("ad".into(), "".into())
        );
        let needs = Graph::new(&project, "needs");
        assert_eq!(
            (ids(&needs.roots), ids(&needs.loose)),
            ("c".into(), "bd".into())
        );
        let nothing = Graph::new(&project, "blocks");
        assert_eq!(ids(&nothing.loose), "abcd");
    }

    #[test]
    fn the_archive_shows_other_nodes_only_next_to_an_archived_one() {
        let mut project = project(&[
            ("a", "b c"),
            ("b", "x"),
            ("c", ""),
            ("x", "y d"),
            ("y", ""),
            ("z", ""),
            ("d", "c"),
        ]);
        let is_archived = |node: &mut Node| ["x", "y", "z"].contains(&&node.id[..]);
        project.archived = project.nodes.extract_if(.., is_archived).collect();
        let archive = Graph::archive(&project, "leads to");
        assert_eq!(ids(&archive.in_order()), "bxydz");
        assert_eq!(ids(&archive.loose), "z");
        assert_eq!(ids(&Graph::new(&project, "leads to").in_order()), "abcd");
        // Archiving and restoring stay on their side.
        let along = |id: &str| ids(&project.with_inside(project.node(id).unwrap(), "leads to"));
        assert_eq!((along("a"), along("x")), ("abc".into(), "xy".into()));
    }

    #[test]
    fn a_loop_starts_at_its_first_node() {
        let project = project(&[("a", "b"), ("b", "a"), ("c", "d"), ("d", "e"), ("e", "d")]);
        let graph = Graph::new(&project, "leads to");
        assert_eq!(ids(&graph.roots), "ca");
        assert_eq!(ids(&graph.in_order()), "cdeab");
        assert_eq!(graph.inside(&project.nodes[0]), ["b"].into());
    }

    #[test]
    fn a_node_with_two_sources_has_one_place_and_two_ways() {
        let project = project(&[("a", "c"), ("b", "c"), ("c", "d"), ("d", "")]);
        let graph = Graph::new(&project, "leads to");
        assert_eq!(ids(&graph.in_order()), "acdb");
        let way = |collapsed: &[&str]| {
            let collapsed = collapsed.iter().map(|id| id.to_string()).collect();
            graph.way_to("d", &collapsed).map(|way| ids(&way))
        };
        assert_eq!(way(&[]).as_deref(), Some("acd"));
        assert_eq!(way(&["a"]).as_deref(), Some("bcd"));
        assert_eq!(way(&["a", "b"]), None);
    }
}
