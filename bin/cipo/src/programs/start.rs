//! Starts the program of a node, for the window and for Claude alike.

use super::{
    SESSION,
    close::{close_noted, note_started},
    from_saved, to_saved,
};
use crate::Config;
use anyhow::{Context, Result, bail, ensure};
use cipo_core::{
    ConversationState, Kind, LoadedProject, LocalRunningState, Node, NodeRunState, Project,
    Refusal, RexTerminalAddress, conversation_state,
    locks::{NodeProgramLock, try_lock_node_program},
    session_name,
    store::{self, Started},
    write_local,
};
use harness_client::{AgentLaunch, Conversation};
use rex_client::{Activity, Block, Client, ProgramToRun, Session, Size, SpawnRequest, Theme};
use std::{
    path::{Path, PathBuf},
    time::{Duration, Instant},
};

/// How long somebody else may take to start or close the same node.
const PATIENCE: Duration = Duration::from_secs(10);

/// What to start.
pub(super) struct StartRequest<'a> {
    pub id: &'a str,
    /// The node and its folder as they were last read, for when its file can't be read now.
    pub known: Option<(&'a Node, &'a Path)>,
    pub size: Option<Size>,
    pub theme: Option<Theme>,
}

impl<'a> StartRequest<'a> {
    pub(super) fn new(id: &'a str) -> Self {
        Self {
            id,
            known: None,
            size: None,
            theme: None,
        }
    }
}

/// A node's program, whoever started it.
pub(super) struct StartedProgram {
    pub node: Node,
    pub block: Block,
    pub claude_session: Option<String>,
}

/// Starts a node's program, unless it runs already. Two of them would write to the same conversation, so
/// only one at a time gets to decide that.
pub(super) async fn start(
    config: &Config,
    client: &Client,
    session: &Session,
    wanted: StartRequest<'_>,
) -> Result<StartedProgram> {
    let _held = hold_program(config, wanted.id).await?;
    let (node, dir, local) = find(config, &wanted)?;
    let saved = local.nodes.get(&node.id);
    let terminal = saved.and_then(|saved| saved.terminal.as_ref());
    let block = terminal
        .filter(|_| local.rex_server_id == session.server)
        .map(from_saved);
    if let Some(block) = &block
        && is_running(client, session, block).await?
    {
        return Ok(StartedProgram {
            claude_session: saved.and_then(|saved| saved.claude_session.clone()),
            block: block.clone(),
            node,
        });
    }
    // First what can be refused, so that the last screen stays.
    let conversation = conversation(config, &node, saved)?;
    let spawn = SpawnRequest {
        size: wanted.size,
        theme: wanted.theme,
        ..spawn(config, &node, folder(&node, dir)?, conversation.as_ref())?
    };
    if let Some(ended) = block {
        let _ = client.close(&ended).await;
    }
    close_what_is_left(config, client, session, terminal).await?;
    forget_program(config, &node.id)?;
    let is_new = matches!(conversation, Some(Conversation::New(_)));
    let claude_session = conversation.map(|conversation| conversation.id().to_owned());
    let block = client.spawn(session, &spawn).await?;
    let started = Started {
        terminal: to_saved(&block),
        claude_session: claude_session.clone(),
        is_new,
    };
    note_started(config, client, session, &node.id, started).await?;
    Ok(StartedProgram {
        node,
        block,
        claude_session,
    })
}

async fn is_running(client: &Client, session: &Session, block: &Block) -> Result<bool> {
    let is_there = client.blocks(session).await?.contains(block);
    Ok(is_there && client.activity(block).await? != Activity::Ended)
}

/// For a tool of Claude's. The user sees it once they open it.
pub async fn start_terminal(config: &Config, id: &str) -> Result<()> {
    let (client, _events) = Client::connect(&config.socket).await?;
    let session = client.open_session(SESSION).await?;
    start(config, &client, &session, StartRequest::new(id))
        .await
        .map(drop)
}

/// Whoever has this is the only one who starts or closes the node's program.
pub(super) async fn hold_program(config: &Config, id: &str) -> Result<NodeProgramLock> {
    let since = Instant::now();
    loop {
        if let Some(held) = try_lock_node_program(&config.project, id)? {
            return Ok(held);
        }
        if since.elapsed() >= PATIENCE {
            bail!(who_is_busy(
                Project::load(&config.project).ok().as_ref(),
                id
            ));
        }
        tokio::time::sleep(Duration::from_millis(50)).await;
    }
}

fn who_is_busy(project: Option<&Project>, id: &str) -> String {
    let node = project.and_then(|project| project.get(id));
    let title = node.map_or(id, |node| &node.title);
    format!("another Cipó is starting or closing \"{title}\"")
}

/// The node as it is now, and makes sure that its terminal isn't about to be closed.
fn find(config: &Config, wanted: &StartRequest) -> Result<(Node, PathBuf, LocalRunningState)> {
    match store::settle(&config.project) {
        Ok(LoadedProject { project, local, .. }) => match (project.find(wanted.id), wanted.known) {
            (Ok(node), _) if project.archived(&node.id).is_some() => {
                let title = node.title.clone();
                bail!(Refusal::Archived { title })
            }
            (Ok(node), _) => Ok((node.clone(), project.dir_of(node), local)),
            (Err(Refusal::Broken(_)), Some((node, dir))) => Ok((node.clone(), dir.into(), local)),
            (Err(Refusal::NoNode(_)), _) => bail!("it was deleted"),
            (Err(broken), _) => bail!(broken),
        },
        // While the nodes can't be read, nobody closes anything.
        Err(error) => {
            let (node, dir) = wanted.known.ok_or(error)?;
            Ok((
                node.clone(),
                dir.to_owned(),
                LocalRunningState::load(&config.project)?,
            ))
        }
    }
}

