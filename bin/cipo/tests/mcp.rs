//! Claude's tools as Claude Code uses them: a `cipo mcp` process, over standard input and output.

mod fake_claude;

use cipo_core::store::{self, Started};
use fake_claude::{cipo, run_hook, running, write_node};
use harness_client::Harness;
use serde_json::{Value, json};
use std::{
    fs,
    io::{BufRead, BufReader, Write},
    path::Path,
    process::{Command, Stdio},
};

/// Runs one for the node "root".
fn hook(folder: &Path, name: &str, socket: Option<&str>, input: &str) {
    let mut hook = cipo(name);
    hook.env(harness_client::PROJECT_ENV_VAR, folder)
        .env(harness_client::NODE_ENV_VAR, "root");
    if let Some(socket) = socket {
        hook.env(Harness::ClaudeCode.inbox_variable(), socket);
    }
    run_hook(&mut hook, input);
}

#[test]
fn a_cleared_conversation_is_followed_with_its_socket() {
    let folder = tempfile::tempdir().unwrap();
    // An agent's hooks run for a node of a map, and a map with no node keeps nothing.
    write_node(folder.path(), "root", "agent", "");
    // One without messages has none.
    for (id, socket) in [("first", Some("/tmp/1.sock")), ("after-clear", None)] {
        let input = json!({ "session_id": id, "source": "clear" });
        hook(folder.path(), "session", socket, &input.to_string());
        let root = running(folder.path(), "root");
        assert_eq!(root.claude_session.as_deref(), Some(id));
        assert_eq!(root.socket.as_deref(), socket.map(Path::new));
        assert!(root.unused);
    }
}

/// The hook can be quicker than whoever started Claude Code.
#[test]
fn a_new_conversation_stays_unused_until_the_first_prompt() {
    let folder = tempfile::tempdir().unwrap();
    let folder = folder.path();
    write_node(folder, "root", "agent", "");
    let note = || {
        let started = Started {
            terminal: ("s".to_owned(), "b".to_owned()).into(),
            claude_session: Some("talk".into()),
            is_new: true,
        };
        assert!(store::note_started(folder, "root", started, |_| {}).unwrap());
    };
    let start = json!({ "session_id": "talk", "source": "startup" });
    hook(folder, "session", Some("/tmp/1.sock"), &start.to_string());
    note();
    let root = running(folder, "root");
    assert!(root.unused && root.socket.is_some() && root.terminal.is_some());

    let prompt = json!({ "session_id": "talk" });
    hook(folder, "turn", None, &prompt.to_string());
    note();
    assert!(!running(folder, "root").unused);
}

#[test]
fn a_prompt_says_which_conversation_is_in_use() {
    let folder = tempfile::tempdir().unwrap();
    let folder = folder.path();
    write_node(folder, "root", "agent", "");
    let start = json!({ "session_id": "talk", "source": "clear" });
    hook(folder, "session", Some("/tmp/1.sock"), &start.to_string());
    let prompt = |session: &str| json!({ "session_id": session }).to_string();
    hook(folder, "turn", None, &prompt("talk"));
    let used = running(folder, "root");
    assert!(!used.unused && used.socket.is_some());
    hook(folder, "turn", None, &prompt("another"));
    let other = running(folder, "root");
    assert_eq!(other.claude_session.as_deref(), Some("another"));
    assert_eq!((other.unused, other.socket), (false, None));

    // Claude Code would take an error for a reason to stop the prompt.
    for nonsense in ["", "{}", "?"] {
        hook(folder, "turn", None, nonsense);
    }
    fs::write(folder.join(".cipo/.local/running.toml"), "?").unwrap();
    hook(folder, "turn", None, &prompt("talk"));
}

