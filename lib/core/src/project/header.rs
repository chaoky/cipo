//! Changes a node's header without rewriting it, because it's the user's file too: their comments, the
//! order of the fields and the spacing stay.

use crate::{Edge, Node, project::comments::give_to_next, project::comments::split_off_loose};
use anyhow::Result;
use toml_edit::{Array, ArrayOfTables, DocumentMut, InlineTable, Item, Table, TableLike, Value};

/// Older versions marked a summary with this when it was out of date. It means nothing now, so it's passed over,
/// and goes with the next change.
const GONE: &str = "outdated";

/// The header without that mark. The line stays, so that errors give the right numbers.
pub(crate) fn without_gone(header: &str) -> String {
    let is_gone = |line: &str| {
        let field = line.split_once('=');
        field.is_some_and(|(name, _)| name.trim() == GONE)
    };
    let lines = header.lines();
    let lines = lines.map(|line| if is_gone(line) { "" } else { line });
    lines.collect::<Vec<_>>().join("\n")
}

/// Only the fields that differ are touched.
pub(crate) fn with_changes(header: &str, before: &Node, after: &Node) -> Result<String> {
    // The line break went with the fence below it.
    let mut fields: DocumentMut = format!("{header}\n").parse()?;
    if after.title != before.title {
        set(&mut fields, "title", after.title.as_str().into());
    }
    if after.version != before.version {
        set(&mut fields, "version", i64::try_from(after.version)?.into());
    }
    if after.dir != before.dir {
        match &after.dir {
            Some(dir) => set(&mut fields, "dir", dir.as_str().into()),
            None => drop(fields.remove("dir")),
        }
    }
    fields.remove(GONE);
    if after.edges != before.edges {
        set_edges(&mut fields, &before.edges, &after.edges);
    }
    Ok(fields.to_string())
}

/// What's around the old value, such as a comment behind it, stays there.
fn set(fields: &mut DocumentMut, name: &str, mut value: Value) {
    match fields.get_mut(name).and_then(Item::as_value_mut) {
        Some(old) => {
            *value.decor_mut() = old.decor().clone();
            *old = value;
        }
        None => drop(fields.insert(name, value.into())),
    }
}

/// Where an edge was before, if it was there: the same one, or one that only got another kind.
fn old_place(edge: &Edge, at: usize, before: &[Edge], after: &[Edge]) -> Option<usize> {
    let mut both = before.iter().zip(after);
    let only_kinds = before.len() == after.len() && both.all(|(old, new)| old.to == new.to);
    if only_kinds {
        return Some(at);
    }
    before.iter().position(|old| old == edge)
}

/// Makes a part of the file say this edge. What it says already stays as it's written.
fn say(part: &mut dyn TableLike, edge: &Edge) {
    for (name, text) in [("to", &edge.to), ("kind", &edge.kind)] {
        match part.get_mut(name).and_then(Item::as_value_mut) {
            Some(old) if old.as_str() == Some(text) => {}
            Some(old) => {
                let mut new = Value::from(text.as_str());
                *new.decor_mut() = old.decor().clone();
                *old = new;
            }
            None => drop(part.insert(name, Value::from(text.as_str()).into())),
        }
    }
}

/// For edges that are written as `[[edges]]`.
fn set_tables(fields: &mut DocumentMut, before: &[Edge], after: &[Edge]) {
    let Some(Item::ArrayOfTables(old)) = fields.remove("edges") else {
        return;
    };
    let old: Vec<_> = old.iter().cloned().collect();
    let places = after.iter().enumerate();
    let places = places.map(|(at, edge)| old_place(edge, at, before, after));
    let places: Vec<_> = places.collect();
    let tables = after.iter().zip(&places).map(|(edge, place)| {
        let known = place.and_then(|place| old.get(place).cloned());
        let mut table = known.unwrap_or_else(|| {
            let mut table = Table::new();
            table.decor_mut().set_prefix("\n");
            table
        });
        say(&mut table, edge);
        // They're in the order of the list, not where they were.
        table.set_position(None);
        table
    });
    let tables: ArrayOfTables = tables.collect();
    if !tables.is_empty() {
        fields.insert("edges", Item::ArrayOfTables(tables));
    }
    let gone = old
        .iter()
        .enumerate()
        .filter(|(at, _)| !places.contains(&Some(*at)));
    let loose: String = gone
        .map(|(_, table)| split_off_loose(table.decor()).0)
        .collect();
    give_to_next(fields, None, &loose);
}

/// An edge in the file, with the comments that belong to it.
#[derive(Clone)]
struct Line {
    edge: Value,
    above: String,
    /// After the comma, on the same line.
    beside: String,
}

/// Everything between the brackets.
#[derive(Default)]
struct Lines {
    /// Beside the opening bracket.
    first: String,
    edges: Vec<Line>,
    /// Above the closing bracket.
    end: String,
}

