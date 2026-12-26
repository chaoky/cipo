//! A change as it's written down: before it's made, so that it can be finished, and in the log.

use crate::{
    Actor, Detail, Node, RexTerminalAddress, Verb, files::inside, files::move_file,
    files::read_bytes, files::remove, files::write, fs, settings::SETTINGS,
};
use anyhow::{Context, Result, ensure};
use serde::{Deserialize, Serialize};
use std::{
    fmt,
    path::{Path, PathBuf},
    str::FromStr,
};

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub(crate) struct Entry {
    /// The nanosecond it was made in, by which it can be undone. 0 in logs from before there was one.
    #[serde(default)]
    pub id: u64,
    /// In seconds since 1970.
    pub at: u64,
    pub by: Actor,
    pub did: Verb,
    /// The node it's about, and its title then. For a kind of edge, only its label.
    pub node: String,
    pub title: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub detail: Option<Detail>,
    /// The ID of the change that this one takes back.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub undoes: Option<u64>,
    /// Where edges of these files led before, though they couldn't: to a missing node, to their own, or twice to
    /// the same. Undo may put those back.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub loose: Vec<String>,
    pub files: Vec<FileChange>,
    /// The nodes that are archived or restored.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub moves: Vec<Move>,
    /// The terminals that go with it.
    pub close: Vec<RexTerminalAddress>,
}

impl Entry {
    /// Whether it changes nothing.
    pub(crate) fn is_empty(&self) -> bool {
        self.changes_nothing_in_files() && self.close.is_empty()
    }

    pub(crate) fn changes_nothing_in_files(&self) -> bool {
        self.files.is_empty() && self.moves.is_empty()
    }

    /// The IDs of the nodes whose files it changes or moves.
    pub(crate) fn nodes(&self) -> impl Iterator<Item = &str> {
        let files = self.files.iter().filter_map(|file| file.path.node());
        let files = files.map(|(_, id)| id);
        files.chain(self.moves.iter().map(|one| &one.node[..]))
    }

    /// Whether it only changes nodes that are there before and after it. Then either all of them can have it
    /// or none, whatever else has happened to the project.
    pub(crate) fn is_in_place(&self) -> bool {
        self.files.iter().all(|file| match file.path {
            ChangeableFile::Node(_) | ChangeableFile::Archive(_) => {
                file.before.is_some() && file.after.is_some()
            }
            ChangeableFile::Trash(_) => false,
            ChangeableFile::Settings => true,
        })
    }
}

/// Which folder a node's file is in.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum NodeFolder {
    Nodes,
    Archive,
}

impl NodeFolder {
    pub fn folder(self) -> &'static str {
        match self {
            Self::Nodes => NODES,
            Self::Archive => ARCHIVE,
        }
    }

    pub fn place(self, id: &str) -> ChangeableFile {
        match self {
            Self::Nodes => ChangeableFile::Node(id.into()),
            Self::Archive => ChangeableFile::Archive(id.into()),
        }
    }

    pub fn other(self) -> Self {
        match self {
            Self::Nodes => Self::Archive,
            Self::Archive => Self::Nodes,
        }
    }
}

/// A node's file goes to this folder from the other one, whatever is in it.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub(crate) struct Move {
    pub node: String,
    pub to: NodeFolder,
}

/// A file's exact text. `None` when there is no file.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub(crate) struct FileChange {
    pub path: ChangeableFile,
    pub before: Option<String>,
    pub after: Option<String>,
}

/// The only files that a change may touch. A project from somebody else can bring a file that claims to
/// be an unfinished change, so a free path would let it write anywhere.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(try_from = "String", into = "String")]
pub enum ChangeableFile {
    /// With the node's ID.
    Node(String),
    Archive(String),
    Trash(String),
    Settings,
}

/// How a file is, compared to a change.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum State {
    Before,
    After,
    /// Somebody has changed it since.
    Edited,
}

impl FileChange {
    /// From how the file is now.
    pub(crate) fn to(project: &Path, path: ChangeableFile, after: Option<String>) -> Result<Self> {
        let file = path.find(project)?;
        let before = read_bytes(&file)?.map(String::from_utf8).transpose();
        Ok(Self {
            path,
            before: before.with_context(|| file.display().to_string())?,
            after,
        })
    }

