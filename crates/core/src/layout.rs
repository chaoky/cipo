//! Where nodes go: the rows of the tree, and the cards and lines of the map.

use crate::{Collapsed, Graph, Node, Tree};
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
/// Extra space between one tree and the next.
const GAP: f32 = 36.;
/// From one loose card to the one beside it, and how many fit in a row at least.
const COLUMN: f32 = 250.;
const COLUMNS: usize = 4;

pub struct Row<'a> {
    pub node: &'a Node,
    pub depth: usize,
    /// The IDs from the root to it. A node can have several rows.
    pub key: String,
}

/// A node has a row under each node that leads to it. A loop stops where it meets itself.
pub fn rows<'a>(graph: &Graph<'a>, collapsed: &Collapsed) -> Vec<Row<'a>> {
    let roots = graph.roots.iter();
    roots
        .flat_map(|root| rows_from(graph, collapsed, &[*root]))
        .collect()
}

/// Those without an edge of the kind, which are listed below the tree.
pub fn loose_rows<'a>(graph: &Graph<'a>) -> Vec<Row<'a>> {
    let row = |node: &&'a Node| Row {
        node,
        depth: 0,
        key: node.id.clone(),
    };
    graph.loose.iter().map(row).collect()
}

/// `way` is the nodes from a root to this one.
fn rows_from<'a>(graph: &Graph<'a>, collapsed: &Collapsed, way: &[&'a Node]) -> Vec<Row<'a>> {
    let node = way[way.len() - 1];
    let depth = way.len() - 1;
    let below = graph
        .open_targets(node, collapsed)
        .iter()
        .filter(|target| !way.iter().any(|passed| passed.id == target.id))
        .flat_map(|target| rows_from(graph, collapsed, &[way, &[*target]].concat()));
    let ids: Vec<_> = way.iter().map(|node| &node.id[..]).collect();
    let key = ids.join("/");
    iter::once(Row { node, depth, key }).chain(below).collect()
}

/// A node on the map, at its top left corner.
#[derive(Clone, Debug, PartialEq)]
pub struct Card {
    pub id: String,
    pub x: f32,
    pub y: f32,
    /// What's inside it is on its left.
    pub leftward: bool,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Map {
    pub width: f32,
    pub height: f32,
    pub cards: Vec<Card>,
}

/// The trees below each other with their roots in one column, and the loose nodes in rows below
/// them.
pub fn map(graph: &Graph, collapsed: &Collapsed) -> Map {
    let forest = Forest::new(graph, collapsed);
    let loose = Grid::new(graph.loose.len(), forest.width());
    let width = forest.width().max(loose.width());
    let gap = if graph.roots.is_empty() || graph.loose.is_empty() {
        0.
    } else {
        GAP
    };
    let below = forest.height() + gap;
    let middle = |own: f32| MARGIN.width + (width - own) / 2.;
    let mut cards = loose.cards(&graph.loose, middle(loose.width()), MARGIN.height + below);
    let left = middle(forest.width());
    cards.extend(forest.cards(left));
    Map {
        width: width + 2. * MARGIN.width,
        height: below + loose.height() + ROW - CARD.height + MARGIN.height,
        cards,
    }
}

/// Every tree, before the map has a size to place them in.
struct Forest<'a> {
    trees: Vec<TwoSided<'a>>,
}

/// A root with what's inside it spread over both sides.
struct TwoSided<'a> {
    root: &'a Node,
    left: Stack<'a>,
    right: Stack<'a>,
}

impl<'a> Forest<'a> {
    fn new(graph: &Graph<'a>, collapsed: &Collapsed) -> Self {
        // The sides come from the trees with everything open, so that opening and closing moves
        // nothing across.
        let open = graph.trees(&Collapsed::new());
        let shown = graph.trees(collapsed);
        let trees = open.iter().zip(shown);
        Self {
            trees: trees
                .map(|(open, shown)| TwoSided::new(shown, &right_side(open)))
                .collect(),
        }
    }

    /// Levels on the widest left side, and on the widest right side.
    fn depths(&self) -> (f32, f32) {
        let widest = |side: fn(&TwoSided<'a>) -> usize| self.trees.iter().map(side).max();
        let left = widest(|tree| tree.left.depth()).unwrap_or(0);
        let right = widest(|tree| tree.right.depth()).unwrap_or(0);
        (left as f32, right as f32)
    }

    fn width(&self) -> f32 {
        if self.trees.is_empty() {
            return 0.;
        }
        let (left, right) = self.depths();
        (left + right) * LEVEL + CARD.width
    }

    fn height(&self) -> f32 {
        let gaps = self.trees.len().saturating_sub(1) as f32 * GAP;
        self.trees.iter().map(TwoSided::height).sum::<f32>() + gaps
    }

    fn cards(self, left: f32) -> Vec<Card> {
        let origin = left + self.depths().0 * LEVEL;
        let mut top = MARGIN.height;
        self.trees
            .into_iter()
            .flat_map(|tree| {
                let start = top;
                top += tree.height() + GAP;
                tree.cards(origin, start)
            })
            .collect()
    }
}

/// The children of a root on its right side: the first ones, until they have half of the height.
fn right_side<'a>(tree: &Tree<'a>) -> HashSet<&'a str> {
    let half = leaves(tree) / 2.;
    let mut used = 0.;
    let mut right = HashSet::new();
    for child in &tree.children {
        let size = leaves(child);
        if used + size / 2. <= half {
            used += size;
            right.insert(&child.node.id[..]);
        }
    }
    right
}

