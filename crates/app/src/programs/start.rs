//! Starts the program of a node, for the window and for Claude alike.

use super::{
    SESSION,
    close::{close_noted, note_started},
    from_saved,
    replay::COMMAND as REPLAY,
    scrollback::save_first,
    to_saved,
};
use crate::{Config, config::PLUGIN};
use anyhow::{Context, Result, bail, ensure};
use claude::{Agent, Conversation};
use rex::{Activity, Block, Client, Program, Session, Size, Spawn, Theme};
use std::{
    path::{Path, PathBuf},
    time::{Duration, Instant},
};
use teia_core::{
    Kind, Loaded, Local, Node, Project, Refusal, Running, Talk,
    locks::{Held, Task, try_hold},
    output,
    store::{self, Started},
    talk, write_local,
};

/// How long somebody else may take to start or close the same node.
const PATIENCE: Duration = Duration::from_secs(10);

/// What to start.
pub struct Wanted<'a> {
    pub id: &'a str,
    /// The node and its folder as they were last read, for when its file can't be read now.
    pub known: Option<(&'a Node, &'a Path)>,
    pub size: Option<Size>,
    pub theme: Option<Theme>,
}

impl<'a> Wanted<'a> {
    pub fn new(id: &'a str) -> Self {
        Self {
            id,
            known: None,
            size: None,
            theme: None,
        }
    }
}

/// A node's program, whoever started it.
pub struct On {
    pub node: Node,
    pub block: Block,
    pub claude_session: Option<String>,
}

