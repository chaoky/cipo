//! What Rex can do with terminals.

use crate::{Client, Input, Spawn, Theme};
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

/// What a terminal holds.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Output {
    Text(String),
    /// A full-screen program hides it.
    FullScreen,
}

const MISSING: &str = "Rex didn't say what's on the screen";

/// The modes of a terminal that show another screen than the one with the history.
const FULL_SCREEN: [&str; 3] = ["47", "1047", "1049"];

/// A long answer that Rex keeps for a while, to be read in parts.
struct Rest {
    id: Value,
    /// In bytes.
    total: usize,
}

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
        let request = json!({ "label": label, "idempotency_key": format!("teia:{label}") });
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
    pub async fn spawn(&self, session: &Session, spawn: &Spawn) -> Result<Block> {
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

    /// The screen as text with escape codes, below everything that has scrolled away. An error if the end of it
    /// can't be read, because that's the screen.
    pub async fn screen(&self, block: &Block) -> Result<String> {
        let (start, rest) = self.format(block, json!({ "format": "vt" })).await?;
        match rest {
            Some(rest) => self.read_on(block, &rest, start.len(), start).await,
            None => Ok(start),
        }
    }

    /// Everything the terminal still holds, as text with colours and one line for each that was printed. If
    /// that's longer than `most` bytes, only the end of it, from the start of a line if there's one nearby.
    pub async fn output(&self, block: &Block, most: usize) -> Result<Output> {
        // The modes come with it, so a full-screen program can't start or end between two questions.
        let kept = json!({ "format": "vt", "unwrap": true, "trim": true, "extra_modes": true });
        let (start, rest) = self.format(block, kept).await?;
        let (modes, text) = split_modes(&start);
        if modes.iter().any(|mode| FULL_SCREEN.contains(mode)) {
            return Ok(Output::FullScreen);
        }
        let whole = match &rest {
            Some(rest) => {
                let from = rest.total.saturating_sub(most.saturating_add(LONGEST_CODE));
                if from > start.len() {
                    let at = self.next_letter(block, rest, from).await?;
                    self.read_on(block, rest, at, String::new()).await?
                } else {
                    self.read_on(block, rest, start.len(), text.into()).await?
                }
            }
            None => text.into(),
        };
        Ok(Output::Text(end_of(&whole, most).into()))
    }

    /// The start of what a terminal holds, and where the rest is.
    async fn format(&self, block: &Block, mut how: Value) -> Result<(String, Option<Rest>)> {
        how["max_bytes"] = json!(MOST);
        let answer = self.method(block, "format", how).await?;
        let start = text(&answer["content"]).context(MISSING)?;
        let id = answer["id"].clone();
        if id.is_null() {
            return Ok((start, None));
        }
        let total = answer["total"].as_u64().context(MISSING)? as usize;
        Ok((start, Some(Rest { id, total })))
    }

    /// Adds everything from this byte on to `text`.
    async fn read_on(
        &self,
        block: &Block,
        rest: &Rest,
        mut at: usize,
        mut text: String,
    ) -> Result<String> {
        loop {
            let (part, is_end) = self.part(block, rest, at, MOST).await?;
            ensure!(is_end || !part.is_empty(), MISSING);
            at += part.len();
            text.push_str(&part);
            if is_end {
                return Ok(text);
            }
        }
    }

    /// Rex ends each part after a whole letter, but begins it in the middle of one if asked to.
    async fn next_letter(&self, block: &Block, rest: &Rest, at: usize) -> Result<usize> {
        for at in at..at + 3 {
            let (part, _) = self.part(block, rest, at, 8).await?;
            if !part.starts_with(char::REPLACEMENT_CHARACTER) {
                return Ok(at);
            }
        }
        Ok(at + 3)
    }

    /// Also says whether it's the last one.
    async fn part(
        &self,
        block: &Block,
        rest: &Rest,
        at: usize,
        most: u64,
    ) -> Result<(String, bool)> {
        let which = json!({ "id": rest.id, "offset": at, "max_bytes": most });
        let part = self.method(block, "blob_read", which).await?;
        let data = text(&part["data"]).context(MISSING)?;
        Ok((data, part["eof"] == true))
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

/// Takes the private modes that are on from the front, `ESC [ ? 7 h` or `l` for each.
fn split_modes(text: &str) -> (Vec<&str>, &str) {
    let (mut modes, mut rest) = (vec![], text);
    while let Some((mode, on, after)) = first_mode(rest) {
        modes.extend(on.then_some(mode));
        rest = after;
    }
    (modes, rest)
}

fn first_mode(text: &str) -> Option<(&str, bool, &str)> {
    let rest = text.strip_prefix("\x1b[?")?;
    let end = rest.find(|c: char| !c.is_ascii_digit())?;
    let (mode, rest) = rest.split_at(end);
    let on = rest.starts_with('h');
    Some((mode, on, rest.strip_prefix(['h', 'l'])?))
}

/// How far before a cut an escape code can begin. Links are the longest.
const LONGEST_CODE: usize = 4096;
/// How far to look for the start of a line. A line can be as long as everything else.
const NEARBY: usize = 64 * 1024;

/// The last `most` bytes, but not from the middle of a line, or of an escape code if the line is long.
fn end_of(text: &str, most: usize) -> &str {
    if text.len() <= most {
        return text;
    }
    let cut = text.ceil_char_boundary(text.len() - most);
    let near = &text[cut..text.floor_char_boundary(cut + NEARBY)];
    let start = match near.find('\n') {
        Some(end) => cut + end + 1,
        None => code_around(text, cut).unwrap_or(cut),
    };
    &text[start..]
}

/// Where the escape code ends that this place is in the middle of.
fn code_around(text: &str, cut: usize) -> Option<usize> {
    let begin = text[..cut].rfind('\x1b')?;
    let code = &text[begin..];
    let length = match code.as_bytes().get(1)? {
        b'[' => code[2..].find(|c| matches!(c, '@'..='~'))? + 3,
        b']' => code.find("\x1b\\")? + 2,
        _ => 2,
    };
    (begin + length > cut).then_some(begin + length)
}

fn text(value: &Value) -> Option<String> {
    value.as_str().map(str::to_owned)
}

/// A JSON list's items, or none if it isn't one.
fn items(value: &Value) -> impl Iterator<Item = &Value> {
    value.as_array().into_iter().flatten()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_end_starts_at_a_line_or_at_least_not_inside_a_code() {
        assert_eq!(end_of("one\r\ntwo", 9), "one\r\ntwo");
        assert_eq!(end_of("one\r\ntwo", 7), "two");
        // A single line, however long, isn't given up for the prompt below it.
        let long = "é".repeat(NEARBY);
        let text = format!("{long}\r\n$ ");
        assert_eq!(end_of(&text, text.len() - 1).len(), text.len() - 2);
        let codes = "\x1b[38;5;1mab\x1b]8;id=1;https://a.b/c\x1b\\link\x1b]8;;\x1b\\";
        let whole: Vec<_> = ["ab", "b", "", "link", "ink", "nk", "k"].into();
        let text = format!("{codes}{long}");
        for most in long.len()..text.len() {
            let end = end_of(&text, most);
            let left = end.strip_suffix(&long).unwrap();
            let is_whole = left.starts_with('\x1b') || whole.iter().any(|w| left.starts_with(w));
            assert!(is_whole && codes.ends_with(left), "{left:?}");
            assert!(!left.starts_with(['[', ']', '\\', ';']), "{left:?}");
        }
    }

    #[test]
    fn the_modes_are_taken_from_the_front() {
        for (text, modes, rest) in [
            ("$ ls", vec![], "$ ls"),
            ("\x1b[?2004h$ ", vec!["2004"], "$ "),
            (
                "\x1b[?7l\x1b[?1049h\x1b[?25lvim\x1b[?47h",
                vec!["1049"],
                "vim\x1b[?47h",
            ),
            ("\x1b[31mred", vec![], "\x1b[31mred"),
            ("\x1b[?10", vec![], "\x1b[?10"),
        ] {
            assert_eq!(split_modes(text), (modes, rest), "{text:?}");
        }
    }
}
