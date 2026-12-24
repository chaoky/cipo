//! The programs of nodes. Rex runs them; this starts them, follows what they're doing, and connects
//! one at a time to a screen.

mod agent;
mod close;
mod connection;
mod doing;
mod limit;
mod replay;
mod scrollback;
mod sleep;
mod start;
mod summary;

pub use agent::{follow_session, note_turn, start_agent};
use close::close_noted;
pub use close::{ask_program, close_terminal, save_output};
use connection::Tell;
pub use connection::{Ask, News, View, start};
pub use doing::{Doing, Seen};
pub use limit::check_message;
pub use replay::{COMMAND as REPLAY, read_only, replay};
pub use scrollback::read_output;
use scrollback::{Job, Saved, Saves};
pub use sleep::stop;
pub use start::start_terminal;
use start::{On, Wanted};
pub use summary::{COMMAND as SUMMARISE, summarise, write_owed};

use crate::{Config, app};
use anyhow::{Result, ensure};
use rex::{Block, Client, Event, Input, Session, Size, Stream, Theme};
use std::{
    collections::BTreeMap,
    time::{Duration, Instant},
};
use teia_core::{Actor, Command, Kind, Local, Running, Terminal, store};
use tokio::task::{JoinHandle, JoinSet};

/// Rex's name for the group of teia's terminals.
const SESSION: &str = "teia";
/// How long the window's last save may take. What isn't saved by then is only lost if Rex stops as well.
const LAST_SAVE: Duration = Duration::from_secs(3);
const ENDED: &[u8] = b"\r\n\x1b[0;2mEnded. Press Enter to start again.\x1b[0m\x1b[?25l";

/// For as long as one connection to Rex lasts.
struct Programs<'a> {
    config: &'a Config,
    theme: Theme,
    news: Tell,
    client: Client,
    session: Session,
    local: Local,
    seen: BTreeMap<String, Seen>,
    saves: Saves,
    /// One at a time, beside everything else, so that nobody waits for it.
    saving: Option<Saving>,
    /// The nodes whose output couldn't be saved, and why.
    unsaved: BTreeMap<String, String>,
}

/// What's being saved.
struct Saving {
    job: Job,
    task: JoinHandle<Result<Saved>>,
}

impl<'a> Programs<'a> {
    /// Finds out what's left of the programs started before.
    async fn recover(config: &'a Config, theme: Theme, news: Tell, client: Client) -> Result<Self> {
        let session = client.open_session(SESSION).await?;
        // Read before asking Rex, so that a terminal another program starts now isn't taken for gone.
        let saved = Local::load(&config.project)?;
        let blocks = client.blocks(&session).await?;
        if saved.rex != session.server {
            // A restarted Rex reopens each terminal as an empty shell. Those are of no use.
            for block in blocks.iter().filter(|b| is_in(&saved, b)) {
                let _ = client.close(block).await;
            }
        }
        let gone = gone(&saved, &blocks);
        let mut programs = Self {
            local: Local::update(&config.project, |local| {
                settle(local, &session.server, &gone);
            })?,
            config,
            theme,
            news,
            client,
            session,
            seen: BTreeMap::new(),
            saves: Saves::default(),
            saving: None,
            unsaved: BTreeMap::new(),
        };
        programs.tell_unsaved();
        for node in programs.local.nodes.clone().keys() {
            programs.look(node).await?;
        }
        programs.report();
        // Whoever deleted their nodes was interrupted, or couldn't reach Rex.
        for terminal in programs.local.closing.clone() {
            programs.close(&terminal).await?;
        }
        let nodes = programs.local.nodes.clone();
        for node in nodes.keys().filter(|node| programs.running(node).is_none()) {
            programs.mark_outdated(node);
        }
        Ok(programs)
    }

