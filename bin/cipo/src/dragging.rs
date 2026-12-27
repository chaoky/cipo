//! Dragging rows in the tree, and Alt with the arrow keys, which do the same. While a row is dragged, the tree shows
//! where it would land: a line between rows, or a ring round the row it would go into. A row's key is the way from its
//! root, so it tells which edge the row stands for: from the node before it in the key. Dragging from the dot under
//! a card on the map is in `from_card_dot`.

pub(crate) mod from_card_dot;

use crate::{model::Model, update::Effect};
use cipo_core::{Command, EdgeDirection, EdgeMove, Link, Moved, NewEdge, OtherEnd, layout};
use std::collections::HashMap;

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
/// between rows, and halfway is the middle of a row.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Drop {
    pub at: f32,
    /// Adds an edge instead of moving one.
    pub ctrl: bool,
}

pub(crate) fn step(model: &mut Model, key: &str, step: Step) -> Vec<Effect> {
    let way = ids(key);
    let Some((node, source)) = ends(&way) else {
        return refused(model, "It has no edge to move. Drag it onto a row instead.");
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
    match rules.landing_of_dragged_row(key, drop) {
        Some(landing) => vec![Effect::Apply(landing.command)],
        None => vec![],
    }
}

/// Where a dragged row would land if it were let go now, as the tree shows it while the row is dragged: a line
/// between rows, a ring round a row, or both, when a new edge would go last under the source of the line that's
/// under the pointer.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct TreeRowDropLandingShown {
    pub line_between_rows: Option<DropLineBetweenRows>,
    /// The row whose node would become a source of the dragged row's node, last among its edges.
    pub ring_round_row_key: Option<String>,
}

/// A line drawn against one row, indented to the level the dragged row would take.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct DropLineBetweenRows {
    pub row_key: String,
    pub depth: usize,
    /// Below the tree's last row, rather than above the row.
    pub is_below_last_row: bool,
    /// Only where the pointer is, because the row would go last under the ringed row, not on the line.
    pub is_faint: bool,
}

impl TreeRowDropLandingShown {
    fn line(line: DropLineBetweenRows) -> Self {
        Self {
            line_between_rows: Some(line),
            ring_round_row_key: None,
        }
    }

    fn ring(row_key: String) -> Self {
        Self {
            line_between_rows: None,
            ring_round_row_key: Some(row_key),
        }
    }
}

/// What a drop there does, and how the tree shows it beforehand. The same for both, so that the line
/// never promises a place the drop doesn't keep.
#[derive(Clone, Debug)]
pub(crate) struct LandingOfDraggedTreeRow {
    pub shown: TreeRowDropLandingShown,
    pub command: Command,
}

/// How near the line between two rows a drop has to be, in rows, to land on the line rather than in a row.
const LINE_BETWEEN_ROWS_REACH: f32 = 0.25;

/// What a dragged row's landing is worked out from, kept by the window so that it can show the landing while the
/// row moves, without a round through `update`.
#[derive(Clone, Debug, Default)]
pub(crate) struct TreeRowDropRules {
    rows_from_top: Vec<RowPlaceInTree>,
    followed_kind: String,
    /// The targets of each source's edges of the followed kind, in their order.
    followed_targets_by_source: HashMap<String, Vec<String>>,
}

#[derive(Clone, Debug)]
struct RowPlaceInTree {
    key: String,
    depth: usize,
}

/// Where in the tree a drop is, before it's known what that does.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum DropSpot {
    /// On the line above the row at this place, or below the last row when it's the number of rows.
    LineAboveRow(usize),
    IntoRow(usize),
}

/// The place among a source's edges that a line between rows stands for.
struct PlaceOnLine<'a> {
    source: &'a str,
    /// The source's own row, which a new edge is shown going into.
    source_row_key: String,
    place: usize,
    shown: DropLineBetweenRows,
}

impl TreeRowDropRules {
    pub(crate) fn from_model(model: &Model) -> Self {
        let rows = layout::rows(&model.tree(), &model.collapsed);
        let rows_from_top = rows.iter().map(|row| RowPlaceInTree {
            key: row.key.clone(),
            depth: row.depth,
        });
        let nodes = model.project.nodes.iter().chain(&model.project.archived);
        let followed_targets_by_source = nodes.map(|node| {
            let followed = node.edges.iter().filter(|edge| edge.kind == model.followed);
            let targets = followed.map(|edge| edge.to.clone()).collect();
            (node.id.clone(), targets)
        });
        Self {
            rows_from_top: rows_from_top.collect(),
            followed_kind: model.followed.clone(),
            followed_targets_by_source: followed_targets_by_source.collect(),
        }
    }

