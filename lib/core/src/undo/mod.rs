//! Taking back a change that's in the log. It's a change of its own, made in the same way as every other.
//!
//! Only the parts that the change touched are put back, and only if they're still as it left them: a title, a
//! text, a folder, or single edges. So what came later stays, and the changes needn't be undone in order.

pub(crate) mod entry;
pub(crate) mod log;

use crate::{
    Actor, Detail, Edge, Node, Project, Refusal, Settings, Verb, edges::kinds::Restyle,
    edges::kinds::find_look, edges::kinds::settled, is_same_kind, label, project::Texts,
    settings::StoredLook, undo::entry::Entry, undo::entry::FileChange, undo::entry::Place,
    undo::entry::Shelf,
};
use anyhow::Result;
use serde::Deserialize;
use std::{
    collections::{BTreeMap, BTreeSet},
    path::Path,
};

/// How many changes are offered. Each time the project is read, they're all tried.
const MOST: usize = 100;

/// A change that can be taken back.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Undoable {
    /// Of its line in the log. A later change has a higher one.
    pub id: u64,
    pub by: Actor,
    pub did: Verb,
    /// The node it was about, and its title then. For a kind of edge, only its label.
    pub node: String,
    pub title: String,
    pub detail: Option<Detail>,
}

impl From<Entry> for Undoable {
    fn from(entry: Entry) -> Self {
        Self {
            id: entry.id,
            by: entry.by,
            did: entry.did,
            node: entry.node,
            title: entry.title,
            detail: entry.detail,
        }
    }
}

/// The changes that can be taken back one after the other, the latest first. What's impossible is left out. A
/// log that's missing or damaged offers nothing, and stops nothing.
pub(crate) fn undoables(folder: &Path, project: &Project) -> Vec<Undoable> {
    let mut draft = Draft::new(project);
    let entries = standing(folder).take(MOST);
    let possible = entries.filter(|entry| {
        let earlier = draft.without(entry);
        earlier.map(|earlier| draft.apply(earlier)).is_ok()
    });
    possible.map(Undoable::from).collect()
}

/// The latest thing that an agent did, if that's a change to take back. After making a node, it would only be
/// surprised to undo something older.
pub fn own_latest(folder: &Path, agent: &str) -> Option<Undoable> {
    let is_own = |head: &Head| matches!(&head.by, Actor::Agent(id) if id == agent);
    let mut lines = not_undone(folder);
    let (head, line) = lines.find(|(head, _)| is_own(head))?;
    let entry = read(&line).filter(|_| head.did.can_be_undone(&head.by))?;
    Some(entry.into())
}

/// The change that they were offered, if it's still there and they may take it back. An agent may not once
/// somebody has made another one to the same node, even if that one led back to how the agent left it.
pub(crate) fn allowed(folder: &Path, offer: &Undoable, actor: &Actor) -> Result<Entry, Refusal> {
    let mut later = vec![];
    let entry = standing(folder).find_map(|entry| {
        if entry.id == offer.id {
            return Some(entry);
        }
        later.extend(entry.nodes().map(str::to_owned));
        None
    });
    let entry = entry.ok_or(Refusal::Late)?;
    if *actor == Actor::User {
        return Ok(entry);
    }
    if entry.by != *actor {
        return Err(Refusal::NotYours);
    }
    if entry
        .nodes()
        .any(|id| later.iter().any(|later| later == id))
    {
        let title = entry.title;
        return Err(Refusal::Moved { title });
    }
    Ok(entry)
}

/// The start of a line in the log. The rest can be long, so it's only read when it's needed.
#[derive(Deserialize)]
struct Head {
    #[serde(default)]
    id: u64,
    by: Actor,
    did: Verb,
    #[serde(default)]
    undoes: Option<u64>,
}

impl Head {
    fn of(line: &str) -> Option<Self> {
        // Quotes in a title have a backslash, so this is only found where the files begin.
        let (start, _) = line.split_once(",\"files\":")?;
        serde_json::from_str(&format!("{start}}}")).ok()
    }
}

/// The changes of a kind that can be undone and that weren't yet, the latest first.
fn standing(folder: &Path) -> impl Iterator<Item = Entry> {
    // Lines from before there were IDs can't be told apart.
    let lines = not_undone(folder);
    let lines = lines.filter(|(head, _)| head.id != 0 && head.did.can_be_undone(&head.by));
    lines.map_while(|(_, line)| read(&line))
}

/// Neither what was undone nor the undoing. What comes before a damaged line isn't known.
fn not_undone(folder: &Path) -> impl Iterator<Item = (Head, String)> {
    let mut undone = BTreeSet::new();
    let lines = log::backwards(folder).map_while(|line| Some((Head::of(&line)?, line)));
    lines.filter(move |(head, _)| {
        undone.extend(head.undoes);
        head.did != Verb::Undo && !undone.contains(&head.id)
    })
}

