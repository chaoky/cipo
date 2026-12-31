//! Where nodes go: the rows of the tree, and the cards and lines of the map.

use crate::{
    Collapsed, Edge, Graph, Link, Node, Project,
    map::{graph::Tree, hand_placed_cards::hand_placed_cards_moved_off_other_cards},
};
use std::{
    collections::{BTreeSet, HashMap, HashSet},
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
    /// It's listed with what's inside it somewhere else, at its main place, where the map has its card.
    pub repeated: bool,
    /// One of the pinned rows, flat above the rest of the tree.
    pub is_in_pinned_section: bool,
}

/// A node has a row under each node that leads to it, but what's inside it is only at its main place.
/// Otherwise nodes with several sources would have a row for every way that leads there, and soon millions.
/// A loop stops where it meets itself.
/// The pinned rows come first, flat.
pub fn rows<'a>(graph: &Graph<'a>, collapsed: &Collapsed) -> Vec<Row<'a>> {
    let pinned = graph.pinned.iter().map(|node| Row {
        node,
        depth: 0,
        key: node.id.clone(),
        repeated: false,
        is_in_pinned_section: true,
    });
    let trees = graph.trees(collapsed);
    let trees = trees.iter();
    pinned
        .chain(trees.flat_map(|tree| rows_from(graph, collapsed, tree, &[])))
        .collect()
}

/// Those without an edge of the kind, which are listed below the tree.
pub fn loose_rows<'a>(graph: &Graph<'a>) -> Vec<Row<'a>> {
    let row = |node: &&'a Node| Row {
        node,
        depth: 0,
        key: node.id.clone(),
        repeated: false,
        is_in_pinned_section: false,
    };
    graph.loose.iter().map(row).collect()
}

/// `above` is the IDs from the root to what this tree is in.
fn rows_from<'a>(
    graph: &Graph<'a>,
    collapsed: &Collapsed,
    tree: &Tree<'a>,
    above: &[&'a str],
) -> Vec<Row<'a>> {
    let way = [above, &[&tree.node.id]].concat();
    let row = |node: &'a Node, way: &[&str], repeated| Row {
        node,
        depth: way.len() - 1,
        key: way.join("/"),
        repeated,
        is_in_pinned_section: false,
    };
    let below = graph.open_targets(tree.node, collapsed).iter();
    let below = below.filter(|target| !way.contains(&&target.id[..]));
    let below = below.flat_map(|target| {
        let main = tree
            .children
            .iter()
            .find(|child| child.node.id == target.id);
        match main {
            Some(main) => rows_from(graph, collapsed, main, &way),
            None => vec![row(target, &[&way[..], &[&target.id]].concat(), true)],
        }
    });
    iter::once(row(tree.node, &way, false))
        .chain(below)
        .collect()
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