/// How many rows a tree needs.
fn leaves(tree: &Tree) -> f32 {
    tree.children.iter().map(leaves).sum::<f32>().max(1.)
}

impl<'a> TwoSided<'a> {
    fn new(tree: Tree<'a>, right: &HashSet<&str>) -> Self {
        let (right, left): (Vec<_>, Vec<_>) = tree
            .children
            .into_iter()
            .partition(|child| right.contains(&child.node.id[..]));
        Self {
            root: tree.node,
            left: Stack::of(left),
            right: Stack::of(right),
        }
    }

    fn height(&self) -> f32 {
        self.left.height.max(self.right.height).max(ROW)
    }

    /// `origin` is where the root's column starts.
    fn cards(self, origin: f32, top: f32) -> Vec<Card> {
        let tall = self.height();
        let root = Card {
            id: self.root.id.clone(),
            x: origin,
            y: top + (tall - ROW) / 2.,
            leftward: false,
        };
        let middle = |own: f32| top + (tall - own) / 2.;
        let (left, right) = (middle(self.left.height), middle(self.right.height));
        iter::once(root)
            .chain(self.right.cards(origin, right, false))
            .chain(self.left.cards(origin, left, true))
            .collect()
    }
}

/// Trees above each other, on one side of a root.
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
    /// Each one below the last.
    fn of(trees: Vec<Tree<'a>>) -> Self {
        let stacks = trees.into_iter().map(Self::tree);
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

    /// A node is halfway between the first and the last of its children.
    fn tree(tree: Tree<'a>) -> Self {
        let inside = Self::of(tree.children);
        let children: Vec<_> = inside.places.iter().filter(|p| p.depth == 1).collect();
        let y = match children[..] {
            [first, .., last] => (first.y + last.y) / 2.,
            [only] => only.y,
            [] => 0.,
        };
        let own = Place {
            node: tree.node,
            depth: 1,
            y,
        };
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

    fn cards(self, origin: f32, top: f32, leftward: bool) -> impl Iterator<Item = Card> {
        let level = if leftward { -LEVEL } else { LEVEL };
        self.places.into_iter().map(move |place| Card {
            id: place.node.id.clone(),
            x: origin + place.depth as f32 * level,
            y: top + place.y,
            leftward,
        })
    }
}

/// Rows of loose cards.
struct Grid {
    count: usize,
    columns: usize,
}

impl Grid {
    /// About as wide as what's above it.
    fn new(count: usize, width: f32) -> Self {
        let fit = ((width + COLUMN - CARD.width) / COLUMN) as usize;
        Self {
            count,
            columns: fit.max(COLUMNS).min(count.max(1)),
        }
    }

    fn width(&self) -> f32 {
        match self.count {
            0 => 0.,
            _ => (self.columns - 1) as f32 * COLUMN + CARD.width,
        }
    }

    fn height(&self) -> f32 {
        self.count.div_ceil(self.columns) as f32 * ROW
    }

    fn cards(&self, nodes: &[&Node], left: f32, top: f32) -> Vec<Card> {
        let place = |(at, node): (usize, &&Node)| Card {
            id: node.id.clone(),
            x: left + (at % self.columns) as f32 * COLUMN,
            y: top + (at / self.columns) as f32 * ROW,
            leftward: false,
        };
        nodes.iter().enumerate().map(place).collect()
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

/// Every edge between two cards, except those that a collapsed node hides.
pub fn lines(graph: &Graph, map: &Map, collapsed: &Collapsed, selected: Option<&str>) -> Lines {
    let cards: HashMap<&str, &Card> = map.cards.iter().map(|c| (&c.id[..], c)).collect();
    let (strong, faint): (Vec<_>, Vec<_>) = graph
        .in_order()
        .into_iter()
        .flat_map(|node| {
            let targets = graph.open_targets(node, collapsed).iter();
            targets.map(move |target| (&node.id[..], &target.id[..]))
        })
        .filter_map(|(from, to)| Some((*cards.get(from)?, *cards.get(to)?)))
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
            arrows: pairs.iter().map(|(from, to)| arrow(from, to)).collect(),
        }
    }
}

/// How far the arrow's tip and the line's end stay off the card.
const TIP: f32 = 1.;
const LINE_END: f32 = 9.;
const ARROW_LENGTH: f32 = 10.;
const ARROW_HALF: f32 = 5.;

/// How far a line between two cards of one column swings out.
const SWING: f32 = 50.;

#[derive(Clone, Copy)]
enum Side {
    Left,
    Right,
}

/// The sides where a line leaves the first card and arrives at the second.
fn sides(from: &Card, to: &Card) -> (Side, Side) {
    if to.x > from.x {
        (Side::Right, Side::Left)
    } else if to.x < from.x {
        (Side::Left, Side::Right)
    } else {
        (Side::Right, Side::Right)
    }
}

fn curve(from: &Card, to: &Card) -> String {
    let (leaves, arrives) = sides(from, to);
    let (start, end) = (beside(from, leaves, 0.), beside(to, arrives, LINE_END));
    let middle = match (leaves, arrives) {
        (Side::Right, Side::Right) => end + SWING,
        _ => (start + end) / 2.,
    };
    let (y1, y2) = (centre(from), centre(to));
    format!("M{start} {y1}C{middle} {y1} {middle} {y2} {end} {y2}")
}

fn arrow(from: &Card, to: &Card) -> String {
    let (_, side) = sides(from, to);
    let (tip, base) = (beside(to, side, TIP), beside(to, side, TIP + ARROW_LENGTH));
    let y = centre(to);
    format!(
        "M{tip} {y}L{base} {}L{base} {}Z",
        y - ARROW_HALF,
        y + ARROW_HALF
    )
}

/// This far from one side of a card.
fn beside(card: &Card, side: Side, distance: f32) -> f32 {
    match side {
        Side::Left => card.x - distance,
        Side::Right => card.x + CARD.width + distance,
    }
}

fn centre(card: &Card) -> f32 {
    card.y + CARD.height / 2.
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{Project, graph::tests::project};

    fn sample() -> Project {
        project(&[
            ("r", "a d c"),
            ("a", "x y"),
            ("c", ""),
            ("d", ""),
            ("x", ""),
            ("y", ""),
        ])
    }

    fn closed(ids: &[&str]) -> Collapsed {
        ids.iter().map(|id| id.to_string()).collect()
    }

    fn graph(project: &Project) -> Graph<'_> {
        Graph::new(project, "leads to")
    }

    fn no_overlap(map: &Map) {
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
    fn a_node_has_a_row_under_each_source() {
        let show = |project: &Project, collapsed: &[&str]| -> String {
            rows(&graph(project), &closed(collapsed))
                .iter()
                .map(|r| format!("{}{} ", r.depth, r.node.id))
                .collect()
        };
        assert_eq!(show(&sample(), &[]), "0r 1a 2x 2y 1d 1c ");
        assert_eq!(show(&sample(), &["a"]), "0r 1a 1d 1c ");
        let shared = project(&[("a", "c"), ("b", "c"), ("c", "d"), ("d", "c")]);
        assert_eq!(show(&shared, &[]), "0a 1c 2d 0b 1c 2d ");
    }

    #[test]
    fn a_root_has_cards_on_both_sides_without_overlap() {
        let project = sample();
        let map = map(&graph(&project), &closed(&[]));
        let card = |id: &str| map.cards.iter().find(|c| c.id == id).unwrap();
        assert!(card("a").x > card("r").x && !card("a").leftward);
        assert!(card("c").x < card("r").x && card("c").leftward);
        assert_eq!(card("a").y, (card("x").y + card("y").y) / 2.);
        no_overlap(&map);
    }

    #[test]
    fn several_trees_and_loose_nodes_share_a_map() {
        let project = project(&[
            ("a", "b c d"),
            ("b", ""),
            ("c", ""),
            ("d", ""),
            ("e", "f d"),
            ("f", ""),
            ("u", ""),
            ("v", ""),
            ("w", ""),
            ("x", ""),
            ("y", ""),
            ("z", ""),
        ]);
        let map = map(&graph(&project), &closed(&[]));
        assert_eq!(map.cards.len(), 12);
        no_overlap(&map);
        let card = |id: &str| map.cards.iter().find(|c| c.id == id).unwrap();
        assert_eq!(card("a").x, card("e").x);
        assert!(card("u").y > card("e").y);
    }

    #[test]
    fn collapsing_keeps_a_card_on_its_side() {
        let project = sample();
        let side = |collapsed: &[&str]| {
            map(&graph(&project), &closed(collapsed))
                .cards
                .into_iter()
                .filter(|c| c.id != "x" && c.id != "y")
                .map(|c| (c.id, c.leftward))
                .collect::<HashMap<_, _>>()
        };
        assert_eq!(side(&[]), side(&["a"]));
    }

    #[test]
    fn a_selected_node_has_its_own_lines_stand_out() {
        let project = sample();
        let graph = graph(&project);
        let count = |selected| {
            let map = map(&graph, &closed(&[]));
            let lines = lines(&graph, &map, &closed(&[]), selected);
            [lines.strong, lines.faint].map(|paths| paths.lines.matches('M').count())
        };
        assert_eq!(count(None), [5, 0]);
        assert_eq!(count(Some("a")), [3, 2]);
    }

    #[test]
    fn an_empty_project_has_a_map() {
        assert!(map(&graph(&project(&[])), &closed(&[])).cards.is_empty());
    }
}