fn read(line: &str) -> Option<Entry> {
    serde_json::from_str(line).ok()
}

/// The project while one change after the other is taken back, without its files.
pub(crate) struct Draft<'a> {
    nodes: BTreeMap<String, Node>,
    /// Those of them that are in the archive.
    archived: BTreeSet<String>,
    looks: BTreeMap<String, StoredLook>,
    project: &'a Project,
}

/// What a change is replaced with.
pub(crate) struct Earlier {
    /// By ID, and `None` if it isn't there. A node comes before the edges to it.
    nodes: Vec<(String, Option<Node>)>,
    /// Where nodes go that were somewhere else, or not there.
    shelves: Vec<(String, Shelf)>,
    looks: BTreeMap<String, StoredLook>,
}

impl<'a> Draft<'a> {
    pub(crate) fn new(project: &'a Project) -> Self {
        let nodes = project.all();
        let archived = project.archived.iter();
        Self {
            nodes: nodes.map(|node| (node.id.clone(), node.clone())).collect(),
            archived: archived.map(|node| node.id.clone()).collect(),
            looks: project.settings.edges.clone(),
            project,
        }
    }

    fn apply(&mut self, earlier: Earlier) {
        for (id, node) in earlier.nodes {
            match node {
                Some(node) => drop(self.nodes.insert(id, node)),
                None => drop(self.nodes.remove(&id)),
            }
        }
        for (id, shelf) in earlier.shelves {
            match shelf {
                Shelf::Nodes => drop(self.archived.remove(&id)),
                Shelf::Archive => drop(self.archived.insert(id)),
            }
        }
        self.looks = earlier.looks;
    }

    fn shelf_of(&self, id: &str) -> Option<Shelf> {
        let is_archived = self.archived.contains(id);
        let shelf = || match is_archived {
            true => Shelf::Archive,
            false => Shelf::Nodes,
        };
        self.nodes.contains_key(id).then(shelf)
    }

    /// How it would be without this change, or why that can't be.
    pub(crate) fn without(&self, entry: &Entry) -> Result<Earlier, Refusal> {
        let files = entry.files.iter().rev();
        let nodes = files.filter_map(|file| Some((file.path.node()?.1, file)));
        let nodes = nodes.map(|(id, file)| {
            self.check_file(id)?;
            let now = self.nodes.get(id);
            let title = || now.map_or(&entry.title, |node| &node.title).clone();
            let node = node_before(id, file, now);
            let node = node.ok_or_else(|| Refusal::Moved { title: title() })?;
            Ok((id.to_owned(), node))
        });
        let nodes = nodes.collect::<Result<Vec<_>, _>>()?;
        self.check_edges(&nodes, &entry.loose)?;
        check_kinds(entry, &self.kinds_with(&[]), &self.kinds_with(&nodes))?;
        Ok(Earlier {
            nodes,
            shelves: self.shelves_before(entry)?,
            looks: self.looks_before(entry)?,
        })
    }

    /// A node that was deleted goes back where it was. One that was archived does too, if it's still there.
    fn shelves_before(&self, entry: &Entry) -> Result<Vec<(String, Shelf)>, Refusal> {
        let removed = entry.files.iter().filter(|file| file.removes_node());
        let removed = removed.filter_map(|file| file.path.node());
        let removed = removed.map(|(shelf, id)| Ok((id.to_owned(), shelf)));
        let moved = entry.moves.iter().map(|one| {
            let id = &one.node;
            self.check_file(id)?;
            if self.shelf_of(id) == Some(one.to) {
                return Ok((id.clone(), one.to.other()));
            }
            let title = self.nodes.get(id).map_or(&entry.title, |node| &node.title);
            let title = title.clone();
            Err(Refusal::Moved { title })
        });
        removed.chain(moved).collect()
    }

    /// A file with a mistake in it stays as it is.
    fn check_file(&self, id: &str) -> Result<(), Refusal> {
        let flaw = self.project.flaw(id);
        flaw.map_or(Ok(()), |flaw| Err(Refusal::Broken(flaw.reason.clone())))
    }

