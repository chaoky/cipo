//! Markdown as blocks. Slint's styled text draws what's within a paragraph; headings, checkboxes and
//! code are drawn by the UI.

use crate::ui::{BlockKind, TextBlock};
use slint::StyledText;

pub fn blocks(markdown: &str) -> Vec<TextBlock> {
    let mut blocks = vec![];
    let mut paragraph = String::new();
    let mut lines = markdown.lines();
    while let Some(line) = lines.next() {
        let trimmed = line.trim();
        if trimmed.starts_with("```") {
            end(&mut paragraph, &mut blocks);
            let code: Vec<_> = lines
                .by_ref()
                .take_while(|l| !l.trim().starts_with("```"))
                .collect();
            blocks.push(TextBlock {
                kind: BlockKind::Code,
                code: code.join("\n").into(),
                text: StyledText::default(),
            });
            continue;
        }
        let special = [
            ("- [ ] ", BlockKind::Task),
            ("- [x] ", BlockKind::Done),
            ("- ", BlockKind::Bullet),
            ("* ", BlockKind::Bullet),
            ("# ", BlockKind::Heading),
            ("## ", BlockKind::Heading),
            ("### ", BlockKind::Heading),
        ]
        .into_iter()
        .find_map(|(mark, kind)| Some((trimmed.strip_prefix(mark)?, kind)));
        match special {
            Some((rest, BlockKind::Heading)) => {
                end(&mut paragraph, &mut blocks);
                blocks.push(styled(BlockKind::Heading, &format!("**{rest}**")));
            }
            Some((rest, kind)) => {
                end(&mut paragraph, &mut blocks);
                blocks.push(styled(kind, rest));
            }
            None if trimmed.is_empty() => end(&mut paragraph, &mut blocks),
            None => {
                if !paragraph.is_empty() {
                    paragraph.push(' ');
                }
                paragraph += trimmed;
            }
        }
    }
    end(&mut paragraph, &mut blocks);
    blocks
}

fn end(paragraph: &mut String, blocks: &mut Vec<TextBlock>) {
    if !paragraph.is_empty() {
        blocks.push(styled(BlockKind::Paragraph, paragraph));
        paragraph.clear();
    }
}

fn styled(kind: BlockKind, markdown: &str) -> TextBlock {
    TextBlock {
        kind,
        // Markdown that Slint doesn't know, such as an image, is shown as written.
        text: StyledText::from_markdown(markdown)
            .unwrap_or_else(|_| StyledText::from_plain_text(markdown)),
        code: Default::default(),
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
