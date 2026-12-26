//! Claude Code: how to start it for a node, what its hooks are told, and how to talk with it.

mod message;
mod screen;

pub(crate) use message::message_line;
pub(crate) use screen::has_unsent_text;

use crate::{
    AgentLaunch, Conversation, Hook, MESSAGE_COMMAND, OpenedConversation, SESSION_COMMAND,
    SetupFile, TURN_COMMAND,
};
use serde_json::{Value, json};
use std::{
    collections::{BTreeMap, BTreeSet},
    env, fs,
    path::{Path, PathBuf},
};

/// The environment variable that tells a hook where its Claude Code takes messages.
pub(crate) const INBOX: &str = "CLAUDE_CODE_MESSAGING_SOCKET";
/// Where its plugin is written.
pub(crate) const SETUP_FOLDER: &str = "claude-plugin";

pub(crate) fn command(agent: &AgentLaunch) -> Vec<String> {
    let tools = tools(agent);
    let setup = agent.setup.to_string_lossy();
    let rest = [
        "--name",
        agent.title,
        "--mcp-config",
        &tools,
        "--plugin-dir",
        &setup,
    ];
    let options = options(agent.conversation);
    let all = ["claude"].into_iter().chain(options).chain(rest);
    all.map(str::to_owned).collect()
}

/// How Claude Code is told which conversation it is.
fn options(conversation: &Conversation) -> Vec<&str> {
    match conversation {
        Conversation::New(id) => vec!["--session-id", id],
        Conversation::Old(id) => vec!["--resume", id],
        Conversation::Fork { from, id } => {
            vec!["--resume", from, "--fork-session", "--session-id", id]
        }
    }
}

/// Tells Claude Code to start `cipo mcp` for this node, and to have its tools at hand without searching for
/// them.
fn tools(agent: &AgentLaunch) -> String {
    let env: BTreeMap<_, _> = agent.env().into_iter().collect();
    json!({ "mcpServers": { "cipo": {
        "command": agent.cipo,
        "args": ["mcp"],
        "env": env,
        "alwaysLoad": true,
    }}})
    .to_string()
}

/// A Claude Code plugin. Its `SessionStart` hook also runs when `/clear` starts a conversation with another ID.
///
/// A plugin, because the user's own `claude` may already be given a `--settings`.
pub(crate) fn setup_files(cipo: &Path) -> Vec<SetupFile> {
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
    let file = |path, text: Value| SetupFile {
        path,
        text: text.to_string(),
    };
    vec![
        file(".claude-plugin/plugin.json", about),
        file("hooks/hooks.json", hooks),
    ]
}

/// As one word for a shell.
fn quoted(text: &str) -> String {
    format!("'{}'", text.replace('\'', r"'\''"))
}

pub(crate) fn opened(hook_input: &str) -> Option<OpenedConversation> {
    let input: Value = serde_json::from_str(hook_input).ok()?;
    Some(OpenedConversation {
        session: session_of(hook_input)?,
        is_new: input["source"] == "startup" || input["source"] == "clear",
    })
}

pub(crate) fn session_of(hook_input: &str) -> Option<String> {
    let input: Value = serde_json::from_str(hook_input).ok()?;
    Some(input["session_id"].as_str()?.to_owned())
}

pub(crate) fn title_of(hook_input: &str) -> Option<String> {
    let input: Value = serde_json::from_str(hook_input).ok()?;
    Some(input["session_title"].as_str()?.to_owned())
}

/// A hook's answer that gives the session this name, as `/rename` would.
pub(crate) fn renamed(hook: Hook, title: &str) -> String {
    json!({ "hookSpecificOutput": {
        "hookEventName": event(hook),
        "sessionTitle": title,
    }})
    .to_string()
}

/// Claude Code's name for the event that runs the hook.
fn event(hook: Hook) -> &'static str {
    match hook {
        Hook::Session => "SessionStart",
        Hook::Turn => "UserPromptSubmit",
    }
}

pub(crate) fn receiver_of(hook_input: &str) -> Option<String> {
    let input: Value = serde_json::from_str(hook_input).ok()?;
    Some(input["tool_input"]["to"].as_str()?.to_owned())
}

