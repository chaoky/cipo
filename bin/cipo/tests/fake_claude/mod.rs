//! A stand-in for Claude Code, which counts how often it's started and what it's sent. The real one costs
//! something as soon as somebody says something.
#![allow(dead_code, reason = "each file of tests uses a part of it")]

use cipo::Config;
use cipo_core::{LocalRunningState, NodeRunState, RexTerminalAddress};
use harness_client::Harness;
use serde_json::json;
use std::{
    env,
    fs::{self, OpenOptions},
    io::{Read, Write},
    os::unix::net::UnixListener,
    path::{Path, PathBuf},
    process::{Command, Stdio},
    thread,
    time::Duration,
};

/// The folder of the stand-in, for the program that plays an agent.
const PLAYS: &str = "CIPO_TEST_PLAYS_CLAUDE";

pub(crate) struct FakeClaude {
    /// Its transcripts, and what became of its agents.
    folder: tempfile::TempDir,
}

impl FakeClaude {
    pub(crate) fn new() -> Self {
        let folder = tempfile::tempdir().unwrap();
        fs::create_dir_all(folder.path().join("projects/-shop")).unwrap();
        Self { folder }
    }

    pub(crate) fn transcripts(&self) -> PathBuf {
        self.folder.path().join("projects")
    }

    pub(crate) fn has_transcript(&self, session: &str) {
        let name = format!("-shop/{session}.jsonl");
        fs::write(self.transcripts().join(name), "").unwrap();
    }

    /// Its agents are this very program, which only runs [`plays_an_agent`] then.
    pub(crate) fn give_to(&self, config: &mut Config) {
        config.harness_folder = self.folder.path().into();
        config.cipo = env!("CARGO_BIN_EXE_cipo").into();
        let folder = format!("{PLAYS}={}", self.folder.path().display());
        let own = env::current_exe().unwrap().to_string_lossy().into_owned();
        let test = "fake_claude::plays_an_agent";
        let command = [
            "/usr/bin/env",
            &folder,
            &own,
            "--exact",
            "--nocapture",
            test,
        ];
        config.stand_in = Some(command.map(Into::into).into());
    }

    /// Where the node's agent takes messages.
    pub(crate) fn socket(&self, node: &str) -> PathBuf {
        self.folder.path().join(format!("{node}.sock"))
    }

    /// The node's agent is idle before its hook has run, which waits until this file is gone.
    pub(crate) fn hold_hook(&self, node: &str) -> PathBuf {
        let file = self.folder.path().join(format!("{node}.late"));
        fs::write(&file, "").unwrap();
        file
    }

    /// The nodes whose agent was started, one for each time.
    pub(crate) fn starts(&self) -> Vec<String> {
        self.lines("starts")
    }

    /// What was sent to the node's agent, one for each connection.
    pub(crate) fn messages(&self, node: &str) -> Vec<String> {
        let messages = self.lines(&format!("{node}.messages")).into_iter();
        messages
            .map(|line| serde_json::from_str(&line).unwrap())
            .collect()
    }

    fn lines(&self, name: &str) -> Vec<String> {
        let text = fs::read_to_string(self.folder.path().join(name)).unwrap_or_default();
        text.lines().map(str::to_owned).collect()
    }
}

/// Not a test: it's what Rex runs in place of Claude Code. Without a folder, there's nothing to do.
#[test]
fn plays_an_agent() {
    let Some(folder) = env::var_os(PLAYS).map(PathBuf::from) else {
        return;
    };
    let node = env::var(harness_client::NODE_ENV_VAR).unwrap();
    let socket = folder.join(format!("{node}.sock"));
    let _ = fs::remove_file(&socket);
    let inbox = UnixListener::bind(&socket).unwrap();
    add_line(&folder.join("starts"), &node);
    let late = folder.join(format!("{node}.late"));
    if late.exists() {
        say_idle();
    }
    while late.exists() {
        thread::sleep(Duration::from_millis(20));
    }
    let start = json!({ "session_id": format!("talk-of-{node}"), "source": "resume" });
    let mut hook = cipo("session");
    run_hook(
        hook.env(Harness::ClaudeCode.inbox_variable(), &socket),
        &start.to_string(),
    );
    say_idle();
    for sender in inbox.incoming() {
        let mut message = String::new();
        sender.unwrap().read_to_string(&mut message).unwrap();
        let line = json!(message).to_string();
        add_line(&folder.join(format!("{node}.messages")), &line);
    }
}

fn say_idle() {
    print!("\x1b]7501;state=idle\x07");
    std::io::stdout().flush().unwrap();
}

fn add_line(file: &Path, line: &str) {
    let mut options = OpenOptions::new();
    let mut file = options.create(true).append(true).open(file).unwrap();
    writeln!(file, "{line}").unwrap();
}

/// One of Claude Code's hooks. The caller says for which node, unless this is its agent.
pub(crate) fn cipo(hook: &str) -> Command {
    let mut cipo = Command::new(env!("CARGO_BIN_EXE_cipo"));
    cipo.arg(hook)
        .env_remove(Harness::ClaudeCode.inbox_variable());
    cipo
}

/// Claude would read what it says, so it says nothing but, as JSON that the model doesn't see, the name
/// that the session is to have.
pub(crate) fn run_hook(hook: &mut Command, input: &str) {
    let hook = hook.stdin(Stdio::piped()).stdout(Stdio::piped()).spawn();
    let mut hook = hook.unwrap();
    hook.stdin
        .take()
        .unwrap()
        .write_all(input.as_bytes())
        .unwrap();
    let output = hook.wait_with_output().unwrap();
    assert!(output.status.success());
    let said = String::from_utf8_lossy(&output.stdout);
    let is_name = |said: &str| {
        let said: serde_json::Value = serde_json::from_str(said).unwrap_or_default();
        said["hookSpecificOutput"]["sessionTitle"].is_string()
    };
    assert!(said.is_empty() || is_name(&said), "{said}");
}

pub(crate) fn write_node(project: &Path, id: &str, kind: &str, body: &str) {
    let nodes = project.join(".cipo/nodes");
    fs::create_dir_all(&nodes).unwrap();
    let text = format!("+++\nkind = \"{kind}\"\ntitle = \"{id}\"\n+++\n{body}\n");
    fs::write(nodes.join(format!("{id}.md")), text).unwrap();
}

/// An agent that sleeps, with a conversation that can go on.
pub(crate) fn write_agent(project: &Path, claude: &FakeClaude, id: &str, body: &str) {
    write_node(project, id, "agent", body);
    let session = format!("talk-of-{id}");
    claude.has_transcript(&session);
    LocalRunningState::update(project, |local| {
        let running = local.nodes.entry(id.into()).or_default();
        running.follow(session, false);
    })
    .unwrap();
}

pub(crate) fn running(project: &Path, id: &str) -> NodeRunState {
    let local = LocalRunningState::load(project).unwrap();
    local.nodes.get(id).cloned().unwrap_or_default()
}

pub(crate) fn terminal(project: &Path, id: &str) -> Option<RexTerminalAddress> {
    running(project, id).terminal
}