    /// Every edge has to lead to a node, unless it didn't before either. `loose` is where some led before the
    /// change.
    fn check_edges(
        &self,
        nodes: &[(String, Option<Node>)],
        loose: &[String],
    ) -> Result<(), Refusal> {
        let is_there = |id: &str| match nodes.iter().find(|(own, _)| own == id) {
            Some((_, node)) => node.is_some(),
            None => self.nodes.contains_key(id),
        };
        let back = nodes.iter().filter_map(|(_, node)| node.as_ref());
        let has_now = |node: &Node, to: &str| {
            let now = self.nodes.get(&node.id);
            now.is_some_and(|now| now.edges.iter().any(|edge| edge.to == to))
        };
        for (node, edge) in back.flat_map(|node| node.edges.iter().map(move |edge| (node, edge))) {
            let to = &edge.to;
            if !is_there(to) && !loose.contains(to) && !has_now(node, to) {
                self.check_file(to)?;
                let title = node.title.clone();
                return Err(Refusal::LeadsNowhere { title });
            }
        }
        let gone = nodes.iter().filter(|(_, node)| node.is_none());
        let mut gone = gone.filter_map(|(id, _)| self.nodes.get(id));
        let leads_to = |id: &str| {
            let mut all = self.with(nodes);
            all.any(|node| node.edges.iter().any(|edge| edge.to == id))
        };
        match gone.find(|node| leads_to(&node.id)) {
            Some(node) => Err(Refusal::Moved {
                title: node.title.clone(),
            }),
            None => Ok(()),
        }
    }

    fn with<'b>(&'b self, nodes: &'b [(String, Option<Node>)]) -> impl Iterator<Item = &'b Node> {
        let is_new = |id: &str| nodes.iter().any(|(own, _)| own == id);
        let kept = self.nodes.values().filter(move |node| !is_new(&node.id));
        kept.chain(nodes.iter().filter_map(|(_, node)| node.as_ref()))
    }

    fn kinds_with<'b>(&'b self, nodes: &'b [(String, Option<Node>)]) -> BTreeSet<&'b str> {
        let edges = self.with(nodes).flat_map(|node| &node.edges);
        edges.map(|edge| &edge.kind[..]).collect()
    }

    /// Looks come and go with their kinds, so only a change to the kind itself insists on them. Those of kinds
    /// that go are still there.
    fn looks_before(&self, entry: &Entry) -> Result<BTreeMap<String, StoredLook>, Refusal> {
        let mut files = entry.files.iter();
        let Some(file) = files.find(|file| file.path == Place::Settings) else {
            return Ok(self.looks.clone());
        };
        let moved = || Refusal::Moved {
            title: Place::Settings.to_string(),
        };
        let is_about_kind = entry.did == Verb::EditKind;
        if self.project.settings_problem.is_some() {
            let same = Ok(self.looks.clone());
            return if is_about_kind { Err(moved()) } else { same };
        }
        let looks = |text: &Option<String>| {
            let settings = Settings::parse(text.as_deref().unwrap_or_default());
            settings.map(|settings| settings.edges).map_err(|_| moved())
        };
        let (before, after) = (looks(&file.before)?, looks(&file.after)?);
        if self.looks == after {
            return Ok(before);
        }
        let mut result = self.looks.clone();
        let names: BTreeSet<_> = before.keys().chain(after.keys()).collect();
        for name in names
            .into_iter()
            .filter(|k| before.get(*k) != after.get(*k))
        {
            let is_own = is_about_kind && is_about(entry, name);
            let is_untouched = self.looks.get(name) == after.get(name);
            match before.get(name) {
                _ if is_own && !is_untouched => return Err(moved()),
                Some(look) if is_untouched => drop(result.insert(name.clone(), *look)),
                None if is_own && entry.detail.is_none() => drop(result.remove(name)),
                // Somebody has changed it since, or its kind may go.
                _ => {}
            }
        }
        Ok(result)
    }
}

/// Whether a change to a kind of edge is about the one with this name.
fn is_about(entry: &Entry, kind: &str) -> bool {
    let new = match &entry.detail {
        Some(Detail::Renamed { to, .. }) => Some(to),
        _ => None,
    };
    is_same_kind(&entry.title, kind) || new.is_some_and(|new| is_same_kind(new, kind))
}

/// A kind mustn't fall in two: with a part of its edges under each name, or with two names that differ only in
/// case.
fn check_kinds(entry: &Entry, now: &BTreeSet<&str>, kinds: &BTreeSet<&str>) -> Result<(), Refusal> {
    let is_left = |kind: &str| restyle(entry).is_some_and(|new| new.was.as_deref() == Some(kind));
    let is_twin = |kind: &str| {
        let mut others = kinds.iter().filter(|other| **other != kind);
        !now.contains(kind) && others.any(|other| is_same_kind(other, kind))
    };
    match kinds.iter().find(|kind| is_left(kind) || is_twin(kind)) {
        Some(kind) => Err(Refusal::Moved { title: label(kind) }),
        None => Ok(()),
    }
}

