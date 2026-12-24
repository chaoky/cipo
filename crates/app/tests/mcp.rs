//! Claude's tools as Claude Code uses them: a `cipo mcp` process, over standard input and output.

use serde_json::{Value, json};
use std::{
    io::{BufRead, BufReader, Write},
    process::{Command, Stdio},
};

#[test]
fn a_cleared_conversation_is_followed() {
    let folder = tempfile::tempdir().unwrap();
    for id in ["first", "after-clear"] {
        let mut hook = Command::new(env!("CARGO_BIN_EXE_cipo"))
            .arg("session")
            .env(claude::PROJECT, folder.path())
            .env(claude::NODE, "root")
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .spawn()
            .unwrap();
        let input = json!({ "session_id": id, "source": "clear" });
        write!(hook.stdin.take().unwrap(), "{input}").unwrap();
        let output = hook.wait_with_output().unwrap();
        assert!(output.status.success());
        assert!(output.stdout.is_empty(), "Claude would read it");
        let local = cipo_core::Local::load(folder.path()).unwrap();
        assert_eq!(local.nodes["root"].claude_session.as_deref(), Some(id));
    }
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
        .env(claude::PROJECT, folder.path())
        .env(claude::NODE, "root")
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
        ["create_node", "delete_node", "read_node", "search_nodes"]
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
    let project = cipo_core::Project::load(folder.path()).unwrap();
    assert!(project.get("root").unwrap().edges.is_empty());
    let refused = call(5, "read_node", json!({"id": "nobody"}));
    assert_eq!(refused["isError"], true);

    // Claude Code closes the connection when it ends.
    drop(input);
    assert!(server.wait().unwrap().success());
}
