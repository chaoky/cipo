//! The programs of nodes. Rex runs them; this starts them, follows what they're doing, and connects
//! one at a time to a screen.
//!
//! Without the `native` feature only what the window and Rex's side tell each other is here, for a
//! stand-in to use.

#[cfg(feature = "native")]
mod agent;
#[cfg(feature = "native")]
mod close;
#[cfg(feature = "native")]
mod connection;
mod doing;
#[cfg(feature = "native")]
mod limit;
mod messages;
#[cfg(feature = "native")]
mod recap;
#[cfg(feature = "native")]
mod sleep;
#[cfg(feature = "native")]
mod start;
#[cfg(feature = "native")]
pub(crate) mod worktree;

#[cfg(feature = "native")]
pub use agent::{agree_on_name, follow_session, note_turn, start_agent};
#[cfg(feature = "native")]
pub use close::{ask_programs, close_terminal};
#[cfg(feature = "native")]
use close::{close_noted, look_at};
#[cfg(feature = "native")]
pub(crate) use connection::start;
pub use doing::{ObservedActivity, ProgramActivity};
#[cfg(feature = "native")]
pub use limit::check_message;
#[cfg(feature = "native")]
pub(crate) use messages::ShownTerminal;
pub use messages::{ConnectionNews, ConnectionRequest};
#[cfg(feature = "native")]
pub use sleep::stop;
#[cfg(feature = "native")]
pub use start::start_terminal;
#[cfg(feature = "native")]
use start::{StartRequest, StartedProgram};

#[cfg(feature = "native")]
use crate::Config;
#[cfg(feature = "native")]
use anyhow::{Result, ensure};
#[cfg(feature = "native")]
use cipo_core::{Actor, Command, Kind, LocalRunningState, NodeRunState, RexTerminalAddress, store};
#[cfg(feature = "native")]
use rex_client::{
    Block, Client, Event, Input, ListeningPort, Session, Size, TerminalOutputStream, Theme,
};
#[cfg(feature = "native")]
use std::{collections::BTreeMap, time::Duration};

/// Rex's name for the group of Cipó's terminals.
#[cfg(feature = "native")]
const SESSION: &str = "cipo";
#[cfg(feature = "native")]
const ENDED: &[u8] = b"\r\n\x1b[0;2mEnded. Press Enter to start again.\x1b[0m\x1b[?25l";

/// For as long as one connection to Rex lasts.
#[cfg(feature = "native")]
struct RexConnection<'a> {
    config: &'a Config,
    theme: Theme,
    news: &'a dyn Fn(ConnectionNews),
    client: Client,
    session: Session,
    local: LocalRunningState,
    seen: BTreeMap<String, ObservedActivity>,
}

#[cfg(feature = "native")]
impl<'a> RexConnection<'a> {
    /// Finds out what's left of the programs started before.
    async fn recover(
        config: &'a Config,
        theme: Theme,
        news: &'a dyn Fn(ConnectionNews),
        client: Client,
    ) -> Result<Self> {
        let session = client.open_session(SESSION).await?;
        // Read before asking Rex, so that a terminal another program starts now isn't taken for gone.
        let saved = LocalRunningState::load(&config.project)?;
        let blocks = client.blocks(&session).await?;
        if saved.rex_server_id != session.server {
            // A restarted Rex reopens each terminal as an empty shell. Those are of no use.
            for block in blocks.iter().filter(|b| is_in(&saved, b)) {
                let _ = client.close(block).await;
            }
        }
        let gone = gone(&saved, &blocks);
        let mut programs = Self {
            local: LocalRunningState::update(&config.project, |local| {
                settle(local, &session.server, &gone);
            })?,
            config,
            theme,
            news,
            client,
            session,
            seen: BTreeMap::new(),
        };
        for node in programs.local.nodes.clone().keys() {
            programs.look(node).await?;
        }
        programs.report();
        // Whoever deleted their nodes was interrupted, or couldn't reach Rex.
        for terminal in programs.local.closing.clone() {
            programs.close(&terminal).await?;
        }
        Ok(programs)
    }

    /// Ends the program of a node that was deleted or archived, unless the node is back.
    async fn close(&mut self, terminal: &RexTerminalAddress) -> Result<()> {
        let closed = close_noted(self.config, &self.client, &self.session, terminal).await;
        self.reload()?;
        if !self.local.terminals().any(|left| left == terminal) {
            self.seen.retain(|_, seen| seen.terminal != *terminal);
        }
        self.report();
        if let Err(error) = &closed
            && !self.client.is_closed()
        {
            let (terminal, reason) = (terminal.clone(), format!("{error:#}"));
            (self.news)(ConnectionNews::StillOpen { terminal, reason });
        }
        self.unless_lost(closed).map(drop)
    }

    /// Starts a node's program without showing it.
    async fn start_unseen(&mut self, node: &str) -> Result<()> {
        let started = self.start(StartRequest::new(node)).await.map(drop);
        if started.is_ok() {
            self.look(node).await?;
            self.report();
            (self.news)(ConnectionNews::Opened(node.into()));
        }
        self.tell_failure(node, &started);
        self.unless_lost(started).map(drop)
    }

