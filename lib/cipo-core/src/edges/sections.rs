//! Changes the `[edges.…]` sections of `cipo.toml` without rewriting it, because it's the user's file too.

use crate::{
    edges::kinds::is_same_kind, project::comments::give_to_next,
    project::comments::split_off_loose, settings::StoredLook,
};
use anyhow::{Context, Result};
use serde::Serialize;
use std::{
    collections::{BTreeMap, HashSet},
    ops::Range,
};
use toml_edit::{
    Decor, Document, DocumentMut, InlineTable, Item, Key, RawString, Table, TableLike, Value,
};

type Looks = BTreeMap<String, StoredLook>;

pub(crate) fn with_changes(
    text: &str,
    before: &Looks,
    after: &Looks,
    renamed: Option<(&str, &str)>,
) -> Result<String> {
    if before == after {
        return Ok(text.into());
    }
    let moved = renamed.and_then(|(old, new)| section_moves(before, after, old, new));
    let is_gone = |name: &&String| {
        !after.contains_key(*name) && moved.is_none_or(|(old, _)| old != name.as_str())
    };
    let text = format!("{}\n", text.trim_end_matches('\n'));
    let gone = before.keys().filter(is_gone);
    let text = gone.fold(text, |text, name| without_lines(&text, name));
    let mut file: DocumentMut = text.parse()?;
    if file.get("edges").is_none() {
        let mut edges = Table::new();
        edges.set_implicit(true);
        file.insert("edges", Item::Table(edges));
    }
    let edges = file.get_mut("edges").and_then(Item::as_table_like_mut);
    let edges = edges.context("`edges` isn't a table")?;
    if let Some((old, new)) = moved {
        rename(edges, old, new);
    }
    let gone: Vec<_> = edges.iter().map(|(name, _)| name.to_owned()).collect();
    let gone = gone.into_iter().filter(|name| !after.contains_key(name));
    let removed: Vec<_> = gone.filter_map(|name| edges.remove(&name)).collect();
    for (name, look) in after {
        set(edges, name, look)?;
    }
    if edges.is_empty() && !has_comments(&file) {
        file.remove("edges");
    }
    removed
        .iter()
        .for_each(|section| keep_comments(&mut file, section));
    Ok(file.to_string().trim_start_matches('\n').into())
}

/// Whether the user has written something at `edges` itself, which goes with it.
fn has_comments(file: &DocumentMut) -> bool {
    let Some((key, item)) = file.get_key_value("edges") else {
        return false;
    };
    let own = match item {
        Item::Table(table) => Some(table.decor()),
        Item::Value(value) => Some(value.decor()),
        _ => None,
    };
    let decors = own.into_iter().chain([key.leaf_decor()]);
    let mut texts = decors.flat_map(|decor| [decor.prefix(), decor.suffix()]);
    texts.any(|text| {
        text.and_then(RawString::as_str)
            .is_some_and(|text| text.contains('#'))
    })
}

/// Takes out a kind that has no header of its own, such as `k = { … }` or `edges.k.line = "dots"`, with the
/// comment right above it. As lines, because `toml_edit` keeps every comment above with the first of them.
fn without_lines(text: &str, name: &str) -> String {
    let places = Document::parse(text).ok();
    let places = places.and_then(|file| places_of(file.get("edges")?.as_table()?, name));
    let mut gone: HashSet<usize> = places
        .into_iter()
        .flatten()
        .flat_map(|place| line_at(text, place.start)..=line_at(text, place.end))
        .collect();
    let lines: Vec<_> = text.split_inclusive('\n').collect();
    if let Some(first) = gone.iter().min().copied() {
        let above = (0..first).rev();
        gone.extend(above.take_while(|at| lines[*at].trim_start().starts_with('#')));
    }
    let kept = lines.iter().enumerate();
    let kept = kept.filter(|(at, _)| !gone.contains(at));
    kept.map(|(_, line)| *line).collect()
}

