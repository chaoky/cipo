use crate::{
    Project, clock,
    files::{inside, local_folder, lock, teia_folder, write},
    locks::{Task, is_held},
    mistake::{in_file, read_toml},
};
use anyhow::{Context, Result};
use serde::{Deserialize, Serialize};
use std::{
    collections::BTreeMap,
    fs,
    path::{Path, PathBuf},
};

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
    /// teia has started this conversation, and nothing was said there yet. Claude Code only writes its
    /// transcript with the first prompt, so a missing one is no loss.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub unused: bool,
    /// When another agent last sent it a message, in seconds since 1970.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub messaged: Option<u64>,
    /// When its conversation last went on, in milliseconds since 1970. `None` until it's used.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub prompted: Option<u64>,
    /// The value of `prompted` that its summary covers.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub summarised: Option<u64>,
    /// When a summary was last asked for. Whoever asks names the one before, so that of two who want the
    /// same summary, only one gets to ask. Each costs the user something.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub tried: Option<u64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub summary: Option<Summary>,
}

/// How writing the last summary goes, or went if it didn't work.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Summary {
    Writing,
    /// For this reason, which can be gone the next time.
    Failed(String),
    /// It was paid for, and still there's none, for this reason. So nobody tries again by themselves until the
    /// conversation goes on.
    Rejected(String),
}

impl Running {
    /// Whether the conversation has gone on since its summary was written.
    pub fn owes_summary(&self) -> bool {
        self.prompted.is_some() && self.prompted != self.summarised
    }

    /// Goes on with this conversation. For another one than before, nothing that's noted holds. `is_new` says
    /// that it's still empty.
    pub fn follow(&mut self, session: String, is_new: bool) {
        if self.claude_session.as_ref() == Some(&session) {
            return;
        }
        *self = Self {
            claude_session: Some(session),
            terminal: self.terminal.take(),
            messaged: self.messaged,
            unused: is_new,
            ..Self::default()
        };
    }

    /// The user or another agent has said something in this conversation, so it's the one that's open.
    pub fn begin_turn(&mut self, session: String) {
        self.follow(session, false);
        self.note_turn();
    }

    /// Of a turn that nobody saw begin, this is the first news.
    pub fn end_turn(&mut self, session: &str) {
        // It's from before `/clear`, so it says nothing about what's open now.
        let is_over = self.claude_session.as_deref() != Some(session);
        // The agent was put to sleep while the news was on its way. The summary covers this turn too.
        let is_covered = self.terminal.is_none() && self.tried > self.prompted;
        if !is_over && !is_covered {
            self.note_turn();
        }
    }

    fn note_turn(&mut self) {
        let before = self.prompted.map_or(0, |before| before + 1);
        self.prompted = Some(clock::milliseconds().max(before));
        self.unused = false;
        // It was about the conversation up to then.
        self.summary.take_if(|summary| *summary != Summary::Writing);
    }

    /// Whether to have the summary written without being asked.
    pub fn may_try_again(&self) -> bool {
        let is_settled = matches!(self.summary, Some(Summary::Writing | Summary::Rejected(_)));
        self.owes_summary() && !is_settled
    }

    /// Notes that a summary is asked for from now on.
    pub fn begin_summary(&mut self) -> u64 {
        // Later than the last try and the last turn, also if the clock was set back.
        let last = self.tried.max(self.prompted);
        let tried = clock::milliseconds().max(last.map_or(0, |last| last + 1));
        self.tried = Some(tried);
        self.summary = Some(Summary::Writing);
        tried
    }
}

