use crate::files::{cipo_folder, local_folder, lock, write};
use anyhow::{Context, Result};
use serde::{Deserialize, Serialize};
use std::{collections::BTreeMap, fs, path::Path};

/// What only means something on this computer, in `.cipo/.local/running.toml`: which Rex terminal and
/// Claude session belong to a node.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Local {
    /// The Rex server's own ID. After a restart it's a new one, and the terminals are gone.
    #[serde(default)]
    pub rex: String,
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
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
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
    let path = local_folder(folder)?.join(name);
    if fs::read_to_string(&path).is_ok_and(|old| old == text) {
        return Ok(());
    }
    fs::create_dir_all(path.parent().context("no folder")?)?;
    write(&path, text)
}

impl Local {
    pub fn load(folder: &Path) -> Result<Self> {
        let path = cipo_folder(folder).join(".local/running.toml");
        match fs::read_to_string(&path) {
            Ok(text) => toml::from_str(&text).with_context(|| path.display().to_string()),
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(Self::default()),
            Err(e) => Err(e.into()),
        }
    }

    /// Changes the file as it is now, because the window and every `cipo mcp` write to it. Returns
    /// what it says afterwards.
    pub fn update(folder: &Path, change: impl FnOnce(&mut Self)) -> Result<Self> {
        let path = local_folder(folder)?.join("running.toml");
        let _lock = lock(folder)?;
        let mut local = Self::load(folder)?;
        change(&mut local);
        write(&path, &toml::to_string(&local)?)?;
        Ok(local)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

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
        let text = fs::read_to_string(folder.path().join(".cipo/.local/running.toml")).unwrap();
        assert!(text.contains(r#"terminal = ["s", "b"]"#), "{text}");
        let ignore = fs::read_to_string(folder.path().join(".cipo/.local/.gitignore")).unwrap();
        assert_eq!(ignore, "*\n");
        write_local(folder.path(), "a/b.json", "{}").unwrap();
        let written = fs::read_to_string(folder.path().join(".cipo/.local/a/b.json"));
        assert_eq!(written.unwrap(), "{}");
        // A later change keeps the ones before it.
        let both = Local::update(folder.path(), |local| {
            local.nodes.entry("c".into()).or_default();
        });
        assert_eq!(both.unwrap().nodes["a"], local.nodes["a"]);
    }
}
