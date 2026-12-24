//! How to start Claude Code for a node, and to have it write a summary. Only builds the commands.

mod screen;
pub mod summary;

pub use screen::has_unsent_text;

use serde_json::{Value, json};
use std::{
    collections::{BTreeMap, BTreeSet},
    env, fs,
    path::{Path, PathBuf},
};

/// Environment variables that tell `teia mcp` which project and node it's for.
pub const PROJECT: &str = "TEIA_PROJECT";
pub const NODE: &str = "TEIA_NODE";
/// Where Rex listens, if not in its usual place.
pub const SOCKET: &str = "TEIA_REX_SOCKET";

/// The subcommand of `teia` that takes in what Claude Code says as a conversation starts.
pub const SESSION_COMMAND: &str = "session";
/// The one that notes that a conversation has gone on.
pub const TURN_COMMAND: &str = "turn";
/// The one that's asked before an agent sends a message.
pub const MESSAGE_COMMAND: &str = "message";

/// Everything needed to start an agent.
pub struct Agent<'a> {
    pub node: &'a str,
    pub title: &'a str,
    pub project: &'a Path,
    /// The `teia` program, which is also the MCP server.
    pub teia: &'a Path,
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
}

impl Conversation {
    pub fn fresh() -> Self {
        Self::New(uuid::Uuid::new_v4().to_string())
    }

    pub fn id(&self) -> &str {
        match self {
            Self::New(id) | Self::Old(id) => id,
        }
    }

    fn option(&self) -> &'static str {
        match self {
            Self::New(_) => "--session-id",
            Self::Old(_) => "--resume",
        }
    }
}

impl Agent<'_> {
    pub fn command(&self) -> Vec<String> {
        [
            "claude",
            self.conversation.option(),
            self.conversation.id(),
            "--name",
            self.title,
            "--mcp-config",
            &self.tools(),
            "--plugin-dir",
            &self.plugin.to_string_lossy(),
        ]
        .map(str::to_owned)
        .into()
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

    /// Tells Claude Code to start `teia mcp` for this node, and to have its tools at hand without
    /// searching for them.
    fn tools(&self) -> String {
        let env: BTreeMap<_, _> = self.env().into_iter().collect();
        json!({ "mcpServers": { "teia": {
            "command": self.teia,
            "args": ["mcp"],
            "env": env,
            "alwaysLoad": true,
        }}})
        .to_string()
    }
}

/// The files of a Claude Code plugin, by their place in its folder. Its hooks run `teia session` when a
/// conversation starts, as `/clear` does with another ID, `teia turn` when it goes on, and `teia message`
/// before a message is sent.
///
/// A plugin, because the user's own `claude` may already be given a `--settings`.
pub fn plugin(teia: &Path) -> [(&'static str, String); 2] {
    let teia = quoted(&teia.to_string_lossy());
    let run = |command| {
        let command = format!("{teia} {command}");
        json!([{ "type": "command", "command": command, "timeout": 10 }])
    };
    let hooks = json!({ "hooks": {
        "SessionStart": [{ "hooks": run(SESSION_COMMAND) }],
        // All three, because a turn can start without the user, and a crash can come before its end.
        "UserPromptSubmit": [{ "hooks": run(TURN_COMMAND) }],
        "Stop": [{ "hooks": run(TURN_COMMAND) }],
        "StopFailure": [{ "hooks": run(TURN_COMMAND) }],
        "PreToolUse": [{ "matcher": "SendMessage", "hooks": run(MESSAGE_COMMAND) }],
    }});
    let about = json!({ "name": "teia", "description": "Keeps teia's map up to date" });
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
    /// `/clear` has just made it, so nothing was said there yet.
    pub is_new: bool,
}

pub fn opened(hook_input: &str) -> Option<Opened> {
    let input: Value = serde_json::from_str(hook_input).ok()?;
    Some(Opened {
        session: input["session_id"].as_str()?.to_owned(),
        is_new: input["source"] == "clear",
    })
}

/// A turn that has begun or ended, from what Claude Code tells a hook.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Turn {
    pub session: String,
    /// It has just got a prompt, so this is the conversation that's open now. The end of a turn can be
    /// told late.
    pub is_start: bool,
}

pub fn turn_of(hook_input: &str) -> Option<Turn> {
    let input: Value = serde_json::from_str(hook_input).ok()?;
    Some(Turn {
        session: input["session_id"].as_str()?.to_owned(),
        is_start: input["hook_event_name"] == "UserPromptSubmit",
    })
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
            teia: Path::new("/bin/teia"),
            socket: Path::new("/run/rex.sock"),
            plugin: Path::new("/plugin"),
            conversation,
        }
        .command()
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
        let server = &tools["mcpServers"]["teia"];
        assert_eq!(server["alwaysLoad"], true);
        assert_eq!(command[7..], ["--plugin-dir", "/plugin"]);
        assert_eq!(server["command"], "/bin/teia");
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
        let [_, (_, hooks)] = plugin(Path::new("/it's here/teia"));
        let hooks: serde_json::Value = serde_json::from_str(&hooks).unwrap();
        let hook = &hooks["hooks"]["SessionStart"][0]["hooks"][0];
        assert_eq!(hook["command"], r"'/it'\''s here/teia' session");
        for event in ["UserPromptSubmit", "Stop", "StopFailure"] {
            let hook = &hooks["hooks"][event][0]["hooks"][0];
            assert_eq!(hook["command"], r"'/it'\''s here/teia' turn");
        }
        let input = r#"{"session_id":"0-1","source":"clear"}"#;
        let cleared = Opened {
            session: "0-1".into(),
            is_new: true,
        };
        assert_eq!(opened(input), Some(cleared));
        assert!(
            !opened(r#"{"session_id":"0-1","source":"resume"}"#)
                .unwrap()
                .is_new
        );
        assert_eq!(opened("{}"), None);
        let turn = |event| {
            let input = json!({ "session_id": "0-1", "hook_event_name": event });
            turn_of(&input.to_string()).unwrap().is_start
        };
        assert!(turn("UserPromptSubmit") && !turn("Stop"));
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
}