    /// Ends the program of a node that was deleted, unless the node is back.
    async fn close(&mut self, terminal: &Terminal) -> Result<()> {
        let closed = close_noted(self.config, &self.client, &self.session, terminal).await;
        self.reload()?;
        if !self.local.terminals().any(|left| left == terminal) {
            self.seen.retain(|_, seen| seen.terminal != *terminal);
        }
        self.report();
        if let Err(error) = &closed
            && !self.client.is_closed()
        {
            (self.news)(News::StillOpen(format!("{error:#}")));
        }
        self.unless_lost(closed).map(drop)
    }

    /// Starts a node's program without showing it.
    async fn start_unseen(&mut self, node: &str) -> Result<()> {
        let started = self.start(Wanted::new(node)).await.map(drop);
        if started.is_ok() {
            self.look(node).await?;
            self.report();
            (self.news)(News::Opened(node.into()));
        }
        self.tell_failure(node, &started);
        self.unless_lost(started).map(drop)
    }

    /// Ends a node's program. The window reads the files again once the summary is there.
    async fn sleep(&mut self, node: &str) -> Result<()> {
        let done = || app::post(app::App::reload);
        let (client, session) = (&self.client, &self.session);
        let slept = sleep::sleep(self.config, client, session, node, &Actor::User, done).await;
        self.reload()?;
        let local = &self.local;
        self.seen
            .retain(|_, seen| local.terminals().any(|left| *left == seen.terminal));
        self.report();
        if let Err(error) = &slept
            && !self.client.is_closed()
        {
            (self.news)(News::Refused(format!("{error:#}")));
        }
        self.unless_lost(slept).map(drop)
    }

    /// Connects a node's terminal to a screen, starting its program if there is none and it may.
    async fn show(&mut self, view: &mut View) -> Result<Option<Stream>> {
        let shown = self.try_show(view).await;
        if let Ok(Some(_)) = shown {
            (self.news)(News::Opened(view.node.id.clone()));
        }
        self.tell_failure(&view.node.id, &shown);
        let shown = self.unless_lost(shown)?;
        view.start = false;
        Ok(shown.flatten())
    }

    fn tell_failure<T>(&self, node: &str, result: &Result<T>) {
        if let Err(error) = result
            && !self.client.is_closed()
        {
            (self.news)(News::Failed {
                node: node.into(),
                reason: format!("{error:#}"),
            });
        }
    }

    async fn try_show(&mut self, view: &View) -> Result<Option<Stream>> {
        self.settle(&view.node.id)?;
        let may_start = view.start || view.node.kind == Kind::Terminal;
        let block = match self.running(&view.node.id) {
            Some(block) => block,
            None if may_start => {
                let wanted = Wanted {
                    known: Some((&view.node, &view.dir)),
                    size: Some(view.size),
                    theme: Some(self.theme),
                    ..Wanted::new(&view.node.id)
                };
                self.start(wanted).await?.block
            }
            // One that ended keeps its last screen.
            None => match self.block(&view.node.id) {
                Some(ended) => ended,
                None => return Ok(None),
            },
        };
        self.client.resize(&block, view.size).await?;
        // An agent that `teia mcp` started doesn't have them yet.
        self.client.set_theme(&block, self.theme).await?;
        let stream = Stream::open(&self.client, &block).await?;
        view.screen.start(view.number, stream.nonce);
        self.look(&view.node.id).await?;
        self.report();
        Ok(Some(stream))
    }

    /// Makes sure that a node's terminal isn't about to be closed. If the nodes can't be read, nobody
    /// closes any.
    fn settle(&mut self, node: &str) -> Result<()> {
        let Ok(loaded) = store::settle(&self.config.project) else {
            return self.reload();
        };
        ensure!(loaded.project.get(node).is_some(), "it was deleted");
        self.local = loaded.local;
        Ok(())
    }