fn set_edges(fields: &mut DocumentMut, before: &[Edge], after: &[Edge]) {
    if fields.get("edges").is_some_and(Item::is_array_of_tables) {
        return set_tables(fields, before, after);
    }
    let old = fields.get("edges").and_then(Item::as_array);
    let old = old.map(lines).unwrap_or_default();
    let line = |(at, edge)| {
        let known = old_place(edge, at, before, after);
        let known = known.and_then(|at| old.edges.get(at).cloned());
        let mut line = known.unwrap_or_else(|| new_line(edge));
        if let Some(part) = line.edge.as_inline_table_mut() {
            say(part, edge);
        }
        line
    };
    let edges = array(Lines {
        edges: after.iter().enumerate().map(line).collect(),
        ..old
    });
    match fields.get_mut("edges") {
        Some(Item::Value(old)) => {
            let decor = old.decor().clone();
            *old = edges.into();
            *old.decor_mut() = decor;
        }
        _ => {
            fields.remove("edges");
            fields.insert("edges", Item::Value(edges.into()));
        }
    }
}

fn new_line(edge: &Edge) -> Line {
    let mut table = InlineTable::new();
    table.insert("to", edge.to.as_str().into());
    table.insert("kind", edge.kind.as_str().into());
    Line {
        edge: table.into(),
        above: "\n  ".into(),
        beside: String::new(),
    }
}

/// TOML keeps a comment behind a comma with the value after it.
fn lines(edges: &Array) -> Lines {
    let above = edges.iter().map(|edge| edge.decor().prefix());
    let gaps = above.chain([Some(edges.trailing())]);
    let gaps = gaps.map(|gap| split_gap(gap.and_then(|gap| gap.as_str()).unwrap_or_default()));
    let (beside, mut above): (Vec<_>, Vec<_>) = gaps.unzip();
    let end = above.pop().unwrap_or_default();
    let lines = edges.iter().zip(above).zip(&beside[1..]);
    let lines = lines.map(|((edge, above), beside)| Line {
        edge: edge.clone(),
        above,
        beside: beside.clone(),
    });
    Lines {
        first: beside[0].clone(),
        edges: lines.collect(),
        end,
    }
}

/// What's between two edges: the end of the first one's line, if there's a comment, and the rest.
fn split_gap(gap: &str) -> (String, String) {
    let end = gap.find('\n').unwrap_or(gap.len());
    let (beside, rest) = gap.split_at(end);
    if beside.contains('#') {
        (beside.into(), rest.into())
    } else {
        (String::new(), gap.into())
    }
}

