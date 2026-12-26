//! The thread that talks to Rex, and keeps the connection up.

use super::{ConnectionNews, ConnectionRequest, RexConnection, ShownTerminal};
use crate::Config;
use anyhow::{Context, Result};
use cipo_core::Refusal;
use rex_client::{Client, Size, TerminalOutputStream, Theme};
use std::{future, time::Duration};
use tokio::sync::mpsc;

const RETRY: Duration = Duration::from_secs(1);

type Asked = mpsc::UnboundedReceiver<ConnectionRequest>;

/// Dropping the sender ends the thread, but no program.
pub(crate) fn start(
    config: Config,
    theme: Theme,
    news: impl Fn(ConnectionNews) + Send + 'static,
) -> mpsc::UnboundedSender<ConnectionRequest> {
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

async fn stay_connected(
    config: Config,
    theme: Theme,
    mut asked: Asked,
    news: impl Fn(ConnectionNews),
) {
    let mut view = None;
    loop {
        match serve(&config, theme, &mut asked, &news, &mut view).await {
            // The window is gone.
            Ok(()) => return,
            Err(error) => news(ConnectionNews::Offline(error.to_string())),
        }
        if pause(&mut asked, &mut view, &news).await.is_none() {
            return;
        }
    }
}

/// Keeps up with the window until it's time to try again. `None` once the window is gone.
async fn pause(
    asked: &mut Asked,
    view: &mut Option<Box<ShownTerminal>>,
    news: &dyn Fn(ConnectionNews),
) -> Option<()> {
    let retry = tokio::time::sleep(RETRY);
    tokio::pin!(retry);
    loop {
        tokio::select! {
            _ = &mut retry => return Some(()),
            ask = asked.recv() => match ask? {
                ConnectionRequest::View(new) => *view = Some(new),
                ConnectionRequest::Leave => *view = None,
                ConnectionRequest::Resize(size) => set_size(view, size),
                // Keys typed now would arrive at a moment nobody expects.
                ConnectionRequest::Input(_) => {}
                // It's noted in `running.toml`, and done as soon as there is a connection.
                ConnectionRequest::Close(_) => {}
                // Connecting looks at everything.
                ConnectionRequest::LookAtNew => {}
                // Nothing runs without Rex.
                ConnectionRequest::Doze(_) => {}
                ConnectionRequest::Start(_) | ConnectionRequest::Sleep(_) | ConnectionRequest::Recap(_) | ConnectionRequest::LookFirst { .. } => {
                    news(ConnectionNews::Refused(format!("{}.", Refusal::NoRex)));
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
    news: &dyn Fn(ConnectionNews),
    view: &mut Option<Box<ShownTerminal>>,
) -> Result<()> {
    let (client, mut events) = Client::connect(&config.socket).await?;
    let mut programs = RexConnection::recover(config, theme, news, client).await?;
    news(ConnectionNews::Online);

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

fn is_on(programs: &RexConnection<'_>, view: &Option<Box<ShownTerminal>>) -> bool {
    let node = view.as_ref().map(|view| &view.node.id);
    node.is_some_and(|node| programs.running(node).is_some())
}

async fn obey(
    ask: ConnectionRequest,
    programs: &mut RexConnection<'_>,
    view: &mut Option<Box<ShownTerminal>>,
    stream: &mut Option<TerminalOutputStream>,
) -> Result<()> {
    match ask {
        ConnectionRequest::View(new) => {
            // The old stream ends first, so that its output can't follow the new snapshot.
            *stream = None;
            // Kept before it's shown, so that it's shown again if the connection drops meanwhile.
            let new = view.insert(new);
            *stream = programs.show(new).await?;
        }
        ConnectionRequest::Leave => (*stream, *view) = (None, None),
        ConnectionRequest::Resize(size) => {
            set_size(view, size);
            if let Some(view) = view {
                programs.resize(&view.node.id, size).await?;
            }
        }
        ConnectionRequest::Input(input) => {
            if let Some(view) = view {
                programs.input(&view.node.id, &input).await?;
            }
        }
        ConnectionRequest::Close(terminal) => programs.close(&terminal).await?,
        ConnectionRequest::Start(node) => programs.start_unseen(&node).await?,
        ConnectionRequest::Sleep(node) => programs.sleep(&node, true).await?,
        ConnectionRequest::Doze(node) => programs.sleep(&node, false).await?,
        ConnectionRequest::LookFirst { command, nodes } => {
            programs.look_first(command, &nodes).await?
        }
        ConnectionRequest::Recap(node) => programs.recap(&node).await?,
        ConnectionRequest::LookAtNew => programs.look_at_new().await?,
    }
    Ok(())
}

fn set_size(view: &mut Option<Box<ShownTerminal>>, size: Size) {
    if let Some(view) = view {
        view.size = size;
    }
}

/// Waits for ever without a stream, which leaves the other branches of a `select!` to run.
async fn next(stream: &mut Option<TerminalOutputStream>) -> Option<Vec<u8>> {
    match stream {
        Some(stream) => stream.next().await,
        None => future::pending().await,
    }
}