    /// Ends a node's program.
    /// `tell` says whether a refusal is told, which it isn't for automatic sleep.
    async fn sleep(&mut self, node: &str, tell: bool) -> Result<()> {
        let (client, session) = (&self.client, &self.session);
        let slept = sleep::sleep(self.config, client, session, node, &Actor::User).await;
        self.reload()?;
        let local = &self.local;
        self.seen
            .retain(|_, seen| local.terminals().any(|left| *left == seen.terminal));
        self.report();
        if let Err(error) = &slept
            && tell
            && !self.client.is_closed()
        {
            (self.news)(ConnectionNews::Refused(format!("{error:#}")));
        }
        self.unless_lost(slept).map(drop)
    }

    /// Finds out what the programs of these nodes are doing, before this is done to them.
    async fn look_first(&mut self, command: Command, nodes: &[String]) -> Result<()> {
        let (client, session) = (&self.client, &self.session);
        let programs = look_at(self.config, client, session, nodes).await;
        if let Err(error) = &programs
            && !self.client.is_closed()
        {
            (self.news)(ConnectionNews::Refused(format!("{error:#}")));
        }
        if let Some(programs) = self.unless_lost(programs)? {
            (self.news)(ConnectionNews::Looked { command, programs });
        }
        Ok(())
    }

    /// Asks an agent for a recap. Whether it writes one shows in its terminal.
    async fn recap(&mut self, node: &str) -> Result<()> {
        self.reload()?;
        self.look(node).await?;
        let running = self.running(node).and_then(|_| self.local.nodes.get(node));
        let asked = match running.and_then(|running| running.socket.as_ref()) {
            Some(socket) => recap::ask(self.config, node, socket).await.is_ok(),
            None => false,
        };
        if !asked {
            (self.news)(ConnectionNews::Unreached(node.into()));
        }
        Ok(())
    }

    /// Looks at the terminals that have been noted since. What Rex said about one before that was about nobody.
    async fn look_at_new(&mut self) -> Result<()> {
        self.reload()?;
        let is_new = |node: &str, running: &NodeRunState| {
            let seen = self.seen.get(node).map(|seen| &seen.terminal);
            running.terminal.is_some() && running.terminal.as_ref() != seen
        };
        let nodes = self.local.nodes.iter();
        let new = nodes.filter(|(node, running)| is_new(node, running));
        let new: Vec<_> = new.map(|(node, _)| node.clone()).collect();
        if new.is_empty() {
            return Ok(());
        }
        for node in new {
            self.look(&node).await?;
        }
        self.report();
        Ok(())
    }

    /// Connects a node's terminal to a screen, starting its program if there is none and it may.
    async fn show(&mut self, view: &mut ShownTerminal) -> Result<Option<TerminalOutputStream>> {
        let shown = self.try_show(view).await;
        if let Ok(Some(_)) = shown {
            (self.news)(ConnectionNews::Opened(view.node.id.clone()));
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
            (self.news)(ConnectionNews::Failed {
                node: node.into(),
                reason: format!("{error:#}"),
            });
        }
    }

