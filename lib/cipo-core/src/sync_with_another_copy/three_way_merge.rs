//! Joins what changed here and in the other copy since they last agreed, as git does with two branches.
//!
//! - **Text**, line by line: a part that changed on one side only takes that side's lines, and the same change on
//!   both sides is taken once. Two different changes to the same lines can't be joined.
//! - **Edges** are a set: one added on either side is there, one removed on either side is gone. They never clash.
//!   The order is this copy's, with the other's new ones after them.
//! - **The rest**, such as the title: whichever side changed it, or this copy's when both did.

use crate::{Edge, sync_with_another_copy::NodeContentThatSyncs};

/// What joining two versions of a text came to.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum MergedText {
    Joined(String),
    /// Both changed the same lines, differently.
    Clashed,
}

/// A node's content as both sides changed it, and whether any part of it couldn't be joined. This copy's part is
/// kept where it couldn't.
pub(crate) struct MergedNode {
    pub content: NodeContentThatSyncs,
    pub has_clash: bool,
}

/// `base` is how both had it when they last agreed. Without one, as when both sides made a node with the same
/// ID, it's as if it had been empty.
pub(crate) fn merge_node(
    base: Option<&NodeContentThatSyncs>,
    here: &NodeContentThatSyncs,
    there: &NodeContentThatSyncs,
) -> MergedNode {
    let text = merge_lines_of_text(base.map_or("", |base| &base.text), &here.text, &there.text);
    let (title, title_clashes) = merge_one_value(base.map(|b| &b.title), &here.title, &there.title);
    let (dir, dir_clashes) = merge_one_value(base.map(|b| &b.dir), &here.dir, &there.dir);
    let (kind, kind_clashes) = merge_one_value(base.map(|b| &b.kind), &here.kind, &there.kind);
    let (is_archived, _) = merge_one_value(
        base.map(|b| &b.is_archived),
        &here.is_archived,
        &there.is_archived,
    );
    let edges = merge_edges(
        base.map_or(&[][..], |b| &b.edges),
        &here.edges,
        &there.edges,
    );
    let (text, text_clashes) = match text {
        MergedText::Joined(text) => (text, false),
        MergedText::Clashed => (here.text.clone(), true),
    };
    MergedNode {
        content: NodeContentThatSyncs {
            kind,
            title,
            dir,
            text,
            edges,
            is_archived,
        },
        // Where it's archived isn't worth a copy: it can be put back in a click.
        has_clash: text_clashes || title_clashes || dir_clashes || kind_clashes,
    }
}

/// The side that changed it, or this one's, with whether both changed it differently.
fn merge_one_value<T: Clone + PartialEq>(base: Option<&T>, here: &T, there: &T) -> (T, bool) {
    if here == there || Some(there) == base {
        (here.clone(), false)
    } else if Some(here) == base {
        (there.clone(), false)
    } else {
        (here.clone(), true)
    }
}

/// This side's edges in their order, without those that the other side removed, and with the ones it added.
fn merge_edges(base: &[Edge], here: &[Edge], there: &[Edge]) -> Vec<Edge> {
    let removed_there = |edge: &&Edge| base.contains(edge) && !there.contains(edge);
    let kept_here = here.iter().filter(|edge| !removed_there(edge));
    let added_there = there
        .iter()
        .filter(|edge| !base.contains(edge) && !here.contains(edge));
    kept_here.chain(added_there).cloned().collect()
}

