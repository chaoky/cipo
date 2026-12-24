//! Starts an agent without the window, for `teia mcp`. Rex keeps it running.

use super::{
    SESSION,
    start::{Wanted, start},
};
use crate::Config;
use anyhow::{Context, Result, bail};
use claude::{Opened, Turn};
use mcp_client::{Readiness, Started};
use rex::{Activity, Block, Client, Event, Events, Status};
use std::{path::Path, time::Duration};
use teia_core::Local;

/// Claude Code takes a few seconds to start.
const PATIENCE: Duration = Duration::from_secs(30);

/// Starts it, or finds it on. Returns once the agent can take messages, or needs the user first.
pub async fn start_agent(config: &Config, id: &str) -> Result<Started> {
    let (client, mut events) = Client::connect(&config.socket).await?;
    let session = client.open_session(SESSION).await?;
    let on = start(config, &client, &session, Wanted::new(id)).await?;
    let answer = first_answer(&client, &mut events, &on.block);
    Ok(Started {
        name: on.node.title,
        session: on.claude_session.unwrap_or_default(),
        readiness: tokio::time::timeout(PATIENCE, answer)
            .await
            .unwrap_or(Ok(Readiness::Starting))?,
    })
}

/// Remembers which conversation an agent is in now, so that opening it later goes on with that one.
pub fn follow_session(project: &Path, node: &str, opened: Opened) -> Result<()> {
    Local::update(project, |local| {
        let running = local.nodes.entry(node.into()).or_default();
        running.follow(opened.session, opened.is_new);
    })
    .map(drop)
}

/// Notes that an agent's conversation has gone on, so that its summary is owed. Returns what Claude is to
/// read with its prompt, which is nothing yet.
pub fn note_turn(project: &Path, node: &str, turn: Turn) -> Result<Option<String>> {
    Local::update(project, |local| {
        let running = local.nodes.entry(node.into()).or_default();
        match turn.is_start {
            true => running.begin_turn(turn.session),
            false => running.end_turn(&turn.session),
        }
    })?;
    Ok(None)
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
