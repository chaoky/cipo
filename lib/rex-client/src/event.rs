use crate::{ListeningPort, listening_ports::read_listening_ports};
use serde_json::Value;

/// Something happened to a terminal, given by its block's ID.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Event {
    /// Its program or that program's status is another one now.
    Changed(String),
    /// It's gone.
    Closed(String),
    /// Its programs listen on other ports now, such as a dev server that started or stopped.
    ListeningPortsChanged {
        block: String,
        ports: Vec<ListeningPort>,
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
            "ports_changed" => Some(Self::ListeningPortsChanged {
                ports: read_listening_ports(&payload["payload"]),
                block,
            }),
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
        let ports = message(json!({ "type": "block_event", "payload": {
            "block_id": "b", "name": "ports_changed", "payload": { "status": "ok", "ports": [
                { "port": 5173, "address": "127.0.0.1", "protocol": "tcp" },
            ]},
        }}));
        let Some(Event::ListeningPortsChanged { block, ports }) = Event::read(&ports) else {
            panic!("ports_changed wasn't read");
        };
        assert_eq!((block.as_str(), ports[0].number), ("b", 5173));
        let other = message(json!({ "type": "window_focused", "payload": {} }));
        assert_eq!(Event::read(&other), None);
    }
}
