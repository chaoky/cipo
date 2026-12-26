//! A message to a running Claude Code, like those that its sessions send each other.

use serde_json::json;

/// The line that hands a message to Claude Code over its socket.
///
/// The socket is documented, but this line isn't: it's what Claude Code's own `SendMessage` writes, as of 2.1.355.
/// Claude Code drops a line that it doesn't know without a word, so run the ignored test `real_claude` after an
/// update. It only names Cipó: more would claim that another Claude Code session sends it.
pub(crate) fn message_line(text: &str) -> String {
    let content =
        format!("<cross-session-message from-name=\"cipo\">\n{text}\n</cross-session-message>");
    let message = json!({ "type": "user", "message": { "role": "user", "content": content } });
    format!("{message}\n")
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::RECAP_PROMPT;
    use serde_json::Value;

    #[test]
    fn a_message_is_one_line_with_the_whole_text_from_cipo() {
        let line = message_line(RECAP_PROMPT);
        assert_eq!(line.find('\n'), Some(line.len() - 1));
        let message: Value = serde_json::from_str(&line).unwrap();
        assert_eq!(message["type"], "user");
        let content = message["message"]["content"].as_str().unwrap();
        assert!(content.contains(RECAP_PROMPT) && content.contains("from-name=\"cipo\""));
        assert!(!content.contains("from=") && !content.contains("from-mode"));
        assert!(message.get("from").is_none());
    }
}
