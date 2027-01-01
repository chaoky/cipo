use crate::{
    ColorThemeChoice, Project, files::cipo_folder, files::inside, files::local_folder, files::lock,
    files::map_has_started, files::write, fs, toml_errors::in_file, toml_errors::read_toml,
    toml_errors::unreadable,
};
use anyhow::{Context, Result};
use serde::{Deserialize, Serialize};
use std::{
    collections::{BTreeMap, BTreeSet},
    path::{Path, PathBuf},
};

/// What only means something on this computer, in `.cipo/.local/running.toml`: which Rex terminal and
/// Claude session belong to a node.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct LocalRunningState {
    /// The Rex server's own ID. After a restart it's a new one, and the terminals are gone.
    #[serde(default, rename = "rex")]
    pub rex_server_id: String,
    /// Light or dark colours for the window on this computer, or whichever the system is set to.
    #[serde(default, skip_serializing_if = "ColorThemeChoice::is_follow_system")]
    pub color_theme: ColorThemeChoice,
    /// Terminals of deleted nodes, until they're closed. Nothing else says that one may be: a node's
    /// file can also be missing because git has switched to another branch.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub closing: Vec<RexTerminalAddress>,
    #[serde(default)]
    pub nodes: BTreeMap<String, NodeRunState>,
    /// Cards that the user has put on the map themselves, by node, in the map's own whole pixels.
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub places: BTreeMap<String, [i32; 2]>,
    /// Nodes that lead the tree.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub pins: Vec<crate::pins::Pin>,
    /// Deleted nodes whose files are in `.local/trash/`. No new node gets one of their IDs, or undoing the
    /// deletion would find it taken, and deleting the new one would replace the old file there.
    #[serde(skip)]
    pub trashed: BTreeSet<String>,
}

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct NodeRunState {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub terminal: Option<RexTerminalAddress>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub claude_session: Option<String>,
    /// Cipó has started this conversation, and nothing was said there yet. Claude Code only writes its
    /// transcript with the first prompt, so a missing one is no loss.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub unused: bool,
    /// When another agent last sent it a message, in seconds since 1970.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub messaged: Option<u64>,
    /// Where its Claude Code takes messages, for this conversation and as long as this program runs. Its name is
    /// only a process number, so it can be somebody else's later.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub socket: Option<PathBuf>,
    /// The conversation it's a copy of, until its own is on this computer. Claude Code only writes that with
    /// the first prompt, so until then each start copies again.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub fork_of: Option<String>,
    /// The last name that the node and its Claude Code session agreed on, to tell which side changed it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub agreed_name: Option<String>,
}

impl NodeRunState {
    /// Goes on with this conversation. For another one than before, nothing that's noted holds. `is_new` says
    /// that it's still empty.
    pub fn follow(&mut self, session: String, is_new: bool) {
        if self.claude_session.as_ref() == Some(&session) {
            return;
        }
        // The first conversation of a fork is its copy. After /clear, it has another.
        let fork_of = self.claude_session.is_none().then(|| self.fork_of.take());
        *self = Self {
            claude_session: Some(session),
            terminal: self.terminal.take(),
            messaged: self.messaged,
            unused: is_new,
            socket: None,
            fork_of: fork_of.flatten(),
            agreed_name: self.agreed_name.take(),
        };
    }

    /// Its program is gone, or about to go.
    pub fn lose_program(&mut self) {
        (self.terminal, self.socket) = (None, None);
    }
}

/// The IDs of the files in `.local/trash/`. Without the folder, nothing was deleted on this computer.
fn trashed(folder: &Path) -> Result<BTreeSet<String>> {
    let path = cipo_folder(folder).join(".local").join("trash");
    let entries = match fs::read_dir(&path) {
        Ok(entries) => entries,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(BTreeSet::new()),
        Err(e) => return Err(in_file(&path, &unreadable(e))),
    };
    let names = entries.filter_map(|entry| entry.ok()?.file_name().into_string().ok());
    Ok(names
        .filter_map(|name| Some(name.strip_suffix(".md")?.to_owned()))
        .collect())
}

/// Where a terminal is in Rex. Saved as a pair.
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(from = "(String, String)", into = "(String, String)")]
pub struct RexTerminalAddress {
    pub session: String,
    pub block: String,
}

impl From<(String, String)> for RexTerminalAddress {
    fn from((session, block): (String, String)) -> Self {
        Self { session, block }
    }
}

