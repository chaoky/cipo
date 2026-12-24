//! What `teia mcp` needs to delete a node with a program: what that's doing, and how to end it.

use super::{Doing, SESSION, from_saved};
use crate::Config;
use anyhow::Result;
use rex::{Client, Session};
use teia_core::{Local, Program, Programs, Terminal};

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

/// Ends the program in a terminal, whatever it's doing.
pub async fn close_terminal(config: &Config, terminal: &Terminal) -> Result<()> {
    let (client, _events) = Client::connect(&config.socket).await?;
    let session = client.open_session(SESSION).await?;
    close(&client, &session, terminal).await?;
    Local::update(&config.project, |local| local.closed(terminal))?;
    Ok(())
}

/// One that's gone already counts as closed.
pub async fn close(client: &Client, session: &Session, terminal: &Terminal) -> Result<()> {
    let block = from_saved(terminal);
    match client.close(&block).await {
        Err(error) if client.blocks(session).await?.contains(&block) => Err(error),
        _ => Ok(()),
    }
}
