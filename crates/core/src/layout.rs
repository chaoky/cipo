//! Where nodes go: the rows of the tree, and the cards and lines of the map.

use crate::{Node, Project};
use std::{
    collections::{HashMap, HashSet},
    iter,
};

pub struct Size {
    pub width: f32,
    pub height: f32,
}

pub const CARD: Size = Size {
    width: 230.,
    height: 72.,
};
/// From one level's cards to the next.
const LEVEL: f32 = 320.;
/// From one card to the one below.
const ROW: f32 = 92.;
/// Around the whole map.
const MARGIN: Size = Size {
    width: 70.,
    height: 30.,
};

/// Nodes whose children are hidden.
pub type Collapsed = HashSet<String>;

pub struct Row<'a> {
    pub node: &'a Node,
    pub depth: usize,
}

pub fn tree<'a>(project: &'a Project, collapsed: &Collapsed) -> Vec<Row<'a>> {
    rows_from(project, collapsed, project.root(), 0)
}

fn rows_from<'a>(
    project: &'a Project,
    collapsed: &Collapsed,
    node: &'a Node,
    depth: usize,
) -> Vec<Row<'a>> {
    let below = shown_children(project, collapsed, node)
        .flat_map(|child| rows_from(project, collapsed, child, depth + 1));
    iter::once(Row { node, depth }).chain(below).collect()
}

fn shown_children<'a>(
    project: &'a Project,
    collapsed: &Collapsed,
    node: &'a Node,
) -> impl Iterator<Item = &'a Node> {
    let hidden = collapsed.contains(&node.id);
    project.children(&node.id).filter(move |_| !hidden)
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
    let (right, left) = sides(project);
    let right = Stack::side(project, collapsed, right);
    let left = Stack::side(project, collapsed, left);

    let tall = right.height.max(left.height).max(ROW);
    let origin = MARGIN.width + left.depth() as f32 * LEVEL;
    let root = Card {
        id: project.root().id.clone(),
        x: origin,
        y: MARGIN.height + (tall - ROW) / 2.,
        leftward: false,
    };
    Map {
        width: (right.depth() + left.depth()) as f32 * LEVEL + CARD.width + 2. * MARGIN.width,
        height: tall + ROW - CARD.height + MARGIN.height,
        cards: iter::once(root)
            .chain(right.cards(origin, tall, false))
            .chain(left.cards(origin, tall, true))
            .collect(),
    }
}

/// The root's branches, on the right until that has half of the height. Counts what's collapsed too,
/// so that opening and closing moves nothing across.
fn sides(project: &Project) -> (Vec<&Node>, Vec<&Node>) {
    let half = leaves(project, project.root()) / 2.;
    let mut used = 0.;
    project.children(&project.root().id).partition(|branch| {
        let size = leaves(project, branch);
        let fits = used + size / 2. <= half;
        if fits {
            used += size;
        }
        fits
    })
}

/// How many rows a node needs with everything open.
fn leaves(project: &Project, node: &Node) -> f32 {
    let inside: f32 = project
        .children(&node.id)
        .map(|child| leaves(project, child))
        .sum();
    inside.max(1.)
}

/// Nodes above each other, before the map has a size to centre them in.
#[derive(Default)]
struct Stack<'a> {
    height: f32,
    places: Vec<Place<'a>>,
}

struct Place<'a> {
    node: &'a Node,
    /// Steps from the root.
    depth: usize,
    y: f32,
}

impl<'a> Stack<'a> {
    /// The branches on one side of the root.
    fn side(project: &'a Project, collapsed: &Collapsed, branches: Vec<&'a Node>) -> Self {
        let open = !collapsed.contains(&project.root().id);
        let shown = branches.into_iter().filter(|_| open);
        Self::of(shown.map(|node| Self::branch(project, collapsed, node)))
    }

    /// Each one below the last.
    fn of(stacks: impl Iterator<Item = Self>) -> Self {
        stacks.fold(Self::default(), |above, below| {
            let moved = below.places.into_iter().map(|place| Place {
                y: place.y + above.height,
                ..place
            });
            Self {
                places: above.places.into_iter().chain(moved).collect(),
                height: above.height + below.height,
            }
        })
    }

