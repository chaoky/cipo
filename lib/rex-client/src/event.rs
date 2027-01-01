use serde_json::Value;

/// Something happened to a terminal, given by its block's ID.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Event {
    /// Its program or that program's status is another one now.
    Changed(String),
    /// It's gone.
    Closed(String),
    /// Its program rang the terminal's bell.
    RangTheBell(String),
    /// Its program asked for a desktop notification, with OSC 9 or OSC 777. OSC 9 sends only a body, so its
    /// title is empty.
    AskedForDesktopNotification {
        block: String,
        title: String,
        body: String,
    },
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
            "bell" => Some(Self::RangTheBell(block)),
            "desktop_notification" => {
                let said = &payload["payload"];
                let text = |field: &str| said[field].as_str().unwrap_or_default().to_owned();
                Some(Self::AskedForDesktopNotification {
                    block,
                    title: text("title"),
                    body: text("body"),
                })
            }
            _ => None,
        }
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

    #[test]
    fn reads_events_of_blocks_and_of_the_session() {
        let status = message(json!({ "type": "block_event", "payload": {
            "block_id": "b", "name": "program_status_changed", "payload": {},
        }}));
        assert_eq!(Event::read(&status), Some(Event::Changed("b".into())));
        let closed = message(json!({ "type": "block_closed", "payload": { "block_id": "b" } }));
        assert_eq!(Event::read(&closed), Some(Event::Closed("b".into())));
        let other = message(json!({ "type": "window_focused", "payload": {} }));
        assert_eq!(Event::read(&other), None);
    }

    /// As `rex events` prints them for `printf '\a'` and `printf '\e]9;hello\a'`.
    #[test]
    fn reads_a_bell_and_a_programs_desktop_notification() {
        let bell = message(json!({ "type": "block_event", "payload": {
            "block_id": "b", "creator_name": "com.superlogical.terminal", "name": "bell", "payload": {},
        }}));
        assert_eq!(Event::read(&bell), Some(Event::RangTheBell("b".into())));
        let notification = message(json!({ "type": "block_event", "payload": {
            "block_id": "b", "creator_name": "com.superlogical.terminal", "name": "desktop_notification",
            "payload": { "title": "", "body": "hello" },
        }}));
        assert_eq!(
            Event::read(&notification),
            Some(Event::AskedForDesktopNotification {
                block: "b".into(),
                title: String::new(),
                body: "hello".into(),
            })
        );
    }
}
