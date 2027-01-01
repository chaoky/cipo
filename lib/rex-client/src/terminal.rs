//! What Rex can do with terminals.

#[cfg(feature = "client")]
use crate::{
    Client, Input, ListeningPort, SpawnRequest, Theme, listening_ports::read_listening_ports,
};
#[cfg(feature = "client")]
use anyhow::{Context, Result, ensure};
use serde_json::{Value, json};

/// Rex's name for a block that runs a program in a terminal.
const FLAVOR: &str = "com.superlogical.terminal.shell";

/// The most to ask Rex for at once, in bytes. It can give less.
const MOST: u64 = 983_040;

/// A group of terminals.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Session {
    pub id: String,
    /// The server's own ID, which is a new one after Rex restarts.
    pub server: String,
}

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

/// What a program says it's doing, through OSC 7501. Claude Code does this.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Status {
    /// Waiting for the user's next request.
    Idle,
    /// On this, or empty if it doesn't say.
    Working(String),
    /// Waiting for an answer to this question.
    Blocked(String),
    Error(String),
    /// Done, or one this version doesn't know.
    Other,
}

/// What Rex itself sees of a terminal's program.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Activity {
    /// Only the program it was started with is there.
    Quiet,
    /// That one has started another, as a shell does with a command.
    Busy,
    Ended,
}

#[cfg(feature = "client")]
impl Client {
    /// Subscribes to every event, and finds or creates the session with this name.
    pub async fn open_session(&self, label: &str) -> Result<Session> {
        let server = self.subscribe().await?;
        let id = match self.find_session(label).await? {
            Some(id) => id,
            None => self.create_session(label).await?,
        };
        self.call("session.attach", json!({ "session_id": id }))
            .await?;
        Ok(Session { id, server })
    }

    async fn subscribe(&self) -> Result<String> {
        let scope = json!({ "event_scope": "all", "attach_session_ids": [] });
        let answer = self.call("session.bootstrap", scope).await?;
        text(&answer["server_status"]["instance_id"]).context("Rex didn't say who it is")
    }

    async fn find_session(&self, label: &str) -> Result<Option<String>> {
        let answer = self.call("session.list", json!({})).await?;
        let found = items(&answer["sessions"]).find(|s| s["label"] == label);
        Ok(found.and_then(|s| text(&s["session_id"])))
    }

    async fn create_session(&self, label: &str) -> Result<String> {
        // With the same key, programs that get here at the same time are given the same session.
        let request = json!({ "label": label, "idempotency_key": format!("cipo:{label}") });
        let answer = self.call("session.create", request).await?;
        text(&answer["session_id"]).context("Rex created no session")
    }

    pub async fn blocks(&self, session: &Session) -> Result<Vec<Block>> {
        let request = json!({ "session_id": session.id });
        let answer = self.call("session.list_blocks", request).await?;
        Ok(items(&answer["blocks"])
            .filter_map(|block| text(&block["block_id"]))
            .map(|id| session.block(id))
            .collect())
    }

    /// Starts a terminal in a window of its own.
    pub async fn spawn(&self, session: &Session, spawn: &SpawnRequest) -> Result<Block> {
        let request = json!({
            "session_id": session.id,
            "window_label": spawn.label,
            "layout": { "block": {
                "flavor": FLAVOR,
                "label": spawn.label,
                "options": spawn.options(),
            }},
        });
        let answer = self.call("session.new_window", request).await?;
        text(&answer["block_ids"][0])
            .map(|id| session.block(id))
            .context("Rex started no terminal")
    }

    pub async fn close(&self, block: &Block) -> Result<()> {
        self.block_call("block.close", block, json!({}))
            .await
            .map(drop)
    }

    /// Resizes the terminal. Rex holds a resize back while another client owns the terminal, so this
    /// takes it over first.
    pub async fn resize(&self, block: &Block, size: Size) -> Result<()> {
        let take = json!({
            "session_id": block.session,
            "block_ids": [block.id],
            "mode": "take",
        });
        self.call("session.own_block", take).await?;
        self.method(block, "resize", size.json()).await.map(drop)
    }

