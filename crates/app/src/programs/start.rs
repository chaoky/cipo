//! What to run for a node.

use super::View;
use crate::Config;
use claude::{Agent, Conversation};
use rex::{Program, Spawn, Theme};
use teia_core::Node;

/// `conversation` is the agent's. A terminal has none.
pub fn spawn(
    config: &Config,
    theme: Theme,
    view: &View,
    conversation: Option<&Conversation>,
) -> Spawn {
    let own = match conversation {
        Some(conversation) => agent(config, &view.node, conversation),
        None => shell(&config.shell),
    };
    Spawn {
        label: view.node.title.clone(),
        program: config.stand_in.clone().map_or(own, Program::Direct),
        cwd: view.dir.clone(),
        size: Some(view.size),
        theme: Some(theme),
        ..Default::default()
    }
}

fn agent(config: &Config, node: &Node, conversation: &Conversation) -> Program {
    let agent = Agent {
        node: &node.id,
        title: &node.title,
        project: &config.project,
        teia: &config.teia,
        conversation,
    };
    Program::InShell(agent.command())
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
