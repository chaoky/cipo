//! Starts an agent without the window, for `teia mcp`. Rex keeps it running.

use super::{SESSION, settle, start, to_saved};
use crate::Config;
use anyhow::{Context, Result, bail};
use claude::Conversation;
use mcp_client::{Readiness, Started};
use rex::{Activity, Block, Client, Event, Events, Status};
use std::{path::Path, time::Duration};
use teia_core::{Local, Project, Running};

/// Claude Code takes a few seconds to start.
const PATIENCE: Duration = Duration::from_secs(30);

/// Returns once the agent can take messages, or needs the user first.
pub async fn start_agent(config: &Config, id: &str) -> Result<Started> {
    let project = Project::load(&config.project)?;
    let node = project.get(id).context("its node is gone")?;
    let conversation = Conversation::resume_or_new(None);
    let spawn = start::spawn(config, node, project.dir_of(node), Some(&conversation))?;

    let (client, mut events) = Client::connect(&config.socket).await?;
    let session = client.open_session(SESSION).await?;
    let block = client.spawn(&session, &spawn).await?;
    let running = Running {
        terminal: Some(to_saved(&block)),
        claude_session: Some(conversation.id().into()),
        messaged: None,
    };
    Local::update(&config.project, |local| {
        settle(local, &session.server, &[]);
        local.nodes.insert(id.into(), running);
    })?;

    let answer = first_answer(&client, &mut events, &block);
    Ok(Started {
        name: node.title.clone(),
        session: conversation.id().into(),
        readiness: tokio::time::timeout(PATIENCE, answer)
            .await
            .unwrap_or(Ok(Readiness::Starting))?,
    })
}

/// Remembers which conversation an agent is in now, so that opening it later goes on with that one.
pub fn follow_session(project: &Path, node: &str, session: String) -> Result<()> {
    Local::update(project, |local| {
        local.nodes.entry(node.into()).or_default().claude_session = Some(session);
    })
    .map(drop)
}

/// Waits for the program to say what it's doing.
async fn first_answer(client: &Client, events: &mut Events, block: &Block) -> Result<Readiness> {
    loop {
        match tokio::try_join!(client.activity(block), client.status(block))? {
            (Activity::Ended, _) => bail!("Claude Code ended as soon as it started"),
            (_, Some(Status::Blocked(question) | Status::Error(question))) => {
                return Ok(Readiness::NeedsUser(question));
            }
            (_, Some(_)) => return Ok(Readiness::Ready),
            (_, None) => changed(events, block).await?,
        }
    }
}

async fn changed(events: &mut Events, block: &Block) -> Result<()> {
    loop {
        match events.recv().await.context("Rex closed the connection")? {
            Event::Changed(id) if id == block.id => return Ok(()),
            Event::Closed(id) if id == block.id => bail!("its terminal was closed"),
            _ => {}
        }
    }
}
