//! What's left of an agent's conversation on this computer. Claude Code keeps it, and deletes old ones.

use crate::{Kind, Node, NodeRunState};
use std::collections::BTreeMap;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ConversationState {
    /// Nothing was ever said, so it starts with an empty conversation.
    New,
    Here,
    /// Claude Code has deleted it.
    Expired,
    /// Its recap came from another computer, through git.
    Elsewhere,
}

/// By node. For one that's missing here, there's nothing to know.
pub type ConversationStates = BTreeMap<String, ConversationState>;

/// `has_transcript` is about the conversation that's saved for the node.
pub fn conversation_state(
    node: &Node,
    running: Option<&NodeRunState>,
    has_transcript: bool,
) -> ConversationState {
    let saved = running.is_some_and(|running| running.claude_session.is_some());
    let is_unused = running.is_some_and(|running| running.unused);
    let has_recap = !node.body.is_empty();
    match (node.kind, saved) {
        (Kind::Note | Kind::Terminal, _) => ConversationState::New,
        (Kind::Agent, true) if has_transcript => ConversationState::Here,
        (Kind::Agent, true) if is_unused => ConversationState::New,
        (Kind::Agent, true) => ConversationState::Expired,
        (Kind::Agent, false) if has_recap => ConversationState::Elsewhere,
        (Kind::Agent, _) => ConversationState::New,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::map::graph::tests::project;

    #[test]
    fn a_conversation_is_here_or_there_is_a_reason() {
        let mut node = project(&[("a", "")]).nodes.remove(0);
        node.kind = Kind::Agent;
        let mut talk_of = |saved: bool, transcript, unused: bool, recap: &str| {
            node.body = recap.into();
            let running = NodeRunState {
                claude_session: saved.then(|| "talk".into()),
                unused,
                ..Default::default()
            };
            conversation_state(&node, Some(&running), transcript)
        };
        assert_eq!(talk_of(true, true, false, ""), ConversationState::Here);
        assert_eq!(talk_of(true, true, true, "Text"), ConversationState::Here);
        assert_eq!(talk_of(true, false, true, ""), ConversationState::New);
        assert_eq!(
            talk_of(true, false, true, "Text"),
            ConversationState::New,
            "after /clear"
        );
        // Also from before Cipó noted whether it was used.
        assert_eq!(
            talk_of(true, false, false, "Text"),
            ConversationState::Expired
        );
        assert_eq!(talk_of(true, false, false, ""), ConversationState::Expired);
        assert_eq!(
            talk_of(false, false, false, "Text"),
            ConversationState::Elsewhere
        );
        assert_eq!(talk_of(false, false, false, ""), ConversationState::New);
        node.body = "Text".into();
        assert_eq!(
            conversation_state(&node, None, false),
            ConversationState::Elsewhere
        );
        node.kind = Kind::Note;
        assert_eq!(
            conversation_state(&node, None, false),
            ConversationState::New
        );
    }
}
