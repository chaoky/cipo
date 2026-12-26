//! Starts an agent without the window, for `cipo mcp`. Rex keeps it running.

use super::{
    SESSION,
    start::{StartRequest, start},
};
use crate::Config;
use anyhow::{Context, Result, bail};
use cipo_core::{
    Actor, Command, Edit, LocalRunningState, NameSync, ProgramStatuses, Project, session_name,
    store, sync_names, title_in,
};
use harness_client::OpenedConversation;
use mcp_tools_server::{Readiness, Started};
use rex_client::{Activity, Block, Client, Event, Events, Status};
use std::{
    path::{Path, PathBuf},
    time::Duration,
};

/// Claude Code takes a few seconds to start.
const PATIENCE: Duration = Duration::from_secs(30);

/// Starts it, or finds it on. Returns once the agent can take messages, or needs the user first.
pub async fn start_agent(config: &Config, id: &str) -> Result<Started> {
    let (client, mut events) = Client::connect(&config.socket).await?;
    let session = client.open_session(SESSION).await?;
    let on = start(config, &client, &session, StartRequest::new(id)).await?;
    let name = Project::load(&config.project).map_or_else(
        |_| on.node.title.clone(),
        |project| session_name(&project, &on.node),
    );
    let answer = first_answer(&client, &mut events, &on.block);
    Ok(Started {
        name,
        session: on.claude_session.unwrap_or_default(),
        readiness: tokio::time::timeout(PATIENCE, answer)
            .await
            .unwrap_or(Ok(Readiness::Starting))?,
    })
}

/// Remembers which conversation an agent is in now, so that opening it later goes on with that one, and where
/// that takes messages.
pub fn follow_session(
    project: &Path,
    node: &str,
    opened: OpenedConversation,
    socket: Option<PathBuf>,
) -> Result<()> {
    LocalRunningState::update(project, |local| {
        let running = local.nodes.entry(node.into()).or_default();
        running.follow(opened.session, opened.is_new);
        running.socket = socket;
    })
    .map(drop)
}

/// Notes that something was said in an agent's conversation, so it's the one that's open, and its transcript is
/// worth something.
pub fn note_turn(project: &Path, node: &str, session: String) -> Result<()> {
    LocalRunningState::update(project, |local| {
        let running = local.nodes.entry(node.into()).or_default();
        running.follow(session, false);
        running.unused = false;
        // A message is a node's first use, so a pin from `New node` has done its job.
        local.used(node);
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

/// Gives the node and its Claude Code session the same name, from a hook. `told` is the session's name now.
/// Returns the name that Claude Code is to take, if it's to change. If both sides changed it, the node's wins.
pub fn agree_on_name(project: &Path, node: &str, told: Option<&str>) -> Result<Option<String>> {
    let nodes = Project::load(project)?;
    let Some(it) = nodes.get(node) else {
        return Ok(None);
    };
    let local = LocalRunningState::load(project)?;
    let agreed = local
        .nodes
        .get(node)
        .and_then(|running| running.agreed_name.as_deref());
    let own = session_name(&nodes, it);
    let (name, tell) = match sync_names(&own, told, agreed) {
        NameSync::Same => (own, None),
        NameSync::ToClaude(own) => (own.clone(), Some(own)),
        NameSync::ToCipo(name) => {
            let name = title_in(&name, it).to_owned();
            let rename = Edit {
                node: node.into(),
                seen: it.version(),
                title: Some(name.clone()),
                text: None,
                dir: None,
            };
            let actor = Actor::Agent(node.into());
            store::change(
                project,
                Command::Edit(rename),
                &actor,
                &ProgramStatuses::new(),
            )??;
            (name, None)
        }
    };
    LocalRunningState::update(project, |local| {
        local.nodes.entry(node.into()).or_default().agreed_name = Some(name);
    })?;
    Ok(tell)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_rename_on_either_side_reaches_the_other() {
        let folder = tempfile::tempdir().unwrap();
        let nodes = folder.path().join(".cipo/nodes");
        std::fs::create_dir_all(&nodes).unwrap();
        let agent = "+++\nkind = \"agent\"\ntitle = \"Pay\"\n+++\n";
        std::fs::write(nodes.join("a.md"), agent).unwrap();
        let project = folder.path();
        let title = || {
            Project::load(project)
                .unwrap()
                .get("a")
                .unwrap()
                .title
                .clone()
        };

        // Claude Code first hears the node's title, then only when it changes.
        assert_eq!(
            agree_on_name(project, "a", None).unwrap(),
            Some("Pay".into())
        );
        assert_eq!(agree_on_name(project, "a", Some("Pay")).unwrap(), None);
        // /rename in Claude Code.
        assert_eq!(agree_on_name(project, "a", Some("Payments")).unwrap(), None);
        assert_eq!(title(), "Payments");
        // Renamed in the window, while Claude Code still has the old name.
        let local = LocalRunningState::load(project).unwrap();
        assert_eq!(local.nodes["a"].agreed_name.as_deref(), Some("Payments"));
        let file = nodes.join("a.md");
        let text = std::fs::read_to_string(&file)
            .unwrap()
            .replace("Payments", "Card");
        std::fs::write(&file, text).unwrap();
        assert_eq!(
            agree_on_name(project, "a", Some("Payments")).unwrap(),
            Some("Card".into())
        );
        assert_eq!(title(), "Card");
    }
}
