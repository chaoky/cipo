use crate::{Client, TERMINAL};
use anyhow::{Context, Result};
use serde_json::{Value, json};
use std::path::PathBuf;

/// A terminal in Rex.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Block {
    pub session: String,
    pub id: String,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Size {
    pub cols: u16,
    pub rows: u16,
    /// Of one cell, in physical pixels.
    pub cell: (u32, u32),
}

impl Size {
    fn json(self) -> Value {
        json!({
            "columns": self.cols,
            "rows": self.rows,
            "cell_width_px": self.cell.0,
            "cell_height_px": self.cell.1,
        })
    }
}

/// What to run in a new terminal.
#[derive(Clone, Debug, Default)]
pub struct Spawn {
    pub label: String,
    /// The user's own shell runs it, so that it's found as it would be in a terminal. Empty for
    /// just the shell.
    pub command: Vec<String>,
    /// `none` runs `command` directly. `None` is the user's own shell.
    pub shell: Option<String>,
    pub cwd: PathBuf,
    pub env: Vec<(String, String)>,
    /// Typed in once the shell is ready.
    pub typed: String,
    pub size: Option<Size>,
    /// Rex's `theme` object.
    pub theme: Value,
}

impl Spawn {
    fn options(&self) -> Value {
        let mut options = json!({
            "cwd": self.cwd,
            "env": self.env.iter().cloned().map(|(k, v)| (k, Value::from(v)))
                .collect::<serde_json::Map<_, _>>(),
            // Keeps the last output on screen when the program ends.
            "exit": { "on_completion": false },
        });
        if !self.command.is_empty() {
            options["command"] = json!(self.command);
        }
        if let Some(shell) = &self.shell {
            options["shell"] = json!(shell);
            // Without a shell there is nothing to log in with, and some programs fail to start.
            options["login"] = json!(shell != "none");
        }
        if !self.typed.is_empty() {
            options["initial_input"] = json!(self.typed);
        }
        if let Some(size) = self.size {
            options["size"] = size.json();
        }
        if !self.theme.is_null() {
            options["theme"] = self.theme.clone();
        }
        options
    }
}

/// What a program says it's doing, through OSC 7501. Claude Code does this.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Status {
    /// `idle`, `working`, `done`, `blocked` or `error`.
    pub state: String,
    /// The question or the error, for example.
    pub message: String,
}

impl Status {
    fn read(record: &Value) -> Self {
        let text = |key: &str| record[key].as_str().unwrap_or_default().to_owned();
        Self {
            state: text("state"),
            message: text("msg"),
        }
    }
}

impl Client {
    /// Subscribes to every event and finds or creates the session with this name. Returns its ID and
    /// the server's own, which changes when Rex restarts.
    pub async fn open_session(&self, label: &str) -> Result<(String, String)> {
        let start = self
            .call(
                "session.bootstrap",
                json!({ "event_scope": "all", "attach_session_ids": [] }),
            )
            .await?;
        let instance = start["server_status"]["instance_id"]
            .as_str()
            .context("Rex didn't say who it is")?
            .to_owned();
        let sessions = self.call("session.list", json!({})).await?;
        let found = sessions["sessions"]
            .as_array()
            .into_iter()
            .flatten()
            .find(|s| s["label"] == label)
            .and_then(|s| s["session_id"].as_str())
            .map(str::to_owned);
        let session = match found {
            Some(session) => session,
            None => self
                .call("session.create", json!({ "label": label }))
                .await?["session_id"]
                .as_str()
                .context("Rex created no session")?
                .to_owned(),
        };
        self.call("session.attach", json!({ "session_id": session }))
            .await?;
        Ok((session, instance))
    }

    pub async fn blocks(&self, session: &str) -> Result<Vec<Block>> {
        let answer = self
            .call("session.list_blocks", json!({ "session_id": session }))
            .await?;
        Ok(answer["blocks"]
            .as_array()
            .into_iter()
            .flatten()
            .filter_map(|b| b["block_id"].as_str())
            .map(|id| Block {
                session: session.into(),
                id: id.into(),
            })
            .collect())
    }

    /// Starts a terminal in a window of its own.
    pub async fn spawn(&self, session: &str, spawn: &Spawn) -> Result<Block> {
        let answer = self
            .call(
                "session.new_window",
                json!({
                    "session_id": session,
                    "window_label": spawn.label,
                    "layout": { "block": {
                        "flavor": TERMINAL,
                        "label": spawn.label,
                        "options": spawn.options(),
                    }},
                }),
            )
            .await?;
        Ok(Block {
            session: session.into(),
            id: answer["block_ids"][0]
                .as_str()
                .context("Rex started no terminal")?
                .into(),
        })
    }

    pub async fn close(&self, block: &Block) -> Result<()> {
        self.call(
            "block.close",
            json!({ "session_id": block.session, "block_id": block.id }),
        )
        .await
        .map(drop)
    }

    /// Calls one of the terminal's own methods.
    pub async fn method(&self, block: &Block, method: &str, args: Value) -> Result<Value> {
        self.call(
            "block.method",
            json!({
                "session_id": block.session,
                "block_id": block.id,
                "method": method,
                "args": args,
            }),
        )
        .await
    }

    /// Resizes the terminal. Rex holds a resize back while another client owns the terminal, so this
    /// takes it over first.
    pub async fn resize(&self, block: &Block, size: Size) -> Result<()> {
        self.call(
            "session.own_block",
            json!({
                "session_id": block.session,
                "block_ids": [block.id],
                "mode": "take",
            }),
        )
        .await?;
        self.method(block, "resize", size.json()).await.map(drop)
    }

    /// Sends a key, paste or mouse event. See [`crate::input`].
    pub async fn input(&self, block: &Block, event: Value) -> Result<()> {
        self.call(
            "block.event",
            json!({
                "session_id": block.session,
                "block_id": block.id,
                "event": event,
            }),
        )
        .await
        .map(drop)
    }

    /// What the program last said it's doing, if it ever did.
    pub async fn status(&self, block: &Block) -> Result<Option<Status>> {
        let answer = self.method(block, "program_status", json!({})).await?;
        Ok(answer["records"]
            .as_array()
            .into_iter()
            .flatten()
            .find(|r| r["id"].as_str().unwrap_or_default().is_empty())
            .map(Status::read))
    }

    /// Whether something other than the shell itself is running, and whether the shell has ended.
    pub async fn activity(&self, block: &Block) -> Result<(bool, bool)> {
        let answer = self.method(block, "process", json!({})).await?;
        let (child, foreground) = (&answer["child"]["pid"], &answer["foreground"]["pid"]);
        Ok((
            foreground.is_number() && foreground != child,
            !child.is_number(),
        ))
    }
}

/// Which terminal an event is about, with the event's name and content.
pub fn block_event(event: &Value) -> Option<(&str, &str, &Value)> {
    let event = &event["payload"]["payload"]["event"];
    let payload = &event["payload"];
    let block = payload["block_id"].as_str()?;
    if event["type"] == "block_event" {
        Some((block, payload["name"].as_str()?, &payload["payload"]))
    } else {
        Some((block, event["type"].as_str()?, payload))
    }
}
