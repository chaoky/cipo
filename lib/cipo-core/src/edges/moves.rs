//! Moving an edge, which is what dragging a row does: to another source, or to another place among the
//! edges of its source.

use crate::{
    Actor, Detail, Edge, Graph, Link, Refusal, RuleContext, Verb, command::Change, command::Write,
    command::allowed, command::with_edge, edges::named,
};

/// Where an edge goes.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Moved {
    /// From another node, the new source. It goes last among that one's edges of its kind.
    Under(String),
    /// From another node, the new source, at this place among that one's edges of its kind, counted from 0.
    /// Where a row dropped on the line between two rows of another source goes.
    UnderAtPlace { new_source: String, place: usize },
    /// To this place among its source's edges of the same kind, counted from 0.
    At(usize),
}

/// The edge `link`, and where it goes.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct EdgeMove {
    pub link: Link,
    pub to: Moved,
}

pub(crate) fn move_edge(
    now: &RuleContext,
    moving: &EdgeMove,
    actor: &Actor,
) -> Result<Change, Refusal> {
    let Link { from, to, kind } = &moving.link;
    let source = allowed(now, Verb::MoveEdge, from, actor)?;
    let target = allowed(now, Verb::MoveEdge, to, actor)?;
    let edge = Edge {
        to: to.clone(),
        kind: kind.clone(),
    };
    if !source.edges.contains(&edge) {
        return Err(Refusal::NoEdge(named(kind, &source.title, &target.title)));
    }
    let detail = |from: &str| Detail::Edge {
        from: from.into(),
        to: target.title.clone(),
    };
    let (writes, detail) = match &moving.to {
        Moved::At(place) => (
            vec![Write::Save(placed(source, &edge, *place))],
            detail(&source.title),
        ),
        Moved::Under(new_source) => {
            let new_source = allowed(now, Verb::MoveEdge, new_source, actor)?;
            let place_last = new_source.edges.len();
            let writes = moved_to_new_source(now, source, new_source, target, &edge, place_last)?;
            (writes, detail(&new_source.title))
        }
        Moved::UnderAtPlace { new_source, place } => {
            let new_source = allowed(now, Verb::MoveEdge, new_source, actor)?;
            let writes = moved_to_new_source(now, source, new_source, target, &edge, *place)?;
            (writes, detail(&new_source.title))
        }
    };
    Ok(Change {
        node: from.clone(),
        writes,
        detail: Some(detail),
        ..Change::new(Verb::MoveEdge)
    })
}

/// The edge taken from its old source and given to the new one, at `place` among the new one's edges of its kind.
fn moved_to_new_source(
    now: &RuleContext,
    old_source: &crate::Node,
    new_source: &crate::Node,
    target: &crate::Node,
    edge: &Edge,
    place: usize,
) -> Result<Vec<Write>, Refusal> {
    if new_source.id == target.id {
        return Err(Refusal::OwnEdge);
    }
    if new_source.edges.contains(edge) {
        let kind = &edge.kind;
        return Err(Refusal::SameEdge(named(
            kind,
            &new_source.title,
            &target.title,
        )));
    }
    // A node would end up inside itself, and its rows would go round.
    let graph = Graph::new(now.project, &edge.kind);
    if graph.inside(target).contains(&new_source.id[..]) {
        let title = target.title.clone();
        return Err(Refusal::IntoItself { title });
    }
    let mut old_source = old_source.clone();
    old_source.edges.retain(|other| other != edge);
    old_source.version += 1;
    let mut new_source = with_edge(new_source, edge.clone());
    put_edge_at_place_among_its_kind(&mut new_source, edge, place);
    Ok(vec![Write::Save(old_source), Write::Save(new_source)])
}

/// The edge at `place` among its own kind. The other kinds keep their places in the file.
fn placed(source: &crate::Node, edge: &Edge, place: usize) -> crate::Node {
    let mut node = source.clone();
    put_edge_at_place_among_its_kind(&mut node, edge, place);
    node.version += 1;
    node
}

/// Moves the node's `edge` to `place` among the edges of its kind, counted from 0. Past the end is last.
pub(crate) fn put_edge_at_place_among_its_kind(node: &mut crate::Node, edge: &Edge, place: usize) {
    let slots: Vec<usize> = (0..node.edges.len())
        .filter(|at| node.edges[*at].kind == edge.kind)
        .collect();
    let mut same: Vec<Edge> = slots.iter().map(|at| node.edges[*at].clone()).collect();
    same.retain(|other| other != edge);
    same.insert(place.min(same.len()), edge.clone());
    for (slot, edge) in slots.into_iter().zip(same) {
        node.edges[slot] = edge;
    }
}
