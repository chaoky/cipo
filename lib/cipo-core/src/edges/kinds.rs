//! How each kind of edge looks. No name is special: a kind without a look of its own gets one from what the
//! others leave free.

use crate::{Project, Settings, settings::StoredLook};
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, BTreeSet};

/// How a line is drawn.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum EdgeLinePattern {
    Solid,
    Dashes,
    DashDot,
    ShortDashes,
    LongDashes,
    DenseDots,
    DashTwoDots,
    Dots,
}

/// By name instead of as numbers, so that every one can be read on Cipó's background.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum EdgeColor {
    Rose,
    Lavender,
    Orange,
    Green,
    Yellow,
    Pink,
    /// Last, because it's hard to tell from lavender for some.
    Blue,
}

impl EdgeLinePattern {
    /// In the order they're given out.
    pub(crate) const ALL: [Self; 8] = [
        Self::Solid,
        Self::Dashes,
        Self::DashDot,
        Self::ShortDashes,
        Self::LongDashes,
        Self::DenseDots,
        Self::DashTwoDots,
        Self::Dots,
    ];
}

impl EdgeColor {
    const ALL: [Self; 7] = [
        Self::Rose,
        Self::Lavender,
        Self::Orange,
        Self::Green,
        Self::Yellow,
        Self::Pink,
        Self::Blue,
    ];
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct EdgeStyle {
    pub line: EdgeLinePattern,
    pub color: EdgeColor,
}

/// A kind as it's shown: with a capital letter.
pub fn label(name: &str) -> String {
    let mut rest = name.chars();
    let first = rest.next().into_iter().flat_map(char::to_uppercase);
    first.chain(rest.clone()).collect()
}

/// Names that differ only in case are one kind.
pub fn is_same_kind(a: &str, b: &str) -> bool {
    a.to_lowercase() == b.to_lowercase()
}

impl Project {
    /// The kind in use that somebody means by what they typed.
    pub fn find_kind(&self, typed: &str) -> Option<&str> {
        let typed = typed.trim();
        let kinds = self.edge_kinds();
        let exact = kinds.iter().find(|kind| **kind == typed);
        exact
            .or_else(|| kinds.iter().find(|kind| is_same_kind(kind, typed)))
            .copied()
    }

    /// The look of each of these kinds. Those in use come first, so that a new one changes none of them.
    pub fn looks<'a>(&'a self, more: impl IntoIterator<Item = &'a str>) -> EdgeStyles {
        let used: BTreeSet<_> = self
            .edge_kinds()
            .into_iter()
            .map(str::to_lowercase)
            .collect();
        let more = more.into_iter().map(str::to_lowercase);
        let more: Vec<_> = more.filter(|kind| !used.contains(kind)).collect();
        let kinds: Vec<_> = used.into_iter().chain(more).collect();
        EdgeStyles::new(&self.settings.edges, &kinds)
    }
}

/// By name, in lower case.
pub struct EdgeStyles(BTreeMap<String, EdgeStyle>);

impl EdgeStyles {
    /// What's stored counts first. The rest take what's used least, one by one.
    fn new(stored: &BTreeMap<String, StoredLook>, kinds: &[String]) -> Self {
        let stored = |kind: &String| find_look(stored, kind).copied().unwrap_or_default();
        let mut lines: Vec<_> = kinds.iter().filter_map(|kind| stored(kind).line).collect();
        let mut colors: Vec<_> = kinds.iter().filter_map(|kind| stored(kind).color).collect();
        let looks = kinds.iter().map(|kind| {
            let own = stored(kind);
            let look = EdgeStyle {
                line: own
                    .line
                    .unwrap_or_else(|| take_rarest(&EdgeLinePattern::ALL, &mut lines)),
                color: own
                    .color
                    .unwrap_or_else(|| take_rarest(&EdgeColor::ALL, &mut colors)),
            };
            (kind.clone(), look)
        });
        Self(looks.collect())
    }

