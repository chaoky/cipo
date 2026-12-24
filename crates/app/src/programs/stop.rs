//! Stops a node's program without the window, for `teia mcp`.

use super::{Doing, SESSION, from_saved};
use crate::Config;
use anyhow::{Result, ensure};
use rex::Client;
use teia_core::Local;

/// Closes a node's terminal, if it has one. A program that's busy isn't stopped.
pub async fn stop(config: &Config, id: &str) -> Result<()> {
    let saved = Local::load(&config.project)?;
    let Some(running) = saved.nodes.get(id) else {
        return Ok(());
    };
    let Some(terminal) = &running.terminal else {
        return Ok(());
    };
    let (client, _events) = Client::connect(&config.socket).await?;
    let session = client.open_session(SESSION).await?;
    let block = from_saved(terminal);
    let exists = saved.rex == session.server && client.blocks(&session).await?.contains(&block);
    if exists {
        let (status, activity) = tokio::try_join!(client.status(&block), client.activity(&block))?;
        let doing = Doing::from(status, activity, running.claude_session.is_some());
        ensure!(
            doing != Doing::Working,
            "it's working. Wait for it, or ask the user to interrupt it"
        );
        client.close(&block).await?;
    }
    Local::update(&config.project, |local| {
        if let Some(running) = local.nodes.get_mut(id) {
            running.terminal.take_if(|now| now == terminal);
        }
    })?;
    Ok(())
}