#[test]
fn an_agent_can_look_around_and_leave_a_note() {
    let folder = tempfile::tempdir().unwrap();
    std::fs::create_dir_all(folder.path().join(".cipo/nodes")).unwrap();
    std::fs::write(
        folder.path().join(".cipo/nodes/root.md"),
        "+++\nkind = \"agent\"\ntitle = \"Shop\"\n+++\nSell bikes\n",
    )
    .unwrap();
    let mut server = Command::new(env!("CARGO_BIN_EXE_cipo"))
        .arg("mcp")
        .env(harness_client::PROJECT_ENV_VAR, folder.path())
        .env(harness_client::NODE_ENV_VAR, "root")
        .env(
            harness_client::REX_SOCKET_ENV_VAR,
            folder.path().join("no-rex.sock"),
        )
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .spawn()
        .unwrap();
    let mut input = server.stdin.take().unwrap();
    let mut output = BufReader::new(server.stdout.take().unwrap()).lines();
    let mut send = |message: Value| writeln!(input, "{message}").unwrap();
    let mut answer = |id: u64| -> Value {
        loop {
            let line = output.next().expect("the server stopped").unwrap();
            let message: Value = serde_json::from_str(&line).unwrap();
            if message["id"] == id {
                return message["result"].clone();
            }
        }
    };

    send(
        json!({"jsonrpc": "2.0", "id": 1, "method": "initialize", "params": {
            "protocolVersion": "2025-06-18",
            "capabilities": {},
            "clientInfo": {"name": "test", "version": "0"},
        }}),
    );
    assert_eq!(answer(1)["serverInfo"]["name"], "cipo");
    send(json!({"jsonrpc": "2.0", "method": "notifications/initialized"}));

    send(json!({"jsonrpc": "2.0", "id": 2, "method": "tools/list"}));
    let tools = answer(2);
    let names: Vec<_> = tools["tools"]
        .as_array()
        .unwrap()
        .iter()
        .map(|t| t["name"].as_str().unwrap())
        .collect();
    assert_eq!(
        names,
        [
            "add_edge",
            "archive_node",
            "create_node",
            "delete_node",
            "edit_edge_kind",
            "edit_node",
            "pin_node",
            "read_node",
            "remove_edge",
            "restore_node",
            "search_nodes",
            "start_node",
            "stop_node",
            "undo",
            "unpin_node"
        ]
    );

    let mut call = |id: u64, name: &str, arguments: Value| {
        send(json!({"jsonrpc": "2.0", "id": id, "method": "tools/call",
            "params": {"name": name, "arguments": arguments}}));
        answer(id)
    };
    let own = call(3, "read_node", json!({}));
    let text = own["content"][0]["text"].as_str().unwrap();
    assert!(text.contains("Sell bikes"), "{own}");
    let made = call(
        4,
        "create_node",
        json!({"kind": "note", "title": "Prices", "text": "From 5"}),
    );
    assert_ne!(made["isError"], true, "{made}");
    let project = cipo_core::Project::load(folder.path()).unwrap();
    let edge = &project.get("root").unwrap().edges[0];
    assert_eq!(project.get(&edge.to).unwrap().title, "Prices");
    assert_eq!(edge.kind, "branches");
    let deleted = call(6, "delete_node", json!({"id": edge.to}));
    assert_ne!(deleted["isError"], true, "{deleted}");
    let load = || cipo_core::Project::load(folder.path()).unwrap();
    assert!(load().get("root").unwrap().edges.is_empty());
    let undone = call(7, "undo", json!({}));
    assert_ne!(undone["isError"], true, "{undone}");
    assert_eq!(
        load().get("root").unwrap().edges,
        std::slice::from_ref(edge)
    );
    let log = std::fs::read_to_string(folder.path().join(".cipo/.local/log.jsonl")).unwrap();
    let log: Vec<Value> = log
        .lines()
        .map(|line| serde_json::from_str(line).unwrap())
        .collect();
    let did: Vec<_> = log.iter().map(|entry| &entry["did"]).collect();
    assert_eq!(did, ["create", "delete", "undo"]);
    assert!(
        log.iter()
            .all(|entry| entry["by"] == json!({ "agent": "root" }))
    );
    let refused = call(5, "read_node", json!({"id": "nobody"}));
    assert_eq!(refused["isError"], true);

    // Claude Code closes the connection when it ends.
    drop(input);
    assert!(server.wait().unwrap().success());
}

/// Two agents, each with a process of its own, add notes and delete them again.
#[test]
fn two_servers_at_once_lose_nothing() {
    let folder = tempfile::tempdir().unwrap();
    std::fs::create_dir_all(folder.path().join(".cipo/nodes")).unwrap();
    let nodes = ["root", "pay"];
    for id in nodes {
        let text = format!("+++\nkind = \"agent\"\ntitle = \"{id}\"\n+++\n");
        std::fs::write(folder.path().join(format!(".cipo/nodes/{id}.md")), text).unwrap();
    }
    std::thread::scope(|s| {
        for id in nodes {
            let folder = folder.path();
            s.spawn(move || add_and_delete(folder, id));
        }
    });
    let project = cipo_core::Project::load(folder.path()).unwrap();
    assert_eq!(project.nodes.len(), 2 + 2 * 5);
    assert_eq!(project.get("root").unwrap().edges.len(), 10);
    let log = std::fs::read_to_string(folder.path().join(".cipo/.local/log.jsonl")).unwrap();
    assert_eq!(log.lines().count(), 2 * (10 + 5));
}

/// Ten new notes under the same node, and every other one is deleted.
fn add_and_delete(folder: &std::path::Path, node: &str) {
    let mut server = Command::new(env!("CARGO_BIN_EXE_cipo"))
        .arg("mcp")
        .env(harness_client::PROJECT_ENV_VAR, folder)
        .env(harness_client::NODE_ENV_VAR, node)
        .env(
            harness_client::REX_SOCKET_ENV_VAR,
            folder.join("no-rex.sock"),
        )
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .spawn()
        .unwrap();
    let mut input = server.stdin.take().unwrap();
    let mut output = BufReader::new(server.stdout.take().unwrap()).lines();
    let mut request = |id: u64, method: &str, params: Value| -> Value {
        let request = json!({"jsonrpc": "2.0", "id": id, "method": method, "params": params});
        writeln!(input, "{request}").unwrap();
        let mut answers = output
            .by_ref()
            .map(|line| serde_json::from_str::<Value>(&line.unwrap()).unwrap());
        answers.find(|answer| answer["id"] == id).unwrap()["result"].clone()
    };
    let client = json!({"name": "test", "version": "0"});
    let hello = json!({"protocolVersion": "2025-06-18", "capabilities": {}, "clientInfo": client});
    request(1, "initialize", hello);
    let mut call = |id: u64, name: &str, arguments: Value| -> Value {
        let answer = request(
            id,
            "tools/call",
            json!({"name": name, "arguments": arguments}),
        );
        assert_ne!(answer["isError"], true, "{answer}");
        serde_json::from_str(answer["content"][0]["text"].as_str().unwrap()).unwrap()
    };
    for n in 0..10 {
        let note = json!({"kind": "note", "title": format!("{node} {n}"), "from": "root"});
        let made = call(10 + 2 * n, "create_node", note);
        if n % 2 == 0 {
            call(11 + 2 * n, "delete_node", json!({"id": made["created"]}));
        }
    }
    drop(input);
    assert!(server.wait().unwrap().success());
}
