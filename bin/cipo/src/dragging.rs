//! Dragging rows in the tree, and Alt with the arrow keys, which do the same. While a row is dragged, the tree shows
//! where it would land as a line between rows, indented to the level it would take. Up and down pick the line, and
//! moving sideways picks the level, as in an outline. At the left, the top level: the row's edge goes, and its node is
//! pinned, flat among the pinned rows above the tree, as `New node` pins a new one. A pinned row dragged into the
//! tree is unpinned, and gets an edge there. A row's key is the way from its root, so it tells which
//! edge the row stands for: from the node before it in the key. Dragging from the dot under a card on the map is in
//! `from_card_dot`.

pub(crate) mod from_card_dot;

use crate::model::{Model, PinFromMovingRowToTheTopLevel};
use crate::update::Effect;
use cipo_core::{Command, EdgeDirection, EdgeMove, Link, Moved, NewEdge, OtherEnd, clock, layout};
use cipo_core::{UndoableChange, Verb};
use std::collections::{HashMap, HashSet};

/// Alt with an arrow key.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Step {
    Up,
    Down,
    /// Into the row above, at the same level.
    In,
    /// Out of its source, into the one above that.
    Out,
}

/// Where a dragged row was let go, counted in rows from the top of the tree. A whole number is the line
/// between rows, and the nearest line counts.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Drop {
    pub at: f32,
    /// How many levels the pointer has moved sideways since the drag began: right is deeper.
    pub levels_moved_sideways: i32,
    /// Adds an edge instead of moving one.
    pub ctrl: bool,
}

pub(crate) fn step(model: &mut Model, key: &str, step: Step) -> Vec<Effect> {
    let way = ids(key);
    let Some((node, source)) = ends(&way) else {
        return refused(
            model,
            "It has no edge to move. Drag it between rows instead.",
        );
    };
    let siblings = siblings(model, source);
    let at = siblings.iter().position(|id| id == node).unwrap_or(0);
    let link = link(model, source, node);
    let moved = match step {
        Step::Up if at == 0 => return vec![],
        Step::Up => Moved::At(at - 1),
        Step::Down => Moved::At(at + 1),
        Step::In if at == 0 => return refused(model, "There's no row above it at its level."),
        Step::In => Moved::Under(siblings[at - 1].clone()),
        Step::Out => match way.len() {
            ..=2 => {
                let why = "It's at the top already. Remove its edge in the edges table instead.";
                return refused(model, why);
            }
            len => Moved::Under(way[len - 3].into()),
        },
    };
    vec![Effect::Apply(Command::MoveEdge(EdgeMove {
        link,
        to: moved,
    }))]
}

pub(crate) fn dropped(model: &mut Model, key: &str, drop: Drop) -> Vec<Effect> {
    let rules = TreeRowDropRules::from_model(model);
    let Some(landing) = rules.landing_of_dragged_row(key, drop) else {
        return vec![];
    };
    let mut effects = vec![];
    if let Some(node) = &landing.pins_node_at_the_top {
        // As `New node` pins a node that has no edge into it, so that it isn't lost among the loose ones.
        model.local.pin(node, clock::seconds(), true);
        if let Some(Command::RemoveEdge(removed)) = &landing.command {
            remember_pin_from_moving_row_to_the_top_level(model, node, &removed.from);
        }
    }
    if let Some(node) = &landing.unpins_node {
        model.local.unpin(node);
    }
    if landing.pins_node_at_the_top.is_some() || landing.unpins_node.is_some() {
        effects.push(Effect::SavePins);
    }
    effects.extend(landing.command.map(Effect::Apply));
    effects
}

/// How many rows moved to the top level are remembered, so that undoing one takes its pin off.
const REMEMBERED_PINS_FROM_MOVING_ROWS_TO_THE_TOP_LEVEL: usize = 20;

fn remember_pin_from_moving_row_to_the_top_level(
    model: &mut Model,
    pinned_node: &str,
    source: &str,
) {
    let remembered = &mut model.pins_from_moving_rows_to_the_top_level;
    remembered.retain(|pin| pin.pinned_node != pinned_node);
    remembered.push(PinFromMovingRowToTheTopLevel {
        pinned_node: pinned_node.into(),
        source_that_lost_its_edge: source.into(),
    });
    let too_many = remembered
        .len()
        .saturating_sub(REMEMBERED_PINS_FROM_MOVING_ROWS_TO_THE_TOP_LEVEL);
    remembered.drain(..too_many);
}