/// Joins two texts that both started from `base`, line by line.
pub fn merge_lines_of_text(base: &str, here: &str, there: &str) -> MergedText {
    if here == there || there == base {
        return MergedText::Joined(here.into());
    }
    if here == base {
        return MergedText::Joined(there.into());
    }
    let (base, here, there) = (lines(base), lines(here), lines(there));
    let here_matches = lines_kept_from_base(&base, &here);
    let there_matches = lines_kept_from_base(&base, &there);
    let mut joined: Vec<&str> = vec![];
    let (mut in_base, mut in_here, mut in_there) = (0, 0, 0);
    let kept_on_both_sides = (0..base.len())
        .filter_map(|line| Some((line, here_matches[line]?, there_matches[line]?)))
        // A pair of matches can cross only if one side moved lines about; those go in the part between.
        .collect::<Vec<_>>();
    for (line, line_here, line_there) in kept_on_both_sides {
        if line < in_base || line_here < in_here || line_there < in_there {
            continue;
        }
        let part = ChangedPart {
            base: &base[in_base..line],
            here: &here[in_here..line_here],
            there: &there[in_there..line_there],
        };
        match part.joined() {
            Some(lines) => joined.extend(lines),
            None => return MergedText::Clashed,
        }
        joined.push(base[line]);
        (in_base, in_here, in_there) = (line + 1, line_here + 1, line_there + 1);
    }
    let last = ChangedPart {
        base: &base[in_base..],
        here: &here[in_here..],
        there: &there[in_there..],
    };
    match last.joined() {
        Some(lines) => joined.extend(last_lines(lines)),
        None => return MergedText::Clashed,
    }
    MergedText::Joined(joined.join("\n"))
}

/// The lines between two that both sides kept from the base.
struct ChangedPart<'a> {
    base: &'a [&'a str],
    here: &'a [&'a str],
    there: &'a [&'a str],
}

impl<'a> ChangedPart<'a> {
    fn joined(&self) -> Option<&'a [&'a str]> {
        if self.here == self.there || self.there == self.base {
            Some(self.here)
        } else if self.here == self.base {
            Some(self.there)
        } else {
            None
        }
    }
}

