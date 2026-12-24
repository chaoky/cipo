//! The thread that talks to Rex, and keeps the connection up.

use super::{Programs, Seen};
use crate::Config;
use anyhow::{Context, Result};
use rex::{Client, Input, Size, Stream, Theme};
use std::{collections::BTreeMap, future, path::PathBuf, sync::Arc, time::Duration};
use teia_core::{Node, Terminal};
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
    /// A deleted node's terminal couldn't be closed, for this reason.
    StillOpen(String),
}

pub enum Ask {
    View(Box<View>),
    /// Stop showing. The program goes on.
    Leave,
    Resize(Size),
    /// For the terminal that's showing.
    Input(Input),
    /// Ends the program of a node that was deleted, unless the node is back.
    Close(Terminal),
}

/// A node's terminal, to be shown on a screen.
pub struct View {
    pub number: u64,
    pub node: Node,
    pub dir: PathBuf,
    pub size: Size,
    pub screen: Arc<Screen>,
}

type Asked = mpsc::UnboundedReceiver<Ask>;

/// Dropping the sender ends the thread, but no program.
pub fn start(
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
        if pause(&mut asked, &mut view).await.is_none() {
            return;
        }
    }
}

/// Keeps up with the window until it's time to try again. `None` once the window is gone.
async fn pause(asked: &mut Asked, view: &mut Option<Box<View>>) -> Option<()> {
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
        tokio::select! {
            ask = asked.recv() => match ask {
                Some(ask) => obey(ask, &mut programs, view, &mut stream).await?,
                None => return Ok(()),
            },
            event = events.recv() => {
                let event = event.context("Rex closed the connection")?;
                programs.follow(&event, view.as_deref()).await?;
            }
            output = next(&mut stream) => match (output, &view) {
                (Some(bytes), Some(view)) => view.screen.data(bytes),
                (None, Some(view)) => stream = programs.show_again(view).await?,
                (_, None) => stream = None,
            },
        }
    }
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