    /// Changes the colours of the terminal, also for what's on it already. Like a resize, this only
    /// takes effect for the owner, so call it after that.
    pub async fn set_theme(&self, block: &Block, theme: Theme) -> Result<()> {
        self.method(block, "set_theme", theme.json())
            .await
            .map(drop)
    }

    /// Rex turns this into the bytes the running program expects.
    pub async fn input(&self, block: &Block, input: &Input) -> Result<()> {
        self.block_call("block.event", block, json!({ "event": input.json() }))
            .await
            .map(drop)
    }

    /// What the program last said it's doing, if it ever did.
    pub async fn status(&self, block: &Block) -> Result<Option<Status>> {
        let answer = self.method(block, "program_status", json!({})).await?;
        // A record with an ID is about a part of the program.
        let own = |record: &&Value| record["id"].as_str().unwrap_or_default().is_empty();
        Ok(items(&answer["records"]).find(own).map(Status::read))
    }

    pub async fn activity(&self, block: &Block) -> Result<Activity> {
        self.method(block, "process", json!({}))
            .await
            .map(|answer| Activity::read(&answer))
    }

    /// The TCP ports that the terminal's programs listen on. Rex tells of later changes with
    /// `Event::ListeningPortsChanged`.
    pub async fn listening_ports(&self, block: &Block) -> Result<Vec<ListeningPort>> {
        self.method(block, "ports", json!({}))
            .await
            .map(|answer| read_listening_ports(&answer))
    }

    /// The screen as text with escape codes, below everything that has scrolled away. An error if the end of it
    /// can't be read, because that's the screen.
    pub async fn screen(&self, block: &Block) -> Result<String> {
        const MISSING: &str = "Rex didn't say what's on the screen";
        let whole = json!({ "format": "vt", "max_bytes": MOST });
        let first = self.method(block, "format", whole).await?;
        let mut screen = text(&first["content"]).context(MISSING)?;
        // With an ID, that was only the start.
        let id = &first["id"];
        let mut is_whole = id.is_null();
        while !is_whole {
            let next = json!({ "id": id, "offset": screen.len(), "max_bytes": MOST });
            let part = self.method(block, "blob_read", next).await?;
            let data = part["data"].as_str().context(MISSING)?;
            is_whole = part["eof"] == true;
            ensure!(is_whole || !data.is_empty(), MISSING);
            screen.push_str(data);
        }
        Ok(screen)
    }

    /// Calls one of the terminal's own methods.
    pub(crate) async fn method(&self, block: &Block, method: &str, args: Value) -> Result<Value> {
        let request = json!({ "method": method, "args": args });
        self.block_call("block.method", block, request).await
    }

    async fn block_call(&self, method: &str, block: &Block, mut request: Value) -> Result<Value> {
        request["session_id"] = json!(block.session);
        request["block_id"] = json!(block.id);
        self.call(method, request).await
    }
}

impl Session {
    fn block(&self, id: String) -> Block {
        Block {
            session: self.id.clone(),
            id,
        }
    }
}

impl Size {
    pub(crate) fn json(self) -> Value {
        json!({
            "columns": self.cols,
            "rows": self.rows,
            "cell_width_px": self.cell.0,
            "cell_height_px": self.cell.1,
        })
    }
}

impl Status {
    fn read(record: &Value) -> Self {
        let message = || text(&record["msg"]).unwrap_or_default();
        match record["state"].as_str() {
            Some("idle") => Self::Idle,
            Some("working") => Self::Working(message()),
            Some("blocked") => Self::Blocked(message()),
            Some("error") => Self::Error(message()),
            _ => Self::Other,
        }
    }
}

impl Activity {
    fn read(answer: &Value) -> Self {
        let (child, foreground) = (&answer["child"]["pid"], &answer["foreground"]["pid"]);
        if !child.is_number() {
            Self::Ended
        } else if foreground.is_number() && foreground != child {
            Self::Busy
        } else {
            Self::Quiet
        }
    }
}

fn text(value: &Value) -> Option<String> {
    value.as_str().map(str::to_owned)
}

/// A JSON list's items, or none if it isn't one.
fn items(value: &Value) -> impl Iterator<Item = &Value> {
    value.as_array().into_iter().flatten()
}
