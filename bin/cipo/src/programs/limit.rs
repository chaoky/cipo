//! Helps to keep the number of agents that work at the same time within the user's limit. An agent
//! starts to work when it gets a message, so that's when this is asked. What the user types is never
//! held back, so there can still be more.

use super::{ProgramActivity, SESSION, from_saved};
use crate::Config;
use anyhow::Result;
use cipo_core::{Kind, LocalRunningState, Node, Project, session_name};
use rex_client::Client;
use std::{
    collections::BTreeSet,
    time::{Duration, SystemTime, UNIX_EPOCH},
};

/// How long a message may take to show up as work. Until then, its receiver counts as working, so
/// that many messages sent at once can't all slip through.
const PENDING: Duration = Duration::from_secs(10);

/// Whether a message may go to the session with this name. If not, says why.
pub async fn check_message(config: &Config, name: &str) -> Result<Result<(), String>> {
    let project = Project::load(&config.project)?;
    let limit = project.settings.max_working_agents;
    let Some(receiver) = agent_named(&project, name) else {
        return Ok(Ok(()));
    };
    let working = working(config).await?;
    let mut admitted = false;
    LocalRunningState::update(&config.project, |local| {
        admitted = admit(local, &working, &receiver, now(), limit);
    })?;
    Ok(admitted.then_some(()).ok_or_else(|| {
        format!(
            "Not sent. The user's limit is {limit} working agents, and it's reached. Send it again \
             when one of them is done. If it can't wait, tell the user, who can still ask \
             \"{name}\" directly."
        )
    }))
}

/// `SendMessage` also takes a name with a reference behind it, as in `Checkout [4e194b]`.
fn agent_named(project: &Project, name: &str) -> Option<String> {
    let bare = name.rsplit_once(" [").map_or(name, |(bare, _)| bare);
    let mut agents = project.nodes.iter().filter(|n| n.kind == Kind::Agent);
    let named = |node: &&Node| {
        let own = session_name(project, node);
        own == name || own == bare
    };
    agents.find(named).map(|node| node.id.clone())
}

/// The agents that are at work now. Idle ones and those that wait for the user aren't.
async fn working(config: &Config) -> Result<BTreeSet<String>> {
    let local = LocalRunningState::load(&config.project)?;
    let (client, _events) = Client::connect(&config.socket).await?;
    let session = client.open_session(SESSION).await?;
    let mut working = BTreeSet::new();
    if local.rex_server_id != session.server {
        return Ok(working);
    }
    for (node, running) in &local.nodes {
        let (Some(terminal), Some(_)) = (&running.terminal, &running.claude_session) else {
            continue;
        };
        let block = from_saved(terminal);
        // One that was closed a moment ago has no answer, and does no work.
        if let Ok((status, activity)) =
            tokio::try_join!(client.status(&block), client.activity(&block))
            && matches!(
                ProgramActivity::from(status, activity, true),
                ProgramActivity::Working(_)
            )
        {
            working.insert(node.clone());
        }
    }
    Ok(working)
}

/// Notes the message if there's room for its receiver, which a working one already has.
fn admit(
    local: &mut LocalRunningState,
    working: &BTreeSet<String>,
    receiver: &str,
    now: u64,
    limit: usize,
) -> bool {
    let pending = local
        .nodes
        .iter()
        .filter(|(_, running)| {
            running
                .messaged
                .is_some_and(|then| now.abs_diff(then) < PENDING.as_secs())
        })
        .map(|(node, _)| node);
    let busy: BTreeSet<_> = working.iter().chain(pending).collect();
    let admitted = busy.len() < limit || busy.contains(&receiver.to_owned());
    if admitted {
        local.nodes.entry(receiver.into()).or_default().messaged = Some(now);
    }
    admitted
}

fn now() -> u64 {
    let since = SystemTime::now().duration_since(UNIX_EPOCH);
    since.unwrap_or_default().as_secs()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_work_counts_and_so_does_a_message_on_its_way() {
        let mut local = LocalRunningState::default();
        let working = ["a".to_owned()].into();
        assert!(admit(&mut local, &working, "b", 100, 2));
        assert!(!admit(&mut local, &working, "c", 100, 2), "b has its place");
        assert!(admit(&mut local, &working, "a", 100, 2), "at work already");
        assert!(admit(&mut local, &working, "b", 100, 2));
        // By then b would be working if it had anything to do.
        assert!(admit(&mut local, &working, "c", 110, 2));
    }

    #[test]
    fn a_message_finds_its_agent_by_the_session_name() {
        let shop =
            std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../examples/bike-shop");
        let mut project = Project::load(&shop).unwrap();
        let agent = project
            .nodes
            .iter()
            .find(|n| n.kind == Kind::Agent)
            .unwrap()
            .clone();
        assert_eq!(agent_named(&project, &agent.title), Some(agent.id.clone()));
        let mut twin = agent.clone();
        twin.id = "twin".into();
        project.nodes.push(twin);
        let own = format!("{} ({})", agent.title, agent.id);
        assert_eq!(agent_named(&project, &own), Some(agent.id.clone()));
        let other = format!("{} (twin) [4e194b]", agent.title);
        assert_eq!(agent_named(&project, &other), Some("twin".into()));
        assert_eq!(
            agent_named(&project, &agent.title),
            None,
            "it could be either"
        );
    }
}
