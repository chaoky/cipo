//! What deleting a node with a program needs: what that's doing, and how to end it.

use super::{Doing, SESSION, from_saved, settle};
use crate::Config;
use anyhow::{Result, anyhow, bail};
use rex::{Client, Session};
use teia_core::{Local, Program, Programs, Running, Terminal, store};

/// What a node's program is doing. Rex needn't be there for a node that has none.
pub async fn ask_program(config: &Config, id: &str) -> Result<Programs> {
    let saved = Local::load(&config.project)?;
    let running = saved.nodes.get(id);
    let Some((running, terminal)) = running.and_then(|r| Some((r, r.terminal.as_ref()?))) else {
        return Ok(Programs::new());
    };
    let (client, _events) = Client::connect(&config.socket).await?;
    let session = client.open_session(SESSION).await?;
    let block = from_saved(terminal);
    let exists = saved.rex == session.server && client.blocks(&session).await?.contains(&block);
    let program = if exists {
        let (status, activity) = tokio::try_join!(client.status(&block), client.activity(&block))?;
        Program::from(&Doing::from(
            status,
            activity,
            running.claude_session.is_some(),
        ))
    } else {
        Program::Resting
    };
    Ok([(terminal.clone(), program)].into())
}

/// For `teia mcp`, after it has deleted a node.
pub async fn close_terminal(config: &Config, terminal: &Terminal) -> Result<()> {
    let (client, _events) = Client::connect(&config.socket).await?;
    let session = client.open_session(SESSION).await?;
    close_deleted(config, &client, &session, terminal).await
}

/// Ends the program of a deleted node, whatever it's doing, unless the node is back.
pub async fn close_deleted(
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
    running: Running,
) -> Result<()> {
    let Some(terminal) = running.terminal.clone() else {
        return Ok(());
    };
    let prepare = |local: &mut Local| settle(local, &session.server, &[]);
    match store::note_started(&config.project, id, running, prepare) {
        Ok(true) => Ok(()),
        Ok(false) => {
            close_deleted(config, client, session, &terminal).await?;
            bail!("it was deleted")
        }
        Err(error) => {
            let _ = close(client, session, &terminal).await;
            Err(error)
        }
    }
}

/// One that's gone already counts as closed.
async fn close(client: &Client, session: &Session, terminal: &Terminal) -> Result<()> {
    let block = from_saved(terminal);
    match client.close(&block).await {
        Err(error) if client.blocks(session).await?.contains(&block) => Err(error),
        _ => Ok(()),
    }
}
