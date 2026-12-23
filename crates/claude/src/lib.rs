//! How to start Claude Code for a node. Only builds the command; Rex runs it.

use serde_json::json;
use std::{
    env, fs,
    path::{Path, PathBuf},
};

/// Environment variables that tell `teia mcp` which project and node it's for.
pub const PROJECT: &str = "TEIA_PROJECT";
pub const NODE: &str = "TEIA_NODE";

/// Everything needed to start an agent.
pub struct Agent<'a> {
    pub node: &'a str,
    pub title: &'a str,
    pub project: &'a Path,
    /// The `teia` program, which is also the MCP server.
    pub teia: &'a Path,
    pub conversation: &'a Conversation,
}

/// Claude Code's own ID for a conversation.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Conversation {
    New(String),
    Old(String),
}

impl Conversation {
    /// Goes on with a saved conversation if Claude Code still has it. It deletes old ones.
    pub fn resume_or_new(saved: Option<&str>) -> Self {
        saved
            .filter(|id| config_folder().is_some_and(|folder| has_transcript(&folder, id)))
            .map_or_else(
                || Self::New(uuid::Uuid::new_v4().to_string()),
                |id| Self::Old(id.into()),
            )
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
        ]
        .map(str::to_owned)
        .into()
    }

    /// Tells Claude Code to start `teia mcp` for this node.
    fn tools(&self) -> String {
        json!({ "mcpServers": { "teia": {
            "command": self.teia,
            "args": ["mcp"],
            "env": { PROJECT: self.project.to_string_lossy(), NODE: self.node },
        }}})
        .to_string()
    }
}

fn config_folder() -> Option<PathBuf> {
    env::var_os("CLAUDE_CONFIG_DIR")
        .map(PathBuf::from)
        .or_else(|| Some(env::home_dir()?.join(".claude")))
}

/// Transcripts are in one folder per working directory, whose name Claude Code makes up. So look
/// in all of them.
fn has_transcript(config: &Path, session: &str) -> bool {
    let file = format!("{session}.jsonl");
    fs::read_dir(config.join("projects"))
        .into_iter()
        .flatten()
        .flatten()
        .any(|folder| folder.path().join(&file).is_file())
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
        assert_eq!(server["command"], "/bin/teia");
        assert_eq!(server["args"], json!(["mcp"]));
        assert_eq!(server["env"][NODE], "7f3a");
        assert_eq!(server["env"][PROJECT], "/home/me/my shop");
    }

    #[test]
    fn an_old_agent_goes_on_where_it_was() {
        let command = command(&Conversation::Old("0-1-2".into()));
        assert_eq!(command[1..3], ["--resume", "0-1-2"]);
    }

    #[test]
    fn finds_a_transcript_in_any_folder() {
        let config = tempfile::tempdir().unwrap();
        assert!(!has_transcript(config.path(), "abc"));
        let folder = config.path().join("projects/-home-me");
        fs::create_dir_all(&folder).unwrap();
        fs::write(folder.join("abc.jsonl"), "").unwrap();
        assert!(has_transcript(config.path(), "abc"));
        assert!(!has_transcript(config.path(), "abcd"));
    }
}
