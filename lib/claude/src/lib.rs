//! How to start Claude Code for a node, and to talk with it. Only builds the texts for that.

mod recap;
mod screen;

pub use recap::{RECAP, message_line};
pub use screen::has_unsent_text;

use serde_json::{Value, json};
use std::{
    collections::{BTreeMap, BTreeSet},
    env, fs,
    path::{Path, PathBuf},
};

/// Environment variables that tell `cipo mcp` which project and node it's for.
pub const PROJECT: &str = "CIPO_PROJECT";
pub const NODE: &str = "CIPO_NODE";
/// Where Rex listens, if not in its usual place.
pub const SOCKET: &str = "CIPO_REX_SOCKET";

/// The subcommand of `cipo` that takes in what Claude Code says as a conversation starts.
pub const SESSION_COMMAND: &str = "session";
/// The one that notes that something was said in a conversation.
pub const TURN_COMMAND: &str = "turn";
/// The one that's asked before an agent sends a message.
pub const MESSAGE_COMMAND: &str = "message";
/// The environment variable that tells a hook where its Claude Code takes messages.
pub const INBOX: &str = "CLAUDE_CODE_MESSAGING_SOCKET";

/// Everything needed to start an agent.
pub struct Agent<'a> {
    pub node: &'a str,
    pub title: &'a str,
    pub project: &'a Path,
    /// The `cipo` program, which is also the MCP server.
    pub cipo: &'a Path,
    /// Where Rex listens, so that the MCP server can start agents too.
    pub socket: &'a Path,
    /// The folder with [`plugin`] in it.
    pub plugin: &'a Path,
    pub conversation: &'a Conversation,
}

/// Claude Code's own ID for a conversation.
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

impl Conversation {
    pub fn fresh() -> Self {
        Self::New(uuid::Uuid::new_v4().to_string())
    }

    pub fn id(&self) -> &str {
        match self {
            Self::New(id) | Self::Old(id) | Self::Fork { id, .. } => id,
        }
    }

    /// How Claude Code is told which conversation it is.
    fn options(&self) -> Vec<&str> {
        match self {
            Self::New(id) => vec!["--session-id", id],
            Self::Old(id) => vec!["--resume", id],
            Self::Fork { from, id } => vec!["--resume", from, "--fork-session", "--session-id", id],
        }
    }
}

impl Agent<'_> {
    pub fn command(&self) -> Vec<String> {
        let tools = self.tools();
        let plugin = self.plugin.to_string_lossy();
        let rest = [
            "--name",
            self.title,
            "--mcp-config",
            &tools,
            "--plugin-dir",
            &plugin,
        ];
        let options = self.conversation.options();
        let all = ["claude"].into_iter().chain(options).chain(rest);
        all.map(str::to_owned).collect()
    }

    /// Which node this is, for the programs that Claude Code starts.
    pub fn env(&self) -> Vec<(String, String)> {
        [
            (PROJECT, self.project.to_string_lossy()),
            (NODE, self.node.into()),
            (SOCKET, self.socket.to_string_lossy()),
        ]
        .map(|(name, value)| (name.into(), value.into_owned()))
        .into()
    }

    /// Tells Claude Code to start `cipo mcp` for this node, and to have its tools at hand without
    /// searching for them.
    fn tools(&self) -> String {
        let env: BTreeMap<_, _> = self.env().into_iter().collect();
        json!({ "mcpServers": { "cipo": {
            "command": self.cipo,
            "args": ["mcp"],
            "env": env,
            "alwaysLoad": true,
        }}})
        .to_string()
    }
}

