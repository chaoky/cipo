//! Everything that talks to Rex, on a thread of its own. It keeps the connection up, starts the
//! programs of nodes, feeds the open terminal to its [`Screen`] and reports each node's state.

use anyhow::{Context, Result, bail};
use rex::{Block, Client, Events, Size, Spawn, Stream, block_event, input};
use serde_json::{Value, json};
use std::{
    collections::{BTreeMap, HashMap},
    env,
    path::PathBuf,
    sync::Arc,
    time::Duration,
};
use teia_core::{Kind, Local, Node, Terminal};
use term::Screen;
use tokio::sync::mpsc;

const SESSION: &str = "teia";
const RETRY: Duration = Duration::from_secs(1);

#[derive(Clone, Debug)]
pub struct Config {
    pub project: PathBuf,
    pub socket: PathBuf,
    /// This program, which agents start as their MCP server.
    pub teia: PathBuf,
    /// Runs in place of `claude` and the user's shell, for tests.
    pub stand_in: Option<Vec<String>>,
}

impl Config {
    pub fn new(folder: PathBuf) -> Result<Self> {
        Ok(Self {
            project: folder
                .canonicalize()
                .with_context(|| format!("{} can't be opened", folder.display()))?,
            socket: env::var_os("TEIA_REX_SOCKET").map_or_else(rex::socket_path, Into::into),
            teia: env::current_exe()?,
            stand_in: None,
        })
    }
}

/// What a node's program is doing.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum State {
    Idle,
    Working,
    NeedsYou(String),
    /// Its program has ended. Opening it starts a new one.
    Ended,
}

pub enum News {
    Online,
    Offline(String),
    /// Every node that has a program.
    States(BTreeMap<String, State>),
    Failed {
        node: String,
        reason: String,
    },
}

/// A node's terminal, to be shown on a screen.
#[derive(Clone)]
pub struct View {
    pub number: u64,
    pub node: Node,
    pub dir: PathBuf,
    pub size: Size,
    pub screen: Arc<Screen>,
}

pub enum Ask {
    View(Box<View>),
    /// Stop showing. The program goes on.
    Leave,
    Resize(Size),
    /// For the terminal that's showing.
    Input(Value),
}

pub fn start(
    config: Config,
    news: impl Fn(News) + Send + Sync + 'static,
) -> mpsc::UnboundedSender<Ask> {
    let (ask, asked) = mpsc::unbounded_channel();
    std::thread::Builder::new()
        .name("rex".into())
        .spawn(move || {
            tokio::runtime::Builder::new_multi_thread()
                .worker_threads(1)
                .enable_all()
                .build()
                .expect("the network thread can't start")
                .block_on(run(config, asked, news));
        })
        .expect("the system has no room for another thread");
    ask
}

async fn run(config: Config, mut asked: mpsc::UnboundedReceiver<Ask>, news: impl Fn(News)) {
    let mut view: Option<Box<View>> = None;
    loop {
        let error = match connected(&config, &mut asked, &news, &mut view).await {
            // The window is gone.
            Ok(()) => return,
            Err(error) => error,
        };
        news(News::Offline(error.to_string()));
        let retry = tokio::time::sleep(RETRY);
        tokio::pin!(retry);
        loop {
            tokio::select! {
                _ = &mut retry => break,
                ask = asked.recv() => match ask {
                    None => return,
                    Some(Ask::View(new)) => view = Some(new),
                    Some(Ask::Leave) => view = None,
                    Some(Ask::Resize(size)) => if let Some(view) = &mut view { view.size = size },
                    // Keys typed now would arrive at a moment nobody expects.
                    Some(Ask::Input(_)) => {}
                },
            }
        }
    }
}

struct Connection<'a, N> {
    config: &'a Config,
    client: Client,
    session: String,
    local: Local,
    states: BTreeMap<String, State>,
    /// Briefs to type once Claude Code is ready for them.
    briefs: HashMap<String, String>,
    news: &'a N,
}

async fn connected(
    config: &Config,
    asked: &mut mpsc::UnboundedReceiver<Ask>,
    news: &impl Fn(News),
    view: &mut Option<Box<View>>,
) -> Result<()> {
    let (client, mut events): (Client, Events) = Client::connect(&config.socket).await?;
    let (session, instance) = client.open_session(SESSION).await?;
    let mut rex = Connection {
        config,
        client,
        session,
        local: Local::load(&config.project)?,
        states: BTreeMap::new(),
        briefs: HashMap::new(),
        news,
    };
    rex.recover(instance).await?;
    news(News::Online);

    let mut stream: Option<Stream> = None;
    if let Some(view) = &view {
        stream = rex.show(view).await?;
    }
    loop {
        tokio::select! {
            ask = asked.recv() => match ask {
                None => return Ok(()),
                Some(Ask::View(new)) => {
                    // The old stream ends first, so that its output can't follow the new snapshot.
                    drop(stream.take());
                    stream = rex.show(&new).await?;
                    *view = Some(new);
                }
                Some(Ask::Leave) => {
                    stream = None;
                    *view = None;
                }
                Some(Ask::Resize(size)) => if let Some(view) = view {
                    view.size = size;
                    if let Some(block) = rex.block(&view.node.id) {
                        rex.tolerate(rex.client.resize(&block, size).await)?;
                    }
                },
                Some(Ask::Input(event)) => {
                    if let Some(block) = view.as_ref().and_then(|v| rex.block(&v.node.id)) {
                        rex.tolerate(rex.client.input(&block, event).await)?;
                    }
                }
            },
            event = events.recv() => {
                let event = event.context("Rex closed the connection")?;
                rex.event(&event, view.as_deref()).await?;
            }
            bytes = next(&mut stream) => match (bytes, &view) {
                (Some(bytes), Some(view)) => view.screen.data(bytes),
                (None, Some(view)) => {
                    // Rex ends a stream that fell behind. If the terminal is still there, start over.
                    drop(stream.take());
                    tokio::time::sleep(Duration::from_millis(100)).await;
                    if rex.exists(&view.node.id).await? {
                        stream = rex.show(view).await?;
                    }
                }
                _ => stream = None,
            },
        }
    }
}

