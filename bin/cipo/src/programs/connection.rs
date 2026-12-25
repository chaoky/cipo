//! The thread that talks to Rex, and keeps the connection up.

use super::{Programs, Seen};
use crate::Config;
use anyhow::{Context, Result};
use cipo_core::{Command, Node, Refusal, Terminal};
use rex::{Client, Input, Size, Stream, Theme};
use std::{collections::BTreeMap, future, path::PathBuf, sync::Arc, time::Duration};
use term::Screen;
use tokio::sync::mpsc;

const RETRY: Duration = Duration::from_secs(1);

pub enum News {
    Online,
    Offline(String),
    /// Every node that has a program.
    Doing(BTreeMap<String, Seen>),
    /// A node's terminal is on the screen.
    Opened(String),
    /// It isn't, although there is a connection.
    Failed {
        node: String,
        reason: String,
    },
    /// What the programs are doing that this command is about.
    Looked {
        command: Command,
        programs: cipo_core::Programs,
    },
    /// The terminal of a deleted or archived node couldn't be closed, for this reason.
    StillOpen {
        terminal: Terminal,
        reason: String,
    },
    /// What the user asked for wasn't done, for this reason.
    Refused(String),
    /// The agent of this node couldn't be given a message.
    Unreached(String),
}

pub(crate) enum Ask {
    View(Box<View>),
    /// Stop showing. The program goes on.
    Leave,
    Resize(Size),
    /// For the terminal that's showing.
    Input(Input),
    /// Ends the program of a node that was deleted or archived, unless the node is back.
    Close(Terminal),
    /// Starts the program of the node with this ID, without showing it.
    Start(String),
    /// Ends it.
    Sleep(String),
    /// Ends it, unless something would be lost. A refusal isn't told.
    Doze(String),
    /// Finds out what the programs of these nodes are doing. The answer is `News::Looked`, with the command that
    /// needs it.
    LookFirst {
        command: Command,
        nodes: Vec<String>,
    },
    /// Asks its agent to write a recap.
    Recap(String),
    /// `running.toml` has changed.
    LookAtNew,
}

/// A node's terminal, to be shown on a screen.
pub(crate) struct View {
    pub number: u64,
    pub node: Node,
    pub dir: PathBuf,
    /// The user has just opened it, so its program may start. Only once: after Rex restarts, it's shown again,
    /// and an agent stays asleep.
    pub start: bool,
    pub size: Size,
    pub screen: Arc<Screen>,
}

type Asked = mpsc::UnboundedReceiver<Ask>;

/// Dropping the sender ends the thread, but no program.
pub(crate) fn start(
    config: Config,
    theme: Theme,
    news: impl Fn(News) + Send + 'static,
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
                .block_on(stay_connected(config, theme, asked, news));
        })
        .expect("the system has no room for another thread");
    ask
}

async fn stay_connected(config: Config, theme: Theme, mut asked: Asked, news: impl Fn(News)) {
    let mut view = None;
    loop {
        match serve(&config, theme, &mut asked, &news, &mut view).await {
            // The window is gone.
            Ok(()) => return,
            Err(error) => news(News::Offline(error.to_string())),
        }
        if pause(&mut asked, &mut view, &news).await.is_none() {
            return;
        }
    }
}

/// Keeps up with the window until it's time to try again. `None` once the window is gone.
async fn pause(asked: &mut Asked, view: &mut Option<Box<View>>, news: &dyn Fn(News)) -> Option<()> {
    let retry = tokio::time::sleep(RETRY);
    tokio::pin!(retry);
    loop {
        tokio::select! {
            _ = &mut retry => return Some(()),
            ask = asked.recv() => match ask? {
                Ask::View(new) => *view = Some(new),
                Ask::Leave => *view = None,
                Ask::Resize(size) => set_size(view, size),
                // Keys typed now would arrive at a moment nobody expects.
                Ask::Input(_) => {}
                // It's noted in `running.toml`, and done as soon as there is a connection.
                Ask::Close(_) => {}
                // Connecting looks at everything.
                Ask::LookAtNew => {}
                // Nothing runs without Rex.
                Ask::Doze(_) => {}
                Ask::Start(_) | Ask::Sleep(_) | Ask::Recap(_) | Ask::LookFirst { .. } => {
                    news(News::Refused(format!("{}.", Refusal::NoRex)));
                }
            },
        }
    }
}

