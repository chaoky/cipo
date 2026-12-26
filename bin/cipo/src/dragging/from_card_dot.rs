//! Dragging from the dot under a card on the map. Let go on another card, and a menu of kinds adds an edge to it.
//! Let go on empty map, and the menu for a new node adds a child of the followed kind, as the `+` on a row does.
//! The window draws the drag and opens the menus. Here is which card is under the pointer, why an item of the
//! menu of kinds is greyed out, and what the chosen one does.

use crate::{model::Model, ui, update::Effect};
use cipo_core::{
    Command, Edge, EdgeDirection, Link, NewEdge, OtherEnd, Project, Refusal, is_same_kind, label,
    layout,
};
use slint::SharedString;
use std::collections::HashMap;

/// The kind was chosen in the menu, so the edge goes out from the dragged card's node to the other one.
pub(crate) fn add_edge_after_card_dot_drop(
    from_node: String,
    to_node: String,
    kind: String,
) -> Vec<Effect> {
    let new_edge = NewEdge {
        node: from_node,
        way: EdgeDirection::Out,
        other: OtherEnd::Node(to_node),
        kind,
        line: None,
    };
    vec![Effect::Apply(Command::AddEdge(new_edge))]
}

/// A place on the map, in its own pixels: the same as a card's `x` and `y`, whatever the zoom.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct MapPoint {
    pub x: f32,
    pub y: f32,
}

/// The node of the card that's drawn on top at that place, if any.
pub(crate) fn node_of_card_under_map_point(
    cards: impl IntoIterator<Item = ui::Card>,
    point: MapPoint,
) -> Option<SharedString> {
    let covers_point = |card: &ui::Card| {
        let across = card.x <= point.x && point.x <= card.x + layout::CARD.width;
        let down = card.y <= point.y && point.y <= card.y + layout::CARD.height;
        across && down
    };
    // Later cards are drawn over earlier ones.
    let under = cards.into_iter().filter(covers_point).last();
    under.map(|card| card.node.id)
}

/// What the menu of kinds needs to know of every node, to grey out an edge that can't be added and say why.
/// The same reasons as `store::change` would give, worked out before the user chooses.
#[derive(Clone, Debug, Default)]
pub(crate) struct NewEdgeRulesForCardDotDrop {
    nodes_by_id: HashMap<String, NodeAsNewEdgeEnd>,
}

#[derive(Clone, Debug)]
struct NodeAsNewEdgeEnd {
    title: String,
    is_archived: bool,
    outgoing_edges: Vec<Edge>,
}

impl NewEdgeRulesForCardDotDrop {
    pub(crate) fn from_project(project: &Project) -> Self {
        let in_use = project.nodes.iter().map(|node| (node, false));
        let archived = project.archived.iter().map(|node| (node, true));
        let nodes_by_id = in_use.chain(archived).map(|(node, is_archived)| {
            let end = NodeAsNewEdgeEnd {
                title: node.title.clone(),
                is_archived,
                outgoing_edges: node.edges.clone(),
            };
            (node.id.clone(), end)
        });
        Self {
            nodes_by_id: nodes_by_id.collect(),
        }
    }

    pub(crate) fn from_model(model: &Model) -> Self {
        Self::from_project(&model.project)
    }

