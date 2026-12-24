//! A change as it's written down: before it's made, so that it can be finished, and in the log.

use crate::{
    Actor, Terminal, Verb,
    files::{inside, read_bytes, remove, write},
};
use anyhow::{Context, Result, ensure};
use serde::{Deserialize, Serialize};
use std::{
    fmt, fs,
    path::{Path, PathBuf},
    str::FromStr,
};

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Entry {
    /// In seconds since 1970.
    pub at: u64,
    pub by: Actor,
    pub did: Verb,
    /// The node it's about, and its title then.
    pub node: String,
    pub title: String,
    pub files: Vec<FileChange>,
    /// The terminals that go with it.
    pub close: Vec<Terminal>,
}

impl Entry {
    /// Whether it changes nothing.
    pub fn is_empty(&self) -> bool {
        self.files.is_empty() && self.close.is_empty()
    }
}

/// A file's exact text. `None` when there is no file.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct FileChange {
    pub path: Place,
    pub before: Option<String>,
    pub after: Option<String>,
}

/// The only files that a change may touch. A project from somebody else can bring a file that claims to
/// be an unfinished change, so a free path would let it write anywhere.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(try_from = "String", into = "String")]
pub enum Place {
    /// With the node's ID.
    Node(String),
    Trash(String),
}

/// How a file is, compared to a change.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum State {
    Before,
    After,
    /// Somebody has changed it since.
    Edited,
}

impl FileChange {
    /// From how the file is now.
    pub fn to(project: &Path, path: Place, after: Option<String>) -> Result<Self> {
        let file = path.find(project)?;
        let before = read_bytes(&file)?.map(String::from_utf8).transpose();
        Ok(Self {
            path,
            before: before.with_context(|| file.display().to_string())?,
            after,
        })
    }

    pub fn state(&self, project: &Path) -> Result<State> {
        let now = read_bytes(&self.path.find(project)?)?;
        let is = |text: &Option<String>| now.as_deref() == text.as_deref().map(str::as_bytes);
        Ok(match () {
            () if is(&self.after) => State::After,
            () if is(&self.before) => State::Before,
            () => State::Edited,
        })
    }

    /// Says how the file was. One that's edited is left alone.
    pub fn make(&self, project: &Path) -> Result<State> {
        let state = self.state(project)?;
        if state == State::Before {
            self.put(project, self.after.as_deref())?;
        }
        Ok(state)
    }

    /// The opposite of `make`.
    pub fn take_back(&self, project: &Path) -> Result<()> {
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
    pub fn removes_node(&self) -> bool {
        matches!(self.path, Place::Node(_)) && self.after.is_none()
    }
}

const NODES: &str = "nodes/";
const TRASH: &str = ".local/trash/";

impl Place {
    /// Where it is on this computer.
    pub fn find(&self, project: &Path) -> Result<PathBuf> {
        let id = self.id();
        ensure!(is_plain(id), "{id:?} can't be the name of a node's file");
        inside(project, &self.to_string())
    }

    pub fn id(&self) -> &str {
        match self {
            Self::Node(id) | Self::Trash(id) => id,
        }
    }
}

impl fmt::Display for Place {
    fn fmt(&self, f: &mut fmt::Formatter) -> fmt::Result {
        match self {
            Self::Node(id) => write!(f, "{NODES}{id}.md"),
            Self::Trash(id) => write!(f, "{TRASH}{id}.md"),
        }
    }
}

impl FromStr for Place {
    type Err = String;

    fn from_str(path: &str) -> Result<Self, String> {
        let id = |folder| path.strip_prefix(folder)?.strip_suffix(".md");
        let node = id(NODES).map(|id| (id, Self::Node(id.into())));
        node.or_else(|| id(TRASH).map(|id| (id, Self::Trash(id.into()))))
            .filter(|(id, _)| is_plain(id))
            .map(|(_, place)| place)
            .ok_or_else(|| format!("{path:?} isn't a node's file"))
    }
}

/// A file name that isn't hidden, with no way to another folder.
fn is_plain(id: &str) -> bool {
    !id.is_empty() && !id.starts_with('.') && !id.contains(['/', '\0'])
}

impl TryFrom<String> for Place {
    type Error = String;

    fn try_from(path: String) -> Result<Self, String> {
        path.parse()
    }
}

impl From<Place> for String {
    fn from(place: Place) -> Self {
        place.to_string()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_the_files_of_nodes_have_a_place() {
        for path in [
            "nodes/7f3a.md",
            ".local/trash/7f3a.md",
            "nodes/a b.md",
            "nodes/a\\b.md",
        ] {
            assert_eq!(path.parse::<Place>().unwrap().to_string(), path);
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
            "teia.toml",
        ] {
            assert!(path.parse::<Place>().is_err(), "{path}");
        }
        for id in ["", "..", ".hidden", "a/b", "../a", "/a"] {
            assert!(Place::Node(id.into()).find(Path::new("x")).is_err(), "{id}");
        }
    }

    #[test]
    fn an_entry_is_readable_and_survives() {
        let entry = Entry {
            at: 7,
            by: Actor::Agent("root".into()),
            did: Verb::Delete,
            node: "a".into(),
            title: "A".into(),
            files: vec![FileChange {
                path: Place::Node("a".into()),
                before: Some("+++\n".into()),
                after: None,
            }],
            close: vec![("s".to_owned(), "b".to_owned()).into()],
        };
        let line = serde_json::to_string(&entry).unwrap();
        assert_eq!(
            line,
            r#"{"at":7,"by":{"agent":"root"},"did":"delete","node":"a","title":"A","files":[{"path":"nodes/a.md","before":"+++\n","after":null}],"close":[["s","b"]]}"#
        );
        assert_eq!(serde_json::from_str::<Entry>(&line).unwrap(), entry);
    }
}
