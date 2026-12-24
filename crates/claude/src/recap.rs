//! Asking a running agent for a recap, in a message like those that agents send each other.

use serde_json::json;

/// What the agent reads. The first line is what the user sees in its terminal.
pub const RECAP: &str = "\
Write a recap of this conversation into your teia node
The user clicked Recap in teia. Read your node with read_node, then replace its text with edit_node. Write for \
someone who comes back in a few weeks.

Use these headings, in this order, and leave out one that would be empty:
## About — one or two sentences
## Where it stopped — what works, what doesn't, and what was being done last
## What's next — open steps as `- [ ] `, the most useful one first
## Decisions — what was chosen and why, one per line. Keep the ones in the node's text that still hold
## Files — the paths that matter, with a few words each

The words after each dash only explain it. Only say what the conversation shows. Don't say that work is finished \
unless it was checked. Use the conversation's language, but keep these headings. Change nothing else, say nothing \
about it afterwards, and go on with what you were doing.";

/// The line that hands a message to Claude Code over its socket.
///
/// The socket is documented, but this line isn't: it's what Claude Code's own `SendMessage` writes, as of 2.1.355.
/// Claude Code drops a line that it doesn't know without a word, so run the ignored test `real_claude` after an
/// update. It only names teia: more would claim that another Claude Code session sends it.
pub fn message_line(text: &str) -> String {
    let content =
        format!("<cross-session-message from-name=\"teia\">\n{text}\n</cross-session-message>");
    let message = json!({ "type": "user", "message": { "role": "user", "content": content } });
    format!("{message}\n")
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::Value;

    #[test]
    fn a_message_is_one_line_with_the_whole_text_from_teia() {
        let line = message_line(RECAP);
        assert_eq!(line.find('\n'), Some(line.len() - 1));
        let message: Value = serde_json::from_str(&line).unwrap();
        assert_eq!(message["type"], "user");
        let content = message["message"]["content"].as_str().unwrap();
        assert!(content.contains(RECAP) && content.contains("from-name=\"teia\""));
        assert!(!content.contains("from=") && !content.contains("from-mode"));
        assert!(message.get("from").is_none());
    }
}