/// The edge that a row lost when it was dragged to the top level is back, through Undo, so its pin goes too and
/// the row is back where it was. Only while the node is still pinned and its source leads to it again.
pub(crate) fn unpin_row_moved_to_the_top_level_once_its_edge_is_back(
    model: &mut Model,
    change: &UndoableChange,
) -> Option<Effect> {
    if change.did != Verb::RemoveEdge {
        return None;
    }
    let source = model.project.get(&change.node)?;
    let led_to_again = |pin: &PinFromMovingRowToTheTopLevel| {
        pin.source_that_lost_its_edge == change.node
            && source.edges.iter().any(|edge| edge.to == pin.pinned_node)
    };
    let at = model
        .pins_from_moving_rows_to_the_top_level
        .iter()
        .rposition(led_to_again)?;
    let pin = model.pins_from_moving_rows_to_the_top_level.remove(at);
    if !model.local.is_pinned(&pin.pinned_node) {
        return None;
    }
    model.local.unpin(&pin.pinned_node);
    Some(Effect::SavePins)
}

/// The line that the tree shows while a row is dragged: against one row, indented to the level that the dragged row
/// would take.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct TreeRowDropLine {
    pub row_key: String,
    pub depth: usize,
    /// Below the tree's last row, rather than above the row.
    pub is_below_last_row: bool,
}

/// What a drop there does, and the line that shows it beforehand. The same for both, so that the line never
/// promises a place the drop doesn't keep.
#[derive(Clone, Debug)]
pub(crate) struct LandingOfDraggedTreeRow {
    pub line: TreeRowDropLine,
    /// Nothing for a row that only goes up to the top level: it has no edge to change.
    pub command: Option<Command>,
    /// The node, when it goes to the top level: up among the pinned rows.
    pub pins_node_at_the_top: Option<String>,
    /// The node of a pinned row dragged into the tree, so that the tree shows it there.
    pub unpins_node: Option<String>,
}

/// How far the pointer moves sideways, in the window's pixels, for one level of the tree.
pub(crate) const SIDEWAYS_DRAG_PER_LEVEL_IN_PIXELS: f32 = 24.0;

/// What a dragged row's landing is worked out from, kept by the window so that it can show the landing while the
/// row moves, without a round through `update`.
#[derive(Clone, Debug, Default)]
pub(crate) struct TreeRowDropRules {
    rows_from_top: Vec<RowPlaceInTree>,
    followed_kind: String,
    /// The targets of each source's edges of the followed kind, in their order.
    followed_targets_by_source: HashMap<String, Vec<String>>,
    pinned_nodes: HashSet<String>,
}

#[derive(Clone, Debug)]
struct RowPlaceInTree {
    key: String,
    depth: usize,
    /// Among the pinned rows, which are flat and show nothing inside them.
    is_in_pinned_section: bool,
}

/// The line between two rows, with the rows on each side of it, if any.
struct LineBetweenRows<'a> {
    above: Option<&'a RowPlaceInTree>,
    below: Option<&'a RowPlaceInTree>,
}

impl TreeRowDropRules {
    pub(crate) fn from_model(model: &Model) -> Self {
        let rows = layout::rows(&model.tree(), &model.collapsed);
        let rows_from_top = rows.iter().map(|row| RowPlaceInTree {
            key: row.key.clone(),
            depth: row.depth,
            is_in_pinned_section: row.is_in_pinned_section,
        });
        let nodes = model.project.nodes.iter().chain(&model.project.archived);
        let followed_targets_by_source = nodes.map(|node| {
            let followed = node.edges.iter().filter(|edge| edge.kind == model.followed);
            let targets = followed.map(|edge| edge.to.clone()).collect();
            (node.id.clone(), targets)
        });
        let pinned_nodes = model.local.pinned().into_iter().map(String::from);
        Self {
            rows_from_top: rows_from_top.collect(),
            followed_kind: model.followed.clone(),
            followed_targets_by_source: followed_targets_by_source.collect(),
            pinned_nodes: pinned_nodes.collect(),
        }
    }

