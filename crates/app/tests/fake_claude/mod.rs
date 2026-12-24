//! A stand-in for the `claude` that writes summaries, which counts how often it's asked. The real one costs
//! something each time.
#![allow(dead_code, reason = "each file of tests uses a part of it")]

use app::Config;
use serde_json::json;
use std::{
    fs,
    path::{Path, PathBuf},
    process::Command,
};
use teia_core::{Local, Project, Running, Terminal};

pub const NEW: &str = "## About\nBikes\n\n## Where it stopped\nIt sells them.";

pub struct FakeClaude {
    /// Its settings and transcripts, and what it was asked.
    pub folder: tempfile::TempDir,
}

impl FakeClaude {
    /// Answers with a summary, at once.
    pub fn new() -> Self {
        let folder = tempfile::tempdir().unwrap();
        fs::create_dir_all(folder.path().join("projects/-shop")).unwrap();
        let claude = Self { folder };
        claude.says(false, NEW);
        claude.takes(0.);
        claude
    }

    pub fn program() -> PathBuf {
        Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fake_claude/claude.sh")
    }

    /// Lets nothing in this config reach the real `claude`.
    pub fn give_to(&self, config: &mut Config) {
        config.claude_folder = self.folder.path().into();
        config.summary_stand_in = Some(Self::program());
        config.teia = env!("CARGO_BIN_EXE_teia").into();
    }

    pub fn says(&self, is_error: bool, text: &str) {
        let answer = json!({ "subtype": "success", "is_error": is_error, "result": text });
        self.write("answer", &answer.to_string());
    }

    pub fn takes(&self, seconds: f32) {
        self.write("delay", &seconds.to_string());
    }

    pub fn has_transcript(&self, session: &str) {
        self.write(&format!("projects/-shop/{session}.jsonl"), "");
    }

    /// Everything it was started with, one line each.
    pub fn calls(&self) -> Vec<String> {
        let calls = fs::read_to_string(self.folder.path().join("calls")).unwrap_or_default();
        calls.lines().map(str::to_owned).collect()
    }

    pub fn read(&self, name: &str) -> String {
        fs::read_to_string(self.folder.path().join(name)).unwrap()
    }

    /// Kills the `teia summarise` that has started it, and what it started itself.
    pub fn kill_writer(&self) {
        let pids = self.read("pids");
        let own = pids.split_whitespace().next().unwrap();
        let stat = fs::read_to_string(format!("/proc/{own}/stat")).unwrap();
        let writer = stat.rsplit(") ").next().unwrap().split(' ').nth(1).unwrap();
        let name = fs::read_to_string(format!("/proc/{writer}/cmdline")).unwrap();
        assert!(name.contains("summarise"), "{name}");
        let pids = [writer].into_iter().chain(pids.split_whitespace());
        for pid in pids {
            Command::new("kill").args(["-9", pid]).status().unwrap();
        }
    }

    pub fn write(&self, name: &str, text: &str) {
        fs::write(self.folder.path().join(name), text).unwrap();
    }
}

/// `teia` with these arguments, as an agent's hooks start it.
pub fn teia(project: &Path, claude: &FakeClaude, args: &[&str]) -> Command {
    let mut teia = Command::new(env!("CARGO_BIN_EXE_teia"));
    teia.args(args)
        .env(claude::PROJECT, project)
        .env(claude::NODE, args.get(1).unwrap_or(&"a"))
        .env(claude::SOCKET, project.join("no-rex.sock"))
        .env(claude::summary::STAND_IN, FakeClaude::program())
        .env("CLAUDE_CONFIG_DIR", claude.folder.path());
    teia
}

pub fn write_node(project: &Path, id: &str, kind: &str, body: &str) {
    let nodes = project.join(".teia/nodes");
    fs::create_dir_all(&nodes).unwrap();
    let text = format!("+++\nkind = \"{kind}\"\ntitle = \"{id}\"\n+++\n{body}\n");
    fs::write(nodes.join(format!("{id}.md")), text).unwrap();
}

/// An agent that has slept through its last turn, with a transcript.
pub fn owe(project: &Path, claude: &FakeClaude, id: &str, body: &str) {
    write_node(project, id, "agent", body);
    let session = format!("talk-of-{id}");
    claude.has_transcript(&session);
    Local::update(project, |local| {
        let running = local.nodes.entry(id.into()).or_default();
        running.follow(session, false);
        running.prompted = Some(5);
    })
    .unwrap();
}

pub fn body(project: &Path, id: &str) -> String {
    let project = Project::load(project).unwrap();
    project.get(id).unwrap().body.clone()
}

pub fn running(project: &Path, id: &str) -> Running {
    let local = Local::load(project).unwrap();
    local.nodes.get(id).cloned().unwrap_or_default()
}

pub fn terminal(project: &Path, id: &str) -> Option<Terminal> {
    running(project, id).terminal
}