    pub(crate) fn state(&self, project: &Path) -> Result<State> {
        let Ok(now) = read_bytes(&self.path.find(project)?) else {
            // Nobody knows what's in it now, so it's left alone too.
            return Ok(State::Edited);
        };
        let is = |text: &Option<String>| now.as_deref() == text.as_deref().map(str::as_bytes);
        Ok(match () {
            () if is(&self.after) => State::After,
            () if is(&self.before) => State::Before,
            () => State::Edited,
        })
    }

    /// Says how the file was. One that's edited is left alone.
    pub(crate) fn make(&self, project: &Path) -> Result<State> {
        let state = self.state(project)?;
        if state == State::Before {
            self.put(project, self.after.as_deref())?;
        }
        Ok(state)
    }

    /// The opposite of `make`.
    pub(crate) fn take_back(&self, project: &Path) -> Result<()> {
        if self.state(project)? == State::After {
            self.put(project, self.before.as_deref())?;
        }
        Ok(())
    }

    fn put(&self, project: &Path, text: Option<&str>) -> Result<()> {
        let path = self.path.find(project)?;
        let Some(text) = text else {
            return remove(&path);
        };
        fs::create_dir_all(path.parent().context("no folder")?)?;
        write(&path, text)
    }

    /// Whether it takes a node out of the project.
    pub(crate) fn removes_node(&self) -> bool {
        self.path.node().is_some() && self.after.is_none()
    }
}

impl Move {
    pub(crate) fn back(&self) -> Self {
        Self {
            node: self.node.clone(),
            to: self.to.other(),
        }
    }

    fn from(&self) -> ChangeableFile {
        self.to.other().place(&self.node)
    }

    pub(crate) fn place(&self) -> ChangeableFile {
        self.to.place(&self.node)
    }

    /// One that can't be used counts as edited while it's still to be moved, and so does one that's gone, or in
    /// both folders.
    pub(crate) fn state(&self, project: &Path) -> Result<State> {
        let (from, to) = (self.from().find(project)?, self.place().find(project)?);
        let is_there = |path: &Path| fs::symlink_metadata(path).is_ok();
        Ok(match (is_there(&from), is_there(&to)) {
            (true, false) if self.can_be_used(&from) => State::Before,
            (false, true) => State::After,
            _ => State::Edited,
        })
    }

    fn can_be_used(&self, path: &Path) -> bool {
        fs::read_to_string(path).is_ok_and(|text| Node::parse(&self.node, &text).is_ok())
    }

    /// Says how the file was. Nothing is ever overwritten.
    pub(crate) fn make(&self, project: &Path) -> Result<State> {
        let state = self.state(project)?;
        if state != State::Before {
            return Ok(state);
        }
        let (from, to) = (self.from().find(project)?, self.place().find(project)?);
        fs::create_dir_all(to.parent().context("no folder")?)?;
        // Somebody can have been quicker than the look above.
        let is_moved = move_file(&from, &to)?;
        Ok(if is_moved { state } else { State::Edited })
    }

    /// The opposite of `make`.
    pub(crate) fn take_back(&self, project: &Path) -> Result<()> {
        if self.state(project)? == State::After {
            self.back().make(project)?;
        }
        Ok(())
    }
}

pub(crate) const NODES: &str = "nodes/";
pub(crate) const ARCHIVE: &str = "archive/";
const TRASH: &str = ".local/trash/";

impl ChangeableFile {
    /// Where it is on this computer.
    pub fn find(&self, project: &Path) -> Result<PathBuf> {
        if let Some(id) = self.id() {
            ensure!(is_plain(id), "{id:?} can't be the name of a node's file");
        }
        inside(project, &self.to_string())
    }

    /// Of the node it's about.
    pub fn id(&self) -> Option<&str> {
        match self {
            Self::Node(id) | Self::Archive(id) | Self::Trash(id) => Some(id),
            Self::Settings => None,
        }
    }