    /// Why an edge of this kind can't go from one node to the other. `None` when it can.
    pub(crate) fn why_edge_cannot_be_added(
        &self,
        from_node: &str,
        to_node: &str,
        kind: &str,
    ) -> Option<String> {
        if from_node == to_node {
            return Some(Refusal::OwnEdge.to_string());
        }
        // A node that's gone meanwhile is for `store::change` to refuse, with its own words.
        let source = self.nodes_by_id.get(from_node)?;
        let target = self.nodes_by_id.get(to_node)?;
        if let Some(archived) = [source, target].into_iter().find(|end| end.is_archived) {
            let title = archived.title.clone();
            return Some(Refusal::Archived { title }.to_string());
        }
        let leads_there_already =
            |edge: &Edge| edge.to == to_node && is_same_kind(&edge.kind, kind);
        if source.outgoing_edges.iter().any(leads_there_already) {
            let existing = Link {
                from: source.title.clone(),
                to: target.title.clone(),
                kind: label(kind),
            };
            return Some(Refusal::SameEdge(existing).to_string());
        }
        None
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::update::{Message, tests::sample, update};

    fn card_at(id: &str, x: f32, y: f32) -> ui::Card {
        let mut card = ui::Card {
            x,
            y,
            ..Default::default()
        };
        card.node.id = id.into();
        card
    }

    #[test]
    fn the_card_under_the_pointer_is_the_one_drawn_on_top() {
        let cards = || [card_at("under", 0., 0.), card_at("over", 100., 40.)];
        let at = |x, y| node_of_card_under_map_point(cards(), MapPoint { x, y });
        assert_eq!(at(10., 10.).as_deref(), Some("under"));
        assert_eq!(at(150., 60.).as_deref(), Some("over"), "both cover it");
        assert_eq!(at(320., 100.).as_deref(), Some("over"));
        assert_eq!(at(10., 100.), None, "below the first, left of the second");
        assert_eq!(at(400., 10.), None);
    }

    #[test]
    fn the_menu_of_kinds_says_why_an_edge_cannot_be_added() {
        let model = sample();
        let rules = NewEdgeRulesForCardDotDrop::from_model(&model);
        let existing = model.project.nodes.iter().find_map(|node| {
            let edge = node.edges.first()?;
            Some((node.id.clone(), edge.to.clone(), edge.kind.clone()))
        });
        let (from, to, kind) = existing.expect("the example has edges");
        let why = rules.why_edge_cannot_be_added(&from, &to, &kind).unwrap();
        assert!(why.contains("already leads from"), "{why}");
        let shouted = kind.to_uppercase();
        assert!(
            rules
                .why_edge_cannot_be_added(&from, &to, &shouted)
                .is_some(),
            "kinds don't differ by case"
        );
        assert!(
            rules
                .why_edge_cannot_be_added(&from, &to, "a kind nobody uses yet")
                .is_none()
        );
        assert!(
            rules.why_edge_cannot_be_added(&to, &from, &kind).is_none(),
            "the other way round, it's another edge"
        );
        let own = rules.why_edge_cannot_be_added(&from, &from, &kind).unwrap();
        assert_eq!(own, Refusal::OwnEdge.to_string());
    }

    #[test]
    fn an_archived_node_gets_no_new_edge_from_a_card_dot() {
        let mut project = sample().project;
        let archived = project.nodes.pop().unwrap();
        let title = archived.title.clone();
        let other = project.nodes[0].id.clone();
        project.archived.push(archived.clone());
        let rules = NewEdgeRulesForCardDotDrop::from_project(&project);
        let why = rules.why_edge_cannot_be_added(&other, &archived.id, "blocks");
        assert_eq!(why, Some(Refusal::Archived { title }.to_string()));
        assert!(
            rules
                .why_edge_cannot_be_added(&archived.id, &other, "blocks")
                .is_some()
        );
    }

    #[test]
    fn the_chosen_kind_adds_an_edge_out_of_the_dragged_card_node() {
        let mut model = sample();
        let effects = update(
            &mut model,
            Message::AddEdgeAfterCardDotDrop {
                from_node: "mail".into(),
                to_node: "pay".into(),
                kind: "blocks".into(),
            },
        );
        let [Effect::Apply(Command::AddEdge(new_edge))] = &effects[..] else {
            panic!("one edge to add");
        };
        assert_eq!(new_edge.node, "mail");
        assert_eq!(new_edge.way, EdgeDirection::Out);
        assert_eq!(new_edge.other, OtherEnd::Node("pay".into()));
        assert_eq!(new_edge.kind, "blocks");
        assert!(new_edge.line.is_none(), "a kind in use keeps its line");
    }
}