/// A kind gets its old name back, and takes its look along.
fn restyle(entry: &Entry) -> Option<Restyle> {
    match &entry.detail {
        Some(Detail::Renamed { from, to }) if entry.did == Verb::EditKind => Some(Restyle {
            kind: from.clone(),
            was: Some(to.clone()),
            line: None,
        }),
        _ => None,
    }
}

/// The node without what a change did to it. `None` if somebody has changed that since.
fn node_before(id: &str, file: &FileChange, now: Option<&Node>) -> Option<Option<Node>> {
    let parse = |text: &Option<String>| {
        let node = text.as_ref().map(|text| Node::parse(id, text).ok());
        node.map_or(Some(None), |node| node.map(Some))
    };
    // The version goes up all the same, because taking back is a change too.
    let version = |old: &Node| 1 + old.version.max(now.map_or(0, |now| now.version));
    match (parse(&file.before)?, parse(&file.after)?, now) {
        (Some(before), None, None) => Some(Some(Node {
            version: version(&before),
            ..before
        })),
        (None, Some(after), Some(now)) => {
            let is_same = Node {
                version: now.version,
                ..after
            } == *now;
            is_same.then_some(None)
        }
        (Some(before), Some(after), Some(now)) if now.kind == after.kind => Some(Some(Node {
            version: version(&before),
            title: part(before.title, &after.title, &now.title)?,
            dir: part(before.dir, &after.dir, &now.dir)?,
            body: part(before.body, &after.body, &now.body)?,
            edges: edges_before(&before.edges, &after.edges, &now.edges)?,
            ..now.clone()
        })),
        _ => None,
    }
}

fn part<T: Clone + PartialEq>(before: T, after: &T, now: &T) -> Option<T> {
    if before == *after {
        return Some(now.clone());
    }
    (now == after).then_some(before)
}

/// Each edge that was removed goes back behind the one it followed.
fn edges_before(before: &[Edge], after: &[Edge], now: &[Edge]) -> Option<Vec<Edge>> {
    let is_added = |edge: &&Edge| !before.contains(edge);
    let is_removed = |edge: &&Edge| !after.contains(edge);
    let is_untouched = after.iter().filter(is_added).all(|edge| now.contains(edge))
        && !before
            .iter()
            .filter(is_removed)
            .any(|edge| now.contains(edge));
    if !is_untouched {
        return None;
    }
    let added: Vec<_> = after.iter().filter(is_added).collect();
    let mut edges: Vec<_> = now.iter().filter(|e| !added.contains(e)).cloned().collect();
    for (at, edge) in before.iter().enumerate() {
        if is_removed(&edge) {
            let earlier = before[..at].iter().rev();
            let mut places = earlier.filter_map(|one| edges.iter().position(|edge| edge == one));
            let place = places.next().map_or(0, |place| place + 1);
            edges.insert(place, edge.clone());
        }
    }
    Some(edges)
}

/// What to write, so that a node is there again before the edges to it are.
pub(crate) fn files(
    folder: &Path,
    entry: &Entry,
    earlier: Earlier,
    project: &Project,
    texts: &Texts,
) -> Result<Vec<FileChange>> {
    let settings = settings(folder, entry, &earlier, project, texts)?;
    let mut nodes: BTreeMap<_, _> = earlier.nodes.into_iter().collect();
    let files = entry
        .files
        .iter()
        .rev()
        .filter_map(|file| match &file.path {
            Place::Node(id) | Place::Archive(id) => {
                let node = nodes.remove(id).flatten();
                // It can have been archived or restored since.
                let place = project.shelf_of(id).map(|shelf| shelf.place(id));
                let place = place.unwrap_or_else(|| file.path.clone());
                Some(node_file(file, place, node, texts.nodes.get(id)))
            }
            // Whatever is in the trash by now, the node is no longer deleted.
            Place::Trash(id) => {
                let trash = Place::Trash(id.clone());
                Some(FileChange::to(folder, trash, file.before.clone()))
            }
            Place::Settings => None,
        });
    files.chain(settings.map(Ok)).collect()
}

fn node_file(
    file: &FileChange,
    path: Place,
    node: Option<Node>,
    now: Option<&String>,
) -> Result<FileChange> {
    let text = node.map(|node| match text_below(file, now) {
        Some(old) => node.to_text_over(old),
        None => node.to_text(),
    });
    Ok(FileChange {
        path,
        before: now.cloned(),
        after: text.transpose()?,
    })
}

/// The text to change. If nobody has touched the file, that's the one from before, with every comment.
fn text_below<'a>(file: &'a FileChange, now: Option<&'a String>) -> Option<&'a String> {
    if now == file.after.as_ref() {
        file.before.as_ref()
    } else {
        now
    }
}

