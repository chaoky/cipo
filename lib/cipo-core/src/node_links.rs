//! Links in a node's text to other nodes, as in `[Checkout](node:21bc)`, and the backlinks they make: for one
//! node, the notes and recaps that link to it. A link isn't an edge. It lives in the text, and changes nothing in
//! the tree or on the map.

use crate::{Node, Project};

/// A node whose text links to the one asked about.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct NodeLinkingHere {
    pub source_node_id: String,
    pub source_is_archived: bool,
    /// The first line of the source's text with a link here, as it reads: links show as their words, and the
    /// marks at the start of a list item or a heading are left out.
    pub first_line_linking_here: String,
    /// How many links to the node the source's text has, one or more.
    pub number_of_links_here: usize,
}

/// The nodes whose text links to `target_node_id`, the open ones by title, then the archived ones. A node's
/// links to itself don't count.
pub fn nodes_linking_to(project: &Project, target_node_id: &str) -> Vec<NodeLinkingHere> {
    let open = project.nodes.iter().map(|node| (node, false));
    let archived = project.archived.iter().map(|node| (node, true));
    open.chain(archived)
        .filter(|(source, _)| source.id != target_node_id)
        .filter_map(|(source, is_archived)| linking_here(source, is_archived, target_node_id))
        .collect()
}

fn linking_here(source: &Node, is_archived: bool, target_node_id: &str) -> Option<NodeLinkingHere> {
    let lines_linking_here: Vec<(&str, usize)> = lines_outside_code_blocks(&source.body)
        .map(|line| (line, count_links_to(line, target_node_id)))
        .filter(|&(_, count)| count > 0)
        .collect();
    let &(first_line, _) = lines_linking_here.first()?;
    Some(NodeLinkingHere {
        source_node_id: source.id.clone(),
        source_is_archived: is_archived,
        first_line_linking_here: readable_line(first_line),
        number_of_links_here: lines_linking_here.iter().map(|&(_, count)| count).sum(),
    })
}

/// The IDs that a line of markdown links to, in order, as often as it names them. Links inside inline code,
/// between backticks, are only shown, not followed.
fn node_ids_linked_from_line(line: &str) -> Vec<&str> {
    parts_outside_inline_code(line)
        .flat_map(node_links_in_part)
        .map(|link| link.node_id)
        .collect()
}

fn count_links_to(line: &str, target_node_id: &str) -> usize {
    node_ids_linked_from_line(line)
        .into_iter()
        .filter(|&id| id == target_node_id)
        .count()
}

/// Code blocks, between lines of three backticks, are shown as they are, so a link in one isn't a link.
fn lines_outside_code_blocks(markdown: &str) -> impl Iterator<Item = &str> {
    let mut inside_code_block = false;
    markdown.lines().filter(move |line| {
        if line.trim().starts_with("```") {
            inside_code_block = !inside_code_block;
            return false;
        }
        !inside_code_block
    })
}

/// The stretches of a line that aren't between backticks.
fn parts_outside_inline_code(line: &str) -> impl Iterator<Item = &str> {
    line.split('`').step_by(2)
}

/// One `[words](node:id)` in a line.
struct NodeLinkInText<'a> {
    /// Where `[` is, in bytes, and where the link ends, after `)`.
    start: usize,
    end: usize,
    words: &'a str,
    node_id: &'a str,
}

const NODE_LINK_MIDDLE: &str = "](node:";

fn node_links_in_part(part: &str) -> Vec<NodeLinkInText<'_>> {
    let mut links = vec![];
    let mut searched_up_to = 0;
    while let Some(found) = part[searched_up_to..].find(NODE_LINK_MIDDLE) {
        let middle = searched_up_to + found;
        searched_up_to = middle + NODE_LINK_MIDDLE.len();
        if let Some(link) = node_link_around(part, middle) {
            searched_up_to = link.end;
            links.push(link);
        }
    }
    links
}

/// The link whose `](node:` starts at `middle`, if it has its `[` before and its `)` after.
fn node_link_around(part: &str, middle: usize) -> Option<NodeLinkInText<'_>> {
    let start = part[..middle].rfind('[')?;
    let id_start = middle + NODE_LINK_MIDDLE.len();
    let id_length = part[id_start..].find(')')?;
    let node_id = &part[id_start..id_start + id_length];
    if node_id.is_empty() || node_id.contains(char::is_whitespace) {
        return None;
    }
    Some(NodeLinkInText {
        start,
        end: id_start + id_length + 1,
        words: &part[start + 1..middle],
        node_id,
    })
}