/// Where the entries of a kind are in the text. `None` if it has a header.
fn places_of(edges: &Table, name: &str) -> Option<Vec<Range<usize>>> {
    let place = |key: &Key, item: &Item| Some(key.span()?.start..item.span()?.end);
    let (key, item) = edges.get_key_value(name)?;
    match item {
        Item::Table(table) if table.is_dotted() => {
            let names = table.iter().map(|(name, _)| name);
            let entries = names.filter_map(|name| table.get_key_value(name));
            entries.map(|(key, item)| place(key, item)).collect()
        }
        Item::Value(_) => Some(vec![place(key, item)?]),
        _ => None,
    }
}

fn line_at(text: &str, at: usize) -> usize {
    text[..at].matches('\n').count()
}

/// The section of a kind that has got another name, unless both names have one.
fn section_moves<'a>(
    before: &'a Looks,
    after: &'a Looks,
    old: &str,
    new: &'a str,
) -> Option<(&'a str, &'a str)> {
    let old = before.keys().find(|name| is_same_kind(name, old))?;
    let is_free = !after.contains_key(old) && !before.contains_key(new);
    (is_free && after.contains_key(new)).then_some((old, new))
}

/// Everything goes out and in again, because a new name would otherwise be the last.
fn rename(edges: &mut dyn TableLike, old: &str, new: &str) {
    let names: Vec<_> = edges.iter().map(|(name, _)| name.to_owned()).collect();
    for name in names {
        let decor = edges.key(&name).map(|key| key.leaf_decor().clone());
        let Some(item) = edges.remove(&name) else {
            continue;
        };
        let name = if name == old { new } else { &name };
        edges.insert(name, item);
        if let (Some(decor), Some(mut key)) = (decor, edges.key_mut(name)) {
            *key.leaf_decor_mut() = decor;
        }
    }
}

fn set(edges: &mut dyn TableLike, name: &str, look: &StoredLook) -> Result<()> {
    if edges.get(name).is_none() {
        edges.insert(name, new_section(edges));
    }
    let section = edges.get_mut(name).and_then(Item::as_table_like_mut);
    let section = section.context("a kind of edge isn't a table")?;
    set_name(section, "line", look.line)?;
    set_name(section, "color", look.color)
}

/// Written like the ones that are there.
fn new_section(edges: &dyn TableLike) -> Item {
    let inline = edges.iter().any(|(_, item)| item.is_value());
    if inline {
        return Item::Value(InlineTable::new().into());
    }
    let mut table = Table::new();
    *table.decor_mut() = Decor::new("\n", "");
    Item::Table(table)
}

fn set_name(section: &mut dyn TableLike, field: &str, name: Option<impl Serialize>) -> Result<()> {
    let name = name.map(|name| serde_json::to_value(name)).transpose()?;
    let Some(name) = name.as_ref().and_then(|name| name.as_str()) else {
        return Ok(());
    };
    match section.get_mut(field).and_then(Item::as_value_mut) {
        Some(old) if old.as_str() == Some(name) => {}
        Some(old) => {
            let mut new = Value::from(name);
            *new.decor_mut() = old.decor().clone();
            *old = new;
        }
        None => drop(section.insert(field, Value::from(name).into())),
    }
    Ok(())
}