    /// Rex ends a stream that fell behind. If the terminal is still there, this starts over.
    async fn show_again(&mut self, view: &mut View) -> Result<Option<Stream>> {
        tokio::time::sleep(Duration::from_millis(100)).await;
        let blocks = self.client.blocks(&self.session).await?;
        match self.block(&view.node.id) {
            Some(block) if blocks.contains(&block) => return self.show(view).await,
            Some(block) => {
                self.tell_end(&block.id, Some(view));
                self.closed(&block.id)?;
            }
            None => {}
        }
        Ok(None)
    }

    async fn start(&mut self, wanted: Wanted<'_>) -> Result<On> {
        let wanted = Wanted {
            theme: Some(self.theme),
            ..wanted
        };
        let node = wanted.id.to_owned();
        let on = start::start(self.config, &self.client, &self.session, wanted).await?;
        self.seen.remove(&node);
        self.reload()?;
        Ok(on)
    }

    /// An agent that ended without Sleep still owes its summary. Whether that can be noted in its file changes
    /// nothing else.
    fn mark_outdated(&self, node: &str) {
        let running = self.local.nodes.get(node);
        if running.is_some_and(Running::owes_summary) {
            let command = Command::MarkOutdated { node: node.into() };
            let nothing = teia_core::Programs::new();
            let _ = store::change(&self.config.project, command, &Actor::User, &nothing);
        }
    }

    /// What's on the screen has changed.
    fn printed(&mut self, view: &View) {
        if let Some(seen) = self.seen.get(&view.node.id) {
            self.saves.printed(&seen.terminal, Instant::now());
        }
    }

    /// The next terminal to save, unless one is being saved.
    fn next_save(&self, view: Option<&View>) -> Option<(Instant, Job)> {
        let is_free = self.saving.is_none();
        let shown = view.map(|view| &view.node.id[..]);
        self.saves.next(shown).filter(|_| is_free)
    }

    fn start_save(&mut self, job: Job) {
        self.saves.begin(&job.terminal, Instant::now());
        let (client, session) = (self.client.clone(), self.session.clone());
        let (config, own) = (self.config.clone(), job.clone());
        let task = async move { scrollback::work(&config, &client, &session, &own).await };
        let task = tokio::spawn(task);
        self.saving = Some(Saving { job, task });
    }

    fn saved(&mut self, how: &Result<Saved>) {
        let Some(Saving { job, .. }) = self.saving.take() else {
            return;
        };
        self.saves.end(&job, how, Instant::now());
        // Without a connection, everything starts over.
        if how.is_err() && self.client.is_closed() {
            return;
        }
        let before = match scrollback::problem(self.config, &job.node, how) {
            Some(problem) => self.unsaved.insert(job.node.clone(), problem),
            None => self.unsaved.remove(&job.node),
        };
        if before.as_ref() != self.unsaved.get(&job.node) {
            self.tell_unsaved();
        }
    }

    fn tell_unsaved(&self) {
        (self.news)(News::Unsaved(self.unsaved.clone()));
    }

    /// Goes on beside everything else, because it can take a moment.
    fn save_first(&self, node: String) {
        let (client, session) = (self.client.clone(), self.session.clone());
        let (config, news) = (self.config.clone(), self.news.clone());
        tokio::spawn(async move {
            let saved = close::save_idle(&config, &client, &session, &node).await;
            news(match saved {
                Ok(()) => News::SavedFirst(node),
                Err(error) => News::Refused(format!("{error:#}")),
            });
        });
    }

    /// Saves as much as there's time for, all at once: one after another, ten long ones take 3 seconds.
    async fn save_all(&mut self, view: Option<&View>) {
        let shown = view.map(|view| &view.node.id[..]);
        let mut saves = JoinSet::new();
        for job in self.saves.all(shown) {
            let (client, session) = (self.client.clone(), self.session.clone());
            let config = self.config.clone();
            saves.spawn(async move { scrollback::work(&config, &client, &session, &job).await });
        }
        let all = async { while saves.join_next().await.is_some() {} };
        let _ = tokio::time::timeout(LAST_SAVE, all).await;
    }

