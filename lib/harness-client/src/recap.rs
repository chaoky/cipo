//! What a running agent is asked when the user clicks Recap.

/// What the agent reads. The first line is what the user sees in its terminal.
pub const RECAP_PROMPT: &str = "\
Write a recap of this conversation into your Cipó node
The user clicked Recap in Cipó. Read your node with read_node, then replace its text with edit_node. Write for \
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
