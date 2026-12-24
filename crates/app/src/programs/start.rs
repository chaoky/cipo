//! What to run for a node.

use crate::{Config, config::PLUGIN};
use anyhow::Result;
use claude::{Agent, Conversation};
use rex::{Program, Spawn};
use std::path::PathBuf;
use teia_core::{Node, write_local};

/// `conversation` is the agent's. A terminal has none.
pub fn spawn(
    config: &Config,
    node: &Node,
    dir: PathBuf,
    conversation: Option<&Conversation>,
) -> Result<Spawn> {
    let (own, env) = match conversation {
        Some(conversation) => agent(config, node, conversation)?,
        None => (shell(&config.shell), vec![]),
    };
    Ok(Spawn {
        label: node.title.clone(),
        program: config.stand_in.clone().map_or(own, Program::Direct),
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

/// Many shells join a running tmux as they start, and then every terminal here would show the user's
/// own session. They leave that out when TMUX is set. Rex removes it from the environment, so `env`
/// sets it after Rex. While it's empty, tmux itself still works.
fn shell(shell: &str) -> Program {
    Program::Direct(
        ["/usr/bin/env", "TMUX=", shell, "-l"]
            .map(Into::into)
            .into(),
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_shell_stays_out_of_tmux() {
        let Program::Direct(command) = shell("/bin/fish") else {
            panic!("another shell would run it, and that one could join tmux");
        };
        assert_eq!(command, ["/usr/bin/env", "TMUX=", "/bin/fish", "-l"]);
    }
}
