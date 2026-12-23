//! The programs of nodes. Rex runs them; this starts them, follows what they're doing, and connects
//! one at a time to a screen.

mod connection;
mod doing;
mod start;

pub use connection::{Ask, News, View, start};
pub use doing::Doing;

use crate::Config;
use anyhow::{Result, bail};
use claude::Conversation;
use rex::{Block, Client, Event, Input, Session, Size, Status, Stream, Theme};
use std::{
    collections::{BTreeMap, HashMap},
    time::Duration,
};
use teia_core::{Kind, Local, Running, Terminal};

/// Rex's name for the group of teia's terminals.
const SESSION: &str = "teia";
const ENDED: &[u8] = b"\r\n\x1b[0;2mEnded. Press Enter to start again.\x1b[0m\x1b[?25l";

/// For as long as one connection to Rex lasts.
struct Programs<'a> {
    config: &'a Config,
    theme: Theme,
    news: &'a dyn Fn(News),
    client: Client,
    session: Session,
    local: Local,
    doing: BTreeMap<String, Doing>,
    /// Briefs to type once Claude Code is ready for them.
    briefs: HashMap<String, String>,
}

impl<'a> Programs<'a> {
    /// Finds out what's left of the programs started before.
    async fn recover(
        config: &'a Config,
        theme: Theme,
        news: &'a dyn Fn(News),
        client: Client,
    ) -> Result<Self> {
        let session = client.open_session(SESSION).await?;
        let blocks = client.blocks(&session).await?;
        let saved = Local::load(&config.project)?;
        if saved.rex != session.server {
            // A restarted Rex reopens each terminal as an empty shell. Those are of no use.
            for block in blocks.iter().filter(|b| is_in(&saved, b)) {
                let _ = client.close(block).await;
            }
        }
        let mut programs = Self {
            local: survivors(saved, &session, &blocks),
            config,
            theme,
            news,
            client,
            session,
            doing: BTreeMap::new(),
            briefs: HashMap::new(),
        };
        programs.save()?;
        for node in programs.local.nodes.clone().keys() {
            programs.look(node).await?;
        }
        programs.report();
        Ok(programs)
    }

    /// Connects a node's terminal to a screen, starting its program if there is none.
    async fn show(&mut self, view: &View) -> Result<Option<Stream>> {
        let shown = self.try_show(view).await;
        if let Err(error) = &shown
            && !self.client.is_closed()
        {
            (self.news)(News::Failed {
                node: view.node.id.clone(),
                reason: format!("{error:#}"),
            });
        }
        self.unless_lost(shown)
    }

    async fn try_show(&mut self, view: &View) -> Result<Stream> {
        let block = match self.running(&view.node.id) {
            Some(block) => block,
            None => self.start(view).await?,
        };
        self.client.resize(&block, view.size).await?;
        let stream = Stream::open(&self.client, &block).await?;
        view.screen.start(view.number, stream.nonce);
        self.look(&view.node.id).await?;
        self.report();
        Ok(stream)
    }

    /// Rex ends a stream that fell behind. If the terminal is still there, this starts over.
    async fn show_again(&mut self, view: &View) -> Result<Option<Stream>> {
        tokio::time::sleep(Duration::from_millis(100)).await;
        let blocks = self.client.blocks(&self.session).await?;
        match self.block(&view.node.id) {
            Some(block) if blocks.contains(&block) => self.show(view).await,
            _ => {
                self.forget(&view.node.id)?;
                Ok(None)
            }
        }
    }

    async fn start(&mut self, view: &View) -> Result<Block> {
        let node = &view.node;
        if let Some(ended) = self.block(&node.id) {
            let _ = self.client.close(&ended).await;
        }
        let conversation = match node.kind {
            Kind::Agent => Some(self.conversation(&node.id)),
            Kind::Terminal => None,
            Kind::Note => bail!("a note has no terminal"),
        };
        let spawn = start::spawn(self.config, self.theme, view, conversation.as_ref());
        let block = self.client.spawn(&self.session, &spawn).await?;

        if let Some(brief) = start::brief(node, conversation.as_ref()) {
            self.briefs.insert(node.id.clone(), brief);
        }
        self.doing.remove(&node.id);
        let running = Running {
            terminal: Some(to_saved(&block)),
            claude_session: conversation.map(|c| c.id().to_owned()),
        };
        self.local.nodes.insert(node.id.clone(), running);
        self.save()?;
        Ok(block)
    }