/// Comments with an empty line below them are about more than the section that's gone.
fn keep_comments(file: &mut DocumentMut, section: &Item) {
    if let Some(table) = section.as_table() {
        let (loose, _) = split_off_loose(table.decor());
        give_to_next(file, table.position(), &loose);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{Settings, edges::kinds::EdgeColor, edges::kinds::EdgeLinePattern};

    const FILE: &str = r#"# Our shop
max_working_agents = 3 # not more

# How lines look

# the usual one
[edges.branches] # first
line = "solid" # plain
color = "rose"

# ask Ana
[edges."depends on"]
color = "lavender"
"#;

    fn after(text: &str, renamed: Option<(&str, &str)>, change: impl FnOnce(&mut Looks)) -> String {
        let mut settings = Settings::parse(text).unwrap();
        change(&mut settings.edges);
        let text = settings.to_text_over(text, renamed).unwrap();
        assert_eq!(Settings::parse(&text).unwrap(), settings, "{text}");
        text
    }

    fn look(line: EdgeLinePattern, color: EdgeColor) -> StoredLook {
        StoredLook {
            line: Some(line),
            color: Some(color),
        }
    }

    #[test]
    fn only_what_differs_is_touched() {
        assert_eq!(after(FILE, None, |_| {}), FILE);
        let restyled = after(FILE, None, |looks| {
            looks.get_mut("branches").unwrap().line = Some(EdgeLinePattern::Dots);
        });
        assert_eq!(restyled, FILE.replace("\"solid\"", "\"dots\""));
        let more = after(FILE, None, |looks| {
            looks.insert(
                "x y".into(),
                look(EdgeLinePattern::DashDot, EdgeColor::Orange),
            );
        });
        let section = "\n[edges.\"x y\"]\nline = \"dash-dot\"\ncolor = \"orange\"\n";
        assert_eq!(more, format!("{FILE}{section}"));
    }

    #[test]
    fn a_renamed_section_keeps_its_place_and_its_comments() {
        let renamed = after(FILE, Some(("Branches", "leads to")), |looks| {
            let look = looks.remove("branches").unwrap();
            looks.insert("leads to".into(), look);
        });
        assert_eq!(renamed, FILE.replace("branches", "\"leads to\""));
    }

    #[test]
    fn a_section_takes_only_its_own_comments_along() {
        let without = after(FILE, None, |looks| {
            looks.remove("branches");
        });
        assert!(
            without.contains("# How lines look\n\n# ask Ana\n[edges.\"dep"),
            "{without}"
        );
        assert!(!without.contains("# the usual one"));
        let none = after(FILE, None, Looks::clear);
        assert_eq!(
            none,
            "# Our shop\nmax_working_agents = 3 # not more\n\n# How lines look\n"
        );
    }

    #[test]
    fn comments_stay_when_the_last_kind_goes_however_it_is_written() {
        for (text, left) in [
            (
                "# See the wiki\n\n# mine\n[edges]\nk = { line = \"dots\" }\n",
                "# See the wiki\n\n# mine\n[edges]\n",
            ),
            (
                "[edges]\n# Solid is for work\n\n# about k\nk = { line = \"dots\" }\n",
                "# Solid is for work\n\n",
            ),
            (
                "max_working_agents = 3\n\n# Solid is for work\n\n# about k\nedges.k.line = \"dots\"\n",
                "max_working_agents = 3\n\n# Solid is for work\n\n",
            ),
            (
                "# Our shop\n\nedges.k.line = \"dots\"\nedges.k.color = \"pink\"\nmax_working_agents = 3\n",
                "# Our shop\n\nmax_working_agents = 3\n",
            ),
            (
                "# All looks\n[edges] # by Ana\n\n[edges.k]\nline = \"dots\"\n",
                "# All looks\n[edges] # by Ana\n",
            ),
            (
                "# All looks\nedges = { k = { line = \"dots\" } } # by Ana\n",
                "# All looks\nedges = {} # by Ana\n",
            ),
        ] {
            assert_eq!(after(text, None, Looks::clear), left);
        }
        let two = "[edges]\n# Solid is for work\n\nk = { line = \"dots\" }\n# usual\no = { line = \"solid\" }\n";
        let one = after(two, None, |looks| {
            looks.remove("k");
        });
        assert_eq!(one, two.replace("k = { line = \"dots\" }\n", ""));
    }

    #[test]
    fn sections_can_be_written_in_any_way() {
        for text in [
            "",
            "max_working_agents = 3",
            "edges = {}",
            "edges = { a = { line = \"dots\" }, b = {} } # mine\n",
            "[edges]\na = { line = \"dots\" } # mine\n",
            "[edges]\na.line = \"dots\" # mine\n",
            "edges.a.line = \"dots\" # mine\nmax_working_agents = 2\n",
        ] {
            let change = |looks: &mut Looks| {
                let old = looks.remove("a").unwrap_or_default();
                looks.insert("a 2".into(), old);
                looks.insert("c".into(), look(EdgeLinePattern::Solid, EdgeColor::Pink));
            };
            let text = after(text, Some(("a", "a 2")), change);
            assert!(!text.starts_with('\n'), "{text}");
            assert!(text.contains("# mine") || !text.contains("dots"), "{text}");
            after(&text, None, Looks::clear);
        }
    }
}