/// Kinds can come and go with an undo too, and the others keep their looks.
fn settings(
    folder: &Path,
    entry: &Entry,
    earlier: &Earlier,
    project: &Project,
    texts: &Texts,
) -> Result<Option<FileChange>> {
    let mut files = entry.files.iter();
    let own = files.find(|file| file.path == Place::Settings);
    if own.is_none() && project.settings.edges.is_empty() {
        // No look was ever written down.
        return Ok(None);
    }
    // Edges can change while the settings can't.
    let is_usable = entry.did == Verb::EditKind || Place::Settings.find(folder).is_ok();
    if !is_usable || project.settings_problem.is_some() {
        return Ok(None);
    }
    let with_looks = |mut project: Project| {
        project.settings.edges = earlier.looks.clone();
        project
    };
    // Only their kinds of edge count here, wherever they are.
    let draft = Draft::new(project);
    let nodes = draft.with(&earlier.nodes).cloned();
    let nodes = nodes.map(|node| (Shelf::Nodes, node)).collect();
    let after = with_looks(project.with_nodes(nodes));
    let restyle = restyle(entry).map(|new| Restyle {
        line: find_look(&earlier.looks, &new.kind).and_then(|look| look.line),
        ..new
    });
    let settings = settled(&with_looks(project.clone()), &after, restyle.as_ref());
    if settings == project.settings {
        return Ok(None);
    }
    let before = texts.settings.clone();
    let after = match own.filter(|own| own.after == before) {
        Some(own) => own.before.clone(),
        None => {
            let renamed = restyle.as_ref();
            let renamed = renamed.and_then(|new| Some((new.was.as_deref()?, &new.kind[..])));
            let old = before.as_deref().unwrap_or_default();
            Some(settings.to_text_over(old, renamed)?)
        }
    };
    Ok(Some(FileChange {
        path: Place::Settings,
        before,
        after,
    }))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{
        Command, Edit, Kind, Local, NewNode, Programs, Terminal, Version, project::tests::sample,
        store, store::Done, store::load, store::trash_file,
    };
    use std::{fs, path::PathBuf};

    fn claude(id: &str) -> Actor {
        Actor::Agent(id.into())
    }

    fn change(folder: &Path, command: Command, actor: &Actor) -> Done {
        let programs = Programs::new();
        let done = store::change(folder, command, actor, &programs);
        done.unwrap().unwrap()
    }

    fn delete(folder: &Path, id: &str, actor: &Actor) -> Undoable {
        let (node, seen) = (id.into(), None);
        let done = change(folder, Command::Delete { node, seen }, actor);
        done.loaded.undo[0].clone()
    }

    fn edit(folder: &Path, id: &str, title: &str) {
        let node = load(folder).unwrap().project.get(id).unwrap().clone();
        let edit = Edit {
            node: node.id.clone(),
            seen: node.version(),
            title: Some(title.into()),
            text: None,
            dir: None,
        };
        change(folder, Command::Edit(edit), &Actor::User);
    }

    fn undo(folder: &Path, offer: &Undoable) -> Result<Done, Refusal> {
        store::undo(folder, offer, &Actor::User).unwrap()
    }

    fn file(folder: &Path, id: &str) -> PathBuf {
        folder.join(format!(".cipo/nodes/{id}.md"))
    }

    fn read(folder: &Path, id: &str) -> String {
        fs::read_to_string(file(folder, id)).unwrap()
    }

    fn versions(folder: &Path) -> Vec<(String, u64, Version)> {
        let nodes = load(folder).unwrap().project.nodes.into_iter();
        nodes
            .map(|node| (node.id.clone(), node.version, node.version()))
            .collect()
    }

    /// "a" leads to "b" between two others, and "b" to "c". Both have comments.
    fn shop() -> tempfile::TempDir {
        let folder = sample(&[
            ("a", "c needs, b needs, d needs, b groups"),
            ("b", "c needs"),
            ("c", ""),
            ("d", ""),
        ]);
        for id in ["a", "b"] {
            let text = read(folder.path(), id);
            let text = text.replace("title", "# mine\ntitle") + "  Text\n\n";
            fs::write(file(folder.path(), id), text).unwrap();
        }
        folder
    }

    #[test]
    fn a_deleted_node_comes_back_as_it_was() {
        let folder = shop();
        let folder = folder.path();
        let before = ["a", "b"].map(|id| read(folder, id));
        let old = versions(folder);
        let offer = delete(folder, "b", &claude("a"));
        assert_eq!((&offer.node[..], &offer.title[..]), ("b", "b"));
        assert_eq!(load(folder).unwrap().undo, std::slice::from_ref(&offer));

        let done = undo(folder, &offer).unwrap();
        assert_eq!((done.verb, &done.node[..]), (Verb::Undo, "b"));
        assert_eq!(done.loaded.undo, []);
        let without_version = |text: &str| {
            let lines = text.lines().filter(|line| !line.starts_with("version"));
            lines.map(str::to_owned).collect::<Vec<_>>()
        };
        for (id, before) in ["a", "b"].iter().zip(&before) {
            assert_eq!(without_version(&read(folder, id)), without_version(before));
        }
        assert!(!trash_file(folder, "b").exists());
        // Whoever read a node before can still edit it, but its number has gone up.
        for ((id, number, version), (_, old, seen)) in versions(folder).iter().zip(&old) {
            assert!(version.same_content(*seen));
            assert_eq!(number > old, ["a", "b"].contains(&&id[..]), "{id}");
        }
    }

    fn ids(changes: &[Undoable]) -> Vec<&str> {
        changes.iter().map(|change| &change.node[..]).collect()
    }

    /// Each of them changed "a", and so did the user since.
    #[test]
    fn several_deletions_are_undone_in_any_order_but_only_once() {
        for order in [[2, 1, 0], [0, 1, 2], [1, 2, 0]] {
            let folder = sample(&[
                ("a", "b needs, c needs, b groups, d needs"),
                ("b", ""),
                ("c", ""),
                ("d", ""),
                ("e", ""),
            ]);
            let folder = folder.path();
            let before = load(folder).unwrap().project;
            let offers = ["b", "c", "d"].map(|id| delete(folder, id, &claude("a")));
            edit(folder, "a", "Mine");
            assert_eq!(ids(&load(folder).unwrap().undo), ["d", "c", "b"]);
            for at in order {
                undo(folder, &offers[at]).unwrap();
                assert_eq!(undo(folder, &offers[at]).unwrap_err(), Refusal::Late);
            }
            let after = load(folder).unwrap();
            assert_eq!(after.undo, []);
            let a = after.project.get("a").unwrap();
            assert_eq!(a.title, "Mine");
            let edges = |edges: &[Edge]| {
                let mut edges: Vec<_> = edges
                    .iter()
                    .map(|e| (e.to.clone(), e.kind.clone()))
                    .collect();
                edges.sort();
                edges
            };
            assert_eq!(edges(&a.edges), edges(&before.get("a").unwrap().edges));
            if order == [2, 1, 0] {
                assert_eq!(a.edges, before.get("a").unwrap().edges);
            }
        }
    }

    /// The first can only come back after the second.
    #[test]
    fn a_node_that_led_to_a_later_deletion_is_still_offered() {
        let folder = sample(&[("a", "b needs"), ("b", "")]);
        let folder = folder.path();
        let first = delete(folder, "a", &Actor::User);
        let second = delete(folder, "b", &Actor::User);
        assert_eq!(load(folder).unwrap().undo, [second.clone(), first.clone()]);
        let title = "a".into();
        assert_eq!(
            undo(folder, &first).unwrap_err(),
            Refusal::LeadsNowhere { title }
        );
        undo(folder, &second).unwrap();
        undo(folder, &first).unwrap();
        assert_eq!(load(folder).unwrap().project.nodes.len(), 2);
    }

    fn rewrite(folder: &Path, id: &str, text: &str, actor: &Actor) -> Vec<Undoable> {
        let node = load(folder).unwrap().project.get(id).unwrap().clone();
        let edit = Edit {
            node: node.id.clone(),
            seen: node.version(),
            title: None,
            text: Some(text.into()),
            dir: None,
        };
        change(folder, Command::Edit(edit), actor).loaded.undo
    }

    #[test]
    fn what_claude_wrote_over_a_note_is_undone_unless_the_user_went_on_from_it() {
        let folder = shop();
        let folder = folder.path();
        let offers = rewrite(folder, "b", "Theirs", &claude("a"));
        assert_eq!((ids(&offers), offers[0].did), (vec!["b"], Verb::Edit));
        edit(folder, "b", "New title");
        undo(folder, &offers[0]).unwrap();
        let project = load(folder).unwrap().project;
        let b = project.get("b").unwrap();
        assert_eq!((&b.title[..], &b.body[..]), ("New title", "Text"));

        let offers = rewrite(folder, "b", "Theirs", &claude("a"));
        assert_eq!(rewrite(folder, "b", "Theirs, and mine", &Actor::User), []);
        let title = "New title".into();
        assert_eq!(
            undo(folder, &offers[0]).unwrap_err(),
            Refusal::Moved { title }
        );
        assert!(read(folder, "b").ends_with("Theirs, and mine\n"));
    }

    #[test]
    fn a_new_title_is_only_told_if_nothing_else_changed() {
        let folder = shop();
        for (text, is_told) in [(None, true), (Some("Theirs".into()), false)] {
            let b = load(folder.path())
                .unwrap()
                .project
                .get("b")
                .unwrap()
                .clone();
            let edit = Edit {
                node: "b".into(),
                seen: b.version(),
                title: Some(format!("{} more", b.title)),
                text,
                dir: None,
            };
            let done = change(folder.path(), Command::Edit(edit), &claude("a"));
            assert_eq!(done.loaded.undo[0].detail.is_some(), is_told);
        }
    }

    /// The note has a text by now, or something leads to it.
    #[test]
    fn a_note_that_came_with_an_edge_is_not_taken_back_once_it_is_used() {
        for is_written in [true, false] {
            let folder = shop();
            let folder = folder.path();
            let edge = |node: &str, other| {
                Command::AddEdge(crate::NewEdge {
                    node: node.into(),
                    way: crate::Way::Out,
                    other,
                    kind: "needs".into(),
                    line: None,
                })
            };
            let made = change(
                folder,
                edge("a", crate::Other::NewNote("New".into())),
                &Actor::User,
            );
            let project = &made.loaded.project;
            let new = project
                .nodes
                .iter()
                .find(|node| node.title == "New")
                .unwrap();
            if is_written {
                rewrite(folder, &new.id, "Precious", &Actor::User);
            } else {
                change(
                    folder,
                    edge("d", crate::Other::Node(new.id.clone())),
                    &Actor::User,
                );
            }
            let title = "New".into();
            let refused = undo(folder, &made.loaded.undo[0]).unwrap_err();
            assert_eq!(refused, Refusal::Moved { title });
            assert!(load(folder).unwrap().project.get(&new.id).is_some());
        }
    }

    #[test]
    fn a_new_node_is_never_taken_back() {
        let folder = shop();
        let folder = folder.path();
        let own = || own_latest(folder, "a").map(|change| change.node);
        delete(folder, "b", &claude("a"));
        assert_eq!(own().as_deref(), Some("b"));
        let new = NewNode {
            kind: Kind::Note,
            title: "New".into(),
            text: "Precious".into(),
            from: None,
        };
        let made = change(folder, Command::Create(new), &claude("a"));
        assert_eq!(ids(&made.loaded.undo), ["b"]);
        assert_eq!(own(), None, "that would be older than what it means");
    }

    #[test]
    fn an_agent_undoes_only_its_own_and_the_user_everything() {
        let folder = shop();
        let folder = folder.path();
        let by = |actor: Actor, offer: &Undoable| store::undo(folder, offer, &actor).unwrap();
        for owner in [Actor::User, claude("d")] {
            let offer = delete(folder, "b", &owner);
            assert_eq!(by(claude("a"), &offer).unwrap_err(), Refusal::NotYours);
            by(Actor::User, &offer).unwrap();
        }
        let offer = delete(folder, "b", &claude("a"));
        by(claude("a"), &offer).unwrap();
        assert!(load(folder).unwrap().project.get("b").is_some());
    }

    /// The edge is as Claude left it, but because the user wanted that.
    #[test]
    fn an_agent_does_not_override_what_was_chosen_later() {
        let folder = shop();
        let folder = folder.path();
        let link = |kind: &str| crate::Link {
            from: "a".into(),
            to: "c".into(),
            kind: kind.into(),
        };
        let remove = |by: Actor| change(folder, Command::RemoveEdge(link("needs")), &by).loaded;
        let offer = remove(claude("a")).undo[0].clone();
        let again = crate::NewEdge {
            node: "a".into(),
            way: crate::Way::Out,
            other: crate::Other::Node("c".into()),
            kind: "needs".into(),
            line: None,
        };
        change(folder, Command::AddEdge(again), &Actor::User);
        remove(Actor::User);
        let title = "a".into();
        let refused = store::undo(folder, &offer, &claude("a")).unwrap();
        assert_eq!(refused.unwrap_err(), Refusal::Moved { title });
        undo(folder, &offer).unwrap();
    }

    /// By hand or with git, which the log doesn't know about.
    #[test]
    fn what_changed_since_is_left_alone() {
        let folder = shop();
        let folder = folder.path();
        let offer = delete(folder, "b", &Actor::User);
        fs::copy(trash_file(folder, "b"), file(folder, "b")).unwrap();
        let title = "b".into();
        assert_eq!(undo(folder, &offer).unwrap_err(), Refusal::Moved { title });
        assert_eq!(load(folder).unwrap().undo, []);
        fs::remove_file(file(folder, "b")).unwrap();

        // Whatever else is in the files stays, also in the one that gets its edge back.
        for id in ["a", "c", "d"] {
            fs::write(file(folder, id), read(folder, id) + "By hand\n").unwrap();
        }
        undo(folder, &offer).unwrap();
        let a = load(folder).unwrap().project.get("a").unwrap().clone();
        assert_eq!(a.edges.len(), 4);
        assert!(read(folder, "a").contains("# mine") && a.body.ends_with("By hand"));
    }

    #[test]
    fn a_node_does_not_come_back_with_an_edge_to_nowhere() {
        let folder = sample(&[("a", ""), ("b", "a needs")]);
        let folder = folder.path();
        let offer = delete(folder, "b", &Actor::User);
        fs::remove_file(file(folder, "a")).unwrap();
        let title = "b".into();
        let refused = undo(folder, &offer).unwrap_err();
        assert_eq!(refused, Refusal::LeadsNowhere { title });
        assert!(load(folder).unwrap().project.nodes.is_empty());
    }

    #[test]
    fn a_missing_or_damaged_log_offers_nothing_and_stops_nothing() {
        let folder = shop();
        let folder = folder.path();
        let log = folder.join(".cipo/.local/log.jsonl");
        let offer = delete(folder, "b", &Actor::User);
        let good = fs::read_to_string(&log).unwrap();
        for damaged in ["", "?\n", "{}\n", good.trim_end(), &good[..40]] {
            fs::write(&log, damaged).unwrap();
            assert_eq!(load(folder).unwrap().undo, [], "{damaged}");
            assert_eq!(undo(folder, &offer).unwrap_err(), Refusal::Late);
        }
        fs::remove_file(&log).unwrap();
        assert_eq!(load(folder).unwrap().undo, []);
        fs::create_dir(&log).unwrap();
        assert_eq!(load(folder).unwrap().undo, []);
        fs::remove_dir(&log).unwrap();
        fs::write(&log, good).unwrap();
        undo(folder, &offer).unwrap();
    }

    fn terminal() -> Terminal {
        ("s".to_owned(), "t".to_owned()).into()
    }

    /// "b" is deleted while it has a terminal that rests.
    fn delete_with_terminal(folder: &Path) -> Undoable {
        Local::update(folder, |local| {
            let running = local.nodes.entry("b".into()).or_default();
            running.terminal = Some(terminal());
            running.claude_session = Some("talk".into());
        })
        .unwrap();
        let programs = [(terminal(), crate::Program::Resting)].into();
        let (node, seen) = ("b".into(), None);
        let command = Command::Delete { node, seen };
        let done = store::change(folder, command, &Actor::User, &programs);
        done.unwrap().unwrap().loaded.undo[0].clone()
    }

    #[test]
    fn a_node_that_is_back_keeps_a_terminal_that_is_not_closed_yet() {
        let folder = shop();
        let folder = folder.path();
        let offer = delete_with_terminal(folder);
        let local = undo(folder, &offer).unwrap().loaded.local;
        assert!(local.closing.is_empty());
        assert_eq!(local.nodes["b"].terminal, Some(terminal()));
        // Whoever wanted to close it comes too late.
        assert!(store::start_closing(folder, &terminal()).unwrap().is_none());
    }

    #[test]
    fn a_node_that_is_back_does_not_get_a_terminal_that_is_closing() {
        for closes in [true, false] {
            let folder = shop();
            let folder = folder.path();
            let offer = delete_with_terminal(folder);
            let closing = store::start_closing(folder, &terminal()).unwrap().unwrap();
            let local = undo(folder, &offer).unwrap().loaded.local;
            assert_eq!(local.nodes["b"].terminal, None);
            assert_eq!(local.nodes["b"].claude_session.as_deref(), Some("talk"));
            assert_eq!(local.closing, [terminal()]);

            // One that stays open after all is the node's again.
            closing.end(folder, closes).unwrap();
            let local = store::settle(folder).unwrap().local;
            assert!(local.closing.is_empty());
            assert_eq!(local.nodes["b"].terminal.is_none(), closes);
        }
    }

    #[test]
    fn only_the_terminal_of_the_node_that_is_back_stays_open() {
        let folder = shop();
        let folder = folder.path();
        let older = delete_with_terminal(folder);
        Local::update(folder, |local| {
            let other = ("s".to_owned(), "other".to_owned()).into();
            local.nodes.entry("d".into()).or_default().terminal = Some(other);
        })
        .unwrap();
        let other = Terminal::from(("s".to_owned(), "other".to_owned()));
        let programs = [(other.clone(), crate::Program::Resting)].into();
        let (node, seen) = ("d".into(), None);
        let command = Command::Delete { node, seen };
        let done = store::change(folder, command, &Actor::User, &programs);
        done.unwrap().unwrap();

        let local = undo(folder, &older).unwrap().loaded.local;
        assert_eq!(local.closing, std::slice::from_ref(&other));
        assert!(store::start_closing(folder, &terminal()).unwrap().is_none());
        assert!(store::start_closing(folder, &other).unwrap().is_some());
    }
}
