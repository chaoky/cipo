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
        Moved::Under(new) => {
            let new = allowed(now, Verb::MoveEdge, new, actor)?;
            if new.id == target.id {
                return Err(Refusal::OwnEdge);
            }
            if new.edges.contains(&edge) {
                return Err(Refusal::SameEdge(named(kind, &new.title, &target.title)));
            }
            // A node would end up inside itself, and its rows would go round.
            let graph = Graph::new(now.project, kind);
            if graph.inside(target).contains(&new.id[..]) {
                let title = target.title.clone();
                return Err(Refusal::IntoItself { title });
            }
            let mut old = source.clone();
            old.edges.retain(|other| *other != edge);
            old.version += 1;
            let writes = vec![Write::Save(old), Write::Save(with_edge(new, edge))];
            (writes, detail(&new.title))
        }
    };
    Ok(Change {
        node: from.clone(),
        writes,
        detail: Some(detail),
        ..Change::new(Verb::MoveEdge)
    })
}

/// The edge at `place` among its own kind. The other kinds keep their places in the file.
fn placed(source: &crate::Node, edge: &Edge, place: usize) -> crate::Node {
    let mut node = source.clone();
    let slots: Vec<usize> = (0..node.edges.len())
        .filter(|at| node.edges[*at].kind == edge.kind)
        .collect();
    let mut same: Vec<Edge> = slots.iter().map(|at| node.edges[*at].clone()).collect();
    same.retain(|other| other != edge);
    same.insert(place.min(same.len()), edge.clone());
    for (slot, edge) in slots.into_iter().zip(same) {
        node.edges[slot] = edge;
    }
    node.version += 1;
    node
}
