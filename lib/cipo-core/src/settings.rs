use crate::fs;
use crate::{
    edges::kinds::EdgeColor, edges::kinds::EdgeLinePattern, edges::sections, files::cipo_folder,
    toml_errors::in_file, toml_errors::read_toml, toml_errors::unreadable,
};
use anyhow::{Result, ensure};
use serde::Deserialize;
use std::{collections::BTreeMap, io::ErrorKind, path::Path};

/// The name of their file.
pub(crate) const SETTINGS: &str = "cipo.toml";

/// What the user can choose for a project, in `.cipo/cipo.toml`. Everything has a default.
#[derive(Clone, Debug, PartialEq, Eq, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct Settings {
    /// How many agents should work at the same time, at most. Cipó helps to stay within it, but
    /// doesn't stop the user from going over.
    pub max_working_agents: usize,
    /// An agent that's idle for this long, and isn't open, goes to sleep. Without it, none does.
    pub sleep_after_minutes: Option<u32>,
    /// How kinds of edges look, by name. `Project::looks` fills in what's missing.
    pub edges: BTreeMap<String, StoredLook>,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct StoredLook {
    pub line: Option<EdgeLinePattern>,
    pub color: Option<EdgeColor>,
}

impl Default for Settings {
    fn default() -> Self {
        Self {
            max_working_agents: 9,
            sleep_after_minutes: None,
            edges: BTreeMap::new(),
        }
    }
}

impl Settings {
    /// Also gives the exact text of the file, if there is one.
    pub(crate) fn load(project: &Path) -> Result<(Self, Option<String>)> {
        let path = cipo_folder(project).join(SETTINGS);
        let read = || -> Result<_> {
            match fs::read_to_string(&path) {
                Ok(text) => Ok((Self::parse(&text)?, Some(text))),
                Err(e) if e.kind() == ErrorKind::NotFound => Ok((Self::default(), None)),
                Err(e) => Err(unreadable(e)),
            }
        };
        read().map_err(|error| in_file(&path, &error))
    }

    pub(crate) fn parse(text: &str) -> Result<Self> {
        let settings: Self = read_toml(text)?;
        ensure!(
            settings.max_working_agents > 0,
            "max_working_agents is at least 1"
        );
        ensure!(
            settings.sleep_after_minutes != Some(0),
            "sleep_after_minutes is at least 1. Leave it out for no automatic sleep"
        );
        Ok(settings)
    }

    /// Changes only what's said about edges in the text of the file, so that the user's comments stay.
    /// `renamed` is a kind that has another name now, and that name.
    pub(crate) fn to_text_over(&self, old: &str, renamed: Option<(&str, &str)>) -> Result<String> {
        let before = Self::parse(old)?;
        sections::with_changes(old, &before.edges, &self.edges, renamed)
    }
}

/// What the settings screen changes. Each value is written only where it differs from the default.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct SettingsScreenValues {
    pub max_working_agents: usize,
    pub sleep_after_minutes: Option<u32>,
}

/// The file's text with these values, and its comments and everything else as they were.
pub(crate) fn with_chosen(old: Option<&str>, chosen: SettingsScreenValues) -> Result<String> {
    let mut document: toml_edit::DocumentMut = old.unwrap_or_default().parse()?;
    let max = i64::try_from(chosen.max_working_agents)?;
    if chosen.max_working_agents == Settings::default().max_working_agents {
        document.remove("max_working_agents");
    } else {
        document["max_working_agents"] = toml_edit::value(max);
    }
    match chosen.sleep_after_minutes {
        Some(minutes) => document["sleep_after_minutes"] = toml_edit::value(i64::from(minutes)),
        None => drop(document.remove("sleep_after_minutes")),
    }
    let text = document.to_string();
    Settings::parse(&text)?;
    Ok(text)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn chosen_values_go_into_the_file_and_its_comments_stay() {
        let old = "# Ours\nmax_working_agents = 3 # not more\n\n[edges.needs]\nline = \"dots\"\n";
        let chosen = |max, sleep| SettingsScreenValues {
            max_working_agents: max,
            sleep_after_minutes: sleep,
        };
        let text = with_chosen(Some(old), chosen(4, Some(30))).unwrap();
        assert!(
            text.contains("# Ours") && text.contains("[edges.needs]"),
            "{text}"
        );
        let settings = Settings::parse(&text).unwrap();
        assert_eq!(
            (settings.max_working_agents, settings.sleep_after_minutes),
            (4, Some(30))
        );
        let back = with_chosen(Some(&text), chosen(9, None)).unwrap();
        assert!(
            !back.contains("max_working_agents") && !back.contains("sleep_after"),
            "{back}"
        );
        assert!(with_chosen(None, chosen(0, None)).is_err());
    }

    #[test]
    fn what_is_left_out_keeps_its_default() {
        assert_eq!(Settings::parse("").unwrap().max_working_agents, 9);
        let three = Settings::parse("max_working_agents = 3").unwrap();
        assert_eq!(three.max_working_agents, 3);
        assert_eq!(
            Settings::parse("sleep_after_minutes = 30")
                .unwrap()
                .sleep_after_minutes,
            Some(30)
        );
        for wrong in [
            "max_working_agents = 0",
            "max_agents = 3",
            "sleep_after_minutes = 0",
        ] {
            assert!(Settings::parse(wrong).is_err());
        }
    }

    #[test]
    fn a_file_that_cannot_be_read_is_named() {
        let folder = tempfile::tempdir().unwrap();
        fs::create_dir_all(folder.path().join(".cipo/cipo.toml")).unwrap();
        let error = Settings::load(folder.path()).unwrap_err();
        assert!(format!("{error:#}").contains("cipo.toml: "), "{error:#}");
    }

    #[test]
    fn a_look_has_names_and_a_mistake_names_its_line() {
        let text = "[edges.\"depends on\"]\nline = \"dash-two-dots\"\ncolor = \"lavender\"\n";
        let look = Settings::parse(text).unwrap().edges["depends on"];
        assert_eq!(look.line, Some(EdgeLinePattern::DashTwoDots));
        assert_eq!(look.color, Some(EdgeColor::Lavender));
        for (right, wrong, line) in [
            ("dash-two-dots", "wavy", "line 2"),
            ("lavender", "#cdbbff", "line 3"),
            ("color", "colour", "line 3"),
        ] {
            let error = Settings::parse(&text.replace(right, wrong)).unwrap_err();
            assert!(error.to_string().contains(line), "{error}");
        }
    }
}