    /// `None` when a drop there would do nothing: past the tree, onto the row itself or inside it, where its
    /// node already is, or at the top level, which keeps no order.
    pub(crate) fn landing_of_dragged_row(
        &self,
        dragged_row_key: &str,
        drop: Drop,
    ) -> Option<LandingOfDraggedTreeRow> {
        let dragged_way = ids(dragged_row_key);
        let dragged_node = *dragged_way.last()?;
        let old_source = dragged_way.len().checked_sub(2).map(|at| dragged_way[at]);
        let adds_an_edge = drop.ctrl || old_source.is_none();
        match self.drop_spot(drop.at)? {
            DropSpot::IntoRow(row) => {
                let onto_row = &self.rows_from_top[row];
                let onto_node = *ids(&onto_row.key).last()?;
                if is_same_or_inside(&onto_row.key, dragged_row_key)
                    || self.leads_to(onto_node, dragged_node)
                {
                    return None;
                }
                let command = match (adds_an_edge, old_source) {
                    (false, Some(old_source)) => {
                        self.edge_move(old_source, dragged_node, Moved::Under(onto_node.into()))
                    }
                    _ => self.new_edge(onto_node, dragged_node),
                };
                let shown = TreeRowDropLandingShown::ring(onto_row.key.clone());
                Some(LandingOfDraggedTreeRow { shown, command })
            }
            DropSpot::LineAboveRow(boundary) => {
                let line = self.place_on_line(boundary, dragged_row_key)?;
                if line.source == dragged_node {
                    return None;
                }
                if adds_an_edge {
                    if self.leads_to(line.source, dragged_node) {
                        return None;
                    }
                    let faint_line = DropLineBetweenRows {
                        is_faint: true,
                        ..line.shown
                    };
                    let shown = TreeRowDropLandingShown {
                        line_between_rows: Some(faint_line),
                        ring_round_row_key: Some(line.source_row_key),
                    };
                    let command = self.new_edge(line.source, dragged_node);
                    return Some(LandingOfDraggedTreeRow { shown, command });
                }
                let old_source = old_source?;
                let moved = if line.source == old_source {
                    let siblings = self.followed_targets(old_source);
                    let from = siblings.iter().position(|id| id == dragged_node)?;
                    // Taken out first, the ones after it move up by one.
                    let to = if from < line.place {
                        line.place - 1
                    } else {
                        line.place
                    };
                    if to == from {
                        return None;
                    }
                    Moved::At(to)
                } else if self.leads_to(line.source, dragged_node) {
                    return None;
                } else {
                    Moved::UnderAtPlace {
                        new_source: line.source.into(),
                        place: line.place,
                    }
                };
                let command = self.edge_move(old_source, dragged_node, moved);
                Some(LandingOfDraggedTreeRow {
                    shown: TreeRowDropLandingShown::line(line.shown),
                    command,
                })
            }
        }
    }

    /// The top and bottom quarter of a row are its lines; past the tree's last line there's nothing to land on.
    fn drop_spot(&self, rows_from_top: f32) -> Option<DropSpot> {
        let count = self.rows_from_top.len();
        let past_the_tree = count as f32 + LINE_BETWEEN_ROWS_REACH;
        if count == 0 || !(0.0..past_the_tree).contains(&rows_from_top) {
            return None;
        }
        let row = rows_from_top.floor() as usize;
        let within_row = rows_from_top.fract();
        Some(if within_row < LINE_BETWEEN_ROWS_REACH {
            DropSpot::LineAboveRow(row)
        } else if within_row > 1.0 - LINE_BETWEEN_ROWS_REACH {
            DropSpot::LineAboveRow(row + 1)
        } else {
            DropSpot::IntoRow(row)
        })
    }

    /// A line is among the edges of the row below it, before that row; below the last row, after that one.
    fn place_on_line(&self, boundary: usize, dragged_row_key: &str) -> Option<PlaceOnLine<'_>> {
        let (row, is_below_last) = match self.rows_from_top.get(boundary) {
            Some(row_below) => (row_below, false),
            None => (self.rows_from_top.get(boundary.checked_sub(1)?)?, true),
        };
        let way = ids(&row.key);
        // At the top level, or inside the dragged row, where its node would go into itself.
        if way.len() < 2 || is_same_or_inside(&row.key, dragged_row_key) {
            return None;
        }
        let (source, beside) = (way[way.len() - 2], way[way.len() - 1]);
        let place_of_beside = self
            .followed_targets(source)
            .iter()
            .position(|id| id == beside)?;
        let place = if is_below_last {
            place_of_beside + 1
        } else {
            place_of_beside
        };
        let shown = DropLineBetweenRows {
            row_key: row.key.clone(),
            depth: row.depth,
            is_below_last_row: is_below_last,
            is_faint: false,
        };
        Some(PlaceOnLine {
            source,
            source_row_key: way[..way.len() - 1].join("/"),
            place,
            shown,
        })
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