    /// For a kind that they were asked for.
    pub fn of(&self, kind: &str) -> EdgeStyle {
        let look = self.0.get(&kind.to_lowercase()).copied();
        look.unwrap_or(EdgeStyle {
            line: EdgeLinePattern::Solid,
            color: EdgeColor::Rose,
        })
    }
}

/// The first of those that are used least.
fn take_rarest<T: Copy + PartialEq>(all: &[T], used: &mut Vec<T>) -> T {
    let count = |one: &&T| used.iter().filter(|other| other == one).count();
    let rarest = *all.iter().min_by_key(count).expect("there are some");
    used.push(rarest);
    rarest
}

/// What the file says about a kind. A hand can write two names that differ only in case.
pub(crate) fn find_look<'a>(
    stored: &'a BTreeMap<String, StoredLook>,
    kind: &str,
) -> Option<&'a StoredLook> {
    let same = || stored.iter().find(|(name, _)| is_same_kind(name, kind));
    stored.get(kind).or_else(|| same().map(|(_, look)| look))
}

/// What a command wants of a kind's look.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct Restyle {
    pub kind: String,
    /// Its name before, if it had another.
    pub was: Option<String>,
    pub line: Option<EdgeLinePattern>,
    pub color: Option<EdgeColor>,
}

impl Restyle {
    /// Whether it asks for another line pattern or colour, and not only for a name.
    fn changes_look(&self) -> bool {
        self.line.is_some() || self.color.is_some()
    }
}

/// The settings after a change. As soon as anything about the kinds changes, every kind in use gets its look
/// written down, so that no later change can make it jump. A kind that lost its last edge loses it.
pub(crate) fn settled(before: &Project, after: &Project, restyle: Option<&Restyle>) -> Settings {
    let names = |project: &Project| -> BTreeSet<String> {
        project
            .edge_kinds()
            .into_iter()
            .map(str::to_owned)
            .collect()
    };
    let (old, new) = (names(before), names(after));
    if old == new && restyle.is_none_or(|restyle| !restyle.changes_look()) {
        return after.settings.clone();
    }
    let was = |kind: &str| -> String {
        let renamed = restyle.filter(|restyle| restyle.kind == kind);
        let was = renamed.and_then(|restyle| restyle.was.clone());
        was.unwrap_or_else(|| kind.into())
    };
    let sources: Vec<_> = new.iter().map(|kind| was(kind)).collect();
    let looks = before.looks(sources.iter().map(String::as_str));
    let own_restyle = |kind: &str| restyle.filter(|restyle| is_same_kind(&restyle.kind, kind));
    let line = |kind: &str| own_restyle(kind).and_then(|restyle| restyle.line);
    let color = |kind: &str| own_restyle(kind).and_then(|restyle| restyle.color);

    let is_in = |kinds: &BTreeSet<String>, name: &str| kinds.iter().any(|k| is_same_kind(k, name));
    let mut edges = before.settings.edges.clone();
    edges.retain(|name, _| is_in(&new, name) || !is_in(&old, name));
    for kind in &new {
        let look = looks.of(&was(kind));
        let look = StoredLook {
            line: Some(line(kind).unwrap_or(look.line)),
            color: Some(color(kind).unwrap_or(look.color)),
        };
        let name = edges.keys().find(|name| is_same_kind(name, kind)).cloned();
        // Only its capitals may have changed.
        if let Some(name) = name.as_ref().filter(|_| was(kind) != *kind) {
            edges.remove(name);
        }
        let name = name.filter(|_| was(kind) == *kind);
        edges.insert(name.unwrap_or_else(|| kind.clone()), look);
    }
    Settings {
        edges,
        ..after.settings.clone()
    }
}

/// The new name of a kind, if all its edges have moved to one that wasn't there before.
pub fn renamed(before: &Project, after: &Project, kind: &str) -> Option<String> {
    let old = ends(before, kind);
    let known = before.edge_kinds();
    if old.is_empty() || !ends(after, kind).is_empty() {
        return None;
    }
    let new = after.edge_kinds().into_iter();
    let mut new = new.filter(|name| !known.contains(name));
    let name = new.find(|name| ends(after, name).is_superset(&old));
    name.map(Into::into)
}