/// A hook's answer that stops a tool.
pub(crate) fn refusal(reason: &str) -> String {
    json!({ "hookSpecificOutput": {
        "hookEventName": "PreToolUse",
        "permissionDecision": "deny",
        "permissionDecisionReason": reason,
    }})
    .to_string()
}

pub(crate) fn data_folder() -> PathBuf {
    let own = env::var_os("CLAUDE_CONFIG_DIR").map(PathBuf::from);
    own.unwrap_or_else(|| env::home_dir().unwrap_or_default().join(".claude"))
}

/// Transcripts are in one folder per working directory, whose name Claude Code makes up, so this looks in all
/// of them.
pub(crate) fn transcript_ids(config: &Path) -> BTreeSet<String> {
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
    use crate::{Harness, NODE_ENV_VAR, PROJECT_ENV_VAR, REX_SOCKET_ENV_VAR};

    fn command(conversation: &Conversation) -> Vec<String> {
        let agent = AgentLaunch {
            node: "7f3a",
            title: "Email \"receipts\"",
            project: Path::new("/home/me/my shop"),
            cipo: Path::new("/bin/cipo"),
            socket: Path::new("/run/rex.sock"),
            setup: Path::new("/plugin"),
            conversation,
        };
        Harness::ClaudeCode.command(&agent)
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
        let tools: Value = serde_json::from_str(&command[6]).unwrap();
        let server = &tools["mcpServers"]["cipo"];
        assert_eq!(server["alwaysLoad"], true);
        assert_eq!(command[7..], ["--plugin-dir", "/plugin"]);
        assert_eq!(server["command"], "/bin/cipo");
        assert_eq!(server["args"], json!(["mcp"]));
        assert_eq!(server["env"][NODE_ENV_VAR], "7f3a");
        assert_eq!(server["env"][REX_SOCKET_ENV_VAR], "/run/rex.sock");
        assert_eq!(server["env"][PROJECT_ENV_VAR], "/home/me/my shop");
    }

    #[test]
    fn an_old_agent_goes_on_where_it_was() {
        let command = command(&Conversation::Old("0-1-2".into()));
        assert_eq!(command[1..3], ["--resume", "0-1-2"]);
    }

    #[test]
    fn a_hook_reports_each_conversation() {
        let files = Harness::ClaudeCode.setup_files(Path::new("/it's here/cipo"));
        let hooks = files.iter().find(|file| file.path == "hooks/hooks.json");
        let hooks: Value = serde_json::from_str(&hooks.unwrap().text).unwrap();
        let hook = &hooks["hooks"]["SessionStart"][0]["hooks"][0];
        assert_eq!(hook["command"], r"'/it'\''s here/cipo' session");
        let hook = &hooks["hooks"]["UserPromptSubmit"][0]["hooks"][0];
        assert_eq!(hook["command"], r"'/it'\''s here/cipo' turn");
        let input = r#"{"session_id":"0-1","source":"clear"}"#;
        let cleared = OpenedConversation {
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
        assert!(transcript_ids(config.path()).is_empty());
        let folder = config.path().join("projects/-home-me");
        fs::create_dir_all(&folder).unwrap();
        fs::write(folder.join("abc.jsonl"), "").unwrap();
        fs::write(folder.join("abc.json"), "").unwrap();
        fs::create_dir_all(config.path().join("projects/-home/memory")).unwrap();
        assert_eq!(transcript_ids(config.path()), ["abc".to_owned()].into());
    }

    #[test]
    fn a_hook_reads_the_session_name_and_can_give_it_another() {
        assert_eq!(title_of(r#"{"session_title":"Pay"}"#), Some("Pay".into()));
        assert_eq!(title_of("{}"), None);
        let answer: Value = serde_json::from_str(&renamed(Hook::Turn, "Card")).unwrap();
        assert_eq!(answer["hookSpecificOutput"]["sessionTitle"], "Card");
        assert_eq!(
            answer["hookSpecificOutput"]["hookEventName"],
            "UserPromptSubmit"
        );
    }
}
