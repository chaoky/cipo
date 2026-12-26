//! How Cipó runs the program behind an agent, a harness such as Claude Code, and talks with it. Callers say
//! which [`Harness`] and get texts back: the command that starts it, the files its hooks need, what those hooks
//! were told, and what its screen shows. What each harness wants stays in its own module.
//!
//! Only builds and reads texts. Claude Code is the only harness so far.

mod claude_code;
mod recap;

pub use recap::RECAP_PROMPT;

use std::{
    collections::BTreeSet,
    path::{Path, PathBuf},
};

/// Environment variables that tell `cipo mcp` and the hooks which project and node they're for.
pub const PROJECT_ENV_VAR: &str = "CIPO_PROJECT";
pub const NODE_ENV_VAR: &str = "CIPO_NODE";
/// Where Rex listens, if not in its usual place.
pub const REX_SOCKET_ENV_VAR: &str = "CIPO_REX_SOCKET";

/// The subcommand of `cipo` that a hook runs as a conversation starts.
pub const SESSION_COMMAND: &str = "session";
/// The one that notes that something was said in a conversation.
pub const TURN_COMMAND: &str = "turn";
/// The one that's asked before an agent sends a message.
pub const MESSAGE_COMMAND: &str = "message";

/// A program that an agent runs in.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Harness {
    #[default]
    ClaudeCode,
}

/// Everything needed to start an agent.
pub struct AgentLaunch<'a> {
    pub node: &'a str,
    pub title: &'a str,
    pub project: &'a Path,
    /// The `cipo` program, which is also the MCP server.
    pub cipo: &'a Path,
    /// Where Rex listens, so that the MCP server can start agents too.
    pub socket: &'a Path,
    /// The folder with the harness's [`Harness::setup_files`] in it.
    pub setup: &'a Path,
    pub conversation: &'a Conversation,
}

/// The harness's own ID for a conversation.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Conversation {
    New(String),
    Old(String),
    /// A copy of the conversation `from`, with an ID of its own.
    Fork {
        from: String,
        id: String,
    },
}

/// A file that the harness reads as it starts, by its place in [`AgentLaunch::setup`].
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SetupFile {
    pub path: &'static str,
    pub text: String,
}

/// The hook that's answering: the one run by `cipo session` or by `cipo turn`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Hook {
    Session,
    Turn,
}

/// A conversation that has just been opened, from what the harness tells a hook.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct OpenedConversation {
    pub session: String,
    /// It was just made, also by `/clear`, so nothing was said there yet.
    pub is_new: bool,
}

impl Harness {
    /// What Rex runs, in a shell, to start or go on with the agent.
    pub fn command(self, agent: &AgentLaunch) -> Vec<String> {
        match self {
            Self::ClaudeCode => claude_code::command(agent),
        }
    }

    /// The name of the folder for [`Self::setup_files`], among the files for this computer.
    pub fn setup_folder(self) -> &'static str {
        match self {
            Self::ClaudeCode => claude_code::SETUP_FOLDER,
        }
    }

    /// Files whose hooks run `cipo session` when a conversation starts, `cipo turn` when it gets a prompt, and
    /// `cipo message` before a message is sent.
    pub fn setup_files(self, cipo: &Path) -> Vec<SetupFile> {
        match self {
            Self::ClaudeCode => claude_code::setup_files(cipo),
        }
    }

    /// The conversation that `cipo session` was told about.
    pub fn opened(self, hook_input: &str) -> Option<OpenedConversation> {
        match self {
            Self::ClaudeCode => claude_code::opened(hook_input),
        }
    }

    /// The conversation that a hook is about.
    pub fn session_of(self, hook_input: &str) -> Option<String> {
        match self {
            Self::ClaudeCode => claude_code::session_of(hook_input),
        }
    }

    /// The session's name, as the user or the harness itself left it.
    pub fn title_of(self, hook_input: &str) -> Option<String> {
        match self {
            Self::ClaudeCode => claude_code::title_of(hook_input),
        }
    }

    /// What `hook` answers to give the session this name, as the user could rename it.
    pub fn renamed(self, hook: Hook, title: &str) -> String {
        match self {
            Self::ClaudeCode => claude_code::renamed(hook, title),
        }
    }

    /// The name that a message is about to go to, as `cipo message` is told.
    pub fn receiver_of(self, hook_input: &str) -> Option<String> {
        match self {
            Self::ClaudeCode => claude_code::receiver_of(hook_input),
        }
    }

    /// What `cipo message` answers to stop a message. The agent reads the reason.
    pub fn refusal(self, reason: &str) -> String {
        match self {
            Self::ClaudeCode => claude_code::refusal(reason),
        }
    }

    /// The environment variable that tells a hook where its agent takes messages.
    pub fn inbox_variable(self) -> &'static str {
        match self {
            Self::ClaudeCode => claude_code::INBOX,
        }
    }

    /// What to write to that socket so that the agent reads `text` as its next prompt.
    pub fn message_line(self, text: &str) -> String {
        match self {
            Self::ClaudeCode => claude_code::message_line(text),
        }
    }

    /// Whether the user has typed something in the agent's prompt and not sent it, from its screen as text
    /// with its escape codes.
    pub fn has_unsent_text(self, screen: &str) -> bool {
        match self {
            Self::ClaudeCode => claude_code::has_unsent_text(screen),
        }
    }

    /// Where the harness keeps what it knows, transcripts among them.
    pub fn data_folder(self) -> PathBuf {
        match self {
            Self::ClaudeCode => claude_code::data_folder(),
        }
    }

    /// The conversations in that folder that can go on.
    pub fn transcript_ids(self, folder: &Path) -> BTreeSet<String> {
        match self {
            Self::ClaudeCode => claude_code::transcript_ids(folder),
        }
    }
}

impl AgentLaunch<'_> {
    /// Which node this is, for the programs that the harness starts.
    pub fn env(&self) -> Vec<(String, String)> {
        [
            (PROJECT_ENV_VAR, self.project.to_string_lossy()),
            (NODE_ENV_VAR, self.node.into()),
            (REX_SOCKET_ENV_VAR, self.socket.to_string_lossy()),
        ]
        .map(|(name, value)| (name.into(), value.into_owned()))
        .into()
    }
}

impl Conversation {
    pub fn fresh() -> Self {
        Self::New(uuid::Uuid::new_v4().to_string())
    }

    pub fn id(&self) -> &str {
        match self {
            Self::New(id) | Self::Old(id) | Self::Fork { id, .. } => id,
        }
    }
}