    async fn try_show(&mut self, view: &ShownTerminal) -> Result<Option<TerminalOutputStream>> {
        self.settle(&view.node.id)?;
        let may_start = view.start || view.node.kind == Kind::Terminal;
        let block = match self.running(&view.node.id) {
            Some(block) => block,
            None if may_start => {
                let wanted = StartRequest {
                    known: Some((&view.node, &view.dir)),
                    size: Some(view.size),
                    theme: Some(self.theme),
                    ..StartRequest::new(&view.node.id)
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
        // An agent that `cipo mcp` started doesn't have them yet.
        self.client.set_theme(&block, self.theme).await?;
        let stream = TerminalOutputStream::open(&self.client, &block).await?;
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
        ensure!(loaded.project.has(node), "it was deleted or archived");
        self.local = loaded.local;
        Ok(())
    }

    /// Rex ends a stream that fell behind. If the terminal is still there, this starts over.
    async fn show_again(
        &mut self,
        view: &mut ShownTerminal,
    ) -> Result<Option<TerminalOutputStream>> {
        tokio::time::sleep(Duration::from_millis(100)).await;
        let blocks = self.client.blocks(&self.session).await?;
        match self.block(&view.node.id) {
            Some(block) if blocks.contains(&block) => return self.show(view).await,
            Some(block) => self.closed(&block.id)?,
            None => {}
        }
        Ok(None)
    }

    async fn start(&mut self, wanted: StartRequest<'_>) -> Result<StartedProgram> {
        let wanted = StartRequest {
            theme: Some(self.theme),
            ..wanted
        };
        let node = wanted.id.to_owned();
        let on = start::start(self.config, &self.client, &self.session, wanted).await?;
        self.seen.remove(&node);
        self.reload()?;
        Ok(on)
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
    async fn follow(&mut self, event: &Event, view: Option<&ShownTerminal>) -> Result<()> {
        let block = match event {
            Event::Changed(block) => block,
            Event::Closed(block) => return self.closed(block),
            Event::ListeningPortsChanged { block, ports } => {
                self.listening_ports_changed(block, ports);
                return Ok(());
            }
        };
        if node_of(&self.local, block).is_none() {
            // It may be an agent that `cipo mcp` has started. If that isn't noted yet, `look_at_new` finds it.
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
        let has_ended = now.is_some_and(|seen| seen.doing == ProgramActivity::Ended);
        if has_ended && let Some(view) = view.filter(|view| view.node.id == node) {
            view.screen.data(ENDED.into());
        }
        self.report();
        Ok(())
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
        let doing = ProgramActivity::from(status, activity, is_agent);
        let listening_ports = match doing {
            ProgramActivity::Ended => Vec::new(),
            _ => self.listening_ports(node, &block).await?,
        };
        let seen = ObservedActivity {
            doing,
            terminal: to_saved(&block),
            listening_ports,
        };
        self.seen.insert(node.into(), seen);
        Ok(())
    }

    /// Asked once for each terminal. After that, Rex tells of changes with `Event::ListeningPortsChanged`.
    /// A Rex that can't tell has nothing to show, and that's no reason to stop.
    async fn listening_ports(&self, node: &str, block: &Block) -> Result<Vec<ListeningPort>> {
        let seen = self.seen.get(node);
        let known = seen.filter(|seen| seen.terminal == to_saved(block));
        if let Some(known) = known {
            return Ok(known.listening_ports.clone());
        }
        let asked = self.client.listening_ports(block).await;
        Ok(self.unless_lost(asked)?.unwrap_or_default())
    }

    /// Keeps what Rex says a terminal listens on now. A terminal not looked at yet gets its ports when it is.
    fn listening_ports_changed(&mut self, block: &str, ports: &[ListeningPort]) {
        let mut seen = self.seen.values_mut();
        let Some(seen) = seen.find(|seen| seen.terminal.block == block) else {
            return;
        };
        if seen.listening_ports != ports && seen.doing != ProgramActivity::Ended {
            seen.listening_ports = ports.to_vec();
            self.report();
        }
    }

    /// Forgets a terminal that's gone. Its node can have another one by now, from a second window or
    /// `cipo mcp`, so nothing here goes by the node.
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

    fn report(&self) {
        (self.news)(ConnectionNews::Doing(self.seen.clone()));
    }

    fn change(&mut self, change: impl FnOnce(&mut LocalRunningState)) -> Result<()> {
        self.local = LocalRunningState::update(&self.config.project, change)?;
        Ok(())
    }

    fn reload(&mut self) -> Result<()> {
        self.local = LocalRunningState::load(&self.config.project)?;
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
                seen.doing == ProgramActivity::Ended && from_saved(&seen.terminal) == *block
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
#[cfg(feature = "native")]
fn gone(saved: &LocalRunningState, blocks: &[Block]) -> Vec<RexTerminalAddress> {
    let terminals = saved.terminals();
    terminals
        .filter(|terminal| !blocks.contains(&from_saved(terminal)))
        .cloned()
        .collect()
}

/// Forgets the terminals that are gone, which is all of them after Rex restarts.
#[cfg(feature = "native")]
fn settle(local: &mut LocalRunningState, server: &str, gone: &[RexTerminalAddress]) {
    let restarted = local.rex_server_id != server;
    let saved: Vec<_> = local.terminals().cloned().collect();
    for terminal in saved.iter().filter(|t| restarted || gone.contains(t)) {
        local.closed(terminal);
    }
    local.rex_server_id = server.into();
}

#[cfg(feature = "native")]
fn is_in(local: &LocalRunningState, block: &Block) -> bool {
    let mut terminals = local.terminals();
    terminals.any(|terminal| from_saved(terminal) == *block)
}

#[cfg(feature = "native")]
fn node_of(local: &LocalRunningState, block: &str) -> Option<String> {
    let has_block =
        |running: &NodeRunState| running.terminal.as_ref().is_some_and(|t| t.block == block);
    let mut nodes = local.nodes.iter();
    nodes
        .find(|(_, running)| has_block(running))
        .map(|(node, _)| node.clone())
}

#[cfg(feature = "native")]
fn from_saved(terminal: &RexTerminalAddress) -> Block {
    Block {
        session: terminal.session.clone(),
        id: terminal.block.clone(),
    }
}

#[cfg(feature = "native")]
fn to_saved(block: &Block) -> RexTerminalAddress {
    RexTerminalAddress {
        session: block.session.clone(),
        block: block.id.clone(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn running(block: &str) -> NodeRunState {
        NodeRunState {
            terminal: Some(RexTerminalAddress {
                session: "s".into(),
                block: block.into(),
            }),
            claude_session: Some("talk".into()),
            ..Default::default()
        }
    }

    #[test]
    fn only_terminals_that_still_exist_survive() {
        let saved = LocalRunningState {
            rex_server_id: "one".into(),
            closing: ["2", "3"].map(|b| running(b).terminal.unwrap()).into(),
            nodes: [("a".into(), running("1")), ("b".into(), running("2"))].into(),
            ..Default::default()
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
        assert_eq!(restarted.rex_server_id, "two");
        assert_eq!(restarted.terminals().count(), 0);
    }
}
