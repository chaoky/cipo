//! Puts an agent to sleep, or closes a terminal, for the window and for Claude alike.

use super::{Doing, SESSION, close::close_noted, close::look, from_saved, start::hold_program};
use crate::Config;
use anyhow::{Context, Result};
use rex::{Client, Session};
use teia_core::{Actor, Command, Effect, Kind, Local, Program, Programs, Project, Terminal, store};

/// Only closes the program. A refusal is an error.
pub async fn sleep(
    config: &Config,
    client: &Client,
    session: &Session,
    id: &str,
    actor: &Actor,
) -> Result<()> {
    let _held = hold_program(config, id).await?;
    let saved = Local::load(&config.project)?;
    let programs = match look(client, session, &saved, id).await? {
        Some((terminal, doing)) => {
            let program = program(config, client, id, &terminal, &doing).await?;
            [(terminal, program)].into()
        }
        None => Programs::new(),
    };
    let command = Command::Sleep { node: id.into() };
    let done = store::change(&config.project, command, actor, &programs)??;
    let mut closed = Ok(());
    for Effect::Close(terminal) in &done.effects {
        closed = close_noted(config, client, session, terminal).await;
    }
    closed.context("it sleeps, but its terminal is still open")
}

/// For a tool of Claude's. One that's off already needs no Rex.
pub async fn stop(config: &Config, id: &str, actor: &Actor) -> Result<()> {
    let local = Local::load(&config.project)?;
    let running = local.nodes.get(id);
    if running.is_none_or(|running| running.terminal.is_none()) {
        let command = Command::Sleep { node: id.into() };
        store::change(&config.project, command, actor, &Programs::new())??;
        return Ok(());
    }
    let (client, _events) = Client::connect(&config.socket).await?;
    let session = client.open_session(SESSION).await?;
    sleep(config, &client, &session, id, actor).await
}

async fn program(
    config: &Config,
    client: &Client,
    id: &str,
    terminal: &Terminal,
    doing: &Doing,
) -> Result<Program> {
    let program = Program::from(doing);
    let project = Project::load(&config.project)?;
    let is_agent = project.get(id).is_some_and(|node| node.kind == Kind::Agent);
    if !is_agent || program != Program::Resting {
        return Ok(program);
    }
    let screen = client.screen(&from_saved(terminal)).await?;
    Ok(if claude::has_unsent_text(&screen) {
        Program::Unsent
    } else {
        program
    })
}