    fn conversation(&self, node: &str) -> Conversation {
        let saved = self.local.nodes.get(node);
        Conversation::resume_or_new(saved.and_then(|r| r.claude_session.as_deref()))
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
        let (Event::Changed(block) | Event::Closed(block)) = event;
        let Some(node) = node_of(&self.local, block) else {
            return Ok(());
        };
        if let Event::Closed(_) = event {
            return self.forget(&node);
        }
        let before = self.doing.get(&node).cloned();
        self.look(&node).await?;
        let now = self.doing.get(&node);
        if now == before.as_ref() {
            return Ok(());
        }
        if now == Some(&Doing::Ended)
            && let Some(view) = view.filter(|view| view.node.id == node)
        {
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
        // Claude Code is waiting for a prompt, so this can't answer another question.
        if status == Some(Status::Idle)
            && let Some(brief) = self.briefs.remove(node)
        {
            self.input(node, &Input::Paste(brief)).await?;
        }
        let is_agent = self.local.nodes[node].claude_session.is_some();
        self.doing
            .insert(node.into(), Doing::from(status, activity, is_agent));
        Ok(())
    }

    fn forget(&mut self, node: &str) -> Result<()> {
        if let Some(running) = self.local.nodes.get_mut(node) {
            running.terminal = None;
            self.save()?;
        }
        if self.doing.remove(node).is_some() {
            self.report();
        }
        Ok(())
    }

    fn report(&self) {
        (self.news)(News::Doing(self.doing.clone()));
    }

    fn save(&self) -> Result<()> {
        self.local.save(&self.config.project)
    }

    fn block(&self, node: &str) -> Option<Block> {
        let running = self.local.nodes.get(node)?;
        running.terminal.as_ref().map(from_saved)
    }

    /// Its terminal, if the program in it hasn't ended.
    fn running(&self, node: &str) -> Option<Block> {
        let ended = self.doing.get(node) == Some(&Doing::Ended);
        self.block(node).filter(|_| !ended)
    }

    /// A refused request is no reason to connect again, but a lost connection is.
    fn unless_lost<T>(&self, result: Result<T>) -> Result<Option<T>> {
        match result {
            Err(error) if self.client.is_closed() => Err(error),
            result => Ok(result.ok()),
        }
    }
}

/// What was saved, without the terminals that are gone.
fn survivors(saved: Local, session: &Session, blocks: &[Block]) -> Local {
    let same_server = saved.rex == session.server;
    let survives = |terminal: &Terminal| same_server && blocks.contains(&from_saved(terminal));
    let nodes = saved.nodes.into_iter().map(|(node, running)| {
        let terminal = running.terminal.filter(survives);
        (
            node,
            Running {
                terminal,
                ..running
            },
        )
    });
    Local {
        rex: session.server.clone(),
        nodes: nodes.collect(),
    }
}

fn is_in(local: &Local, block: &Block) -> bool {
    let mut terminals = local.nodes.values().filter_map(|r| r.terminal.as_ref());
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

    fn session(server: &str) -> Session {
        Session {
            id: "s".into(),
            server: server.into(),
        }
    }

    fn running(block: &str) -> Running {
        Running {
            terminal: Some(Terminal {
                session: "s".into(),
                block: block.into(),
            }),
            claude_session: Some("talk".into()),
        }
    }

    #[test]
    fn only_terminals_that_still_exist_survive() {
        let saved = Local {
            rex: "one".into(),
            nodes: [("a".into(), running("1")), ("b".into(), running("2"))].into(),
        };
        let blocks = [from_saved(running("1").terminal.as_ref().unwrap())];
        assert_eq!(node_of(&saved, "2").as_deref(), Some("b"));

        let same = survivors(saved.clone(), &session("one"), &blocks);
        assert_eq!(same.nodes["a"], running("1"));
        assert_eq!(same.nodes["b"].terminal, None);
        assert_eq!(same.nodes["b"].claude_session.as_deref(), Some("talk"));

        let restarted = survivors(saved, &session("two"), &blocks);
        assert_eq!(restarted.rex, "two");
        assert_eq!(restarted.nodes["a"].terminal, None);
    }
}