    async fn resize(&self, node: &str, size: Size) -> Result<()> {
        let Some(block) = self.block(node) else {
            return Ok(());
        };
        let resized = self.client.resize(&block, size).await;
        self.unless_lost(resized).map(drop)
    }

    async fn input(&self, node: &str, input: &Input) -> Result<()> {
        let Some(block) = self.block(node) else {
            return Ok(());
        };
        let sent = self.client.input(&block, input).await;
        self.unless_lost(sent).map(drop)
    }

    /// Takes in what Rex says has happened. `view` is what's on the screen.
    async fn follow(&mut self, event: &Event, view: Option<&View>) -> Result<()> {
        let block = match event {
            Event::Changed(block) => block,
            Event::Closed(block) => {
                self.tell_end(block, view);
                return self.closed(block);
            }
        };
        if node_of(&self.local, block).is_none() {
            // It may be an agent that `teia mcp` has started.
            self.reload()?;
        }
        let Some(node) = node_of(&self.local, block) else {
            return Ok(());
        };
        let before = self.seen.get(&node).cloned();
        self.look(&node).await?;
        let now = self.seen.get(&node);
        if now == before.as_ref() {
            return Ok(());
        }
        let has_ended = now.is_some_and(|seen| seen.doing == Doing::Ended);
        if has_ended {
            self.mark_outdated(&node);
        }
        if has_ended && let Some(view) = view.filter(|view| view.node.id == node) {
            view.screen.data(ENDED.into());
        }
        self.report();
        Ok(())
    }

    /// Somebody else has closed the terminal on the screen, and its program hadn't ended before. An agent shows its
    /// summary then.
    fn tell_end(&self, block: &str, view: Option<&View>) {
        let view = view.filter(|view| view.node.kind == Kind::Terminal);
        let Some(view) = view else { return };
        let seen = self.seen.get(&view.node.id);
        if seen.is_some_and(|seen| seen.terminal.block == block && seen.doing != Doing::Ended) {
            view.screen.data(ENDED.into());
        }
    }

    /// Asks Rex what a node's program is doing.
    async fn look(&mut self, node: &str) -> Result<()> {
        let Some(block) = self.block(node) else {
            return Ok(());
        };
        let answers = tokio::try_join!(self.client.status(&block), self.client.activity(&block));
        let Some((status, activity)) = self.unless_lost(answers)? else {
            // Closed a moment ago. The event about that is on its way.
            return Ok(());
        };
        let is_agent = self.local.nodes[node].claude_session.is_some();
        let seen = Seen {
            doing: Doing::from(status, activity, is_agent),
            terminal: to_saved(&block),
        };
        self.seen.insert(node.into(), seen);
        Ok(())
    }

    /// Forgets a terminal that's gone. Its node can have another one by now, from a second window or
    /// `teia mcp`, so nothing here goes by the node.
    fn closed(&mut self, block: &str) -> Result<()> {
        self.reload()?;
        let saved = self.local.terminals().filter(|t| t.block == block);
        let saved: Vec<_> = saved.cloned().collect();
        if !saved.is_empty() {
            self.change(|local| saved.iter().for_each(|terminal| local.closed(terminal)))?;
        }
        let before = self.seen.len();
        self.seen.retain(|_, seen| seen.terminal.block != block);
        if !saved.is_empty() || self.seen.len() != before {
            self.report();
        }
        Ok(())
    }

    fn report(&mut self) {
        (self.news)(News::Doing(self.seen.clone()));
        let nodes = &self.local.nodes;
        let is_agent = |node| {
            nodes
                .get(node)
                .is_some_and(|own| own.claude_session.is_some())
        };
        let terminals = self.seen.iter().filter(|(node, _)| !is_agent(*node));
        self.saves.follow(terminals, Instant::now());
        let before = self.unsaved.len();
        self.unsaved.retain(|node, _| self.saves.has(node));
        if self.unsaved.len() != before {
            self.tell_unsaved();
        }
    }

