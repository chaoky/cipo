//! The thread that talks to Rex, and keeps the connection up.

use super::{
    Programs, Saving, Seen,
    scrollback::{Job, Saved},
};
use crate::Config;
use anyhow::{Context, Result};
use rex::{Client, Input, Size, Stream, Theme};
use std::{
    collections::BTreeMap,
    future,
    path::PathBuf,
    sync::Arc,
    time::{Duration, Instant},
};
use teia_core::{Node, Refusal, Terminal};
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
    /// What the user asked for wasn't done, for this reason.
    Refused(String),
    /// The output of these nodes can't be saved, for these reasons.
    Unsaved(BTreeMap<String, String>),
    /// What this node's terminal has printed is saved, as `Ask::SaveFirst` wanted.
    SavedFirst(String),
}

/// Tells the window. Tasks that go on by themselves do it too.
pub type Tell = Arc<dyn Fn(News) + Send + Sync>;

pub enum Ask {
    View(Box<View>),
    /// Stop showing. The program goes on.
    Leave,
    Resize(Size),
    /// For the terminal that's showing.
    Input(Input),
    /// Ends the program of a node that was deleted, unless the node is back.
    Close(Terminal),
    /// Starts the program of the node with this ID, without showing it.
    Start(String),
    /// Ends it, and has its summary written.
    Sleep(String),
    /// Saves what a terminal has printed, because its node is about to be deleted. The answer is
    /// `News::SavedFirst` or `News::Refused`.
    SaveFirst(String),
    /// Saves everything, because the window has closed, and says when that's done.
    SaveAll(std::sync::mpsc::Sender<()>),
}

/// A node's terminal, to be shown on a screen.
pub struct View {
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
pub fn start(
    config: Config,
    theme: Theme,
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
                .block_on(stay_connected(config, theme, asked, Arc::new(news)));
        })
        .expect("the system has no room for another thread");
    ask
}

async fn stay_connected(config: Config, theme: Theme, mut asked: Asked, news: Tell) {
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
async fn pause(asked: &mut Asked, view: &mut Option<Box<View>>, news: &Tell) -> Option<()> {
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
                Ask::Start(_) | Ask::Sleep(_) | Ask::SaveFirst(_) => {
                    news(News::Refused(format!("{}.", Refusal::NoRex)));
                }
                // Dropping the sender tells that nothing more will come.
                Ask::SaveAll(_) => {}
            },
        }
    }
}

/// Lasts until the connection is lost, or ends well with the window.
async fn serve(
    config: &Config,
    theme: Theme,
    asked: &mut Asked,
    news: &Tell,
    view: &mut Option<Box<View>>,
) -> Result<()> {
    let (client, mut events) = Client::connect(&config.socket).await?;
    let mut programs = Programs::recover(config, theme, news.clone(), client).await?;
    news(News::Online);

    let mut stream = match view {
        Some(view) => programs.show(view).await?,
        None => None,
    };
    loop {
        let was_on = is_on(&programs, view);
        let to_save = programs.next_save(view.as_deref());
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
                (Some(bytes), Some(view)) => {
                    view.screen.data(bytes);
                    programs.printed(view);
                }
                (None, Some(view)) => stream = programs.show_again(view).await?,
                (_, None) => stream = None,
            },
            job = due(to_save) => programs.start_save(job),
            saved = finished(&mut programs.saving) => programs.saved(&saved),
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
        Ask::Sleep(node) => programs.sleep(&node).await?,
        Ask::SaveFirst(node) => programs.save_first(node),
        Ask::SaveAll(done) => {
            programs.save_all(view.as_deref()).await;
            let _ = done.send(());
        }
    }
    Ok(())
}

fn set_size(view: &mut Option<Box<View>>, size: Size) {
    if let Some(view) = view {
        view.size = size;
    }
}

/// Waits until it's time for this, and for ever without anything to do.
async fn due(next: Option<(Instant, Job)>) -> Job {
    match next {
        Some((at, job)) => {
            tokio::time::sleep_until(at.into()).await;
            job
        }
        None => future::pending().await,
    }
}

/// Waits for what's being saved.
async fn finished(saving: &mut Option<Saving>) -> Result<Saved> {
    match saving {
        Some(saving) => (&mut saving.task).await?,
        None => future::pending().await,
    }
}

/// Waits for ever without a stream, which leaves the other branches of a `select!` to run.
async fn next(stream: &mut Option<Stream>) -> Option<Vec<u8>> {
    match stream {
        Some(stream) => stream.next().await,
        None => future::pending().await,
    }
}