/// The files of a Claude Code plugin, by their place in its folder. Its hooks run `cipo session` when a
/// conversation starts, as `/clear` does with another ID, `cipo turn` when it gets a prompt, and `cipo message`
/// before a message is sent.
///
/// A plugin, because the user's own `claude` may already be given a `--settings`.
pub fn plugin(cipo: &Path) -> [(&'static str, String); 2] {
    let cipo = quoted(&cipo.to_string_lossy());
    let run = |command| {
        let command = format!("{cipo} {command}");
        json!([{ "type": "command", "command": command, "timeout": 10 }])
    };
    let hooks = json!({ "hooks": {
        "SessionStart": [{ "hooks": run(SESSION_COMMAND) }],
        "UserPromptSubmit": [{ "hooks": run(TURN_COMMAND) }],
        "PreToolUse": [{ "matcher": "SendMessage", "hooks": run(MESSAGE_COMMAND) }],
    }});
    let about = json!({ "name": "cipo", "description": "Keeps Cipó's map up to date" });
    [
        (".claude-plugin/plugin.json", about.to_string()),
        ("hooks/hooks.json", hooks.to_string()),
    ]
}

/// As one word for a shell.
fn quoted(text: &str) -> String {
    format!("'{}'", text.replace('\'', r"'\''"))
}

/// A conversation that has just been opened, from what Claude Code tells a hook.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Opened {
    pub session: String,
    /// It was just made, also by `/clear`, so nothing was said there yet.
    pub is_new: bool,
}

pub fn opened(hook_input: &str) -> Option<Opened> {
    let input: Value = serde_json::from_str(hook_input).ok()?;
    Some(Opened {
        session: session_of(hook_input)?,
        is_new: input["source"] == "startup" || input["source"] == "clear",
    })
}

/// The conversation that a hook is about.
pub fn session_of(hook_input: &str) -> Option<String> {
    let input: Value = serde_json::from_str(hook_input).ok()?;
    Some(input["session_id"].as_str()?.to_owned())
}

/// The session's name, as `/rename` or Claude Code itself left it.
pub fn title_of(hook_input: &str) -> Option<String> {
    let input: Value = serde_json::from_str(hook_input).ok()?;
    Some(input["session_title"].as_str()?.to_owned())
}

/// A hook's answer that gives the session this name, as `/rename` would. `event` is the hook's own.
pub fn renamed(event: &str, title: &str) -> String {
    json!({ "hookSpecificOutput": {
        "hookEventName": event,
        "sessionTitle": title,
    }})
    .to_string()
}

/// The name that a message is about to go to, from the same.
pub fn receiver_of(hook_input: &str) -> Option<String> {
    let input: Value = serde_json::from_str(hook_input).ok()?;
    Some(input["tool_input"]["to"].as_str()?.to_owned())
}

/// A hook's answer that stops a tool. Claude reads the reason.
pub fn refusal(reason: &str) -> String {
    json!({ "hookSpecificOutput": {
        "hookEventName": "PreToolUse",
        "permissionDecision": "deny",
        "permissionDecisionReason": reason,
    }})
    .to_string()
}

/// Where Claude Code keeps what it knows, transcripts among them.
pub fn config_folder() -> PathBuf {
    let own = env::var_os("CLAUDE_CONFIG_DIR").map(PathBuf::from);
    own.unwrap_or_else(|| env::home_dir().unwrap_or_default().join(".claude"))
}