    /// `None` when a drop there would change nothing: past the tree, inside the row itself, where its node already
    /// is, or among the pinned rows for a pinned row.
    pub(crate) fn landing_of_dragged_row(
        &self,
        dragged_row_key: &str,
        drop: Drop,
    ) -> Option<LandingOfDraggedTreeRow> {
        let dragged_way = ids(dragged_row_key);
        let dragged_node = *dragged_way.last()?;
        let old_source = dragged_way.len().checked_sub(2).map(|at| dragged_way[at]);
        let is_pinned_row = dragged_way.len() == 1 && self.pinned_nodes.contains(dragged_node);
        let line_between_rows = self.nearest_line_between_rows(drop.at)?;
        let depth = self.depth_on_line(&line_between_rows, dragged_row_key, drop)?;
        if depth == 0 {
            return self.landing_at_the_top(dragged_node, old_source, drop.ctrl);
        }
        let line = Self::line_shown(&line_between_rows, depth);
        // A depth past the top level has a row above it, by `depth_on_line`.
        let above = line_between_rows.above?;
        let above_way = ids(&above.key);
        let new_source = above_way[depth - 1];
        let new_source_row_key = above_way[..depth].join("/");
        if new_source == dragged_node || is_same_or_inside(&new_source_row_key, dragged_row_key) {
            return None;
        }
        let place = if depth - 1 == above.depth {
            0
        } else {
            let sibling_above = above_way[depth];
            let place_of_sibling = self
                .followed_targets(new_source)
                .iter()
                .position(|id| id == sibling_above)?;
            place_of_sibling + 1
        };
        let unpins_node = (is_pinned_row && !drop.ctrl).then(|| dragged_node.to_owned());
        // A pinned row isn't shown under its sources, so it can go to its own source's edges too.
        let source_already_there = old_source.or(unpins_node
            .as_ref()
            .filter(|_| self.leads_to(new_source, dragged_node))
            .map(|_| new_source));
        let command = match source_already_there {
            Some(old_source) if !drop.ctrl && old_source == new_source => {
                let siblings = self.followed_targets(old_source);
                let from = siblings.iter().position(|id| id == dragged_node)?;
                // Taken out first, the ones after it move up by one.
                let to = if from < place { place - 1 } else { place };
                if to == from && unpins_node.is_none() {
                    return None;
                }
                (to != from).then(|| self.edge_move(old_source, dragged_node, Moved::At(to)))
            }
            _ if self.leads_to(new_source, dragged_node) => return None,
            Some(old_source) if !drop.ctrl => Some(self.edge_move(
                old_source,
                dragged_node,
                Moved::UnderAtPlace {
                    new_source: new_source.into(),
                    place,
                },
            )),
            _ => Some(self.new_edge_at_place(new_source, dragged_node, place)),
        };
        Some(LandingOfDraggedTreeRow {
            line,
            command,
            pins_node_at_the_top: None,
            unpins_node,
        })
    }

    /// The top level keeps no order: pinned nodes lead the tree, newest first, so that's where the row goes. With
    /// Ctrl, its edge stays too.
    fn landing_at_the_top(
        &self,
        dragged_node: &str,
        old_source: Option<&str>,
        ctrl: bool,
    ) -> Option<LandingOfDraggedTreeRow> {
        let first_row = self.rows_from_top.first()?;
        let line_at_the_top = TreeRowDropLine {
            row_key: first_row.key.clone(),
            depth: 0,
            is_below_last_row: false,
        };
        let command = old_source.filter(|_| !ctrl).map(|old_source| {
            Command::RemoveEdge(Link {
                from: old_source.into(),
                to: dragged_node.into(),
                kind: self.followed_kind.clone(),
            })
        });
        let is_there_already = command.is_none() && self.pinned_nodes.contains(dragged_node);
        if is_there_already {
            return None;
        }
        Some(LandingOfDraggedTreeRow {
            line: line_at_the_top,
            command,
            pins_node_at_the_top: Some(dragged_node.into()),
            unpins_node: None,
        })
    }

