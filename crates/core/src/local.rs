use crate::project::{local_folder, lock, write};
use anyhow::{Context, Result};
use serde::{Deserialize, Serialize};
use std::{collections::BTreeMap, fs, path::Path};

/// What only means something on this computer, in `.local/running.toml`: which Rex terminal and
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
    /// Rex's session and block.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub terminal: Option<(String, String)>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub claude_session: Option<String>,
}

impl Local {
    pub fn load(folder: &Path) -> Result<Self> {
        let path = folder.join(".local/running.toml");
        match fs::read_to_string(&path) {
            Ok(text) => toml::from_str(&text).with_context(|| path.display().to_string()),
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(Self::default()),
            Err(e) => Err(e.into()),
        }
    }

    pub fn save(&self, folder: &Path) -> Result<()> {
        let path = local_folder(folder)?.join("running.toml");
        let _lock = lock(folder)?;
        write(&path, &toml::to_string(self)?)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn is_kept_out_of_git() {
        let folder = tempfile::tempdir().unwrap();
        assert_eq!(Local::load(folder.path()).unwrap(), Local::default());
        let mut local = Local {
            rex: "server".into(),
            ..Default::default()
        };
        local.nodes.entry("a".into()).or_default().terminal = Some(("s".into(), "b".into()));
        local.save(folder.path()).unwrap();
        assert_eq!(Local::load(folder.path()).unwrap(), local);
        let ignore = fs::read_to_string(folder.path().join(".local/.gitignore")).unwrap();
        assert_eq!(ignore, "*\n");
    }
}