fn array(lines: Lines) -> Array {
    let mut edges = Array::new();
    let mut beside = lines.first;
    for line in lines.edges {
        let mut edge = line.edge;
        edge.decor_mut().set_prefix(beside + &line.above);
        edges.push_formatted(edge);
        beside = line.beside;
    }
    let has_comment = lines.end.contains('#');
    let end = if has_comment { &lines.end } else { "\n" };
    if !edges.is_empty() || has_comment || !beside.is_empty() {
        edges.set_trailing(beside + end);
    }
    edges.set_trailing_comma(!edges.is_empty());
    edges
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::Kind;

    const HEADER: &str = r#"kind = "note" # not an agent
# Why it's here
title = "Old"
edges = [ # by importance
  # the first
  { to = "a", kind = "needs" }, # beside a
  { to = "b", kind = "needs" }, # beside b
  # the last
  {to="c",kind="groups"}, # beside c
]

# The end"#;

    fn edges(edges: &str) -> Vec<Edge> {
        let edge = |(to, kind): (&str, &str)| Edge {
            to: to.into(),
            kind: kind.into(),
        };
        let edges = edges.split(", ").filter_map(|edge| edge.split_once(' '));
        edges.map(edge).collect()
    }

    fn node(header: &str) -> Node {
        Node::parse("x", &format!("+++\n{header}\n+++\n")).unwrap()
    }

    /// The header after a change. It has to read as what was asked for.
    fn after(header: &str, change: impl FnOnce(&mut Node)) -> String {
        let before = node(header);
        let mut after = before.clone();
        change(&mut after);
        let text = with_changes(header, &before, &after).unwrap();
        assert_eq!(node(text.trim_end()), after, "{text}");
        text
    }

    #[test]
    fn comments_stay_with_the_edge_they_are_about() {
        assert_eq!(after(HEADER, |_| {}), format!("{HEADER}\n"));
        let without_b = after(HEADER, |node| {
            node.edges = edges("c groups, a needs, d leads to");
        });
        let expected = r#"kind = "note" # not an agent
# Why it's here
title = "Old"
edges = [ # by importance
  # the last
  {to="c",kind="groups"}, # beside c
  # the first
  { to = "a", kind = "needs" }, # beside a
  { to = "d", kind = "leads to" },
]

# The end
"#;
        assert_eq!(without_b, expected);
    }

    #[test]
    fn fields_can_come_and_go() {
        let text = after(HEADER, |node| {
            node.version = 2;
            node.dir = Some("shop".into());
        });
        assert!(text.contains("version = 2\ndir = \"shop\"\n"), "{text}");
        assert!(
            !after("kind = \"note\"\ntitle = \"A\"\ndir = \"x\"", |n| n.dir =
                None)
            .contains("dir")
        );
        assert_eq!(node(HEADER).kind, Kind::Note);
    }

    #[test]
    fn edges_can_be_written_in_any_way() {
        let start = "kind = \"note\"\ntitle = \"A\"\n";
        let two = |rest: &str| {
            after(&format!("{start}{rest}"), |node| {
                node.version = 2;
                node.edges.retain(|edge| edge.to != "b");
                node.edges.extend(edges("c needs"));
            })
        };
        two("");
        two("edges = []");
        two("edges = [{ to = \"a\", kind = \"x\" }]");
        two("edges = [{ to = \"a\", kind = \"x\" }, { to = \"b\", kind = \"x\" }]");
        two("edges = [\n  { to = \"a\", kind = \"x\" } # last\n]");
        two("[[edges]]\nto = \"a\"\nkind = \"x\"\n[[edges]]\nto = \"b\"\nkind = \"x\"");
        let none = after(HEADER, |node| node.edges.clear());
        assert!(none.contains("edges = [ # by importance\n]"), "{none}");
    }

    #[test]
    fn comments_that_are_about_no_edge_stay() {
        let start = "kind = \"note\"\ntitle = \"A\"\n";
        let add = |rest: &str| {
            let text = after(&format!("{start}{rest}"), |node| {
                node.edges.extend(edges("c needs"));
            });
            text.strip_prefix(start).unwrap().to_owned()
        };
        assert_eq!(
            add("edges = []"),
            "edges = [\n  { to = \"c\", kind = \"needs\" },\n]\n"
        );
        assert_eq!(
            add("edges = [ # none yet\n]"),
            "edges = [ # none yet\n  { to = \"c\", kind = \"needs\" },\n]\n"
        );
        assert_eq!(
            add("edges = [\n  # none yet\n]"),
            "edges = [\n  { to = \"c\", kind = \"needs\" },\n  # none yet\n]\n"
        );
        let two = "edges = [\n  { to = \"b\", kind = \"x\" }, # beside b\n  # more to come\n]";
        assert_eq!(
            add(two),
            "edges = [\n  { to = \"b\", kind = \"x\" }, # beside b\n  { to = \"c\", kind = \"needs\" },\n  # more to come\n]\n"
        );
        let none = after(&format!("{start}{two}"), |node| node.edges.clear());
        assert_eq!(none, format!("{start}edges = [\n  # more to come\n]\n"));
    }

    const TABLES: &str = r#"kind = "note"
title = "A" # mine

# What it needs

# the first
[[edges]] # one
to = "a" # beside a
kind = "x"

# the second
[[edges]]
kind = "x"
to = "b" # beside b
# The end"#;

    #[test]
    fn edges_that_are_tables_keep_their_comments() {
        assert_eq!(after(TABLES, |_| {}), format!("{TABLES}\n"));
        let added = after(TABLES, |node| node.edges.extend(edges("c x")));
        let expected = TABLES.replace(
            "# The end",
            "\n[[edges]]\nto = \"c\"\nkind = \"x\"\n# The end\n",
        );
        assert_eq!(added, expected);

        let without_a = after(TABLES, |node| drop(node.edges.remove(0)));
        assert!(!without_a.contains("beside a") && !without_a.contains("the first"));
        for kept in [
            "# mine",
            "# What it needs",
            "# the second\n[[edges]]",
            "# beside b",
            "# The end",
        ] {
            assert!(without_a.contains(kept), "{kept}: {without_a}");
        }
        let turned = after(TABLES, |node| node.edges.reverse());
        assert!(
            turned.find("beside b") < turned.find("# the first\n[[edges]] # one"),
            "{turned}"
        );
        let none = after(TABLES, |node| node.edges.clear());
        assert!(
            none.contains("# What it needs") && none.contains("# The end"),
            "{none}"
        );
    }

    #[test]
    fn another_kind_changes_nothing_else_about_an_edge() {
        let rename = |header: &str, from: &str, to: &str| {
            let text = after(header, |node| {
                let edges = node.edges.iter_mut().filter(|edge| edge.kind == from);
                edges.for_each(|edge| edge.kind = to.into());
            });
            let (from, to) = (format!("\"{from}\""), format!("\"{to}\""));
            assert_eq!(text, format!("{}\n", header.replace(&from, &to)));
        };
        rename(HEADER, "needs", "waits for");
        rename(TABLES, "x", "waits for");
    }
}