/// Never a new one in place of one that's gone.
fn conversation(
    config: &Config,
    node: &Node,
    saved: Option<&NodeRunState>,
) -> Result<Option<Conversation>> {
    match node.kind {
        Kind::Agent => {}
        Kind::Terminal => return Ok(None),
        Kind::Note => bail!(Refusal::NothingToStart),
    }
    let id = saved.and_then(|saved| saved.claude_session.as_ref());
    let has_transcript = id.is_some_and(|id| {
        config
            .harness
            .transcript_ids(&config.harness_folder)
            .contains(id)
    });
    if let Some(from) = saved.and_then(|saved| saved.fork_of.clone())
        && !has_transcript
    {
        let id = id
            .cloned()
            .unwrap_or_else(|| Conversation::fresh().id().to_owned());
        return Ok(Some(Conversation::Fork { from, id }));
    }
    let title = node.title.clone();
    match (conversation_state(node, saved, has_transcript), id) {
        (ConversationState::Here, Some(id)) => Ok(Some(Conversation::Old(id.clone()))),
        (ConversationState::Here | ConversationState::New, _) => Ok(Some(Conversation::fresh())),
        (ConversationState::Expired, _) => bail!(Refusal::Expired { title }),
        (ConversationState::Elsewhere, _) => bail!(Refusal::Elsewhere { title }),
    }
}

/// Rex would start the program in the home folder instead, without a word.
fn folder(node: &Node, dir: PathBuf) -> Result<PathBuf> {
    ensure!(
        dir.is_dir(),
        "there is no folder {}",
        node.dir
            .clone()
            .unwrap_or_else(|| dir.display().to_string())
    );
    Ok(dir)
}

/// The last program of this node may be among them, if it couldn't be closed when it went to sleep. Then
/// nothing starts, or the conversation would have two. Another node's is only tried: it isn't in the way, and
/// the window tells about it.
async fn close_what_is_left(
    config: &Config,
    client: &Client,
    session: &Session,
    own: Option<&RexTerminalAddress>,
) -> Result<()> {
    for terminal in LocalRunningState::load(&config.project)?.closing {
        let closed = close_noted(config, client, session, &terminal).await;
        if own == Some(&terminal) {
            closed.context("an older terminal is still open")?;
        }
    }
    Ok(())
}

/// Before the new one starts, because its hook can note the new socket at any time after that.
fn forget_program(config: &Config, id: &str) -> Result<()> {
    LocalRunningState::update(&config.project, |local| {
        if let Some(running) = local.nodes.get_mut(id) {
            running.lose_program();
        }
    })
    .map(drop)
}

/// `conversation` is the agent's. A terminal has none.
fn spawn(
    config: &Config,
    node: &Node,
    dir: PathBuf,
    conversation: Option<&Conversation>,
) -> Result<SpawnRequest> {
    let (own, env) = match conversation {
        Some(conversation) => agent(config, node, conversation)?,
        None => (shell(&config.shell), vec![]),
    };
    Ok(SpawnRequest {
        label: node.title.clone(),
        program: config.stand_in.clone().map_or(own, ProgramToRun::Direct),
        cwd: dir,
        env,
        ..Default::default()
    })
}

type Env = Vec<(String, String)>;

fn agent(config: &Config, node: &Node, conversation: &Conversation) -> Result<(ProgramToRun, Env)> {
    let folder = config.harness.setup_folder();
    for file in config.harness.setup_files(&config.cipo) {
        write_local(
            &config.project,
            &format!("{folder}/{}", file.path),
            &file.text,
        )?;
    }
    // The project may not be readable now. Then the title will do until the next start.
    let name = Project::load(&config.project).map_or_else(
        |_| node.title.clone(),
        |project| session_name(&project, node),
    );
    let agent = AgentLaunch {
        node: &node.id,
        title: &name,
        project: &config.project,
        cipo: &config.cipo,
        socket: &config.socket,
        setup: &config.setup(),
        conversation,
    };
    let command = config.harness.command(&agent);
    Ok((ProgramToRun::InShell(command), agent.env()))
}

/// Many shells join a running tmux as they start, and then every terminal here would show the user's
/// own session. They leave that out when TMUX is set. Rex removes it from the environment, so `env`
/// sets it after Rex. While it's empty, tmux itself still works.
fn shell(shell: &str) -> ProgramToRun {
    ProgramToRun::Direct(
        ["/usr/bin/env", "TMUX=", shell, "-l"]
            .map(Into::into)
            .into(),
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_busy_node_is_named() {
        let shop = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../examples/bike-shop");
        let shop = Project::load(&shop).unwrap();
        let busy = "another Cipó is starting or closing";
        assert_eq!(
            who_is_busy(Some(&shop), "pay"),
            format!("{busy} \"Checkout\"")
        );
        assert_eq!(who_is_busy(None, "pay"), format!("{busy} \"pay\""));
    }

    #[test]
    fn a_shell_stays_out_of_tmux() {
        let ProgramToRun::Direct(command) = shell("/bin/fish") else {
            panic!("another shell would run it, and that one could join tmux");
        };
        assert_eq!(command, ["/usr/bin/env", "TMUX=", "/bin/fish", "-l"]);
    }
}
