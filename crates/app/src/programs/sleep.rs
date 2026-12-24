//! Puts an agent to sleep, or closes a terminal, for the window and for Claude alike.

use super::{
    Doing, SESSION, close::close_noted, close::look, from_saved, scrollback::save_first,
    start::hold_program, summary,
};
use crate::Config;
use anyhow::{Context, Result};
use rex::{Client, Session};
use teia_core::{
    Actor, Command, Effect, Kind, Local, Program, Programs, Project, Summary, Terminal,
    store::{self, Try},
};

/// Closes the program first. Its summary is written after that, by a process of its own, so the answer
/// doesn't wait for it. `then` runs when that's over. A refusal is an error.
pub async fn sleep(
    config: &Config,
    client: &Client,
    session: &Session,
    id: &str,
    actor: &Actor,
    then: impl FnOnce() + Send + 'static,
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
    if !programs.values().any(|p| matches!(p, Program::Working(_))) {
        save_first(config, client, session, id).await?;
    }
    let command = Command::Sleep { node: id.into() };
    let done = store::change(&config.project, command, actor, &programs)??;
    let mut closed = Ok(());
    for Effect::Close(terminal) in &done.effects {
        closed = close_noted(config, client, session, terminal).await;
    }
    let running = done.loaded.local.nodes.get(id);
    if let Some(running) = running.filter(|_| !done.effects.is_empty())
        && running.summary == Some(Summary::Writing)
    {
        summary::start(config, id, Try::After(running.tried), then)?;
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
    sleep(config, &client, &session, id, actor, || {}).await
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
    if !is_agent || program != Program::Resting || *doing == Doing::Ended {
        return Ok(program);
    }
    let screen = client.screen(&from_saved(terminal)).await?;
    Ok(if claude::has_unsent_text(&screen) {
        Program::Unsent
    } else {
        program
    })
}
