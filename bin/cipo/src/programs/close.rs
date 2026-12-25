//! What a program is doing, and how to end it once its node is deleted, archived or asleep.

use super::{Doing, SESSION, from_saved, settle};
use crate::Config;
use anyhow::{Result, anyhow, bail};
use cipo_core::{
    Kind, Local, Program, Programs, Project, Terminal,
    store::{self, Started},
};
use rex_client::{Client, Session};

/// What the programs of these nodes are doing. Rex needn't be there if none of them has one.
pub async fn ask_programs(config: &Config, ids: &[String]) -> Result<Programs> {
    let saved = Local::load(&config.project)?;
    let running = |id: &String| saved.nodes.get(id)?.terminal.as_ref();
    if !ids.iter().any(|id| running(id).is_some()) {
        return Ok(Programs::new());
    }
    let (client, _events) = Client::connect(&config.socket).await?;
    let session = client.open_session(SESSION).await?;
    look_at(config, &client, &session, ids).await
}

/// What the rules need to know about the programs of these nodes.
pub(super) async fn look_at(
    config: &Config,
    client: &Client,
    session: &Session,
    ids: &[String],
) -> Result<Programs> {
    let project = Project::load(&config.project)?;
    let saved = Local::load(&config.project)?;
    let mut programs = Programs::new();
    for id in ids {
        let Some((terminal, doing)) = look(client, session, &saved, id).await? else {
            continue;
        };
        let is_agent = project
            .node(id)
            .is_some_and(|node| node.kind == Kind::Agent);
        let program = match Program::from(&doing) {
            Program::Resting if is_agent && has_unsent_text(config, client, &terminal).await? => {
                Program::Unsent
            }
            program => program,
        };
        programs.insert(terminal, program);
    }
    Ok(programs)
}

async fn has_unsent_text(config: &Config, client: &Client, terminal: &Terminal) -> Result<bool> {
    let screen = client.screen(&from_saved(terminal)).await?;
    Ok(config.harness.has_unsent_text(&screen))
}

/// What the program in a node's terminal is doing. One that's gone counts as ended.
async fn look(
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

/// For `cipo mcp`, after it has deleted or archived a node.
pub async fn close_terminal(config: &Config, terminal: &Terminal) -> Result<()> {
    let (client, _events) = Client::connect(&config.socket).await?;
    let session = client.open_session(SESSION).await?;
    close_noted(config, &client, &session, terminal).await
}

/// Ends a program that's noted to be closed, whatever it's doing. Not one of a node that's back.
pub(super) async fn close_noted(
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

/// Saves which terminal a node has now. Starting it took a moment, and if the node was deleted or
/// archived meanwhile, or this can't be saved, it's closed again, because nobody else would.
pub(super) async fn note_started(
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
            bail!("it was deleted or archived")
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
