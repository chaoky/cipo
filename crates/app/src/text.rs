//! Markdown as blocks. Slint's styled text draws what's within a paragraph; headings, checkboxes and
//! code are drawn by the UI.

use crate::ui::{BlockKind, TextBlock};
use slint::{SharedString, StyledText};
use std::{
    iter::{self, Peekable},
    str::Lines,
};

pub fn blocks(markdown: &str) -> Vec<TextBlock> {
    let mut lines = markdown.lines().peekable();
    iter::from_fn(|| next_block(&mut lines)).collect()
}

fn next_block(lines: &mut Peekable<Lines>) -> Option<TextBlock> {
    let line = lines.find(|line| !line.trim().is_empty())?;
    if is_fence(line) {
        return Some(code(lines.take_while(|line| !is_fence(line)).collect()));
    }
    if let Some((kind, rest)) = marked(line) {
        return Some(styled(kind, rest));
    }
    let more = iter::from_fn(|| lines.next_if(|line| is_plain(line)));
    let paragraph: Vec<_> = iter::once(line).chain(more).map(str::trim).collect();
    Some(styled(BlockKind::Paragraph, &paragraph.join(" ")))
}

fn is_fence(line: &str) -> bool {
    line.trim().starts_with("```")
}

/// Goes on with the paragraph above it.
fn is_plain(line: &str) -> bool {
    !line.trim().is_empty() && !is_fence(line) && marked(line).is_none()
}

/// A line that's a block by itself, without its mark.
fn marked(line: &str) -> Option<(BlockKind, &str)> {
    [
        ("- [ ] ", BlockKind::Task),
        ("- [x] ", BlockKind::Done),
        ("- ", BlockKind::Bullet),
        ("* ", BlockKind::Bullet),
        ("# ", BlockKind::Heading),
        ("## ", BlockKind::Heading),
        ("### ", BlockKind::Heading),
    ]
    .into_iter()
    .find_map(|(mark, kind)| Some((kind, line.trim().strip_prefix(mark)?)))
}

fn code(lines: Vec<&str>) -> TextBlock {
    TextBlock {
        kind: BlockKind::Code,
        code: lines.join("\n").into(),
        text: StyledText::default(),
    }
}

fn styled(kind: BlockKind, markdown: &str) -> TextBlock {
    let markdown = match kind {
        BlockKind::Heading => format!("**{markdown}**"),
        _ => markdown.into(),
    };
    TextBlock {
        kind,
        // Markdown that Slint doesn't know, such as an image, is shown as written.
        text: StyledText::from_markdown(&markdown)
            .unwrap_or_else(|_| StyledText::from_plain_text(&markdown)),
        code: SharedString::default(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn splits_a_summary_into_blocks() {
        let text = "## Next\n- [x] One\n- [ ] Two [Card](node:card)\n\nA line\nand more\n\n```\na  b\n```\n- **Bold**";
        let blocks = blocks(text);
        use BlockKind::*;
        let kinds: Vec<_> = blocks.iter().map(|b| b.kind).collect();
        assert_eq!(kinds, [Heading, Done, Task, Paragraph, Code, Bullet]);
        assert_eq!(blocks[4].code, "a  b");
        assert_eq!(
            blocks[2].text,
            StyledText::from_markdown("Two [Card](node:card)").unwrap()
        );
        assert_eq!(
            blocks[3].text,
            StyledText::from_markdown("A line and more").unwrap()
        );
    }
}