impl From<RexTerminalAddress> for (String, String) {
    fn from(terminal: RexTerminalAddress) -> Self {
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

impl LocalRunningState {
    pub const FILE: &str = "running.toml";

    /// The folder it's in, which only means something on this computer.
    pub fn folder(project: &Path) -> Result<PathBuf> {
        local_folder(project)
    }

    pub fn load(folder: &Path) -> Result<Self> {
        let path = cipo_folder(folder).join(".local").join(Self::FILE);
        let local = match fs::read_to_string(&path) {
            Ok(text) => read_toml(&text).map_err(|error| in_file(&path, &error))?,
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => Self::default(),
            Err(e) => return Err(in_file(&path, &unreadable(e))),
        };
        Ok(Self {
            trashed: trashed(folder)?,
            ..local
        })
    }

    /// Changes the file as it is now, because the window and every `cipo mcp` write to it. Returns
    /// what it says afterwards.
    pub fn update(folder: &Path, change: impl FnOnce(&mut Self)) -> Result<Self> {
        if !map_has_started(folder) {
            return Ok(Self::changed_without_saving(folder, change));
        }
        let _lock = lock(folder)?;
        Self::update_locked(folder, change)
    }

    /// Before a map has its first node, nothing about this computer is worth keeping, such as which Rex
    /// server was seen, and saving it would start the map.
    fn changed_without_saving(folder: &Path, change: impl FnOnce(&mut Self)) -> Self {
        let mut local = Self::load(folder).unwrap_or_default();
        change(&mut local);
        local
    }

    /// For someone who holds the lock already. Taking it twice would wait for ever.
    pub(crate) fn update_locked(folder: &Path, change: impl FnOnce(&mut Self)) -> Result<Self> {
        let path = local_folder(folder)?.join(Self::FILE);
        let mut local = Self::load(folder)?;
        change(&mut local);
        write(&path, &toml::to_string(&local)?)?;
        Ok(local)
    }

    /// Every terminal that Cipó has started and not closed yet.
    pub fn terminals(&self) -> impl Iterator<Item = &RexTerminalAddress> {
        let nodes = self.nodes.values();
        nodes
            .filter_map(|r| r.terminal.as_ref())
            .chain(&self.closing)
    }

    /// The terminals to close. One whose node is there isn't among them: its file came back, from git
    /// or the trash, before its terminal was closed. That goes for a file with a mistake in it too.
    pub fn to_close(&self, project: &Project) -> Vec<RexTerminalAddress> {
        let back = |terminal| {
            let mut nodes = self.nodes.iter();
            nodes
                .any(|(id, running)| running.terminal.as_ref() == Some(terminal) && project.has(id))
        };
        let left = self.closing.iter().filter(|terminal| !back(terminal));
        left.cloned().collect()
    }

    /// Takes a terminal from its node, which is returned. A node that comes back from now on starts anew,
    /// instead of getting a terminal that's about to close.
    pub fn release(&mut self, terminal: &RexTerminalAddress) -> Option<String> {
        let mut nodes = self.nodes.iter_mut();
        let (id, running) = nodes.find(|(_, r)| r.terminal.as_ref() == Some(terminal))?;
        running.lose_program();
        Some(id.clone())
    }

    /// The opposite, for a terminal that couldn't be closed. The node may have got another one since.
    pub(crate) fn give_back(&mut self, node: &str, terminal: &RexTerminalAddress) {
        if let Some(running) = self.nodes.get_mut(node) {
            running.terminal.get_or_insert_with(|| terminal.clone());
        }
    }

    /// Takes these terminals from their node, to be closed. Doing this twice is the same as once.
    pub(crate) fn put_to_sleep(&mut self, terminals: &[RexTerminalAddress]) {
        for terminal in terminals {
            self.release(terminal);
            if !self.closing.contains(terminal) {
                self.closing.push(terminal.clone());
            }
        }
    }

    /// Forgets a terminal that's gone. The node's conversation is kept.
    pub fn closed(&mut self, terminal: &RexTerminalAddress) {
        self.closing.retain(|closing| closing != terminal);
        self.release(terminal);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::map::graph::tests::project;

    fn on() -> NodeRunState {
        NodeRunState {
            terminal: Some(("s".to_owned(), "b".to_owned()).into()),
            claude_session: Some("talk".into()),
            socket: Some("/tmp/1.sock".into()),
            ..Default::default()
        }
    }

    #[test]
    fn a_socket_goes_with_its_conversation_or_its_program() {
        let mut running = on();
        running.follow("talk".into(), false);
        assert_eq!(running, on());
        running.follow("another".into(), true);
        assert_eq!(
            (&running.terminal, &running.socket),
            (&on().terminal, &None)
        );
        assert!(running.unused);

        let nodes = [("a".to_owned(), on())];
        let mut local = LocalRunningState {
            nodes: nodes.into(),
            ..Default::default()
        };
        local.closed(&on().terminal.unwrap());
        let asleep = NodeRunState {
            claude_session: on().claude_session,
            ..Default::default()
        };
        assert_eq!(local.nodes["a"], asleep);
    }

    #[test]
    fn a_node_that_goes_to_sleep_loses_its_terminal_and_only_once() {
        let terminals = [on().terminal.unwrap()];
        let nodes = [("a".to_owned(), on())];
        let mut local = LocalRunningState {
            nodes: nodes.into(),
            ..Default::default()
        };
        local.put_to_sleep(&terminals);
        let asleep = &local.nodes["a"];
        assert_eq!((&asleep.terminal, &asleep.socket), (&None, &None));
        assert_eq!(asleep.claude_session, on().claude_session);
        assert_eq!(local.to_close(&project(&[("a", "")])), terminals);
        let once = local.clone();
        local.put_to_sleep(&terminals);
        assert_eq!(local, once);
    }

    #[test]
    fn what_older_versions_noted_about_summaries_is_passed_over() {
        let folder = tempfile::tempdir().unwrap();
        let file = local_folder(folder.path())
            .unwrap()
            .join(LocalRunningState::FILE);
        for summary in ["\"writing\"", "{ failed = \"No network\" }"] {
            let text = format!(
                "rex = \"one\"\n[nodes.a]\nclaude_session = \"talk\"\nprompted = 5\nsummarised = 4\n\
                 tried = 3\nsummary = {summary}\n"
            );
            fs::write(&file, text).unwrap();
            let local = LocalRunningState::load(folder.path()).unwrap();
            assert_eq!(local.nodes["a"].claude_session.as_deref(), Some("talk"));
        }
    }

    #[test]
    fn a_picked_color_theme_is_kept_and_following_the_system_is_left_out() {
        let folder = tempfile::tempdir().unwrap();
        // Before the map starts, nothing is saved.
        fs::create_dir(folder.path().join(".cipo")).unwrap();
        let file = folder.path().join(".cipo/.local/running.toml");
        assert_eq!(
            LocalRunningState::load(folder.path()).unwrap().color_theme,
            ColorThemeChoice::FollowSystem
        );
        for choice in [
            ColorThemeChoice::Light,
            ColorThemeChoice::BlackAndWhite,
            ColorThemeChoice::Dark,
        ] {
            let local =
                LocalRunningState::update(folder.path(), |local| local.color_theme = choice)
                    .unwrap();
            assert_eq!(LocalRunningState::load(folder.path()).unwrap(), local);
            assert_eq!(local.color_theme, choice);
        }
        let text = fs::read_to_string(&file).unwrap();
        assert!(text.contains("color_theme = \"dark\""), "{text}");
        LocalRunningState::update(folder.path(), |local| {
            local.color_theme = ColorThemeChoice::BlackAndWhite;
        })
        .unwrap();
        let text = fs::read_to_string(&file).unwrap();
        assert!(text.contains("color_theme = \"black-and-white\""), "{text}");
        LocalRunningState::update(folder.path(), |local| {
            local.color_theme = ColorThemeChoice::FollowSystem;
        })
        .unwrap();
        let text = fs::read_to_string(&file).unwrap();
        assert!(!text.contains("color_theme"), "{text}");
    }

    #[test]
    fn is_kept_out_of_git() {
        let folder = tempfile::tempdir().unwrap();
        // Before the map starts, nothing is saved.
        fs::create_dir(folder.path().join(".cipo")).unwrap();
        assert_eq!(
            LocalRunningState::load(folder.path()).unwrap(),
            LocalRunningState::default()
        );
        let local = LocalRunningState::update(folder.path(), |local| {
            local.nodes.entry("a".into()).or_default().terminal = Some(RexTerminalAddress {
                session: "s".into(),
                block: "b".into(),
            });
        })
        .unwrap();
        assert_eq!(LocalRunningState::load(folder.path()).unwrap(), local);
        let text = fs::read_to_string(folder.path().join(".cipo/.local/running.toml")).unwrap();
        assert!(text.contains(r#"terminal = ["s", "b"]"#), "{text}");
        let ignore = fs::read_to_string(folder.path().join(".cipo/.local/.gitignore")).unwrap();
        assert_eq!(ignore, "*\n");
        write_local(folder.path(), "a/b.json", "{}").unwrap();
        let written = fs::read_to_string(folder.path().join(".cipo/.local/a/b.json"));
        assert_eq!(written.unwrap(), "{}");
        // A later change keeps the ones before it.
        let both = LocalRunningState::update(folder.path(), |local| {
            local.nodes.entry("c".into()).or_default();
        });
        let mut both = both.unwrap();
        assert_eq!(both.nodes["a"], local.nodes["a"]);

        let terminal = both.nodes["a"].terminal.clone().unwrap();
        both.closing = vec![terminal.clone()];
        let text = toml::to_string(&both).unwrap();
        assert_eq!(toml::from_str::<LocalRunningState>(&text).unwrap(), both);
        let nobody = project(&[]);
        assert_eq!(both.to_close(&nobody), both.closing);
        assert!(both.to_close(&project(&[("a", "")])).is_empty());
        both.closed(&terminal);
        assert_eq!(both.terminals().count(), 0);
    }

    #[test]
    fn knows_which_nodes_are_in_the_trash_without_saving_it() {
        let folder = tempfile::tempdir().unwrap();
        write_local(folder.path(), "trash/3fa9.md", "+++\n+++\n").unwrap();
        write_local(folder.path(), "trash/notes.txt", "").unwrap();
        let local = LocalRunningState::update(folder.path(), |_| {}).unwrap();
        assert_eq!(local.trashed, ["3fa9".to_owned()].into());
        assert_eq!(LocalRunningState::load(folder.path()).unwrap(), local);
        let text = fs::read_to_string(folder.path().join(".cipo/.local/running.toml")).unwrap();
        assert!(!text.contains("3fa9"), "{text}");
    }
}