    /// A node with what's inside it. A parent is halfway between its first and last child.
    fn branch(project: &'a Project, collapsed: &Collapsed, node: &'a Node) -> Self {
        let inside = Self::of(
            shown_children(project, collapsed, node)
                .map(|child| Self::branch(project, collapsed, child)),
        );
        let children: Vec<_> = inside.places.iter().filter(|p| p.depth == 1).collect();
        let y = match children[..] {
            [first, .., last] => (first.y + last.y) / 2.,
            [only] => only.y,
            [] => 0.,
        };
        let own = Place { node, depth: 1, y };
        let deeper = inside.places.into_iter().map(|place| Place {
            depth: place.depth + 1,
            ..place
        });
        Self {
            height: inside.height.max(ROW),
            places: iter::once(own).chain(deeper).collect(),
        }
    }

    fn depth(&self) -> usize {
        self.places.iter().map(|p| p.depth).max().unwrap_or(0)
    }

    /// On one side of the root's `origin`, in the middle of the map's height.
    fn cards(self, origin: f32, tall: f32, leftward: bool) -> impl Iterator<Item = Card> {
        let level = if leftward { -LEVEL } else { LEVEL };
        let top = MARGIN.height + (tall - self.height) / 2.;
        self.places.into_iter().map(move |place| Card {
            id: place.node.id.clone(),
            x: origin + place.depth as f32 * level,
            y: top + place.y,
            leftward,
        })
    }
}

/// The map's lines as SVG path commands. Those that touch the selected node are apart, because
/// they're drawn stronger.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Lines {
    pub strong: Paths,
    pub faint: Paths,
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Paths {
    pub lines: String,
    pub arrows: String,
}

pub fn lines(project: &Project, map: &Map, selected: Option<&str>) -> Lines {
    let cards: HashMap<&str, &Card> = map.cards.iter().map(|c| (&c.id[..], c)).collect();
    let (strong, faint): (Vec<_>, Vec<_>) = project
        .nodes
        .iter()
        .filter_map(|node| {
            let parent = cards.get(node.parent.as_deref()?)?;
            Some((*parent, *cards.get(&node.id[..])?))
        })
        .partition(|(from, to)| selected.is_none_or(|s| s == from.id || s == to.id));
    Lines {
        strong: Paths::between(&strong),
        faint: Paths::between(&faint),
    }
}

impl Paths {
    fn between(pairs: &[(&Card, &Card)]) -> Self {
        Self {
            lines: pairs.iter().map(|(from, to)| curve(from, to)).collect(),
            arrows: pairs.iter().map(|(_, to)| arrow(to)).collect(),
        }
    }
}

/// How far the arrow's tip and the line's end stay off the card.
const TIP: f32 = 1.;
const LINE_END: f32 = 9.;
const ARROW_LENGTH: f32 = 10.;
const ARROW_HALF: f32 = 5.;

fn curve(from: &Card, to: &Card) -> String {
    let start = if to.leftward {
        from.x
    } else {
        from.x + CARD.width
    };
    let (end, middle) = (before(to, LINE_END), (start + before(to, LINE_END)) / 2.);
    let (y1, y2) = (centre(from), centre(to));
    format!("M{start} {y1}C{middle} {y1} {middle} {y2} {end} {y2}")
}

fn arrow(to: &Card) -> String {
    let (tip, base, y) = (before(to, TIP), before(to, TIP + ARROW_LENGTH), centre(to));
    format!(
        "M{tip} {y}L{base} {}L{base} {}Z",
        y - ARROW_HALF,
        y + ARROW_HALF
    )
}

/// This far from the side where a card's line arrives.
fn before(card: &Card, distance: f32) -> f32 {
    if card.leftward {
        card.x + CARD.width + distance
    } else {
        card.x - distance
    }
}

fn centre(card: &Card) -> f32 {
    card.y + CARD.height / 2.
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
            assert!(a.x >= 0. && a.x + CARD.width <= map.width);
            assert!(a.y >= 0. && a.y + CARD.height <= map.height);
            for b in &map.cards[i + 1..] {
                let apart = (a.x - b.x).abs() >= CARD.width || (a.y - b.y).abs() >= CARD.height;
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
        assert_eq!((count(&all.strong.lines), count(&all.faint.lines)), (5, 0));
        let a = lines(&project, &map, Some("a"));
        assert_eq!((count(&a.strong.lines), count(&a.faint.lines)), (3, 2));
    }
}