fn last_lines<'a>(lines: &'a [&'a str]) -> impl Iterator<Item = &'a str> {
    lines.iter().copied()
}

fn lines(text: &str) -> Vec<&str> {
    text.split('\n').collect()
}

/// For each line of the base, the line of `changed` that it became, if it's still there: the longest common
/// subsequence. Long texts that have nothing to do with each other would take long to compare, so past a size
/// only the lines at the start and end that are the same count.
fn lines_kept_from_base(base: &[&str], changed: &[&str]) -> Vec<Option<usize>> {
    const MOST_LINE_PAIRS_COMPARED: usize = 4_000_000;
    let same_at_start = base.iter().zip(changed).take_while(|(a, b)| a == b).count();
    let rest_of_base = &base[same_at_start..];
    let rest_of_changed = &changed[same_at_start..];
    let same_at_end = rest_of_base
        .iter()
        .rev()
        .zip(rest_of_changed.iter().rev())
        .take_while(|(a, b)| a == b)
        .count();
    let middle_of_base = &rest_of_base[..rest_of_base.len() - same_at_end];
    let middle_of_changed = &rest_of_changed[..rest_of_changed.len() - same_at_end];
    let middle = if middle_of_base.len() * middle_of_changed.len() <= MOST_LINE_PAIRS_COMPARED {
        longest_common_lines(middle_of_base, middle_of_changed)
    } else {
        vec![None; middle_of_base.len()]
    };
    let start = (0..same_at_start).map(Some);
    let middle = middle
        .into_iter()
        .map(|line| line.map(|line| line + same_at_start));
    let end_in_changed = changed.len() - same_at_end;
    let end = (0..same_at_end).map(|line| Some(end_in_changed + line));
    start.chain(middle).chain(end).collect()
}

fn longest_common_lines(base: &[&str], changed: &[&str]) -> Vec<Option<usize>> {
    let (rows, columns) = (base.len(), changed.len());
    // `longest[i][j]`: how many lines `base[i..]` and `changed[j..]` have in common, in order.
    let mut longest = vec![vec![0u32; columns + 1]; rows + 1];
    for i in (0..rows).rev() {
        for j in (0..columns).rev() {
            longest[i][j] = if base[i] == changed[j] {
                longest[i + 1][j + 1] + 1
            } else {
                longest[i + 1][j].max(longest[i][j + 1])
            };
        }
    }
    let mut matches = vec![None; rows];
    let (mut i, mut j) = (0, 0);
    while i < rows && j < columns {
        if base[i] == changed[j] {
            matches[i] = Some(j);
            (i, j) = (i + 1, j + 1);
        } else if longest[i + 1][j] >= longest[i][j + 1] {
            i += 1;
        } else {
            j += 1;
        }
    }
    matches
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::Kind;

    fn joined(base: &str, here: &str, there: &str) -> MergedText {
        merge_lines_of_text(base, here, there)
    }

    #[test]
    fn changes_to_different_lines_are_both_kept() {
        let base = "# Plan\n- one\n- two\n- three";
        let here = "# Plan\n- one, done\n- two\n- three";
        let there = "# Plan\n- one\n- two\n- three\n- four";
        assert_eq!(
            joined(base, here, there),
            MergedText::Joined("# Plan\n- one, done\n- two\n- three\n- four".into())
        );
    }

    #[test]
    fn the_same_change_on_both_sides_is_taken_once() {
        let base = "a\nb\nc";
        let both = "a\nB\nc";
        assert_eq!(joined(base, both, both), MergedText::Joined(both.into()));
        assert_eq!(
            joined("a\nb\nc\nd", "a\nB\nc\nd", "a\nB\nc\nD"),
            MergedText::Joined("a\nB\nc\nD".into())
        );
    }

    #[test]
    fn different_changes_to_the_same_line_clash() {
        assert_eq!(
            joined("a\nb\nc", "a\nhere\nc", "a\nthere\nc"),
            MergedText::Clashed
        );
    }

    #[test]
    fn a_side_that_changed_nothing_takes_the_other() {
        assert_eq!(joined("a", "a", "b"), MergedText::Joined("b".into()));
        assert_eq!(joined("a", "b", "a"), MergedText::Joined("b".into()));
    }

    #[test]
    fn lines_added_at_both_ends_come_together() {
        assert_eq!(
            joined("middle", "top\nmiddle", "middle\nbottom"),
            MergedText::Joined("top\nmiddle\nbottom".into())
        );
    }

    #[test]
    fn a_line_removed_on_one_side_and_another_changed_on_the_other() {
        assert_eq!(
            joined("a\nb\nc\nd", "a\nc\nd", "a\nb\nc\nD"),
            MergedText::Joined("a\nc\nD".into())
        );
    }

    fn note(title: &str, text: &str, edges: &[(&str, &str)]) -> NodeContentThatSyncs {
        NodeContentThatSyncs {
            kind: Kind::Note,
            title: title.into(),
            dir: None,
            text: text.into(),
            edges: edges
                .iter()
                .map(|(to, kind)| Edge {
                    to: (*to).into(),
                    kind: (*kind).into(),
                })
                .collect(),
            is_archived: false,
        }
    }

    #[test]
    fn edges_added_and_removed_on_either_side_are_joined() {
        let base = note("Plan", "", &[("a", "branches"), ("b", "branches")]);
        let here = note("Plan", "", &[("b", "branches"), ("c", "branches")]);
        let there = note(
            "Plan",
            "",
            &[("a", "branches"), ("b", "branches"), ("d", "depends on")],
        );
        let merged = merge_node(Some(&base), &here, &there);
        let to: Vec<_> = merged.content.edges.iter().map(|e| e.to.as_str()).collect();
        assert_eq!(to, ["b", "c", "d"]);
        assert!(!merged.has_clash);
    }

    #[test]
    fn a_title_renamed_on_both_sides_keeps_this_one_and_clashes() {
        let base = note("Plan", "", &[]);
        let merged = merge_node(
            Some(&base),
            &note("Plan A", "", &[]),
            &note("Plan B", "", &[]),
        );
        assert_eq!(merged.content.title, "Plan A");
        assert!(merged.has_clash);
        let renamed_there = merge_node(
            Some(&base),
            &note("Plan", "x", &[]),
            &note("Plan B", "", &[]),
        );
        assert_eq!(renamed_there.content.title, "Plan B");
        assert_eq!(renamed_there.content.text, "x");
        assert!(!renamed_there.has_clash);
    }
}