    /// The line nearest the pointer, between the tree's first and last rows. Past them there's none.
    fn nearest_line_between_rows(&self, rows_from_top: f32) -> Option<LineBetweenRows<'_>> {
        let count = self.rows_from_top.len();
        let reach = -0.5..=count as f32 + 0.5;
        if count == 0 || !reach.contains(&rows_from_top) {
            return None;
        }
        let boundary = (rows_from_top.round().max(0.0) as usize).min(count);
        Some(LineBetweenRows {
            above: boundary.checked_sub(1).map(|at| &self.rows_from_top[at]),
            below: self.rows_from_top.get(boundary),
        })
    }

    /// The level the row would take: its own, moved by how far the pointer went sideways, between the level of the
    /// row below the line and one deeper than the row above it. Never inside the dragged row itself.
    fn depth_on_line(
        &self,
        line: &LineBetweenRows,
        dragged_row_key: &str,
        drop: Drop,
    ) -> Option<usize> {
        let dragged_depth = self
            .rows_from_top
            .iter()
            .find(|row| row.key == dragged_row_key)
            .map_or(0, |row| row.depth);
        let is_inside_dragged = |row: &RowPlaceInTree| is_same_or_inside(&row.key, dragged_row_key);
        let below_is_inside = line
            .below
            .is_some_and(|below| below.key != dragged_row_key && is_inside_dragged(below));
        if below_is_inside {
            return None;
        }
        // Pinned rows show nothing inside them, so nothing goes in under one.
        let mut deepest = line
            .above
            .map_or(0, |above| match above.is_in_pinned_section {
                true => 0,
                false => above.depth + 1,
            });
        if line.above.is_some_and(is_inside_dragged) {
            deepest = deepest.min(dragged_depth);
        }
        let shallowest = line.below.map_or(0, |below| below.depth);
        let wanted = dragged_depth as i64 + i64::from(drop.levels_moved_sideways);
        Some(wanted.clamp(shallowest as i64, deepest.max(shallowest) as i64) as usize)
    }

    fn line_shown(line: &LineBetweenRows, depth: usize) -> TreeRowDropLine {
        match (line.below, line.above) {
            (Some(below), _) => TreeRowDropLine {
                row_key: below.key.clone(),
                depth,
                is_below_last_row: false,
            },
            (None, above) => TreeRowDropLine {
                row_key: above.map(|row| row.key.clone()).unwrap_or_default(),
                depth,
                is_below_last_row: true,
            },
        }
    }

    fn followed_targets(&self, source: &str) -> &[String] {
        self.followed_targets_by_source
            .get(source)
            .map_or(&[], Vec::as_slice)
    }

    fn leads_to(&self, source: &str, target: &str) -> bool {
        self.followed_targets(source).iter().any(|id| id == target)
    }

    fn edge_move(&self, source: &str, node: &str, moved: Moved) -> Command {
        Command::MoveEdge(EdgeMove {
            link: Link {
                from: source.into(),
                to: node.into(),
                kind: self.followed_kind.clone(),
            },
            to: moved,
        })
    }

    fn new_edge_at_place(&self, source: &str, node: &str, place: usize) -> Command {
        Command::AddEdgeAtPlace {
            new_edge: NewEdge {
                node: source.into(),
                way: EdgeDirection::Out,
                other: OtherEnd::Node(node.into()),
                kind: self.followed_kind.clone(),
                line: None,
            },
            place_among_its_kind: place,
        }
    }
}

/// The row with `key` is the dragged row, or one of the rows inside it.
fn is_same_or_inside(key: &str, dragged_row_key: &str) -> bool {
    key == dragged_row_key
        || key
            .strip_prefix(dragged_row_key)
            .is_some_and(|rest| rest.starts_with('/'))
}

fn ids(key: &str) -> Vec<&str> {
    key.split('/').collect()
}

/// The node of a row, and what it's under.
fn ends<'a>(way: &[&'a str]) -> Option<(&'a str, &'a str)> {
    match way {
        [.., source, node] => Some((node, source)),
        _ => None,
    }
}

fn link(model: &Model, source: &str, node: &str) -> Link {
    Link {
        from: source.into(),
        to: node.into(),
        kind: model.followed.clone(),
    }
}

