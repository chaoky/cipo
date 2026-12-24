//! Taking back the latest change. It's a change of its own, made in the same way as every other.

use crate::{
    Actor, Detail, Node, Project, Refusal, Verb,
    entry::{Entry, FileChange, Place, State},
    log,
};
use anyhow::{Context, Result};
use std::path::Path;

/// The latest change, while it can be taken back.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Undoable {
    /// In seconds since 1970.
    pub at: u64,
    pub by: Actor,
    pub did: Verb,
    /// The node it was about, and its title then. For a kind of edge, only its label.
    pub node: String,
    pub title: String,
    pub detail: Option<Detail>,
}

impl Undoable {
    fn new(entry: &Entry) -> Option<Self> {
        entry.did.can_be_undone().then(|| Self {
            at: entry.at,
            by: entry.by.clone(),
            did: entry.did,
            node: entry.node.clone(),
            title: entry.title.clone(),
            detail: entry.detail.clone(),
        })
    }
}

/// What can be taken back now. A log that's missing or damaged offers nothing, and stops nothing.
pub fn undoable(folder: &Path) -> Option<Undoable> {
    Undoable::new(&latest(folder)?)
}

/// The latest change, if they may take it back. `offer` is what they were told it is.
pub fn allowed(folder: &Path, offer: &Undoable, actor: &Actor) -> Result<Entry, Refusal> {
    let latest = latest(folder).filter(|entry| Undoable::new(entry).as_ref() == Some(offer));
    let entry = latest.ok_or(Refusal::Late)?;
    if matches!(actor, Actor::Agent(_)) && entry.by != *actor {
        return Err(Refusal::NotYours);
    }
    Ok(entry)
}

/// What agents did since only changes their summaries, and stays when this is taken back.
fn latest(folder: &Path) -> Option<Entry> {
    let read = |line: &str| serde_json::from_str::<Entry>(line).ok();
    let is_change = |line: &str| read(line).is_none_or(|entry| !entry.did.is_status());
    let mut lines = log::since(folder, is_change).ok()??;
    let latest = read(&lines.pop()?)?;
    let since = lines.iter().rev().filter_map(|line| read(line));
    let mut files = since.flat_map(|entry| entry.files);
    files.try_fold(latest, |latest, file| with_status(latest, &file))
}

/// The same change, as if this had come before it.
fn with_status(mut entry: Entry, status: &FileChange) -> Option<Entry> {
    let mut files = entry.files.iter_mut();
    let file = files.find(|file| file.path == status.path && file.after == status.before);
    let (Some(file), Some(after)) = (file, &status.after) else {
        return Some(entry);
    };
    if let (Place::Node(id), Some(before)) = (&file.path, &file.before) {
        let (old, new) = (Node::parse(id, before).ok()?, Node::parse(id, after).ok()?);
        let with_status = Node {
            body: new.body,
            outdated: new.outdated,
            ..old
        };
        file.before = Some(with_status.to_text_over(before).ok()?);
    }
    file.after = status.after.clone();
    Some(entry)
}

/// A file that isn't as the change left it.
pub fn moved(folder: &Path, entry: &Entry) -> Result<Option<Place>> {
    for file in kept(entry) {
        if file.state(folder)? != State::After {
            return Ok(Some(file.path.clone()));
        }
    }
    Ok(None)
}

/// The same files the other way round, so a node is there again before the edges to it are.
pub fn reversed(folder: &Path, entry: &Entry) -> Result<Vec<FileChange>> {
    let files = entry.files.iter().rev().map(|file| match &file.path {
        Place::Node(id) => Ok(FileChange {
            path: file.path.clone(),
            before: file.after.clone(),
            after: with_higher_version(id, file)?,
        }),
        // Whatever is in the trash by now, the node is no longer deleted.
        Place::Trash(id) => FileChange::to(folder, Place::Trash(id.clone()), file.before.clone()),
        Place::Settings => Ok(FileChange {
            path: Place::Settings,
            before: file.after.clone(),
            after: file.before.clone(),
        }),
    });
    files.collect()
}

/// The trash is nobody's.
fn kept(entry: &Entry) -> impl Iterator<Item = &FileChange> {
    let files = entry.files.iter();
    files.filter(|file| !matches!(file.path, Place::Trash(_)))
}

/// The old text. Its version goes up all the same, because taking back is a change too.
fn with_higher_version(id: &str, file: &FileChange) -> Result<Option<String>> {
    let Some(before) = &file.before else {
        return Ok(None);
    };
    let node = Node::parse(id, before).with_context(|| file.path.to_string())?;
    let after = file.after.as_ref().map(|text| Node::parse(id, text));
    let latest = after.transpose()?.map_or(node.version, |node| node.version);
    let version = latest.max(node.version) + 1;
    Node { version, ..node }.to_text_over(before).map(Some)
}

