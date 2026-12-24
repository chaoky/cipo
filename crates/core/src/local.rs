use crate::{
    Project,
    files::{inside, local_folder, lock, teia_folder, write},
};
use anyhow::{Context, Result};
use serde::{Deserialize, Serialize};
use std::{collections::BTreeMap, fs, path::Path};

/// What only means something on this computer, in `.teia/.local/running.toml`: which Rex terminal and
/// Claude session belong to a node.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Local {
    /// The Rex server's own ID. After a restart it's a new one, and the terminals are gone.
    #[serde(default)]
    pub rex: String,
    /// Terminals of deleted nodes, until they're closed. Nothing else says that one may be: a node's
    /// file can also be missing because git has switched to another branch.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub closing: Vec<Terminal>,
    #[serde(default)]
    pub nodes: BTreeMap<String, Running>,
}

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Running {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub terminal: Option<Terminal>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub claude_session: Option<String>,
    /// When another agent last sent it a message, in seconds since 1970.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub messaged: Option<u64>,
}

/// Where a terminal is in Rex. Saved as a pair.
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(from = "(String, String)", into = "(String, String)")]
pub struct Terminal {
    pub session: String,
    pub block: String,
}

impl From<(String, String)> for Terminal {
    fn from((session, block): (String, String)) -> Self {
        Self { session, block }
    }
}

impl From<Terminal> for (String, String) {
    fn from(terminal: Terminal) -> Self {
        (terminal.session, terminal.block)
    }
}

/// Writes a file that only this computer needs, if it isn't like that yet.
pub fn write_local(folder: &Path, name: &str, text: &str) -> Result<()> {
    local_folder(folder)?;
    let path = inside(folder, &format!(".local/{name}"))?;
    if fs::read_to_string(&path).is_ok_and(|old| old == text) {
        return Ok(());
    }
    fs::create_dir_all(path.parent().context("no folder")?)?;
    write(&path, text)
}

impl Local {
    pub fn load(folder: &Path) -> Result<Self> {
        let path = teia_folder(folder).join(".local/running.toml");
        match fs::read_to_string(&path) {
            Ok(text) => toml::from_str(&text).with_context(|| path.display().to_string()),
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(Self::default()),
            Err(e) => Err(e.into()),
        }
    }

    /// Changes the file as it is now, because the window and every `teia mcp` write to it. Returns
    /// what it says afterwards.
    pub fn update(folder: &Path, change: impl FnOnce(&mut Self)) -> Result<Self> {
        let _lock = lock(folder)?;
        Self::update_locked(folder, change)
    }

    /// For someone who holds the lock already. Taking it twice would wait for ever.
    pub(crate) fn update_locked(folder: &Path, change: impl FnOnce(&mut Self)) -> Result<Self> {
        let path = local_folder(folder)?.join("running.toml");
        let mut local = Self::load(folder)?;
        change(&mut local);
        write(&path, &toml::to_string(&local)?)?;
        Ok(local)
    }

    /// Every terminal that teia has started and not closed yet.
    pub fn terminals(&self) -> impl Iterator<Item = &Terminal> {
        let nodes = self.nodes.values();
        nodes
            .filter_map(|r| r.terminal.as_ref())
            .chain(&self.closing)
    }

    /// The terminals to close. One whose node is there isn't among them: its file came back, from git
    /// or the trash, before its terminal was closed.
    pub fn to_close(&self, project: &Project) -> Vec<Terminal> {
        let back = |terminal| {
            let mut nodes = self.nodes.iter();
            nodes.any(|(id, running)| {
                running.terminal.as_ref() == Some(terminal) && project.get(id).is_some()
            })
        };
        let left = self.closing.iter().filter(|terminal| !back(terminal));
        left.cloned().collect()
    }

    /// Takes a terminal from its node, which is returned. A node that comes back from now on starts anew,
    /// instead of getting a terminal that's about to close.
    pub fn release(&mut self, terminal: &Terminal) -> Option<String> {
        let mut nodes = self.nodes.iter_mut();
        nodes.find_map(|(id, running)| {
            let taken = running.terminal.take_if(|own| own == terminal);
            taken.map(|_| id.clone())
        })
    }

    /// The opposite, for a terminal that couldn't be closed. The node may have got another one since.
    pub fn give_back(&mut self, node: &str, terminal: &Terminal) {
        if let Some(running) = self.nodes.get_mut(node) {
            running.terminal.get_or_insert_with(|| terminal.clone());
        }
    }

    /// Forgets a terminal that's gone. The node's conversation is kept.
    pub fn closed(&mut self, terminal: &Terminal) {
        self.closing.retain(|closing| closing != terminal);
        for running in self.nodes.values_mut() {
            running.terminal.take_if(|own| own == terminal);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::graph::tests::project;

    #[test]
    fn is_kept_out_of_git() {
        let folder = tempfile::tempdir().unwrap();
        assert_eq!(Local::load(folder.path()).unwrap(), Local::default());
        let local = Local::update(folder.path(), |local| {
            local.nodes.entry("a".into()).or_default().terminal = Some(Terminal {
                session: "s".into(),
                block: "b".into(),
            });
        })
        .unwrap();
        assert_eq!(Local::load(folder.path()).unwrap(), local);
        let text = fs::read_to_string(folder.path().join(".teia/.local/running.toml")).unwrap();
        assert!(text.contains(r#"terminal = ["s", "b"]"#), "{text}");
        let ignore = fs::read_to_string(folder.path().join(".teia/.local/.gitignore")).unwrap();
        assert_eq!(ignore, "*\n");
        write_local(folder.path(), "a/b.json", "{}").unwrap();
        let written = fs::read_to_string(folder.path().join(".teia/.local/a/b.json"));
        assert_eq!(written.unwrap(), "{}");
        // A later change keeps the ones before it.
        let both = Local::update(folder.path(), |local| {
            local.nodes.entry("c".into()).or_default();
        });
        let mut both = both.unwrap();
        assert_eq!(both.nodes["a"], local.nodes["a"]);

        let terminal = both.nodes["a"].terminal.clone().unwrap();
        both.closing = vec![terminal.clone()];
        let text = toml::to_string(&both).unwrap();
        assert_eq!(toml::from_str::<Local>(&text).unwrap(), both);
        let nobody = project(&[]);
        assert_eq!(both.to_close(&nobody), both.closing);
        assert!(both.to_close(&project(&[("a", "")])).is_empty());
        both.closed(&terminal);
        assert_eq!(both.terminals().count(), 0);
    }
}