/// What the source leads to, by the followed kind, in its order.
fn siblings(model: &Model, source: &str) -> Vec<String> {
    let node = model.project.get(source);
    let edges = node.into_iter().flat_map(|node| &node.edges);
    let same = edges.filter(|edge| edge.kind == model.followed);
    same.map(|edge| edge.to.clone()).collect()
}

fn refused(model: &mut Model, why: &str) -> Vec<Effect> {
    model.problems.refused = Some(why.into());
    vec![]
}

#[cfg(test)]
mod tests {
    use super::*;

    /// `p` is pinned, above the tree. `r` leads to `a`, `b` and `c`, and `a` to `a1`. `x` is under No edges.
    fn tree_with_one_root() -> TreeRowDropRules {
        let rows = ["p", "r", "r/a", "r/a/a1", "r/b", "r/c"];
        let rows_from_top = rows.iter().map(|key| RowPlaceInTree {
            key: (*key).into(),
            depth: key.matches('/').count(),
            is_in_pinned_section: *key == "p",
        });
        let edges = [("r", vec!["a", "b", "c"]), ("a", vec!["a1"])];
        let followed_targets_by_source = edges.into_iter().map(|(source, targets)| {
            let targets = targets.into_iter().map(String::from).collect();
            (source.to_owned(), targets)
        });
        TreeRowDropRules {
            rows_from_top: rows_from_top.collect(),
            followed_kind: "leads to".into(),
            followed_targets_by_source: followed_targets_by_source.collect(),
            pinned_nodes: ["p".to_owned()].into(),
        }
    }

    fn landing(
        dragged_row_key: &str,
        at: f32,
        levels_moved_sideways: i32,
        ctrl: bool,
    ) -> Option<LandingOfDraggedTreeRow> {
        let drop = Drop {
            at,
            levels_moved_sideways,
            ctrl,
        };
        tree_with_one_root().landing_of_dragged_row(dragged_row_key, drop)
    }

    fn line(row_key: &str, depth: usize) -> TreeRowDropLine {
        TreeRowDropLine {
            row_key: row_key.into(),
            depth,
            is_below_last_row: false,
        }
    }

    fn moved_to(landing: &LandingOfDraggedTreeRow) -> (&str, &Moved) {
        match &landing.command {
            Some(Command::MoveEdge(moving)) => (&moving.link.from, &moving.to),
            other => panic!("{other:?}"),
        }
    }

    fn added(landing: &LandingOfDraggedTreeRow) -> (&str, &OtherEnd, usize) {
        match &landing.command {
            Some(Command::AddEdgeAtPlace {
                new_edge,
                place_among_its_kind,
            }) => (&new_edge.node, &new_edge.other, *place_among_its_kind),
            other => panic!("{other:?}"),
        }
    }

    #[test]
    fn a_row_dropped_on_the_line_between_its_siblings_takes_that_place() {
        let up = landing("r/c", 2.1, 0, false).unwrap();
        assert_eq!(up.line, line("r/a", 1));
        assert_eq!(moved_to(&up), ("r", &Moved::At(0)));
        // Taken out from before the line, so it's one place less.
        let down = landing("r/a", 5.0, 0, false).unwrap();
        assert_eq!(down.line, line("r/c", 1));
        assert_eq!(moved_to(&down), ("r", &Moved::At(1)));
        // The nearest line counts.
        assert_eq!(landing("r/a", 4.6, 0, false).unwrap().line, line("r/c", 1));
    }

    #[test]
    fn moving_sideways_picks_the_level_between_the_rows_above_and_below() {
        // Below `a1` and above `b`: a sibling of `b`, of `a1`, or deeper is too deep.
        let as_sibling_of_a1 = landing("r/c", 4.0, 1, false).unwrap();
        assert_eq!(as_sibling_of_a1.line, line("r/b", 2));
        let after_a1 = Moved::UnderAtPlace {
            new_source: "a".into(),
            place: 1,
        };
        assert_eq!(moved_to(&as_sibling_of_a1), ("r", &after_a1));
        let too_deep = landing("r/c", 4.0, 5, false).unwrap();
        assert_eq!(too_deep.line, line("r/b", 3), "one deeper than a1 at most");
        // Under `b` with nothing inside it yet: below `b`, moved right.
        let into_b = landing("r/c", 5.0, 1, false).unwrap();
        let first_in_b = Moved::UnderAtPlace {
            new_source: "b".into(),
            place: 0,
        };
        assert_eq!(moved_to(&into_b), ("r", &first_in_b));
        assert_eq!(into_b.line, line("r/c", 2));
    }