/// How long the program that writes a summary may take to start.
const STARTING: u64 = 5_000;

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
    pub const FILE: &str = "running.toml";

    /// The folder it's in, which only means something on this computer.
    pub fn folder(project: &Path) -> Result<PathBuf> {
        local_folder(project)
    }

    /// With a summary that nobody is writing any more marked as failed.
    pub fn load(folder: &Path) -> Result<Self> {
        let mut local = Self::read(folder)?;
        let writing = |running: &Running| running.summary == Some(Summary::Writing);
        let nodes = local.nodes.iter_mut();
        for (id, running) in nodes.filter(|(_, running)| writing(running)) {
            let since = clock::milliseconds().saturating_sub(running.tried.unwrap_or_default());
            if since > STARTING && !is_held(folder, id, Task::Summary) {
                running.summary = Some(Summary::Failed("It was interrupted".into()));
            }
        }
        Ok(local)
    }

    fn read(folder: &Path) -> Result<Self> {
        let path = teia_folder(folder).join(".local").join(Self::FILE);
        match fs::read_to_string(&path) {
            Ok(text) => read_toml(&text).map_err(|error| in_file(&path, &error)),
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(Self::default()),
            Err(e) => Err(in_file(&path, &e.into())),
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
        let path = local_folder(folder)?.join(Self::FILE);
        let mut local = Self::read(folder)?;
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

    /// Takes a node's terminals from it, to be closed. Its summary is the next thing to do, if there's
    /// anything new to say. Doing this twice is the same as once.
    pub fn put_to_sleep(&mut self, node: &str, terminals: &[Terminal]) {
        let released = terminals.iter().filter(|terminal| {
            let node = self.release(terminal);
            if !self.closing.contains(terminal) {
                self.closing.push((*terminal).clone());
            }
            node.is_some()
        });
        if released.count() > 0
            && let Some(running) = self.nodes.get_mut(node)
            && running.claude_session.is_some()
            && running.owes_summary()
        {
            running.begin_summary();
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
    fn a_summary_is_owed_until_it_covers_the_last_turn() {
        let mut running = Running::default();
        running.follow("one".into(), false);
        assert!(!running.owes_summary(), "it was never used");
        running.prompted = Some(5);
        assert!(running.owes_summary());
        running.summarised = Some(5);
        assert!(!running.owes_summary());
        running.prompted = Some(6);
        running.follow("one".into(), false);
        assert!(running.owes_summary());
        // `/clear` starts another conversation.
        running.follow("two".into(), false);
        assert_eq!((running.prompted, running.summarised), (None, None));
        assert!(!running.owes_summary());
    }

    #[test]
    fn a_summary_that_nobody_writes_any_more_has_failed() {
        let folder = tempfile::tempdir().unwrap();
        let folder = folder.path();
        let state = || Local::load(folder).unwrap().nodes["a"].summary.clone();
        let failed = Some(Summary::Failed("It was interrupted".into()));
        let begin = |ago| {
            Local::update(folder, |local| {
                let running = local.nodes.entry("a".into()).or_default();
                running.begin_summary();
                running.tried = Some(clock::milliseconds() - ago);
            })
            .unwrap()
        };
        begin(0);
        assert_eq!(state(), Some(Summary::Writing), "it's about to start");
        begin(STARTING + 1000);
        assert_eq!(state(), failed);
        let held = crate::locks::hold(folder, "a", Task::Summary).unwrap();
        assert_eq!(state(), Some(Summary::Writing));
        drop(held);
        assert_eq!(state(), failed);

        // It's written as a word or with its reason.
        Local::update(folder, |local| {
            local.nodes.get_mut("a").unwrap().summary = failed.clone();
            local.nodes.entry("b".into()).or_default().begin_summary();
        })
        .unwrap();
        assert_eq!(state(), failed);
        let text = fs::read_to_string(folder.join(".teia/.local/running.toml")).unwrap();
        assert!(text.contains("summary = \"writing\""), "{text}");
        assert!(text.contains("failed = \"It was interrupted\""), "{text}");
    }

    #[test]
    fn a_turn_counts_once_and_not_after_the_summary_was_asked_for() {
        let mut running = Running::default();
        running.follow("one".into(), true);
        assert!(running.unused);
        running.terminal = Some(("s".to_owned(), "b".to_owned()).into());
        running.begin_turn("one".into());
        assert!(!running.unused && running.owes_summary());
        let first = running.prompted;
        running.end_turn("one");
        assert!(running.prompted > first);

        // It sleeps, and only then the end of the last turn is told.
        running.terminal = None;
        running.begin_summary();
        let asleep = running.clone();
        running.end_turn("one");
        assert_eq!(running, asleep);
        running.summarised = running.prompted;
        running.end_turn("one");
        assert!(!running.owes_summary());

        // Nobody knew about this one when it went to sleep.
        running.tried = None;
        running.end_turn("one");
        assert!(running.owes_summary());
        let last = running.clone();
        running.end_turn("another");
        assert_eq!(running, last);
    }

    #[test]
    fn what_was_paid_for_in_vain_waits_for_a_new_turn() {
        let mut running = Running::default();
        running.begin_turn("one".into());
        assert!(running.may_try_again());
        running.begin_summary();
        assert!(!running.may_try_again());
        running.summary = Some(Summary::Failed("No network".into()));
        assert!(running.may_try_again());
        running.summary = Some(Summary::Rejected("It took too long".into()));
        assert!(!running.may_try_again());
        running.begin_turn("one".into());
        assert!(running.may_try_again());
    }

    #[test]
    fn each_try_has_a_number_of_its_own() {
        let mut running = Running::default();
        let first = running.begin_summary();
        assert!(running.begin_summary() > first);
        running.tried = Some(u64::MAX / 2);
        assert_eq!(running.begin_summary(), u64::MAX / 2 + 1);
    }

    #[test]
    fn a_node_that_goes_to_sleep_loses_its_terminal_and_only_once() {
        let terminal = Terminal::from(("s".to_owned(), "b".to_owned()));
        let mut local = Local::default();
        let running = local.nodes.entry("a".into()).or_default();
        running.follow("talk".into(), false);
        running.terminal = Some(terminal.clone());
        running.prompted = Some(1);
        local.put_to_sleep("a", std::slice::from_ref(&terminal));
        assert_eq!(local.nodes["a"].terminal, None);
        assert_eq!(local.nodes["a"].summary, Some(Summary::Writing));
        assert_eq!(
            local.to_close(&project(&[("a", "")])),
            std::slice::from_ref(&terminal)
        );
        let once = local.clone();
        local.put_to_sleep("a", &[terminal]);
        assert_eq!(local, once);
    }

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