    fn new_edge(&self, source: &str, node: &str) -> Command {
        Command::AddEdge(NewEdge {
            node: source.into(),
            way: EdgeDirection::Out,
            other: OtherEnd::Node(node.into()),
            kind: self.followed_kind.clone(),
            line: None,
        })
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

    /// `r` leads to `a`, `b` and `c`, and `a` to `a1`. `x` is under No edges.
    fn tree_with_one_root() -> TreeRowDropRules {
        let rows = ["r", "r/a", "r/a/a1", "r/b", "r/c"];
        let rows_from_top = rows.iter().map(|key| RowPlaceInTree {
            key: (*key).into(),
            depth: key.matches('/').count(),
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
        }
    }

    fn landing(dragged_row_key: &str, at: f32, ctrl: bool) -> Option<LandingOfDraggedTreeRow> {
        tree_with_one_root().landing_of_dragged_row(dragged_row_key, Drop { at, ctrl })
    }

    fn moved_to(landing: &LandingOfDraggedTreeRow) -> (&str, &Moved) {
        match &landing.command {
            Command::MoveEdge(moving) => (&moving.link.from, &moving.to),
            other => panic!("{other:?}"),
        }
    }

    fn new_edge_from(landing: &LandingOfDraggedTreeRow) -> (&str, &OtherEnd) {
        match &landing.command {
            Command::AddEdge(new) => (&new.node, &new.other),
            other => panic!("{other:?}"),
        }
    }

    fn line(row_key: &str, depth: usize) -> DropLineBetweenRows {
        DropLineBetweenRows {
            row_key: row_key.into(),
            depth,
            is_below_last_row: false,
            is_faint: false,
        }
    }

    fn line_above(row_key: &str, depth: usize) -> TreeRowDropLandingShown {
        TreeRowDropLandingShown::line(line(row_key, depth))
    }

    fn into(row_key: &str) -> TreeRowDropLandingShown {
        TreeRowDropLandingShown::ring(row_key.into())
    }

    #[test]
    fn a_row_dropped_on_the_line_between_its_siblings_takes_that_place() {
        let up = landing("r/c", 1.1, false).unwrap();
        assert_eq!(up.shown, line_above("r/a", 1));
        assert_eq!(moved_to(&up), ("r", &Moved::At(0)));
        // Taken out from before the line, so it's one place less.
        let down = landing("r/a", 4.0, false).unwrap();
        assert_eq!(down.shown, line_above("r/c", 1));
        assert_eq!(moved_to(&down), ("r", &Moved::At(1)));
        // The bottom quarter of a row is the line below it.
        assert_eq!(
            landing("r/a", 3.9, false).unwrap().shown,
            line_above("r/c", 1)
        );
    }

    #[test]
    fn a_row_dropped_on_a_line_among_another_source_goes_to_that_place_not_last() {
        let between = landing("r/b", 2.1, false).unwrap();
        assert_eq!(between.shown, line_above("r/a/a1", 2));
        let at_the_line = Moved::UnderAtPlace {
            new_source: "a".into(),
            place: 0,
        };
        assert_eq!(moved_to(&between), ("r", &at_the_line));
    }

    #[test]
    fn below_the_last_row_there_is_a_line_after_it() {
        let last = landing("r/a", 5.1, false).unwrap();
        let below = TreeRowDropLandingShown::line(DropLineBetweenRows {
            is_below_last_row: true,
            ..line("r/c", 1)
        });
        assert_eq!(last.shown, below);
        assert_eq!(moved_to(&last), ("r", &Moved::At(2)));
    }

    #[test]
    fn a_row_dropped_into_another_goes_under_it() {
        let under = landing("r/b", 1.5, false).unwrap();
        assert_eq!(under.shown, into("r/a"));
        assert_eq!(moved_to(&under), ("r", &Moved::Under("a".into())));
        let with_ctrl = landing("r/b", 1.5, true).unwrap();
        assert_eq!(
            new_edge_from(&with_ctrl),
            ("a", &OtherEnd::Node("b".into()))
        );
    }

    #[test]
    fn a_row_from_no_edges_gets_an_edge_from_where_it_is_dropped() {
        let into_b = landing("x", 3.5, false).unwrap();
        assert_eq!(into_b.shown, into("r/b"));
        assert_eq!(new_edge_from(&into_b), ("b", &OtherEnd::Node("x".into())));
        // A new edge goes last, so the line under the pointer is faint, and the line's source has the ring.
        let on_line = landing("x", 3.1, false).unwrap();
        let faint_line_and_ring = TreeRowDropLandingShown {
            line_between_rows: Some(DropLineBetweenRows {
                is_faint: true,
                ..line("r/b", 1)
            }),
            ring_round_row_key: Some("r".into()),
        };
        assert_eq!(on_line.shown, faint_line_and_ring);
        assert_eq!(new_edge_from(&on_line), ("r", &OtherEnd::Node("x".into())));
    }

    #[test]
    fn a_drop_that_would_change_nothing_lands_nowhere() {
        assert!(landing("r/a", 3.1, false).is_none(), "where it is already");
        assert!(landing("r/a", 2.5, false).is_none(), "inside itself");
        assert!(landing("r/a", 1.5, false).is_none(), "onto itself");
        assert!(landing("r/b", 0.5, false).is_none(), "onto its own source");
        assert!(
            landing("r/b", 0.1, false).is_none(),
            "the top level has no order"
        );
        assert!(
            landing("r/b", 6.0, false).is_none(),
            "past the tree, under No edges"
        );
        assert!(landing("r/b", -0.5, false).is_none(), "above the tree");
    }
}