/// The conversations that can go on. Their transcripts are in one folder per working directory, whose name
/// Claude Code makes up, so this looks in all of them.
pub fn transcripts(config: &Path) -> BTreeSet<String> {
    let folders = fs::read_dir(config.join("projects"));
    let folders = folders.into_iter().flatten().flatten();
    let files = folders.filter_map(|folder| fs::read_dir(folder.path()).ok());
    let names = files.flatten().flatten().map(|file| file.file_name());
    names
        .filter_map(|name| Some(name.to_str()?.strip_suffix(".jsonl")?.to_owned()))
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn command(conversation: &Conversation) -> Vec<String> {
        Agent {
            node: "7f3a",
            title: "Email \"receipts\"",
            project: Path::new("/home/me/my shop"),
            cipo: Path::new("/bin/cipo"),
            socket: Path::new("/run/rex.sock"),
            plugin: Path::new("/plugin"),
            conversation,
        }
        .command()
    }

    #[test]
    fn a_fork_copies_the_conversation_into_a_new_one() {
        let fork = Conversation::Fork {
            from: "old".into(),
            id: "new".into(),
        };
        let command = command(&fork);
        assert_eq!(
            command[..6],
            [
                "claude",
                "--resume",
                "old",
                "--fork-session",
                "--session-id",
                "new"
            ]
        );
        assert_eq!(command[6..8], ["--name", "Email \"receipts\""]);
    }

    #[test]
    fn a_new_agent_knows_its_node_and_has_the_tools() {
        let command = command(&Conversation::New("0-1-2".into()));
        assert_eq!(
            command[..5],
            [
                "claude",
                "--session-id",
                "0-1-2",
                "--name",
                "Email \"receipts\""
            ]
        );
        let tools: serde_json::Value = serde_json::from_str(&command[6]).unwrap();
        let server = &tools["mcpServers"]["cipo"];
        assert_eq!(server["alwaysLoad"], true);
        assert_eq!(command[7..], ["--plugin-dir", "/plugin"]);
        assert_eq!(server["command"], "/bin/cipo");
        assert_eq!(server["args"], json!(["mcp"]));
        assert_eq!(server["env"][NODE], "7f3a");
        assert_eq!(server["env"][SOCKET], "/run/rex.sock");
        assert_eq!(server["env"][PROJECT], "/home/me/my shop");
    }

    #[test]
    fn an_old_agent_goes_on_where_it_was() {
        let command = command(&Conversation::Old("0-1-2".into()));
        assert_eq!(command[1..3], ["--resume", "0-1-2"]);
    }

    #[test]
    fn a_hook_reports_each_conversation() {
        let [_, (_, hooks)] = plugin(Path::new("/it's here/cipo"));
        let hooks: serde_json::Value = serde_json::from_str(&hooks).unwrap();
        let hook = &hooks["hooks"]["SessionStart"][0]["hooks"][0];
        assert_eq!(hook["command"], r"'/it'\''s here/cipo' session");
        let hook = &hooks["hooks"]["UserPromptSubmit"][0]["hooks"][0];
        assert_eq!(hook["command"], r"'/it'\''s here/cipo' turn");
        let input = r#"{"session_id":"0-1","source":"clear"}"#;
        let cleared = Opened {
            session: "0-1".into(),
            is_new: true,
        };
        assert_eq!(opened(input), Some(cleared));
        let is_new = |source| {
            let input = json!({ "session_id": "0-1", "source": source });
            opened(&input.to_string()).unwrap().is_new
        };
        assert!(is_new("startup") && !is_new("resume") && !is_new("compact"));
        assert!(
            !opened(r#"{"session_id":"0-1","source":"resume"}"#)
                .unwrap()
                .is_new
        );
        assert_eq!(opened("{}"), None);
        assert_eq!(session_of(input).as_deref(), Some("0-1"));
        let input = r#"{"tool_name":"SendMessage","tool_input":{"to":"Checkout"}}"#;
        assert_eq!(receiver_of(input).as_deref(), Some("Checkout"));
    }

    #[test]
    fn finds_a_transcript_in_any_folder() {
        let config = tempfile::tempdir().unwrap();
        assert!(transcripts(config.path()).is_empty());
        let folder = config.path().join("projects/-home-me");
        fs::create_dir_all(&folder).unwrap();
        fs::write(folder.join("abc.jsonl"), "").unwrap();
        fs::write(folder.join("abc.json"), "").unwrap();
        fs::create_dir_all(config.path().join("projects/-home/memory")).unwrap();
        assert_eq!(transcripts(config.path()), ["abc".to_owned()].into());
    }

    #[test]
    fn a_hook_reads_the_session_name_and_can_give_it_another() {
        assert_eq!(title_of(r#"{"session_title":"Pay"}"#), Some("Pay".into()));
        assert_eq!(title_of("{}"), None);
        let answer: Value = serde_json::from_str(&renamed("UserPromptSubmit", "Card")).unwrap();
        assert_eq!(answer["hookSpecificOutput"]["sessionTitle"], "Card");
        assert_eq!(
            answer["hookSpecificOutput"]["hookEventName"],
            "UserPromptSubmit"
        );
    }
}