/// The line as it reads in Focus, short of its styles.
fn readable_line(line: &str) -> String {
    let without_marks = without_leading_marks(line.trim());
    with_node_links_as_words(without_marks)
        .replace("**", "")
        .replace("__", "")
}

fn without_leading_marks(line: &str) -> &str {
    let line = line.trim_start_matches('#').trim_start();
    let line = [
        "- [ ] ", "- [x] ", "- [X] ", "* [ ] ", "* [x] ", "- ", "* ", "+ ", "> ",
    ]
    .iter()
    .find_map(|mark| line.strip_prefix(mark))
    .unwrap_or(line);
    line.trim_start()
}

fn with_node_links_as_words(line: &str) -> String {
    let mut readable = String::new();
    let mut copied_up_to = 0;
    for link in node_links_in_part(line) {
        readable.push_str(&line[copied_up_to..link.start]);
        readable.push_str(link.words);
        copied_up_to = link.end;
    }
    readable.push_str(&line[copied_up_to..]);
    readable
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{Kind, Settings};

    fn node(id: &str, title: &str, body: &str) -> Node {
        Node {
            id: id.into(),
            kind: Kind::Note,
            title: title.into(),
            dir: None,
            version: 1,
            edges: vec![],
            body: body.into(),
        }
    }

    fn project(nodes: Vec<Node>, archived: Vec<Node>) -> Project {
        Project {
            folder: "/nowhere".into(),
            settings: Settings::default(),
            settings_problem: None,
            nodes,
            archived,
            broken: vec![],
        }
    }

    #[test]
    fn finds_every_node_link_in_a_line_in_order() {
        let line = "See [Checkout](node:pay), [the site](https://example.com) and [Pay](node:pay) or [Mail](node:mail).";
        assert_eq!(node_ids_linked_from_line(line), ["pay", "pay", "mail"]);
    }

    #[test]
    fn links_in_code_or_without_both_brackets_are_not_links() {
        for line in [
            "`[Checkout](node:pay)`",
            "Checkout](node:pay)",
            "[Checkout](node:pay",
            "[Checkout](node:)",
            "[Checkout](node:two words)",
        ] {
            assert!(node_ids_linked_from_line(line).is_empty(), "{line}");
        }
        assert_eq!(
            node_ids_linked_from_line("`code` then [Checkout](node:pay)"),
            ["pay"]
        );
    }

    #[test]
    fn lists_the_nodes_that_link_here_with_their_first_line_and_count() {
        let project = project(
            vec![
                node(
                    "cart",
                    "Cart",
                    "# Cart\n- [ ] Tell [Checkout](node:pay) when it's settled\nAsk [Checkout](node:pay) **again**",
                ),
                node("pay", "Checkout", "Links to [itself](node:pay)."),
                node("words", "Words", "Nothing about it."),
            ],
            vec![node("old", "Old plan", "> Before [Checkout](node:pay)")],
        );
        assert_eq!(
            nodes_linking_to(&project, "pay"),
            [
                NodeLinkingHere {
                    source_node_id: "cart".into(),
                    source_is_archived: false,
                    first_line_linking_here: "Tell Checkout when it's settled".into(),
                    number_of_links_here: 2,
                },
                NodeLinkingHere {
                    source_node_id: "old".into(),
                    source_is_archived: true,
                    first_line_linking_here: "Before Checkout".into(),
                    number_of_links_here: 1,
                },
            ]
        );
    }

    #[test]
    fn a_link_inside_a_code_block_is_only_shown() {
        let project = project(
            vec![node("a", "A", "```\n[Checkout](node:pay)\n```\nno link")],
            vec![],
        );
        assert!(nodes_linking_to(&project, "pay").is_empty());
    }

    #[test]
    fn other_links_in_the_line_read_as_their_words_too() {
        assert_eq!(
            readable_line("## Send with [Mail](node:mail), after [Checkout](node:pay)"),
            "Send with Mail, after Checkout"
        );
    }
}