/// A node that comes back with an edge to one that's gone.
pub fn leads_nowhere(project: &Project, files: &[FileChange]) -> Result<Option<Refusal>> {
    let texts = files.iter().filter_map(|file| match &file.path {
        Place::Node(id) => Some((id, file.after.as_ref()?)),
        Place::Trash(_) | Place::Settings => None,
    });
    let nodes = texts.map(|(id, text)| Node::parse(id, text));
    let nodes = nodes.collect::<Result<Vec<_>>>()?;
    let is_there = |id: &str| project.get(id).is_some() || nodes.iter().any(|node| node.id == id);
    let mut lost = nodes.iter().filter(|node| {
        let mut edges = node.edges.iter();
        edges.any(|edge| !is_there(&edge.to))
    });
    Ok(lost.next().map(|node| Refusal::LeadsNowhere {
        title: node.title.clone(),
    }))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{
        Command, Edit, Kind, Local, NewNode, Programs, Terminal, Version,
        project::tests::sample,
        store::{self, Done, load, trash_file},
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
        done.loaded.undo.unwrap()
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
        folder.join(format!(".teia/nodes/{id}.md"))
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
        assert_eq!(load(folder).unwrap().undo.as_ref(), Some(&offer));

        let done = undo(folder, &offer).unwrap();
        assert_eq!((done.verb, &done.node[..]), (Verb::Undo, "b"));
        assert_eq!(done.loaded.undo, None);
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

    #[test]
    fn only_the_latest_change_can_be_undone_and_only_once() {
        let folder = shop();
        let folder = folder.path();
        assert_eq!(load(folder).unwrap().undo, None);
        let first = delete(folder, "d", &Actor::User);
        let second = delete(folder, "b", &Actor::User);
        assert_eq!(undo(folder, &first).unwrap_err(), Refusal::Late);
        undo(folder, &second).unwrap();
        for offer in [&second, &first] {
            assert_eq!(undo(folder, offer).unwrap_err(), Refusal::Late);
        }

        let offer = delete(folder, "b", &Actor::User);
        edit(folder, "c", "New");
        assert_eq!(load(folder).unwrap().undo, None);
        assert_eq!(undo(folder, &offer).unwrap_err(), Refusal::Late);
        assert!(load(folder).unwrap().project.get("b").is_none());
    }

    #[test]
    fn a_new_node_is_never_taken_back() {
        let folder = shop();
        let folder = folder.path();
        delete(folder, "b", &Actor::User);
        let new = NewNode {
            kind: Kind::Note,
            title: "New".into(),
            text: "Precious".into(),
            from: None,
        };
        let made = change(folder, Command::Create(new), &Actor::User);
        assert_eq!(made.loaded.undo, None);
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

    /// By hand or with git, which the log doesn't know about.
    #[test]
    fn files_that_changed_since_are_left_alone() {
        let folder = shop();
        let folder = folder.path();
        let offer = delete(folder, "b", &Actor::User);
        let good = read(folder, "a");
        let refused = |title: &str| {
            let now = read(folder, "a");
            let title = title.into();
            assert_eq!(undo(folder, &offer).unwrap_err(), Refusal::Moved { title });
            assert_eq!(read(folder, "a"), now);
        };
        fs::write(file(folder, "a"), good.clone() + "By hand\n").unwrap();
        refused("a");
        fs::write(file(folder, "a"), &good).unwrap();
        fs::copy(trash_file(folder, "b"), file(folder, "b")).unwrap();
        refused("b");
        fs::remove_file(file(folder, "b")).unwrap();

        // Other files don't matter, not even those the node leads to.
        for id in ["c", "d"] {
            fs::write(file(folder, id), read(folder, id) + "By hand\n").unwrap();
        }
        undo(folder, &offer).unwrap();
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
        let log = folder.join(".teia/.local/log.jsonl");
        let offer = delete(folder, "b", &Actor::User);
        let good = fs::read_to_string(&log).unwrap();
        for damaged in ["", "?\n", "{}\n", good.trim_end(), &good[..40]] {
            fs::write(&log, damaged).unwrap();
            assert_eq!(load(folder).unwrap().undo, None, "{damaged}");
            assert_eq!(undo(folder, &offer).unwrap_err(), Refusal::Late);
        }
        fs::remove_file(&log).unwrap();
        assert_eq!(load(folder).unwrap().undo, None);
        fs::create_dir(&log).unwrap();
        assert_eq!(load(folder).unwrap().undo, None);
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
        done.unwrap().unwrap().loaded.undo.unwrap()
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
}