/// With the cards that the user has put somewhere themselves, as in `places`, there instead, or as near as they
/// can be without covering another card. The map grows to hold them. What's left where it was laid out stays
/// there.
pub fn placed(mut map: Map, places: &std::collections::BTreeMap<String, [i32; 2]>) -> Map {
    for card in &mut map.cards {
        if let Some([x, y]) = places.get(&card.id) {
            (card.x, card.y) = ((*x).max(0) as f32, (*y).max(0) as f32);
        }
    }
    hand_placed_cards_moved_off_other_cards(&mut map.cards, |card| places.contains_key(&card.id));
    let right = map
        .cards
        .iter()
        .map(|card| card.x + CARD.width + MARGIN.width);
    let bottom = map
        .cards
        .iter()
        .map(|card| card.y + CARD.height + MARGIN.height);
    map.width = right.fold(map.width, f32::max);
    map.height = bottom.fold(map.height, f32::max);
    map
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

/// The edges of one kind between cards, as SVG path commands.
#[derive(Clone, Debug, PartialEq)]
pub struct Line {
    pub kind: String,
    /// The others are drawn faintly, behind these.
    pub strong: bool,
    pub paths: Paths,
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Paths {
    pub lines: String,
    pub arrows: String,
    /// About how long the lines are together, for how much work their pattern is.
    pub length: f32,
}

/// The followed kind, except for edges that a collapsed node hides. With a node selected, those are faint,
/// and all of that node's own edges are strong, of every kind.
pub fn lines(
    project: &Project,
    followed: &str,
    map: &Map,
    collapsed: &Collapsed,
    selected: Option<&str>,
) -> Vec<Line> {
    let cards = Cards::new(map);
    let is_own = |from: &str, to: &str| selected.is_some_and(|id| id == from || id == to);
    let background = edges(project).filter(|(from, edge)| {
        edge.kind == followed && !collapsed.contains(&from.id) && !is_own(&from.id, &edge.to)
    });
    let background = Line {
        kind: followed.into(),
        strong: selected.is_none(),
        paths: cards.paths(background, 0.),
    };
    let own = selected
        .map(|id| lanes(project, followed, id))
        .unwrap_or_default();
    let own = own.into_iter().map(|(kind, lane)| {
        let edges = edges(project);
        let edges = edges.filter(|(from, edge)| edge.kind == kind && is_own(&from.id, &edge.to));
        Line {
            kind: kind.into(),
            strong: true,
            paths: cards.paths(edges, lane),
        }
    });
    let lines = iter::once(background).chain(own);
    lines.filter(|line| !line.paths.lines.is_empty()).collect()
}

/// One of the selected node's edges, where `lines` draws it. `None` if one of its cards isn't on the map.
pub fn line_of(
    project: &Project,
    followed: &str,
    map: &Map,
    link: &Link,
    selected: &str,
) -> Option<Paths> {
    let cards = Cards::new(map);
    let lanes = lanes(project, followed, selected);
    let (_, lane) = lanes.iter().find(|(kind, _)| *kind == link.kind)?;
    let edges = edges(project).filter(|(from, edge)| {
        from.id == link.from && edge.to == link.to && edge.kind == link.kind
    });
    Some(cards.paths(edges, *lane)).filter(|paths| !paths.lines.is_empty())
}

fn edges(project: &Project) -> impl Iterator<Item = (&Node, &Edge)> {
    let nodes = project.nodes.iter();
    let edges = nodes.flat_map(|node| node.edges.iter().map(move |edge| (node, edge)));
    // One to a missing node has no card to lead to.
    edges.filter(|(node, edge)| edge.to != node.id)
}

/// How far from the middle of its cards each kind of a node's edges runs, so that none covers another. The
/// followed one is in the middle.
fn lanes<'a>(project: &'a Project, followed: &str, node: &str) -> Vec<(&'a str, f32)> {
    const OTHERS: [f32; 4] = [14., -14., 28., -28.];
    let own = edges(project).filter(|(from, edge)| from.id == node || edge.to == node);
    let kinds: BTreeSet<_> = own.map(|(_, edge)| &edge.kind[..]).collect();
    let (middle, others): (Vec<_>, Vec<_>) = kinds.into_iter().partition(|kind| *kind == followed);
    let others = others.into_iter().zip(OTHERS.into_iter().cycle());
    middle
        .into_iter()
        .map(|kind| (kind, 0.))
        .chain(others)
        .collect()
}

struct Cards<'a>(HashMap<&'a str, &'a Card>);

impl<'a> Cards<'a> {
    fn new(map: &'a Map) -> Self {
        Self(map.cards.iter().map(|card| (&card.id[..], card)).collect())
    }

    /// Two edges between the same cards share a line, with an arrow at each end.
    fn paths<'b>(&self, edges: impl Iterator<Item = (&'b Node, &'b Edge)>, lane: f32) -> Paths {
        let card = |id: &str| {
            self.0.get(id).map(|card| Card {
                y: card.y + lane,
                ..(*card).clone()
            })
        };
        let pairs = edges.filter_map(|(from, edge)| Some((card(&from.id)?, card(&edge.to)?)));
        let pairs: Vec<_> = pairs.collect();
        let ways: HashSet<_> = pairs
            .iter()
            .map(|(from, to)| (&from.id[..], &to.id[..]))
            .collect();
        let is_double = |from: &Card, to: &Card| ways.contains(&(&to.id[..], &from.id[..]));
        let drawn = pairs
            .iter()
            .filter(|(from, to)| !(is_double(from, to) && to.id < from.id));
        let drawn: Vec<_> = drawn.collect();
        Paths {
            length: drawn.iter().map(|(from, to)| length(from, to)).sum(),
            lines: drawn
                .iter()
                .map(|(from, to)| curve(from, to, is_double(from, to)))
                .collect(),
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

/// `is_double` leaves room for an arrow at its start too.
fn curve(from: &Card, to: &Card, is_double: bool) -> String {
    let (leaves, arrives) = sides(from, to);
    let start = beside(from, leaves, if is_double { LINE_END } else { 0. });
    let end = beside(to, arrives, LINE_END);
    let middle = match (leaves, arrives) {
        (Side::Right, Side::Right) => end + SWING,
        _ => (start + end) / 2.,
    };
    let (y1, y2) = (centre(from), centre(to));
    format!("M{start} {y1}C{middle} {y1} {middle} {y2} {end} {y2}")
}

fn length(from: &Card, to: &Card) -> f32 {
    let across = ((from.x - to.x).abs() - CARD.width).max(SWING);
    across.hypot(from.y - to.y)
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
    use crate::{Project, map::graph::tests::project};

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

    fn show(project: &Project, collapsed: &[&str]) -> String {
        rows(&graph(project), &closed(collapsed))
            .iter()
            .map(|r| {
                let mark = if r.repeated { "*" } else { "" };
                format!("{}{}{mark} ", r.depth, r.node.id)
            })
            .collect()
    }

    #[test]
    fn a_node_has_a_row_under_each_source() {
        assert_eq!(show(&sample(), &[]), "0r 1a 2x 2y 1d 1c ");
        assert_eq!(show(&sample(), &["a"]), "0r 1a 1d 1c ");
        let shared = project(&[("a", "c"), ("b", "c"), ("c", "d"), ("d", "c")]);
        assert_eq!(show(&shared, &[]), "0a 1c 2d 0b 1c* ");
        assert_eq!(
            show(&shared, &["a"]),
            "0a 0b 1c 2d ",
            "the map moves it too"
        );
    }

    /// In time too: this would take longer than anyone waits if it went every way.
    #[test]
    fn many_ways_to_a_node_make_no_more_rows_than_edges() {
        let id = |name: &str, at: usize| format!("{name}{at}");
        let diamond = |at: usize| {
            let next = id("n", at + 1);
            [
                (id("n", at), format!("{} {}", id("a", at), id("b", at))),
                (id("a", at), next.clone()),
                (id("b", at), next),
            ]
        };
        let last = (id("n", 30), String::new());
        let diamonds: Vec<_> = (0..30).flat_map(diamond).chain([last]).collect();
        // Every step is new for each node, and most edges are in loops.
        let targets = |from: usize| {
            let steps = [1, 7, 31, 58, 90]
                .into_iter()
                .take(if from < 20 { 5 } else { 4 });
            steps
                .map(|step| id("n", (from * 3 + step) % 120))
                .collect::<Vec<_>>()
        };
        let tangle: Vec<_> = (0..120)
            .map(|from| (id("n", from), targets(from).join(" ")))
            .collect();
        for (nodes, edges) in [(diamonds, 120), (tangle, 500)] {
            let nodes: Vec<_> = nodes.iter().map(|(id, to)| (&id[..], &to[..])).collect();
            let project = project(&nodes);
            let graph = graph(&project);
            let rows = rows(&graph, &closed(&[]));
            assert!(rows.len() <= edges + graph.roots.len(), "{}", rows.len());
            let keys: HashSet<_> = rows.iter().map(|row| &row.key).collect();
            assert_eq!(keys.len(), rows.len());
            let main = rows.iter().filter(|row| !row.repeated).count();
            assert_eq!(main, nodes.len(), "each has one main place");
        }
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

    /// Each line as its kind, whether it's strong, and how many edges and arrows it has.
    fn lines(
        project: &Project,
        collapsed: &[&str],
        selected: Option<&str>,
    ) -> Vec<(String, bool, usize, usize)> {
        let collapsed = closed(collapsed);
        let map = map(&graph(project), &collapsed);
        let lines = super::lines(project, "leads to", &map, &collapsed, selected);
        let count = |path: &str| path.matches('M').count();
        let line = |line: Line| {
            let Paths { lines, arrows, .. } = &line.paths;
            (line.kind, line.strong, count(lines), count(arrows))
        };
        lines.into_iter().map(line).collect()
    }

    #[test]
    fn a_selected_node_has_its_own_lines_stand_out() {
        let project = sample();
        let all = |strong, count| ("leads to".into(), strong, count, count);
        assert_eq!(lines(&project, &[], None), [all(true, 5)]);
        assert_eq!(
            lines(&project, &[], Some("a")),
            [all(false, 2), all(true, 3)]
        );
        assert_eq!(lines(&project, &["a"], None), [all(true, 3)]);
        assert_eq!(
            lines(&project, &["a"], Some("a")),
            [all(false, 2), all(true, 1)]
        );
    }

    #[test]
    fn a_selected_node_shows_its_edges_of_every_kind() {
        let project = project(&[("a", "b c:needs"), ("b", "a a:groups c:needs"), ("c", "")]);
        let line = |kind: &str, strong, lines, arrows| (kind.to_owned(), strong, lines, arrows);
        assert_eq!(
            lines(&project, &[], Some("a")),
            [
                line("leads to", true, 1, 2),
                line("groups", true, 1, 1),
                line("needs", true, 1, 1),
            ],
            "both ways are one line, and the other node's own isn't there"
        );
    }

    #[test]
    fn each_kind_has_a_lane_and_the_line_of_an_edge_is_in_it() {
        let project = project(&[("a", "b b:w b:x b:y b:z b:needs"), ("b", ""), ("c", "a:w")]);
        let map = map(&graph(&project), &closed(&[]));
        let all = super::lines(&project, "leads to", &map, &closed(&[]), Some("a"));
        let starts: HashSet<_> = all
            .iter()
            .map(|line| line.paths.lines.split('C').next())
            .collect();
        assert_eq!(
            (all.len(), starts.len()),
            (6, 5),
            "the fifth other kind starts again"
        );
        let link = |kind: &str| Link {
            from: "a".into(),
            to: "b".into(),
            kind: kind.into(),
        };
        for line in &all {
            let own = line_of(&project, "leads to", &map, &link(&line.kind), "a").unwrap();
            assert!(line.paths.lines.contains(&own.lines), "{}", line.kind);
        }
        assert_eq!(line_of(&project, "leads to", &map, &link("no"), "a"), None);
        let one = Map {
            cards: map.cards[..1].to_vec(),
            ..map
        };
        assert_eq!(line_of(&project, "leads to", &one, &link("w"), "a"), None);
    }

    #[test]
    fn an_empty_project_has_a_map() {
        assert!(map(&graph(&project(&[])), &closed(&[])).cards.is_empty());
    }
}