    #[test]
    fn below_the_last_row_there_is_a_line_after_it() {
        let last = landing("r/a", 6.1, 0, false).unwrap();
        let below = TreeRowDropLine {
            is_below_last_row: true,
            ..line("r/c", 1)
        };
        assert_eq!(last.line, below);
        assert_eq!(moved_to(&last), ("r", &Moved::At(2)));
    }

    #[test]
    fn a_row_moved_to_the_left_goes_to_the_top_level_and_is_pinned() {
        // Above `r`, a top-level row, moved left.
        let top = landing("r/b", 1.0, -1, false).unwrap();
        assert_eq!(top.line, line("p", 0), "pinned rows lead the tree");
        let removed = Command::RemoveEdge(Link {
            from: "r".into(),
            to: "b".into(),
            kind: "leads to".into(),
        });
        assert_eq!(format!("{:?}", top.command), format!("{:?}", Some(removed)));
        assert_eq!(top.pins_node_at_the_top.as_deref(), Some("b"));
        // A row from No edges goes up without an edge to change.
        let loose = landing("x", 1.0, 0, false).unwrap();
        assert!(loose.command.is_none());
        assert_eq!(loose.pins_node_at_the_top.as_deref(), Some("x"));
        assert!(landing("p", 1.0, 0, false).is_none(), "pinned already");
        let pinned_with_its_edge = landing("r/b", 1.0, -1, true).unwrap();
        assert!(
            pinned_with_its_edge.command.is_none(),
            "with Ctrl, the edge stays"
        );
        assert_eq!(
            pinned_with_its_edge.pins_node_at_the_top.as_deref(),
            Some("b")
        );
        assert_eq!(
            landing("r/c", 4.0, -1, false).unwrap().line,
            line("r/b", 1),
            "the row below the line sets the shallowest level"
        );
    }

    #[test]
    fn nothing_goes_in_under_a_pinned_row() {
        // Below `p`, moved right: still the top level.
        let below_p = landing("r/c", 1.0, 3, false).unwrap();
        assert_eq!(below_p.line, line("p", 0));
        assert_eq!(below_p.pins_node_at_the_top.as_deref(), Some("c"));
    }

    #[test]
    fn a_pinned_row_dragged_into_the_tree_is_unpinned_and_gets_an_edge_there() {
        let under_a = landing("p", 4.0, 2, false).unwrap();
        assert_eq!(under_a.line, line("r/b", 2));
        assert_eq!(added(&under_a), ("a", &OtherEnd::Node("p".into()), 1));
        assert_eq!(under_a.unpins_node.as_deref(), Some("p"));
        let with_ctrl = landing("p", 4.0, 2, true).unwrap();
        assert!(
            with_ctrl.unpins_node.is_none(),
            "with Ctrl it stays pinned too"
        );
    }

    #[test]
    fn a_row_from_no_edges_gets_an_edge_at_the_line() {
        let between_a_and_b = landing("x", 4.0, 2, false).unwrap();
        assert_eq!(between_a_and_b.line, line("r/b", 2));
        assert_eq!(
            added(&between_a_and_b),
            ("a", &OtherEnd::Node("x".into()), 1)
        );
        let with_ctrl = landing("r/c", 4.0, 1, true).unwrap();
        assert_eq!(added(&with_ctrl), ("a", &OtherEnd::Node("c".into()), 1));
    }

    #[test]
    fn a_drop_that_would_change_nothing_lands_nowhere() {
        assert!(
            landing("r/a", 4.0, 0, false).is_none(),
            "where it is already"
        );
        assert!(landing("r/a", 3.0, 0, false).is_none(), "inside itself");
        assert!(landing("r/a", 4.0, 1, false).is_none(), "under itself");
        assert!(
            landing("r/b", 9.0, 0, false).is_none(),
            "past the tree, under No edges"
        );
        assert!(landing("r/b", -1.0, 0, false).is_none(), "above the tree");
    }
}
