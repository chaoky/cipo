//! What the tools answer, and how a refusal is told to an agent.

use crate::{Readiness, Started};
use anyhow::Result;
use cipo_core::{AppliedChange, Edge, Link, Node, Project, Refusal, Version};
use serde_json::{Value, json};

pub(crate) const UNDOABLE: &str = "Only deleting, archiving, editing and changes to edges can be undone, and only your last change.";

/// The nodes that a change has put into the archive, or taken out.
pub(crate) fn moved(done: &AppliedChange) -> Vec<Value> {
    let (before, after) = (&done.before, &done.loaded.project);
    let is_moved = |node: &&Node| before.get(&node.id).is_some() != after.get(&node.id).is_some();
    let nodes = after.all().filter(is_moved);
    nodes
        .map(|node| json!({ "id": node.id, "title": node.title }))
        .collect()
}

pub(crate) fn has_edge(project: &Project, link: &Link) -> bool {
    let edges = project
        .node(&link.from)
        .into_iter()
        .flat_map(|node| &node.edges);
    edges
        .into_iter()
        .any(|edge| edge.to == link.to && edge.kind == link.kind)
}

/// Both ways, for a reason. Empty if one of the nodes isn't there, because the reason says so already.
pub(crate) fn edges_between(project: &Project, link: &Link) -> String {
    if project.node(&link.from).is_none() || project.node(&link.to).is_none() {
        return String::new();
    }
    let ways = [(&link.from, &link.to), (&link.to, &link.from)];
    let edges = ways.into_iter().flat_map(|(from, to)| {
        let edges = project.node(from).into_iter().flat_map(|node| &node.edges);
        let edges = edges.filter(move |edge| edge.to == *to);
        edges.map(move |edge| format!("\"{}\" from {from} to {to}", edge.kind))
    });
    let edges: Vec<_> = edges.collect();
    if edges.is_empty() {
        " There are no edges between them.".into()
    } else {
        format!(" Between them: {}.", edges.join(", "))
    }
}

pub(crate) fn edge_value(Link { from, to, kind }: &Link) -> Value {
    json!({ "from": from, "to": to, "kind": kind })
}

pub(crate) fn with_warning(mut answer: Value, warning: Option<String>) -> String {
    if let Some(warning) = warning {
        answer["warning"] = warning.into();
    }
    answer.to_string()
}

pub(crate) fn read_version(text: &str) -> Result<Version, String> {
    let version = text.parse();
    version.map_err(|error: anyhow::Error| format!("{error:#}. read_node gives the current one."))
}

/// With what an agent can do about it.
pub(crate) fn explain_refusal(refusal: Refusal) -> String {
    match &refusal {
        Refusal::NoNode(_) => format!("{refusal} search_nodes lists them."),
        Refusal::Broken(_) => {
            format!("Its file in .cipo has a mistake. Nothing was changed. {refusal}")
        }
        Refusal::Archived { .. } => format!("{refusal} restore_node brings it back."),
        Refusal::Working { .. } => {
            format!("{refusal} Wait for it, or ask the user to interrupt it.")
        }
        Refusal::Unsent { title } => {
            format!("The user has unsent text in \"{title}\". Leave it on.")
        }
        Refusal::Expired { title } | Refusal::Elsewhere { title } => {
            format!("\"{title}\" can't be resumed: {refusal}.")
        }
        Refusal::Changed { title } => format!(
            "\"{title}\" has changed since you read it. Nothing was changed. Read it again with \
             read_node, and use its new version."
        ),
        Refusal::Late => format!("{refusal} {UNDOABLE}"),
        Refusal::Own(_)
        | Refusal::NotArchived { .. }
        | Refusal::NothingToStart
        | Refusal::NoRex
        | Refusal::Unknown
        | Refusal::NotYours
        | Refusal::Moved { .. }
        | Refusal::LeadsNowhere { .. }
        | Refusal::SameEdge(_)
        | Refusal::NoEdge(_)
        | Refusal::OwnEdge
        | Refusal::IntoItself { .. }
        | Refusal::NoKind(_)
        | Refusal::KindExists(_)
        | Refusal::Settings(_)
        | Refusal::Wrong(_) => refusal.to_string(),
    }
}

pub(crate) fn explain(error: anyhow::Error) -> String {
    match error.downcast::<Refusal>() {
        Ok(refusal) => explain_refusal(refusal),
        Err(error) => format!("{error:#}"),
    }
}

pub(crate) fn why_not_started(node: &Node, error: anyhow::Error) -> String {
    let title = &node.title;
    let is_lost = matches!(
        error.downcast_ref(),
        Some(Refusal::Expired { .. } | Refusal::Elsewhere { .. })
    );
    match (error.is::<Refusal>(), is_lost && !node.body.is_empty()) {
        (_, true) => format!(
            "{} Its recap is in read_node; create a new agent to go on from it.",
            explain(error)
        ),
        (true, false) => explain(error),
        (false, _) => format!("\"{title}\" didn't start: {error:#}"),
    }
}

/// What the creator of an agent needs to talk to it.
pub(crate) fn session(started: Result<Started>) -> Value {
    match started {
        Ok(Started {
            name,
            session,
            readiness,
        }) => json!({
            "name": name,
            "session_id": session,
            "state": match readiness {
                Readiness::Ready => "ready for a message".into(),
                Readiness::NeedsUser(question) => {
                    format!("can't take messages until the user opens it and answers: {question}")
                }
                Readiness::Starting => "still starting. ListAgents shows it once it's ready".into(),
            },
        }),
        Err(error) => json!({
            "state": format!("not started: {error:#}. It starts when the user opens it"),
        }),
    }
}

/// What a list says about a node.
pub(crate) fn brief(node: &Node) -> Value {
    json!({
        "id": node.id,
        "kind": node.kind,
        "title": node.title,
        "version": node.version().to_string(),
        "gist": node.gist(),
    })
}

/// Everything about a node.
pub(crate) fn whole(project: &Project, node: &Node) -> Value {
    let mut answer = brief(node);
    answer["text"] = json!(node.body);
    answer["dir"] = json!(node.dir);
    answer["edges"] = project
        .edges_of(node)
        .filter_map(|edge| Some(end(project, edge, project.node(&edge.to)?)))
        .collect();
    answer["incoming"] = project
        .incoming(&node.id)
        .map(|(source, edge)| end(project, edge, source))
        .collect();
    answer
}

/// The other end of an edge.
pub(crate) fn end(project: &Project, edge: &Edge, node: &Node) -> Value {
    let mut end = json!({ "kind": edge.kind, "node": node.id, "title": node.title });
    if project.archived(&node.id).is_some() {
        end["archived"] = true.into();
    }
    end
}
