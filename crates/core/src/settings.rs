use crate::files::teia_folder;
use anyhow::{Context, Result, ensure};
use serde::Deserialize;
use std::{fs, io::ErrorKind, path::Path};

/// What the user can choose for a project, in `.teia/teia.toml`. Everything has a default.
#[derive(Clone, Debug, PartialEq, Eq, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct Settings {
    /// How many agents should work at the same time, at most. teia helps to stay within it, but
    /// doesn't stop the user from going over.
    pub max_working_agents: usize,
}

impl Default for Settings {
    fn default() -> Self {
        Self {
            max_working_agents: 9,
        }
    }
}

impl Settings {
    pub(crate) fn load(project: &Path) -> Result<Self> {
        let path = teia_folder(project).join("teia.toml");
        match fs::read_to_string(&path) {
            Ok(text) => Self::parse(&text).with_context(|| path.display().to_string()),
            Err(e) if e.kind() == ErrorKind::NotFound => Ok(Self::default()),
            Err(e) => Err(e).with_context(|| path.display().to_string()),
        }
    }

    fn parse(text: &str) -> Result<Self> {
        let settings: Self = toml::from_str(text)?;
        ensure!(
            settings.max_working_agents > 0,
            "max_working_agents is at least 1"
        );
        Ok(settings)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn what_is_left_out_keeps_its_default() {
        assert_eq!(Settings::parse("").unwrap().max_working_agents, 9);
        let three = Settings::parse("max_working_agents = 3").unwrap();
        assert_eq!(three.max_working_agents, 3);
        for wrong in ["max_working_agents = 0", "max_agents = 3"] {
            assert!(Settings::parse(wrong).is_err());
        }
    }

    #[test]
    fn a_file_that_cannot_be_read_is_named() {
        let folder = tempfile::tempdir().unwrap();
        fs::create_dir_all(folder.path().join(".teia/teia.toml")).unwrap();
        let error = Settings::load(folder.path()).unwrap_err();
        assert!(format!("{error:#}").contains("teia.toml: "), "{error:#}");
    }
}
