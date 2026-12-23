//! Where nodes go: the rows of the tree, and the cards and lines of the map.

use crate::{Node, Project};
use std::collections::{HashMap, HashSet};

pub const CARD: (f32, f32) = (230., 72.);
/// From one level's cards to the next.
const LEVEL: f32 = 320.;
const ROW: f32 = 92.;
const MARGIN: (f32, f32) = (70., 30.);

/// Nodes whose children are hidden.
pub type Collapsed = HashSet<String>;

pub struct Row<'a> {
    pub node: &'a Node,
    pub depth: usize,
    pub children: bool,
}

pub fn tree<'a>(project: &'a Project, collapsed: &Collapsed) -> Vec<Row<'a>> {
    fn add<'a>(
        project: &'a Project,
        collapsed: &Collapsed,
        node: &'a Node,
        depth: usize,
        rows: &mut Vec<Row<'a>>,
    ) {
        rows.push(Row {
            node,
            depth,
            children: project.children(&node.id).next().is_some(),
        });
        if !collapsed.contains(&node.id) {
            for child in project.children(&node.id) {
                add(project, collapsed, child, depth + 1, rows);
            }
        }
    }
    let mut rows = vec![];
    add(project, collapsed, project.root(), 0, &mut rows);
    rows
}

/// A node on the map, at its top left corner.
#[derive(Clone, Debug, PartialEq)]
pub struct Card {
    pub id: String,
    pub x: f32,
    pub y: f32,
    /// Its children are on its left.
    pub leftward: bool,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Map {
    pub width: f32,
    pub height: f32,
    pub cards: Vec<Card>,
}

/// The root in the middle, with its branches spread over both sides. A branch stays on its side when
/// something is collapsed.
pub fn map(project: &Project, collapsed: &Collapsed) -> Map {
    let root = project.root();
    let half = leaves(project, root) / 2.;
    let mut right = 0.;
    let (mut rightward, mut leftward) = (vec![], vec![]);
    for branch in project.children(&root.id) {
        let size = leaves(project, branch);
        if right + size / 2. <= half {
            right += size;
            rightward.push(branch);
        } else {
            leftward.push(branch);
        }
    }

    let lay = |branches: &[&Node]| {
        let mut side = Side {
            project,
            collapsed,
            next: 0.,
            depth: 0,
            places: vec![],
        };
        if !collapsed.contains(&root.id) {
            for branch in branches {
                side.place(branch, 1);
            }
        }
        side
    };
    let (rightward, leftward) = (lay(&rightward), lay(&leftward));
    let tall = rightward.next.max(leftward.next).max(ROW);
    let origin = MARGIN.0 + leftward.depth as f32 * LEVEL;

    let mut cards = vec![Card {
        id: root.id.clone(),
        x: origin,
        y: MARGIN.1 + (tall - ROW) / 2.,
        leftward: false,
    }];
    for (side, is_left) in [(&rightward, false), (&leftward, true)] {
        let top = MARGIN.1 + (tall - side.next) / 2.;
        cards.extend(side.places.iter().map(|(id, depth, y)| Card {
            id: id.clone(),
            x: origin + *depth as f32 * if is_left { -LEVEL } else { LEVEL },
            y: top + y,
            leftward: is_left,
        }));
    }
    Map {
        width: (rightward.depth + leftward.depth) as f32 * LEVEL + CARD.0 + 2. * MARGIN.0,
        height: tall + 50.,
        cards,
    }
}

fn leaves(project: &Project, node: &Node) -> f32 {
    let inside: f32 = project
        .children(&node.id)
        .map(|child| leaves(project, child))
        .sum();
    inside.max(1.)
}

struct Side<'a> {
    project: &'a Project,
    collapsed: &'a Collapsed,
    /// Where the next card without children goes.
    next: f32,
    depth: usize,
    places: Vec<(String, usize, f32)>,
}

impl Side<'_> {
    /// Returns the card's height on the side. A parent is halfway between its first and last child.
    fn place(&mut self, node: &Node, depth: usize) -> f32 {
        self.depth = self.depth.max(depth);
        let mut ends: Option<(f32, f32)> = None;
        if !self.collapsed.contains(&node.id) {
            for child in self.project.children(&node.id) {
                let y = self.place(child, depth + 1);
                ends = Some((ends.map_or(y, |(first, _)| first), y));
            }
        }
        let y = match ends {
            Some((first, last)) => (first + last) / 2.,
            None => {
                self.next += ROW;
                self.next - ROW
            }
        };
        self.places.push((node.id.clone(), depth, y));
        y
    }
}

/// The map's lines as SVG path commands. Those that touch the selected node are apart, because
/// they're drawn stronger.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Lines {
    pub strong: String,
    pub strong_arrows: String,
    pub faint: String,
    pub faint_arrows: String,
}