/// Starts a node's program, unless it runs already. Two of them would write to the same conversation, so
/// only one at a time gets to decide that.
pub async fn start(
    config: &Config,
    client: &Client,
    session: &Session,
    wanted: Wanted<'_>,
) -> Result<On> {
    let _held = hold_program(config, wanted.id).await?;
    let (node, dir, local) = find(config, &wanted)?;
    let saved = local.nodes.get(&node.id);
    let terminal = saved.and_then(|saved| saved.terminal.as_ref());
    let block = terminal
        .filter(|_| local.rex == session.server)
        .map(from_saved);
    if let Some(block) = &block
        && is_running(client, session, block).await?
    {
        return Ok(On {
            claude_session: saved.and_then(|saved| saved.claude_session.clone()),
            block: block.clone(),
            node,
        });
    }
    // First what can be refused, so that the last screen stays.
    let conversation = conversation(config, &node, saved)?;
    let dir = folder(&node, dir)?;
    if block.is_some() {
        // It has ended, and without a way to start it again the user would be stuck. The file still has what
        // was saved before, and the new terminal is saved too, so the bar says it if that can't work.
        let _ = save_first(config, client, session, &node.id).await;
    }
    let spawn = Spawn {
        size: wanted.size,
        theme: wanted.theme,
        ..spawn(config, &node, dir, conversation.as_ref())?
    };
    if let Some(ended) = block {
        let _ = client.close(&ended).await;
    }
    close_what_is_left(config, client, session).await?;
    let is_new = matches!(conversation, Some(Conversation::New(_)));
    let claude_session = conversation.map(|conversation| conversation.id().to_owned());
    let block = client.spawn(session, &spawn).await?;
    let started = Started {
        terminal: to_saved(&block),
        claude_session: claude_session.clone(),
        is_new,
    };
    note_started(config, client, session, &node.id, started).await?;
    Ok(On {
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
    start(config, &client, &session, Wanted::new(id))
        .await
        .map(drop)
}

/// Whoever has this is the only one who starts or closes the node's program.
pub async fn hold_program(config: &Config, id: &str) -> Result<Held> {
    let since = Instant::now();
    loop {
        if let Some(held) = try_hold(&config.project, id, Task::Program)? {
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
    format!("another teia is starting or closing \"{title}\"")
}

/// The node as it is now, and makes sure that its terminal isn't about to be closed.
fn find(config: &Config, wanted: &Wanted) -> Result<(Node, PathBuf, Local)> {
    match store::settle(&config.project) {
        Ok(Loaded { project, local, .. }) => {
            let node = project.get(wanted.id).context("it was deleted")?;
            Ok((node.clone(), project.dir_of(node), local))
        }
        // While the nodes can't be read, nobody closes anything.
        Err(error) => {
            let (node, dir) = wanted.known.ok_or(error)?;
            Ok((node.clone(), dir.to_owned(), Local::load(&config.project)?))
        }
    }
}

/// Never a new one in place of one that's gone.
fn conversation(
    config: &Config,
    node: &Node,
    saved: Option<&Running>,
) -> Result<Option<Conversation>> {
    match node.kind {
        Kind::Agent => {}
        Kind::Terminal => return Ok(None),
        Kind::Note => bail!(Refusal::NothingToStart),
    }
    let id = saved.and_then(|saved| saved.claude_session.as_ref());
    let has_transcript =
        id.is_some_and(|id| claude::transcripts(&config.claude_folder).contains(id));
    let title = node.title.clone();
    match (talk(node, saved, has_transcript), id) {
        (Talk::Here, Some(id)) => Ok(Some(Conversation::Old(id.clone()))),
        (Talk::Here | Talk::New, _) => Ok(Some(Conversation::fresh())),
        (Talk::Expired, _) => bail!(Refusal::Expired { title }),
        (Talk::Elsewhere, _) => bail!(Refusal::Elsewhere { title }),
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
    ensure!(
        dir.to_str().is_some(),
        "Rex can't start anything in {}, because its name isn't UTF-8",
        dir.display()
    );
    Ok(dir)
}

/// The last program of this node may be among them, if it couldn't be closed when it went to sleep.
async fn close_what_is_left(config: &Config, client: &Client, session: &Session) -> Result<()> {
    for terminal in Local::load(&config.project)?.closing {
        close_noted(config, client, session, &terminal)
            .await
            .context("an older terminal is still open")?;
    }
    Ok(())
}

/// `conversation` is the agent's. A terminal has none.
fn spawn(
    config: &Config,
    node: &Node,
    dir: PathBuf,
    conversation: Option<&Conversation>,
) -> Result<Spawn> {
    let (program, env) = match conversation {
        Some(conversation) => {
            let (own, env) = agent(config, node, conversation)?;
            let stand_in = config.stand_in.clone().map(Program::Direct);
            (stand_in.unwrap_or(own), env)
        }
        None => (terminal(config, &node.id), vec![]),
    };
    Ok(Spawn {
        label: node.title.clone(),
        program,
        cwd: dir,
        env,
        ..Default::default()
    })
}

type Env = Vec<(String, String)>;

fn agent(config: &Config, node: &Node, conversation: &Conversation) -> Result<(Program, Env)> {
    for (name, text) in claude::plugin(&config.teia) {
        write_local(&config.project, &format!("{PLUGIN}/{name}"), &text)?;
    }
    let agent = Agent {
        node: &node.id,
        title: &node.title,
        project: &config.project,
        teia: &config.teia,
        socket: &config.socket,
        plugin: &config.plugin(),
        conversation,
    };
    Ok((Program::InShell(agent.command()), agent.env()))
}

/// If something was saved, the shell starts below that.
fn terminal(config: &Config, id: &str) -> Program {
    let own = || vec![config.shell.clone(), "-l".into()];
    let command = config.stand_in.clone().unwrap_or_else(own);
    // Where this can't be noted, nothing can be saved either, so the file is safe all the same.
    let replays = output::begin_replay(&config.project, id);
    let replays = replays.unwrap_or_else(|_| output::exists(&config.project, id));
    // The shell matters more than what comes before it. The note stays then, and keeps the file as it is.
    match replay(config, id).filter(|_| replays) {
        Some(replay) => shell([replay, command].concat()),
        None => shell(command),
    }
}

/// What prints the saved output, and becomes the program that follows. `None` if that can't work: teia was
/// removed since it started, or Rex, which takes only UTF-8, can't be told a path.
fn replay(config: &Config, id: &str) -> Option<Vec<String>> {
    let teia = config.teia.to_str().filter(|_| config.teia.is_file())?;
    let project = config.project.to_str()?;
    Some([teia, REPLAY, project, id, "--"].map(Into::into).into())
}

/// Many shells join a running tmux as they start, and then every terminal here would show the user's
/// own session. They leave that out when TMUX is set. Rex removes it from the environment, so `env`
/// sets it after Rex. While it's empty, tmux itself still works.
fn shell(command: Vec<String>) -> Program {
    let env = ["/usr/bin/env", "TMUX="].map(Into::into);
    Program::Direct(env.into_iter().chain(command).collect())
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::{ffi::OsStr, os::unix::ffi::OsStrExt};

    #[test]
    fn a_busy_node_is_named() {
        let shop = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../examples/bike-shop");
        let shop = Project::load(&shop).unwrap();
        let busy = "another teia is starting or closing";
        assert_eq!(
            who_is_busy(Some(&shop), "pay"),
            format!("{busy} \"Checkout\"")
        );
        assert_eq!(who_is_busy(None, "pay"), format!("{busy} \"pay\""));
    }

    #[test]
    fn a_folder_that_rex_cannot_be_told_is_refused() {
        let root = tempfile::tempdir().unwrap();
        let odd = root.path().join(OsStr::from_bytes(b"caf\xe9"));
        std::fs::create_dir(&odd).unwrap();
        let shop = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../examples/bike-shop");
        let shop = Project::load(&shop).unwrap();
        let error = folder(shop.get("dev").unwrap(), odd.clone()).unwrap_err();
        assert!(error.to_string().contains("isn't UTF-8"), "{error}");
        let config = Config::new(odd).unwrap();
        assert!(config.teia.is_file() && replay(&config, "dev").is_none());
    }

    #[test]
    fn a_shell_stays_out_of_tmux() {
        let Program::Direct(command) = shell(vec!["/bin/fish".into(), "-l".into()]) else {
            panic!("another shell would run it, and that one could join tmux");
        };
        assert_eq!(command, ["/usr/bin/env", "TMUX=", "/bin/fish", "-l"]);
    }
}