    fn change(&mut self, change: impl FnOnce(&mut Local)) -> Result<()> {
        self.local = Local::update(&self.config.project, change)?;
        Ok(())
    }

    fn reload(&mut self) -> Result<()> {
        self.local = Local::load(&self.config.project)?;
        Ok(())
    }

    fn block(&self, node: &str) -> Option<Block> {
        let running = self.local.nodes.get(node)?;
        running.terminal.as_ref().map(from_saved)
    }

    /// Its terminal, if the program in it hasn't ended.
    fn running(&self, node: &str) -> Option<Block> {
        let ended = |block: &Block| {
            let seen = self.seen.get(node);
            seen.is_some_and(|seen| {
                seen.doing == Doing::Ended && from_saved(&seen.terminal) == *block
            })
        };
        self.block(node).filter(|block| !ended(block))
    }

    /// A refused request is no reason to connect again, but a lost connection is.
    fn unless_lost<T>(&self, result: Result<T>) -> Result<Option<T>> {
        match result {
            Err(error) if self.client.is_closed() => Err(error),
            result => Ok(result.ok()),
        }
    }
}

/// The saved terminals that Rex no longer has.
fn gone(saved: &Local, blocks: &[Block]) -> Vec<Terminal> {
    let terminals = saved.terminals();
    terminals
        .filter(|terminal| !blocks.contains(&from_saved(terminal)))
        .cloned()
        .collect()
}

/// Forgets the terminals that are gone, which is all of them after Rex restarts.
fn settle(local: &mut Local, server: &str, gone: &[Terminal]) {
    let restarted = local.rex != server;
    let saved: Vec<_> = local.terminals().cloned().collect();
    for terminal in saved.iter().filter(|t| restarted || gone.contains(t)) {
        local.closed(terminal);
    }
    local.rex = server.into();
}

fn is_in(local: &Local, block: &Block) -> bool {
    let mut terminals = local.terminals();
    terminals.any(|terminal| from_saved(terminal) == *block)
}

fn node_of(local: &Local, block: &str) -> Option<String> {
    let has_block = |running: &Running| running.terminal.as_ref().is_some_and(|t| t.block == block);
    let mut nodes = local.nodes.iter();
    nodes
        .find(|(_, running)| has_block(running))
        .map(|(node, _)| node.clone())
}

fn from_saved(terminal: &Terminal) -> Block {
    Block {
        session: terminal.session.clone(),
        id: terminal.block.clone(),
    }
}

fn to_saved(block: &Block) -> Terminal {
    Terminal {
        session: block.session.clone(),
        block: block.id.clone(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn running(block: &str) -> Running {
        Running {
            terminal: Some(Terminal {
                session: "s".into(),
                block: block.into(),
            }),
            claude_session: Some("talk".into()),
            ..Default::default()
        }
    }

    #[test]
    fn only_terminals_that_still_exist_survive() {
        let saved = Local {
            rex: "one".into(),
            closing: ["2", "3"].map(|b| running(b).terminal.unwrap()).into(),
            nodes: [("a".into(), running("1")), ("b".into(), running("2"))].into(),
        };
        let blocks = ["1", "3"].map(|b| from_saved(&running(b).terminal.unwrap()));
        assert_eq!(node_of(&saved, "2").as_deref(), Some("b"));

        let mut same = saved.clone();
        settle(&mut same, "one", &gone(&saved, &blocks));
        assert_eq!(same.nodes["a"], running("1"));
        assert_eq!(same.nodes["b"].terminal, None);
        assert_eq!(same.closing, [running("3").terminal.unwrap()]);
        assert_eq!(same.nodes["b"].claude_session.as_deref(), Some("talk"));

        let mut restarted = saved;
        settle(&mut restarted, "two", &[]);
        assert_eq!(restarted.rex, "two");
        assert_eq!(restarted.terminals().count(), 0);
    }
}
