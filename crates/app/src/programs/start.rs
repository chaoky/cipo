//! What to run for a node.

use super::View;
use crate::Config;
use claude::{Agent, Conversation};
use rex::{Program, Spawn, Theme};
use teia_core::{Kind, Node};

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
        typed: start_command(&view.node).into(),
        size: Some(view.size),
        theme: Some(theme),
        ..Default::default()
    }
}

/// The text to give a new agent. An old one goes on where it was.
pub fn brief(node: &Node, conversation: Option<&Conversation>) -> Option<String> {
    let is_new = matches!(conversation, Some(Conversation::New(_)));
    (is_new && !node.body.is_empty()).then(|| node.body.clone())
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
/// own session, with the start command typed into it. They leave that out when TMUX is set. Rex
/// removes it from the environment, so `env` sets it after Rex. While it's empty, tmux itself still
/// works.
fn shell(shell: &str) -> Program {
    Program::Direct(
        ["/usr/bin/env", "TMUX=", shell, "-l"]
            .map(Into::into)
            .into(),
    )
}

/// Only the first line, because a line break would run it.
fn start_command(node: &Node) -> &str {
    match node.kind {
        Kind::Terminal => node.body.lines().next().unwrap_or_default(),
        Kind::Agent | Kind::Note => "",
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn node(kind: &str, body: &str) -> Node {
        let header = format!("id = \"a\"\nkind = \"{kind}\"\ntitle = \"A\"");
        Node::parse(&format!("+++\n{header}\n+++\n{body}")).unwrap()
    }

    #[test]
    fn only_a_new_agent_gets_its_brief() {
        let (new, old) = (Conversation::New("1".into()), Conversation::Old("1".into()));
        let agent = node("agent", "Fix it\nplease");
        assert_eq!(brief(&agent, Some(&new)).as_deref(), Some("Fix it\nplease"));
        assert_eq!(brief(&agent, Some(&old)), None);
        assert_eq!(brief(&node("agent", ""), Some(&new)), None);
    }

    #[test]
    fn only_the_first_line_of_a_command_is_typed() {
        assert_eq!(start_command(&node("terminal", "ls\nrm x")), "ls");
        assert_eq!(start_command(&node("agent", "Fix it")), "");
    }

    #[test]
    fn a_shell_stays_out_of_tmux() {
        let Program::Direct(command) = shell("/bin/fish") else {
            panic!("another shell would run it, and that one could join tmux");
        };
        assert_eq!(command, ["/usr/bin/env", "TMUX=", "/bin/fish", "-l"]);
    }
}
