//! Taking back a change that's in the log. It's a change of its own, made in the same way as every other.
//!
//! Only the parts that the change touched are put back, and only if they're still as it left them: a title, a
//! text, a folder, or single edges. So what came later stays, and the changes needn't be undone in order.

pub(crate) mod entry;
pub(crate) mod log;

use crate::{
    Actor, Detail, Edge, Node, Project, Refusal, Settings, Verb, edges::kinds::Restyle,
    edges::kinds::find_look, edges::kinds::settled, is_same_kind, label, project::Texts,
    settings::StoredLook, undo::entry::ChangeableFile, undo::entry::Entry, undo::entry::FileChange,
    undo::entry::NodeFolder,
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
pub struct UndoableChange {
    /// Of its line in the log. A later change has a higher one.
    pub id: u64,
    pub by: Actor,
    pub did: Verb,
    /// The node it was about, and its title then. For a kind of edge, only its label.
    pub node: String,
    pub title: String,
    pub detail: Option<Detail>,
}

impl From<Entry> for UndoableChange {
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
pub(crate) fn undoables(folder: &Path, project: &Project) -> Vec<UndoableChange> {
    let mut draft = Draft::new(project);
    let entries = standing(folder).take(MOST);
    let possible = entries.filter(|entry| {
        let earlier = draft.without(entry);
        earlier.map(|earlier| draft.apply(earlier)).is_ok()
    });
    possible.map(UndoableChange::from).collect()
}

/// The latest thing that an agent did, if that's a change to take back. After making a node, it would only be
/// surprised to undo something older.
pub fn own_latest(folder: &Path, agent: &str) -> Option<UndoableChange> {
    let is_own = |head: &Head| matches!(&head.by, Actor::Agent(id) if id == agent);
    let mut lines = not_undone(folder);
    let (head, line) = lines.find(|(head, _)| is_own(head))?;
    let entry = read(&line).filter(|_| head.did.can_be_undone(&head.by))?;
    Some(entry.into())
}

/// The change that they were offered, if it's still there and they may take it back. An agent may not once
/// somebody has made another one to the same node, even if that one led back to how the agent left it.
pub(crate) fn allowed(
    folder: &Path,
    offer: &UndoableChange,
    actor: &Actor,
) -> Result<Entry, Refusal> {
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
    shelves: Vec<(String, NodeFolder)>,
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
                NodeFolder::Nodes => drop(self.archived.remove(&id)),
                NodeFolder::Archive => drop(self.archived.insert(id)),
            }
        }
        self.looks = earlier.looks;
    }

    fn shelf_of(&self, id: &str) -> Option<NodeFolder> {
        let is_archived = self.archived.contains(id);
        let shelf = || match is_archived {
            true => NodeFolder::Archive,
            false => NodeFolder::Nodes,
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
    fn shelves_before(&self, entry: &Entry) -> Result<Vec<(String, NodeFolder)>, Refusal> {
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
        let Some(file) = files.find(|file| file.path == ChangeableFile::Settings) else {
            return Ok(self.looks.clone());
        };
        let moved = || Refusal::Moved {
            title: ChangeableFile::Settings.to_string(),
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
            color: None,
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
            ChangeableFile::Node(id) | ChangeableFile::Archive(id) => {
                let node = nodes.remove(id).flatten();
                // It can have been archived or restored since.
                let place = project.shelf_of(id).map(|shelf| shelf.place(id));
                let place = place.unwrap_or_else(|| file.path.clone());
                Some(node_file(file, place, node, texts.nodes.get(id)))
            }
            // Whatever is in the trash by now, the node is no longer deleted.
            ChangeableFile::Trash(id) => {
                let trash = ChangeableFile::Trash(id.clone());
                Some(FileChange::to(folder, trash, file.before.clone()))
            }
            ChangeableFile::Settings => None,
        });
    files.chain(settings.map(Ok)).collect()
}

fn node_file(
    file: &FileChange,
    path: ChangeableFile,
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
    let own = files.find(|file| file.path == ChangeableFile::Settings);
    if own.is_none() && project.settings.edges.is_empty() {
        // No look was ever written down.
        return Ok(None);
    }
    // Edges can change while the settings can't.
    let is_usable = entry.did == Verb::EditKind || ChangeableFile::Settings.find(folder).is_ok();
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
    let nodes = nodes.map(|node| (NodeFolder::Nodes, node)).collect();
    let after = with_looks(project.with_nodes(nodes));
    let restyle = restyle(entry).map(|new| {
        let earlier_look = find_look(&earlier.looks, &new.kind);
        Restyle {
            line: earlier_look.and_then(|look| look.line),
            color: earlier_look.and_then(|look| look.color),
            ..new
        }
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
        path: ChangeableFile::Settings,
        before,
        after,
    }))
}

#[cfg(test)]
mod tests;