pub fn lines(project: &Project, map: &Map, selected: Option<&str>) -> Lines {
    use std::fmt::Write;
    let cards: HashMap<&str, &Card> = map.cards.iter().map(|c| (&c.id[..], c)).collect();
    let mut lines = Lines::default();
    for node in &project.nodes {
        let Some(parent) = node.parent.as_deref() else {
            continue;
        };
        let (Some(a), Some(b)) = (cards.get(parent), cards.get(&node.id[..])) else {
            continue;
        };
        let near = selected.is_none_or(|s| s == parent || s == node.id);
        let (path, arrows) = if near {
            (&mut lines.strong, &mut lines.strong_arrows)
        } else {
            (&mut lines.faint, &mut lines.faint_arrows)
        };
        let (from_y, to_y) = (a.y + CARD.1 / 2., b.y + CARD.1 / 2.);
        // The line stops short of the card, behind its arrow.
        let (from, to, tip, back) = if b.leftward {
            (a.x, b.x + CARD.0 + 9., b.x + CARD.0 + 1., 10.)
        } else {
            (a.x + CARD.0, b.x - 9., b.x - 1., -10.)
        };
        let middle = (from + to) / 2.;
        let _ = write!(
            path,
            "M{from} {from_y}C{middle} {from_y} {middle} {to_y} {to} {to_y}"
        );
        let base = tip + back;
        let _ = write!(
            arrows,
            "M{tip} {to_y}L{base} {} L{base} {}Z",
            to_y - 5.,
            to_y + 5.
        );
    }
    lines
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::Kind;
    use std::path::PathBuf;

    fn project(nodes: &[(&str, &str)]) -> Project {
        let node = |id: &str, parent: &str| Node {
            id: id.into(),
            kind: Kind::Note,
            title: id.into(),
            parent: (!parent.is_empty()).then(|| parent.into()),
            dir: None,
            order: 0,
            summary: None,
            version: 1,
            edges: vec![],
            body: String::new(),
        };
        Project {
            folder: PathBuf::new(),
            nodes: nodes.iter().map(|(id, parent)| node(id, parent)).collect(),
        }
    }

    fn sample() -> Project {
        project(&[
            ("root", ""),
            ("a", "root"),
            ("a1", "a"),
            ("a2", "a"),
            ("b", "root"),
            ("c", "root"),
        ])
    }

    #[test]
    fn the_tree_hides_what_is_collapsed() {
        let project = sample();
        let show = |collapsed: &[&str]| {
            let collapsed = collapsed.iter().map(|s| s.to_string()).collect();
            tree(&project, &collapsed)
                .iter()
                .map(|r| format!("{}{}", r.depth, r.node.id))
                .collect::<Vec<_>>()
        };
        assert_eq!(show(&[]), ["0root", "1a", "2a1", "2a2", "1b", "1c"]);
        assert_eq!(show(&["a"]), ["0root", "1a", "1b", "1c"]);
    }

    #[test]
    fn branches_go_on_both_sides_without_overlap() {
        let project = sample();
        let map = map(&project, &Collapsed::new());
        let card = |id: &str| map.cards.iter().find(|c| c.id == id).unwrap();
        assert!(card("a").x > card("root").x && !card("a").leftward);
        assert!(card("c").x < card("root").x && card("c").leftward);
        assert_eq!(card("a").y, (card("a1").y + card("a2").y) / 2.);
        for (i, a) in map.cards.iter().enumerate() {
            assert!(a.x >= 0. && a.x + CARD.0 <= map.width);
            assert!(a.y >= 0. && a.y + CARD.1 <= map.height);
            for b in &map.cards[i + 1..] {
                let apart = (a.x - b.x).abs() >= CARD.0 || (a.y - b.y).abs() >= CARD.1;
                assert!(apart, "{} is over {}", a.id, b.id);
            }
        }
    }

    #[test]
    fn collapsing_keeps_a_branch_on_its_side() {
        let project = sample();
        let side = |collapsed: &[&str]| {
            let collapsed = collapsed.iter().map(|s| s.to_string()).collect();
            map(&project, &collapsed)
                .cards
                .into_iter()
                .filter(|c| c.id != "a1" && c.id != "a2")
                .map(|c| (c.id, c.leftward))
                .collect::<HashMap<_, _>>()
        };
        assert_eq!(side(&[]), side(&["a"]));
    }

    #[test]
    fn a_selected_node_has_its_own_lines_stand_out() {
        let project = sample();
        let map = map(&project, &Collapsed::new());
        let count = |s: &str| s.matches('M').count();
        let all = lines(&project, &map, None);
        assert_eq!((count(&all.strong), count(&all.faint)), (5, 0));
        let a = lines(&project, &map, Some("a"));
        assert_eq!((count(&a.strong), count(&a.faint)), (3, 2));
    }
}
