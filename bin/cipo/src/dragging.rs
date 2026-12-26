//! Dragging rows in the tree, and Alt with the arrow keys, which do the same. A row's key is the way from its
//! root, so it tells which edge the row stands for: from the node before it in the key. Dragging from the dot under
//! a card on the map is in `from_card_dot`.

pub(crate) mod from_card_dot;

use crate::{model::Model, update::Effect};
use cipo_core::{Command, EdgeDirection, EdgeMove, Link, Moved, NewEdge, OtherEnd, layout};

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
    let rows = layout::rows(&model.tree(), &model.collapsed);
    let row = drop.at.floor() as usize;
    let Some(target) = rows.get(row.min(rows.len().saturating_sub(1))) else {
        return vec![];
    };
    let (is_between, target) = (drop.at.fract() < 0.25, ids(&target.key));
    let way = ids(key);
    let Some(node) = way.last().copied() else {
        return vec![];
    };
    let source = way.len().checked_sub(2).map(|at| way[at]);
    let onto = target.last().copied().unwrap_or_default();
    let onto_source = target.len().checked_sub(2).map(|at| target[at]);
    let command = match (source, is_between, drop.ctrl) {
        // Between rows of the same source: another place among them.
        (Some(source), true, false) if onto_source == Some(source) => {
            let siblings = siblings(model, source);
            let to = siblings.iter().position(|id| id == onto).unwrap_or(0);
            let from = siblings.iter().position(|id| id == node).unwrap_or(0);
            let to = if from < to { to - 1 } else { to };
            Command::MoveEdge(EdgeMove {
                link: link(model, source, node),
                to: Moved::At(to),
            })
        }
        // Between rows of another source: into that one.
        (Some(source), true, false) => match onto_source {
            Some(new) => moved(model, source, node, new),
            None => return vec![],
        },
        (Some(source), false, false) => moved(model, source, node, onto),
        // Without an edge to move, or with Ctrl held, it gets another one.
        (None, _, _) | (_, _, true) => {
            let onto = if is_between {
                onto_source.unwrap_or(onto)
            } else {
                onto
            };
            Command::AddEdge(NewEdge {
                node: onto.into(),
                way: EdgeDirection::Out,
                other: OtherEnd::Node(node.into()),
                kind: model.followed.clone(),
                line: None,
            })
        }
    };
    if onto == node && !is_between {
        return vec![];
    }
    vec![Effect::Apply(command)]
}

fn moved(model: &Model, source: &str, node: &str, new: &str) -> Command {
    Command::MoveEdge(EdgeMove {
        link: link(model, source, node),
        to: Moved::Under(new.into()),
    })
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