/// Where the edges of a kind come from, and where they go.
fn ends<'a>(project: &'a Project, kind: &str) -> BTreeSet<(&'a str, &'a str)> {
    let edges = project
        .all()
        .flat_map(|node| node.edges.iter().map(move |edge| (node, edge)));
    edges
        .filter(|(_, edge)| edge.kind == kind)
        .map(|(node, edge)| (&node.id[..], &edge.to[..]))
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::map::graph::tests::project;

    fn looks(kinds: [&str; 3]) -> Vec<EdgeStyle> {
        let edges = kinds.map(|kind| format!("b:{kind}")).join(" ");
        let project = project(&[("a", &edges), ("b", "")]);
        let looks = project.looks([]);
        kinds.iter().map(|kind| looks.of(kind)).collect()
    }

    #[test]
    fn no_name_is_special() {
        let expected = [
            (EdgeLinePattern::Solid, EdgeColor::Rose),
            (EdgeLinePattern::Dashes, EdgeColor::Lavender),
            (EdgeLinePattern::DashDot, EdgeColor::Orange),
        ];
        let expected = expected.map(|(line, color)| EdgeStyle { line, color });
        assert_eq!(looks(["branches", "depends-on", "groups"]), expected);
        assert_eq!(looks(["x", "y", "z"]), expected);
    }

    #[test]
    fn looks_repeat_as_late_as_they_can_and_go_round_what_is_stored() {
        let edges: String = ('c'..='k').map(|kind| format!("b:{kind} ")).collect();
        let mut project = project(&[("a", &edges), ("b", "")]);
        let lines = |project: &Project| -> Vec<EdgeLinePattern> {
            let looks = project.looks([]);
            ('c'..='k')
                .map(|kind| looks.of(&kind.to_string()).line)
                .collect()
        };
        assert_eq!(lines(&project)[..8], EdgeLinePattern::ALL);
        assert_eq!(lines(&project)[8], EdgeLinePattern::Solid);
        let stored = StoredLook {
            line: Some(EdgeLinePattern::Solid),
            color: None,
        };
        project.settings.edges.insert("K".into(), stored);
        assert_eq!(lines(&project)[8], EdgeLinePattern::Solid);
        assert_eq!(
            lines(&project)[..2],
            [EdgeLinePattern::Dashes, EdgeLinePattern::DashDot]
        );
        let first = project.looks([]).of("c").color;
        assert_eq!(first, EdgeColor::Rose, "only the line is taken");
    }

    #[test]
    fn a_kind_is_found_in_any_case() {
        let project = project(&[("a", "b:Needs c:needs"), ("b", "a:Élan"), ("c", "")]);
        assert_eq!(project.find_kind(" needs "), Some("needs"));
        assert_eq!(project.find_kind("Needs"), Some("Needs"));
        assert_eq!(project.find_kind("élan"), Some("Élan"));
        assert_eq!(project.find_kind("need"), None);
        assert_eq!((label("élan"), label("")), ("Élan".into(), "".into()));
    }

    #[test]
    fn a_rename_is_told_from_edges_that_moved() {
        let before = project(&[("a", "b:x c:x b:z"), ("b", ""), ("c", "")]);
        let after = |edges: &str| {
            let after = project(&[("a", edges), ("b", ""), ("c", "")]);
            renamed(&before, &after, "x")
        };
        assert_eq!(after("b:y c:y b:z").as_deref(), Some("y"));
        assert_eq!(after("b:X c:X b:z").as_deref(), Some("X"));
        assert_eq!(after("b:y b:z"), None, "one is gone");
        assert_eq!(after("b:y c:x b:z"), None, "one has stayed");
        assert_eq!(after("b:y c:w b:z"), None);
        assert_eq!(after("c:z b:z"), None, "that one was there before");
        assert_eq!(renamed(&before, &before, "nothing"), None);
    }
}
