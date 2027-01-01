//! The list at the foot of a text in Focus: the notes and recaps whose text links to the node, as Obsidian's
//! backlinks do. Which ones they are is worked out in `cipo-core`, for the window and Claude alike; this says how
//! each row reads.

use crate::{model::Model, ui, view::Descendants, view::info};
use cipo_core::{Node, NodeLinkingHere, nodes_linking_to};

pub(crate) fn rows_linking_to(
    model: &Model,
    inside: &Descendants,
    target: &Node,
) -> Vec<ui::NodeLinkingHereRow> {
    nodes_linking_to(&model.project, &target.id)
        .into_iter()
        .filter_map(|linking| row(model, inside, &linking))
        .collect()
}

fn row(
    model: &Model,
    inside: &Descendants,
    linking: &NodeLinkingHere,
) -> Option<ui::NodeLinkingHereRow> {
    let source = model.project.node(&linking.source_node_id)?;
    Some(ui::NodeLinkingHereRow {
        node: info(model, inside, source),
        line: linking.first_line_linking_here.as_str().into(),
        more: more_about(linking).into(),
    })
}

/// What the title and the line don't say: that it links here more than once, or is in the archive.
fn more_about(linking: &NodeLinkingHere) -> String {
    let links = (linking.number_of_links_here > 1)
        .then(|| format!("{} links", linking.number_of_links_here));
    let archived = linking.source_is_archived.then(|| "Archived".to_string());
    let parts: Vec<String> = links.into_iter().chain(archived).collect();
    parts.join(" · ")
}

#[cfg(test)]
mod tests {
    use super::*;

    fn linking(number_of_links_here: usize, source_is_archived: bool) -> NodeLinkingHere {
        NodeLinkingHere {
            source_node_id: "cart".into(),
            source_is_archived,
            first_line_linking_here: "Tell Checkout".into(),
            number_of_links_here,
        }
    }

    #[test]
    fn says_only_what_the_title_and_line_leave_out() {
        assert_eq!(more_about(&linking(1, false)), "");
        assert_eq!(more_about(&linking(3, false)), "3 links");
        assert_eq!(more_about(&linking(1, true)), "Archived");
        assert_eq!(more_about(&linking(2, true)), "2 links · Archived");
    }
}
