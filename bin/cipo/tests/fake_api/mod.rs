//! Plays Claude for the real Claude Code: asked for a recap, it reads the node "a" and writes one there.

use serde_json::{Value, json};
use std::{
    io::{BufRead, BufReader, Read, Write},
    net::{TcpListener, TcpStream},
    sync::{
        Arc,
        atomic::{AtomicUsize, Ordering},
    },
    thread,
};

pub(crate) const RECAP: &str = "## About\nA made-up recap";

pub(crate) struct FakeApi {
    requests: Arc<AtomicUsize>,
}

impl FakeApi {
    pub(crate) fn start(port: u16) -> Self {
        let listener = TcpListener::bind(("127.0.0.1", port)).unwrap();
        let requests = Arc::new(AtomicUsize::new(0));
        let count = requests.clone();
        thread::spawn(move || {
            for stream in listener.incoming().flatten() {
                let count = count.clone();
                thread::spawn(move || serve(stream, &count));
            }
        });
        Self { requests }
    }

    /// How many there were that would cost something.
    pub(crate) fn requests(&self) -> usize {
        self.requests.load(Ordering::SeqCst)
    }
}

/// One request for each connection.
fn serve(mut stream: TcpStream, count: &AtomicUsize) -> Option<()> {
    let mut reader = BufReader::new(stream.try_clone().ok()?);
    let mut lines = reader.by_ref().lines().map_while(Result::ok);
    let first = lines.next()?;
    let head: Vec<_> = lines.take_while(|line| !line.is_empty()).collect();
    let length = head.iter().find_map(|line| {
        let (name, value) = line.split_once(':')?;
        let is_length = name.eq_ignore_ascii_case("content-length");
        is_length.then(|| value.trim().parse().ok())?
    });
    let mut body = vec![0; length.unwrap_or(0)];
    reader.read_exact(&mut body).ok()?;
    let is_prompt = first.starts_with("POST /v1/messages") && !first.contains("count_tokens");
    let (status, kind, answer) = if is_prompt {
        count.fetch_add(1, Ordering::SeqCst);
        let events = events(&answer(&serde_json::from_slice(&body).ok()?));
        ("200 OK", "text/event-stream", events)
    } else {
        ("404 Not Found", "application/json", "{}".into())
    };
    let head = format!("HTTP/1.1 {status}\r\ncontent-type: {kind}\r\nconnection: close\r\n\r\n");
    stream.write_all((head + &answer).as_bytes()).ok()
}

/// The next step, by what the user or a tool said last.
fn answer(request: &Value) -> Value {
    // Claude Code can add a message of its own, from the system.
    let mut messages = request["messages"].as_array().into_iter().flatten();
    let last = messages.rfind(|message| message["role"] == "user");
    let last = last.cloned().unwrap_or_default();
    let parts = last["content"].as_array().cloned().unwrap_or_default();
    let result = parts.iter().find(|part| part["type"] == "tool_result");
    match result {
        Some(result) if result["tool_use_id"] == "toolu_read_node" => {
            let version = version(result);
            use_tool(
                "edit_node",
                &json!({ "id": "a", "version": version, "text": RECAP }),
            )
        }
        None if last.to_string().contains("clicked Recap in Cipó") => {
            use_tool("read_node", &json!({ "id": "a" }))
        }
        _ => json!({ "type": "text", "text": "Done." }),
    }
}

fn version(result: &Value) -> String {
    let content = &result["content"];
    let text = content[0]["text"].as_str().or(content.as_str());
    let node: Value = serde_json::from_str(text.unwrap_or_default()).unwrap_or_default();
    node["version"].as_str().unwrap_or_default().to_owned()
}

fn use_tool(name: &str, input: &Value) -> Value {
    json!({
        "type": "tool_use",
        "id": format!("toolu_{name}"),
        "name": format!("mcp__cipo__{name}"),
        "input": input,
    })
}

/// An answer with one part, as the API streams it.
fn events(part: &Value) -> String {
    let (begin, delta, stop) = match part["type"].as_str() {
        Some("tool_use") => {
            let mut begin = part.clone();
            begin["input"] = json!({});
            let input = part["input"].to_string();
            let delta = json!({ "type": "input_json_delta", "partial_json": input });
            (begin, delta, "tool_use")
        }
        _ => (
            json!({ "type": "text", "text": "" }),
            json!({ "type": "text_delta", "text": part["text"] }),
            "end_turn",
        ),
    };
    // Claude Code joins answers that have the same one.
    let id = format!("msg_{}", part["id"].as_str().unwrap_or("text"));
    let message = json!({
        "id": id, "type": "message", "role": "assistant", "model": "claude-opus-5-6", "content": [],
        "stop_reason": null, "stop_sequence": null, "usage": { "input_tokens": 1, "output_tokens": 1 },
    });
    let events = [
        json!({ "type": "message_start", "message": message }),
        json!({ "type": "content_block_start", "index": 0, "content_block": begin }),
        json!({ "type": "content_block_delta", "index": 0, "delta": delta }),
        json!({ "type": "content_block_stop", "index": 0 }),
        json!({
            "type": "message_delta",
            "delta": { "stop_reason": stop, "stop_sequence": null },
            "usage": { "output_tokens": 1 },
        }),
        json!({ "type": "message_stop" }),
    ];
    let line = |event: &Value| {
        let name = event["type"].as_str().unwrap_or_default();
        format!("event: {name}\ndata: {event}\n\n")
    };
    events.iter().map(line).collect()
}