/// Lasts until the connection is lost, or ends well with the window.
async fn serve(
    config: &Config,
    theme: Theme,
    asked: &mut Asked,
    news: &dyn Fn(News),
    view: &mut Option<Box<View>>,
) -> Result<()> {
    let (client, mut events) = Client::connect(&config.socket).await?;
    let mut programs = Programs::recover(config, theme, news, client).await?;
    news(News::Online);

    let mut stream = match view {
        Some(view) => programs.show(view).await?,
        None => None,
    };
    loop {
        let was_on = is_on(&programs, view);
        tokio::select! {
            ask = asked.recv() => match ask {
                Some(ask) => obey(ask, &mut programs, view, &mut stream).await?,
                None => return Ok(()),
            },
            event = events.recv() => {
                let event = event.context("Rex closed the connection")?;
                programs.follow(&event, view.as_deref()).await?;
            }
            output = next(&mut stream) => match (output, view.as_deref_mut()) {
                (Some(bytes), Some(view)) => view.screen.data(bytes),
                (None, Some(view)) => stream = programs.show_again(view).await?,
                (_, None) => stream = None,
            },
        }
        // Its own start failed, and then somebody else's worked. Tried once, because showing it can fail too.
        let is_new = !was_on && is_on(&programs, view);
        if let (true, None, Some(view)) = (is_new, &stream, view.as_deref_mut()) {
            stream = programs.show(view).await?;
        }
    }
}

fn is_on(programs: &Programs<'_>, view: &Option<Box<View>>) -> bool {
    let node = view.as_ref().map(|view| &view.node.id);
    node.is_some_and(|node| programs.running(node).is_some())
}

async fn obey(
    ask: Ask,
    programs: &mut Programs<'_>,
    view: &mut Option<Box<View>>,
    stream: &mut Option<Stream>,
) -> Result<()> {
    match ask {
        Ask::View(new) => {
            // The old stream ends first, so that its output can't follow the new snapshot.
            *stream = None;
            // Kept before it's shown, so that it's shown again if the connection drops meanwhile.
            let new = view.insert(new);
            *stream = programs.show(new).await?;
        }
        Ask::Leave => (*stream, *view) = (None, None),
        Ask::Resize(size) => {
            set_size(view, size);
            if let Some(view) = view {
                programs.resize(&view.node.id, size).await?;
            }
        }
        Ask::Input(input) => {
            if let Some(view) = view {
                programs.input(&view.node.id, &input).await?;
            }
        }
        Ask::Close(terminal) => programs.close(&terminal).await?,
        Ask::Start(node) => programs.start_unseen(&node).await?,
        Ask::Sleep(node) => programs.sleep(&node, true).await?,
        Ask::Doze(node) => programs.sleep(&node, false).await?,
        Ask::LookFirst { command, nodes } => programs.look_first(command, &nodes).await?,
        Ask::Recap(node) => programs.recap(&node).await?,
        Ask::LookAtNew => programs.look_at_new().await?,
    }
    Ok(())
}

fn set_size(view: &mut Option<Box<View>>, size: Size) {
    if let Some(view) = view {
        view.size = size;
    }
}

/// Waits for ever without a stream, which leaves the other branches of a `select!` to run.
async fn next(stream: &mut Option<Stream>) -> Option<Vec<u8>> {
    match stream {
        Some(stream) => stream.next().await,
        None => future::pending().await,
    }
}
