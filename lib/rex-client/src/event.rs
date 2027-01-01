use serde_json::Value;

/// Something happened to a terminal, given by its block's ID.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Event {
    /// Its program or that program's status is another one now.
    Changed(String),
    /// It's gone.
    Closed(String),
    /// Its program copied text, with OSC 52, as Claude Code's `/copy` and Neovim's yank do. Rex itself puts
    /// nothing on the computer's clipboard: that's up to the client.
    ProgramCopiedText {
        block: String,
        copy: ProgramClipboardCopy,
    },
}

/// What Rex tells of a copy that a program made. A small copy comes whole with the event; a larger one is kept by
/// Rex for about a minute, to be read by its ID with [`crate::Client::read_program_clipboard_copy`].
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ProgramClipboardCopy {
    /// Rex's number for this copy in its terminal.
    pub copy_id: u64,
    /// The length of the whole copied text, in bytes.
    pub total_bytes: u64,
    /// The whole text, when it was small enough to come with the event.
    pub text_if_sent_whole: Option<String>,
}

impl Event {
    /// `None` for the many events Cipó has no use for.
    pub(crate) fn read(message: &Value) -> Option<Self> {
        let event = &message["payload"]["payload"]["event"];
        let payload = &event["payload"];
        let block = payload["block_id"].as_str()?.to_owned();
        // A block's own events are wrapped once more.
        let name = match event["type"].as_str()? {
            "block_event" => payload["name"].as_str()?,
            name => name,
        };
        match name {
            "process_changed"
            | "program_status_changed"
            | "program_status_removed"
            | "child_exited" => Some(Self::Changed(block)),
            "block_closed" => Some(Self::Closed(block)),
            "clipboard_written" => Some(Self::ProgramCopiedText {
                block,
                copy: ProgramClipboardCopy::read(&payload["payload"])?,
            }),
            _ => None,
        }
    }
}

impl ProgramClipboardCopy {
    /// From the payload of `clipboard_written`: `{"text": "copy", "id": 1, "bytes": 4}`, where `text` is left out
    /// of a large copy.
    fn read(payload: &Value) -> Option<Self> {
        let copy_id = payload["id"].as_u64()?;
        let total_bytes = payload["bytes"].as_u64()?;
        // Text that falls short of the copy's length is only its start, so it's read again from Rex.
        let text_if_sent_whole = payload["text"]
            .as_str()
            .filter(|text| text.len() as u64 == total_bytes)
            .map(str::to_owned);
        Some(Self {
            copy_id,
            total_bytes,
            text_if_sent_whole,
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn message(event: Value) -> Value {
        json!({ "type": "event", "payload": { "type": "session_event", "payload": {
            "session_id": "s", "event": event,
        }}})
    }

    fn block_event(name: &str, payload: Value) -> Value {
        message(json!({ "type": "block_event", "payload": {
            "block_id": "b", "name": name, "payload": payload,
        }}))
    }

    #[test]
    fn reads_events_of_blocks_and_of_the_session() {
        let status = block_event("program_status_changed", json!({}));
        assert_eq!(Event::read(&status), Some(Event::Changed("b".into())));
        let closed = message(json!({ "type": "block_closed", "payload": { "block_id": "b" } }));
        assert_eq!(Event::read(&closed), Some(Event::Closed("b".into())));
        let other = message(json!({ "type": "window_focused", "payload": {} }));
        assert_eq!(Event::read(&other), None);
    }

    #[test]
    fn a_small_copy_comes_whole_with_the_event() {
        let copied = block_event(
            "clipboard_written",
            json!({ "text": "copy", "id": 1, "bytes": 4 }),
        );
        let copy = ProgramClipboardCopy {
            copy_id: 1,
            total_bytes: 4,
            text_if_sent_whole: Some("copy".into()),
        };
        assert_eq!(
            Event::read(&copied),
            Some(Event::ProgramCopiedText {
                block: "b".into(),
                copy
            })
        );
    }

    #[test]
    fn a_large_copy_comes_without_its_text_and_is_read_later() {
        let copied = block_event("clipboard_written", json!({ "id": 7, "bytes": 90000 }));
        let Some(Event::ProgramCopiedText { copy, .. }) = Event::read(&copied) else {
            panic!("not a copy");
        };
        assert_eq!((copy.copy_id, copy.total_bytes), (7, 90000));
        assert_eq!(copy.text_if_sent_whole, None);
        // Only a part of it came, so the whole is read from Rex.
        let cut = block_event(
            "clipboard_written",
            json!({ "text": "cop", "id": 8, "bytes": 4 }),
        );
        let Some(Event::ProgramCopiedText { copy, .. }) = Event::read(&cut) else {
            panic!("not a copy");
        };
        assert_eq!(copy.text_if_sent_whole, None);
    }

    #[test]
    fn a_copy_without_its_number_is_left_out() {
        let copied = block_event("clipboard_written", json!({ "text": "copy" }));
        assert_eq!(Event::read(&copied), None);
    }
}
