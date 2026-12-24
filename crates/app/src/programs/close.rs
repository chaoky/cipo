//! What a program is doing, and how to end it once its node is deleted or asleep.

use super::{Doing, SESSION, from_saved, scrollback::save_first, settle};
use crate::Config;
use anyhow::{Result, anyhow, bail};
use rex::{Client, Session};
use teia_core::{
    Local, Program, Programs, Terminal,
    store::{self, Started},
};

/// What a node's program is doing. Rex needn't be there for a node that has none.
pub async fn ask_program(config: &Config, id: &str) -> Result<Programs> {
    let saved = Local::load(&config.project)?;
    let running = saved.nodes.get(id);
    if running.is_none_or(|running| running.terminal.is_none()) {
        return Ok(Programs::new());
    }
    let (client, _events) = Client::connect(&config.socket).await?;
    let session = client.open_session(SESSION).await?;
    let seen = look(&client, &session, &saved, id).await?;
    let program = |(terminal, doing)| (terminal, Program::from(&doing));
    Ok(seen.map(program).into_iter().collect())
}

/// What the program in a node's terminal is doing. One that's gone counts as ended.
pub async fn look(
    client: &Client,
    session: &Session,
    saved: &Local,
    id: &str,
) -> Result<Option<(Terminal, Doing)>> {
    let running = saved.nodes.get(id);
    let Some((running, terminal)) = running.and_then(|r| Some((r, r.terminal.as_ref()?))) else {
        return Ok(None);
    };
    let block = from_saved(terminal);
    let exists = saved.rex == session.server && client.blocks(session).await?.contains(&block);
    let doing = if exists {
        let (status, activity) = tokio::try_join!(client.status(&block), client.activity(&block))?;
        Doing::from(status, activity, running.claude_session.is_some())
    } else {
        Doing::Ended
    };
    Ok(Some((terminal.clone(), doing)))
}

/// For `teia mcp`, before it deletes a node: saves what its terminal has printed. One that's working isn't
/// deleted anyway.
pub async fn save_output(config: &Config, id: &str) -> Result<()> {
    let saved = Local::load(&config.project)?;
    let running = saved.nodes.get(id);
    if running.is_none_or(|running| running.terminal.is_none()) {
        return Ok(());
    }
    let (client, _events) = Client::connect(&config.socket).await?;
    let session = client.open_session(SESSION).await?;
    save_idle(config, &client, &session, id).await
}

/// Before a node is deleted.
pub async fn save_idle(
    config: &Config,
    client: &Client,
    session: &Session,
    id: &str,
) -> Result<()> {
    let saved = Local::load(&config.project)?;
    match look(client, session, &saved, id).await? {
        Some((_, doing)) if !matches!(doing, Doing::Working(_)) => {
            save_first(config, client, session, id).await
        }
        _ => Ok(()),
    }
}

/// For `teia mcp`, after it has deleted a node.
pub async fn close_terminal(config: &Config, terminal: &Terminal) -> Result<()> {
    let (client, _events) = Client::connect(&config.socket).await?;
    let session = client.open_session(SESSION).await?;
    close_noted(config, &client, &session, terminal).await
}

/// Ends a program that's noted to be closed, whatever it's doing. Not one of a deleted node that's back.
pub async fn close_noted(
    config: &Config,
    client: &Client,
    session: &Session,
    terminal: &Terminal,
) -> Result<()> {
    let Some(closing) = store::start_closing(&config.project, terminal)? else {
        return Ok(());
    };
    let closed = close(client, session, terminal).await;
    let noted = closing.end(&config.project, closed.is_ok());
    closed?;
    noted.map_err(|error| anyhow!("it's closed, but that can't be noted: {error:#}"))
}

/// Saves which terminal a node has now. Starting it took a moment, and if the node was deleted meanwhile,
/// or this can't be saved, it's closed again, because nobody else would.
pub async fn note_started(
    config: &Config,
    client: &Client,
    session: &Session,
    id: &str,
    started: Started,
) -> Result<()> {
    let terminal = started.terminal.clone();
    let prepare = |local: &mut Local| settle(local, &session.server, &[]);
    match store::note_started(&config.project, id, started, prepare) {
        Ok(true) => Ok(()),
        Ok(false) => {
            close_noted(config, client, session, &terminal).await?;
            bail!("it was deleted")
        }
        Err(error) => {
            let _ = close(client, session, &terminal).await;
            Err(error)
        }
    }
}

/// Closes the terminal that a node has now, whose program has ended.
pub async fn forget(
    config: &Config,
    client: &Client,
    session: &Session,
    terminal: &Terminal,
) -> Result<()> {
    close(client, session, terminal).await?;
    Local::update(&config.project, |local| local.closed(terminal)).map(drop)
}

/// One that's gone already counts as closed.
async fn close(client: &Client, session: &Session, terminal: &Terminal) -> Result<()> {
    let block = from_saved(terminal);
    match client.close(&block).await {
        Err(error) if client.blocks(session).await?.contains(&block) => Err(error),
        _ => Ok(()),
    }
}