/// Waits for ever without a stream, which leaves the other branches of a `select!` to run.
async fn next(stream: &mut Option<Stream>) -> Option<Vec<u8>> {
    match stream {
        Some(stream) => stream.next().await,
        None => std::future::pending().await,
    }
}

impl<N: Fn(News)> Connection<'_, N> {
    /// Finds out what's left of the programs started before.
    async fn recover(&mut self, instance: String) -> Result<()> {
        let blocks = self.client.blocks(&self.session).await?;
        // A restarted Rex reopens each terminal as an empty shell. Those are of no use.
        let restarted = self.local.rex != instance;
        for node in self.local.nodes.values_mut() {
            let Some(block) = node.terminal.clone().map(block) else {
                continue;
            };
            let exists = blocks.contains(&block);
            if restarted && exists {
                let _ = self.client.close(&block).await;
            }
            if restarted || !exists {
                node.terminal = None;
            }
        }
        self.local.rex = instance;
        self.local.save(&self.config.project)?;
        let running: Vec<_> = self
            .local
            .nodes
            .iter()
            .filter(|(_, n)| n.terminal.is_some())
            .map(|(id, _)| id.clone())
            .collect();
        for node in running {
            self.look(&node).await?;
        }
        (self.news)(News::States(self.states.clone()));
        Ok(())
    }

    fn block(&self, node: &str) -> Option<Block> {
        self.local.nodes.get(node)?.terminal.clone().map(block)
    }

    /// Whether the node's terminal is still in Rex. Forgets it if not.
    async fn exists(&mut self, node: &str) -> Result<bool> {
        let blocks = self.client.blocks(&self.session).await?;
        let exists = self.block(node).is_some_and(|b| blocks.contains(&b));
        if !exists {
            self.forget(node)?;
        }
        Ok(exists)
    }

    fn forget(&mut self, node: &str) -> Result<()> {
        if let Some(running) = self.local.nodes.get_mut(node) {
            running.terminal = None;
            self.local.save(&self.config.project)?;
        }
        if self.states.remove(node).is_some() {
            (self.news)(News::States(self.states.clone()));
        }
        Ok(())
    }

    /// A refused request is no reason to reconnect, but a lost connection is.
    fn tolerate(&self, result: Result<()>) -> Result<()> {
        match result {
            Err(error) if self.client.is_closed() => Err(error),
            _ => Ok(()),
        }
    }

    /// Connects a node's terminal to a screen, starting its program if there is none.
    async fn show(&mut self, view: &View) -> Result<Option<Stream>> {
        match self.try_show(view).await {
            Ok(stream) => Ok(Some(stream)),
            Err(error) if self.client.is_closed() => Err(error),
            Err(error) => {
                (self.news)(News::Failed {
                    node: view.node.id.clone(),
                    reason: format!("{error:#}"),
                });
                Ok(None)
            }
        }
    }

    async fn try_show(&mut self, view: &View) -> Result<Stream> {
        let id = &view.node.id;
        let ended = self.states.get(id) == Some(&State::Ended);
        let block = match self.block(id) {
            Some(block) if !ended => block,
            old => {
                if let Some(old) = old {
                    let _ = self.client.close(&old).await;
                }
                self.spawn(view).await?
            }
        };
        self.client.resize(&block, view.size).await?;
        let stream = Stream::open(&self.client, &block).await?;
        view.screen.start(view.number, stream.nonce);
        self.look(id).await?;
        (self.news)(News::States(self.states.clone()));
        Ok(stream)
    }

    async fn spawn(&mut self, view: &View) -> Result<Block> {
        let node = &view.node;
        let running = self.local.nodes.entry(node.id.clone()).or_default();
        let mut spawn = Spawn {
            label: node.title.clone(),
            cwd: view.dir.clone(),
            size: Some(view.size),
            theme: theme(),
            ..Default::default()
        };
        match node.kind {
            Kind::Agent => {
                // The conversation goes on if there is one. If not, it starts with the brief.
                let old = running
                    .claude_session
                    .take()
                    .filter(|s| claude::has_transcript(s));
                let resume = old.is_some();
                let session = old.unwrap_or_else(claude::new_session);
                spawn.command = claude::Agent {
                    node: &node.id,
                    title: &node.title,
                    project: &self.config.project,
                    teia: &self.config.teia,
                    session: &session,
                    resume,
                }
                .command();
                running.claude_session = Some(session);
                if !resume && !node.body.is_empty() {
                    self.briefs.insert(node.id.clone(), node.body.clone());
                }
            }
            // Only the first line, because a line break would run it.
            Kind::Terminal => {
                // Many shells join a running tmux as they start, and then every terminal here would
                // show the user's own session, with the start command typed into it. They leave that
                // out when TMUX is set. Rex removes it from the environment, so `env` sets it after
                // Rex. While it's empty, tmux itself still works.
                spawn.command = vec![
                    "/usr/bin/env".into(),
                    "TMUX=".into(),
                    user_shell(),
                    "-l".into(),
                ];
                spawn.shell = Some("none".into());
                spawn.typed = node.body.lines().next().unwrap_or_default().to_owned();
            }
            Kind::Note => bail!("a note has no terminal"),
        }
        if let Some(command) = &self.config.stand_in {
            spawn.command = command.clone();
            spawn.shell = Some("none".into());
        }
        let block = self.client.spawn(&self.session, &spawn).await?;
        running.terminal = Some(Terminal {
            session: block.session.clone(),
            block: block.id.clone(),
        });
        self.local.save(&self.config.project)?;
        self.states.remove(&node.id);
        Ok(block)
    }

    async fn event(&mut self, event: &Value, view: Option<&View>) -> Result<()> {
        let Some((block, name, _)) = block_event(event) else {
            return Ok(());
        };
        let node = self
            .local
            .nodes
            .iter()
            .find(|(_, n)| n.terminal.as_ref().is_some_and(|t| t.block == block))
            .map(|(id, _)| id.clone());
        let Some(node) = node else {
            return Ok(());
        };
        match name {
            "process_changed"
            | "program_status_changed"
            | "program_status_removed"
            | "child_exited" => {
                let before = self.states.get(&node).cloned();
                self.look(&node).await?;
                let now = self.states.get(&node);
                if now == before.as_ref() {
                    return Ok(());
                }
                if now == Some(&State::Ended)
                    && let Some(view) = view.filter(|v| v.node.id == node)
                {
                    view.screen.data(
                        b"\r\n\x1b[0;2mEnded. Press Enter to start again.\x1b[0m\x1b[?25l".into(),
                    );
                }
                (self.news)(News::States(self.states.clone()));
            }
            "block_closed" => self.forget(&node)?,
            _ => {}
        }
        Ok(())
    }

    /// Asks Rex what a node's program is doing.
    async fn look(&mut self, node: &str) -> Result<()> {
        let Some(block) = self.block(node) else {
            return Ok(());
        };
        let asked = async {
            anyhow::Ok((
                self.client.status(&block).await?,
                self.client.activity(&block).await?,
            ))
        };
        let (status, (busy, ended)) = match asked.await {
            Ok(answer) => answer,
            Err(error) if self.client.is_closed() => return Err(error),
            // Closed a moment ago. The event about that is on its way.
            Err(_) => return Ok(()),
        };
        let is_agent = self.local.nodes[node].claude_session.is_some();
        let state = match status {
            _ if ended => State::Ended,
            Some(s) if s.state == "blocked" || s.state == "error" => State::NeedsYou(s.message),
            Some(s) if s.state == "working" => State::Working,
            Some(s) => {
                // Claude Code is waiting for a prompt, so this can't answer another question.
                if s.state == "idle"
                    && let Some(brief) = self.briefs.remove(node)
                {
                    let sent = self.client.input(&block, input::paste(&brief)).await;
                    self.tolerate(sent)?;
                }
                State::Idle
            }
            None if busy && !is_agent => State::Working,
            None => State::Idle,
        };
        self.states.insert(node.to_owned(), state);
        Ok(())
    }
}

fn block(terminal: Terminal) -> Block {
    Block {
        session: terminal.session,
        id: terminal.block,
    }
}

/// The account's own shell. `SHELL` can be another one, as it is inside `devenv shell`.
fn user_shell() -> String {
    let account = || {
        let user = env::var("USER").ok()?;
        let accounts = std::fs::read_to_string("/etc/passwd").ok()?;
        let line = accounts
            .lines()
            .find(|l| l.split(':').next() == Some(&user))?;
        let shell = line.rsplit(':').next()?.to_owned();
        (!shell.is_empty()).then_some(shell)
    };
    account()
        .or_else(|| env::var("SHELL").ok())
        .unwrap_or_else(|| "/bin/sh".into())
}

/// The terminal's colours, which match the UI's `Theme`.
fn theme() -> Value {
    json!({
        "foreground": "#ffe3e9",
        "background": "#210612",
        "cursor": "#ffd84a",
        "scheme": "dark",
    })
}
