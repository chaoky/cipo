//! An agent's title and its Claude Code session name are one name, whichever side changes it. Each side
//! is compared with the last name both agreed on, to tell which one changed.

use crate::{Kind, Node, Project};

/// The name of a node's Claude Code session. Claude Code renames the newer of two sessions with one name,
/// and messages go by name, so an agent that shares its title with another one has its ID added.
pub fn session_name(project: &Project, node: &Node) -> String {
    let agents = project
        .nodes
        .iter()
        .filter(|other| other.kind == Kind::Agent);
    let mut twins = agents.filter(|other| other.id != node.id && other.title == node.title);
    match twins.next() {
        Some(_) => format!("{} ({})", node.title, node.id),
        None => node.title.clone(),
    }
}

/// The title that a session's name stands for: without the ID that [`session_name`] may have added.
pub fn title_in<'a>(name: &'a str, node: &Node) -> &'a str {
    name.strip_suffix(&format!(" ({})", node.id))
        .unwrap_or(name)
}

/// What has to happen so both sides have the same name.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum NameSync {
    Same,
    /// Claude Code gets the node's title.
    ToClaude(String),
    /// The node gets the name that was set in Claude Code, as with `/rename`.
    ToCipo(String),
}

/// `claude` is what the hook was told, if anything. If both sides have changed, the node's title wins.
pub fn sync_names(title: &str, claude: Option<&str>, agreed: Option<&str>) -> NameSync {
    let claude = claude.map(str::trim).filter(|name| !name.is_empty());
    match claude {
        Some(name) if name == title => NameSync::Same,
        Some(name) if agreed == Some(title) => NameSync::ToCipo(name.into()),
        _ if agreed == Some(title) && claude.is_none() => NameSync::Same,
        _ => NameSync::ToClaude(title.into()),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn agents_with_one_title_get_their_ids_in_their_session_names() {
        let mut project = crate::map::graph::tests::project(&[("a", ""), ("b", ""), ("c", "")]);
        for node in &mut project.nodes {
            node.title = "New agent".into();
        }
        project.nodes[0].kind = Kind::Agent;
        let name = |project: &Project, at: usize| session_name(project, &project.nodes[at]);
        assert_eq!(name(&project, 0), "New agent", "the others are notes");
        project.nodes[1].kind = Kind::Agent;
        assert_eq!(name(&project, 0), "New agent (a)");
        assert_eq!(title_in(&name(&project, 1), &project.nodes[1]), "New agent");
        assert_eq!(title_in("Other (a)", &project.nodes[1]), "Other (a)");
    }

    #[test]
    fn whichever_side_changed_the_name_gives_it_to_the_other() {
        let to_claude = |name: &str| NameSync::ToClaude(name.into());
        assert_eq!(sync_names("Pay", Some("Pay"), Some("Old")), NameSync::Same);
        assert_eq!(
            sync_names("Pay", Some("Payments"), Some("Pay")),
            NameSync::ToCipo("Payments".into())
        );
        assert_eq!(
            sync_names("Pay", Some("Old"), Some("Old")),
            to_claude("Pay"),
            "renamed in Cipó"
        );
        assert_eq!(
            sync_names("Pay", Some("Both"), Some("Old")),
            to_claude("Pay"),
            "both: Cipó wins"
        );
        assert_eq!(
            sync_names("Pay", None, None),
            to_claude("Pay"),
            "never agreed yet"
        );
        assert_eq!(sync_names("Pay", None, Some("Pay")), NameSync::Same);
        assert_eq!(sync_names("Pay", Some(" "), Some("Pay")), NameSync::Same);
    }
}
