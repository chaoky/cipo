//! Puts an agent to sleep, or closes a terminal, for the window and for Claude alike.

use super::{SESSION, close::close_noted, close::look_at, start::hold_program};
use crate::Config;
use anyhow::{Context, Result};
use cipo_core::{Actor, Command, Effect, LocalRunningState, ProgramStatuses, store};
use rex_client::{Client, Session};

/// Only closes the program. A refusal is an error.
pub(super) async fn sleep(
    config: &Config,
    client: &Client,
    session: &Session,
    id: &str,
    actor: &Actor,
) -> Result<()> {
    let _held = hold_program(config, id).await?;
    let programs = look_at(config, client, session, &[id.into()]).await?;
    let command = Command::Sleep { node: id.into() };
    let done = store::change(&config.project, command, actor, &programs)??;
    for Effect::Close(terminal) in &done.effects {
        close_noted(config, client, session, terminal)
            .await
            .context("it sleeps, but its terminal is still open")?;
    }
    Ok(())
}

/// For a tool of Claude's. One that's off already needs no Rex.
pub async fn stop(config: &Config, id: &str, actor: &Actor) -> Result<()> {
    let local = LocalRunningState::load(&config.project)?;
    let running = local.nodes.get(id);
    if running.is_none_or(|running| running.terminal.is_none()) {
        let command = Command::Sleep { node: id.into() };
        store::change(&config.project, command, actor, &ProgramStatuses::new())??;
        return Ok(());
    }
    let (client, _events) = Client::connect(&config.socket).await?;
    let session = client.open_session(SESSION).await?;
    sleep(config, &client, &session, id, actor).await
}