    /// The node whose file it is, unless that's only a deleted one.
    pub fn node(&self) -> Option<(NodeFolder, &str)> {
        match self {
            Self::Node(id) => Some((NodeFolder::Nodes, id)),
            Self::Archive(id) => Some((NodeFolder::Archive, id)),
            Self::Trash(_) | Self::Settings => None,
        }
    }
}

impl fmt::Display for ChangeableFile {
    fn fmt(&self, f: &mut fmt::Formatter) -> fmt::Result {
        match self {
            Self::Node(id) => write!(f, "{NODES}{id}.md"),
            Self::Archive(id) => write!(f, "{ARCHIVE}{id}.md"),
            Self::Trash(id) => write!(f, "{TRASH}{id}.md"),
            Self::Settings => f.write_str(SETTINGS),
        }
    }
}

impl FromStr for ChangeableFile {
    type Err = String;

    fn from_str(path: &str) -> Result<Self, String> {
        if path == SETTINGS {
            return Ok(Self::Settings);
        }
        let id = |folder| path.strip_prefix(folder)?.strip_suffix(".md");
        let node = id(NODES).map(|id| (id, Self::Node(id.into())));
        node.or_else(|| id(ARCHIVE).map(|id| (id, Self::Archive(id.into()))))
            .or_else(|| id(TRASH).map(|id| (id, Self::Trash(id.into()))))
            .filter(|(id, _)| is_plain(id))
            .map(|(_, place)| place)
            .ok_or_else(|| format!("{path:?} isn't a file that a change can touch"))
    }
}

/// A file name that isn't hidden, with no way to another folder.
fn is_plain(id: &str) -> bool {
    !id.is_empty() && !id.starts_with('.') && !id.contains(['/', '\0'])
}

impl TryFrom<String> for ChangeableFile {
    type Error = String;

    fn try_from(path: String) -> Result<Self, String> {
        path.parse()
    }
}

impl From<ChangeableFile> for String {
    fn from(place: ChangeableFile) -> Self {
        place.to_string()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_the_files_of_nodes_and_the_settings_have_a_place() {
        for path in [
            "cipo.toml",
            "nodes/7f3a.md",
            "archive/7f3a.md",
            ".local/trash/7f3a.md",
            "nodes/a b.md",
            "nodes/a\\b.md",
        ] {
            assert_eq!(path.parse::<ChangeableFile>().unwrap().to_string(), path);
        }
        for path in [
            "",
            "/etc/passwd",
            "/nodes/a.md",
            "../nodes/a.md",
            "nodes/../../a.md",
            "nodes/../a.md",
            "nodes//a.md",
            "nodes/..md",
            "nodes/...md",
            "nodes/.md",
            "nodes/.hidden.md",
            "nodes/b/a.md",
            "nodes/a",
            "nodes/a.md/",
            "nodes/a\0.md",
            ".local/running.toml",
            ".local/trash/../running.md",
            ".local/cipo.toml",
            "nodes/cipo.toml",
            "archive/../a.md",
            "archive/.md",
            "./cipo.toml",
        ] {
            assert!(path.parse::<ChangeableFile>().is_err(), "{path}");
        }
        for id in ["", "..", ".hidden", "a/b", "../a", "/a"] {
            assert!(
                ChangeableFile::Node(id.into())
                    .find(Path::new("x"))
                    .is_err(),
                "{id}"
            );
        }
    }

    #[test]
    fn an_entry_is_readable_and_survives() {
        let entry = Entry {
            id: 5,
            at: 7,
            by: Actor::Agent("root".into()),
            did: Verb::Delete,
            node: "a".into(),
            title: "A".into(),
            detail: None,
            undoes: None,
            loose: vec![],
            files: vec![FileChange {
                path: ChangeableFile::Node("a".into()),
                before: Some("+++\n".into()),
                after: None,
            }],
            moves: vec![],
            close: vec![("s".to_owned(), "b".to_owned()).into()],
        };
        let line = serde_json::to_string(&entry).unwrap();
        assert_eq!(
            line,
            r#"{"id":5,"at":7,"by":{"agent":"root"},"did":"delete","node":"a","title":"A","files":[{"path":"nodes/a.md","before":"+++\n","after":null}],"close":[["s","b"]]}"#
        );
        assert_eq!(serde_json::from_str::<Entry>(&line).unwrap(), entry);
    }
}
