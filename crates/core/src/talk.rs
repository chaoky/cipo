//! What's left of an agent's conversation on this computer. Claude Code keeps it, and deletes old ones.

use crate::{Kind, Node, Running};
use std::collections::BTreeMap;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Talk {
    /// Nothing was ever said, so it starts with an empty conversation.
    New,
    Here,
    /// Claude Code has deleted it.
    Expired,
    /// Its summary came from another computer, through git.
    Elsewhere,
}

/// By node. For one that's missing here, there's nothing to know.
pub type Talks = BTreeMap<String, Talk>;

/// `has_transcript` is about the conversation that's saved for the node.
pub fn talk(node: &Node, running: Option<&Running>, has_transcript: bool) -> Talk {
    let saved = running.is_some_and(|running| running.claude_session.is_some());
    let is_unused = running.is_some_and(|running| running.unused);
    let has_summary = !node.body.is_empty();
    match (node.kind, saved) {
        (Kind::Note | Kind::Terminal, _) => Talk::New,
        (Kind::Agent, true) if has_transcript => Talk::Here,
        (Kind::Agent, true) if is_unused => Talk::New,
        (Kind::Agent, true) => Talk::Expired,
        (Kind::Agent, false) if has_summary => Talk::Elsewhere,
        (Kind::Agent, _) => Talk::New,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::graph::tests::project;

    #[test]
    fn a_conversation_is_here_or_there_is_a_reason() {
        let mut node = project(&[("a", "")]).nodes.remove(0);
        node.kind = Kind::Agent;
        let mut talk_of = |saved: bool, transcript, unused: bool, summary: &str| {
            node.body = summary.into();
            let running = Running {
                claude_session: saved.then(|| "talk".into()),
                unused,
                ..Default::default()
            };
            talk(&node, Some(&running), transcript)
        };
        assert_eq!(talk_of(true, true, false, ""), Talk::Here);
        assert_eq!(talk_of(true, true, true, "Text"), Talk::Here);
        assert_eq!(talk_of(true, false, true, ""), Talk::New);
        assert_eq!(
            talk_of(true, false, true, "Text"),
            Talk::New,
            "after /clear"
        );
        // Also from before teia noted whether it was used.
        assert_eq!(talk_of(true, false, false, "Text"), Talk::Expired);
        assert_eq!(talk_of(true, false, false, ""), Talk::Expired);
        assert_eq!(talk_of(false, false, false, "Text"), Talk::Elsewhere);
        assert_eq!(talk_of(false, false, false, ""), Talk::New);
        node.body = "Text".into();
        assert_eq!(talk(&node, None, false), Talk::Elsewhere);
        node.kind = Kind::Note;
        assert_eq!(talk(&node, None, false), Talk::New);
    }
}
