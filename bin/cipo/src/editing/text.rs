//! Markdown as blocks. Slint's styled text draws what's within a paragraph; headings, checkboxes and
//! code are drawn by the UI.

use crate::{ui::BlockKind, ui::TextBlock, update::TextClick};
use slint::StyledText;
use std::{
    iter::{self, Enumerate, Peekable},
    str::Lines,
};

pub(crate) fn blocks(markdown: &str) -> Vec<TextBlock> {
    let mut lines = markdown.lines().enumerate().peekable();
    let mut blocks: Vec<TextBlock> = iter::from_fn(|| next_block(&mut lines)).collect();
    let all: Vec<&str> = markdown.lines().collect();
    let line_of =
        |blocks: &[TextBlock], block: usize| blocks.get(block).map_or(-1, |found| found.line);
    for block in 0..blocks.len() {
        let after_section = last_block_of_section(&blocks, &all, block) + 1;
        blocks[block].next_block_line = line_of(&blocks, block + 1);
        blocks[block].first_line_after_section = line_of(&blocks, after_section);
    }
    blocks
}

fn next_block(lines: &mut Peekable<Enumerate<Lines>>) -> Option<TextBlock> {
    let (at, line) = lines.find(|(_, line)| !line.trim().is_empty())?;
    let (block, count) = if is_fence(line) {
        let inside = lines.map(|(_, line)| line);
        let inside: Vec<_> = inside.take_while(|line| !is_fence(line)).collect();
        (code(&inside), inside.len() + 2)
    } else if let Some((kind, rest)) = marked(line) {
        (styled(kind, rest), 1)
    } else {
        let more = iter::from_fn(|| lines.next_if(|(_, line)| is_plain(line)));
        let more = more.map(|(_, line)| line);
        let paragraph: Vec<_> = iter::once(line).chain(more).map(str::trim).collect();
        (
            styled(BlockKind::Paragraph, &paragraph.join(" ")),
            paragraph.len(),
        )
    };
    Some(TextBlock {
        line: at as i32,
        lines: count as i32,
        ..block
    })
}

/// The line under the mouse. Long ones wrap, so it's a guess.
pub(crate) fn clicked_line(place: &TextClick) -> usize {
    let last = place.lines.saturating_sub(1);
    let down = (place.share.max(0.) * place.lines as f32) as usize;
    place.line + down.min(last)
}

/// Where a line ends, in bytes. Without one, or past the last one, that's the end of the text.
pub(crate) fn end_of_line(text: &str, line: Option<usize>) -> usize {
    let ends = text.match_indices('\n').map(|(at, _)| at);
    line.and_then(|line| ends.into_iter().nth(line))
        .unwrap_or(text.len())
}

/// The number of the line that a byte is on, from 0.
pub(crate) fn line_number_at_byte_offset(text: &str, offset: usize) -> usize {
    let before = text.get(..offset.min(text.len())).unwrap_or(text);
    before.matches('\n').count()
}

/// The text with the task on this line ticked, or unticked. `None` when there's no task.
pub(crate) fn ticked(text: &str, line: usize) -> Option<String> {
    let content = text.lines().nth(line)?;
    let mark = match marked(content)?.0 {
        BlockKind::Task => "x",
        BlockKind::Done => " ",
        _ => return None,
    };
    let start = line.checked_sub(1);
    let start = start.map_or(0, |before| end_of_line(text, Some(before)) + 1);
    let mark_at = start + content.find('[')? + 1;
    let (before, after) = (&text[..mark_at], &text[mark_at + 1..]);
    Some(format!("{before}{mark}{after}"))
}

/// The text with the block that starts on `from_line` moved in front of the block that starts on
/// `before_line`, or to the end. A heading takes its section along: what's under it, up to the next heading
/// as big or bigger. A list item takes the items indented under it. The blank lines inside what moves stay as
/// they were; blocks that only now meet get one between them, so that two paragraphs never run into one,
/// unless both are list items. `None` when nothing would move.
pub(crate) fn with_section_moved(
    text: &str,
    from_line: usize,
    before_line: Option<usize>,
) -> Option<String> {
    let blocks = blocks(text);
    let all: Vec<&str> = text.lines().collect();
    let start_of = |block: usize| blocks[block].line as usize;
    let end_of =
        |block: usize| ((blocks[block].line + blocks[block].lines) as usize).min(all.len());
    let first = blocks
        .iter()
        .position(|block| block.line as usize == from_line)?;
    let last = last_block_of_section(&blocks, &all, first);
    let target = match before_line {
        Some(line) => blocks
            .iter()
            .position(|block| block.line as usize == line)?,
        None => blocks.len(),
    };
    if (first..=last + 1).contains(&target) {
        return None;
    }
    let section = first..=last;
    let mut order: Vec<usize> = (0..blocks.len())
        .filter(|block| !section.contains(block))
        .collect();
    let place = order
        .iter()
        .position(|&block| block == target)
        .unwrap_or(order.len());
    order.splice(place..place, section);

    let is_list_item = |block: usize| {
        matches!(
            blocks[block].kind,
            BlockKind::Bullet | BlockKind::Task | BlockKind::Done
        )
    };
    let mut lines: Vec<&str> = all[..start_of(0)].to_vec();
    for (place, &block) in order.iter().enumerate() {
        if let Some(&before) = place.checked_sub(1).and_then(|place| order.get(place)) {
            if block == before + 1 {
                lines.extend(&all[end_of(before)..start_of(block)]);
            } else if !(is_list_item(before) && is_list_item(block)) {
                lines.push("");
            }
        }
        lines.extend(&all[start_of(block)..end_of(block)]);
    }
    lines.extend(&all[end_of(blocks.len() - 1)..]);
    let end = if text.ends_with('\n') { "\n" } else { "" };
    Some(lines.join("\n") + end)
}

/// The last block that goes along with this one when it moves.
fn last_block_of_section(blocks: &[TextBlock], all: &[&str], first: usize) -> usize {
    let line = |block: usize| {
        all.get(blocks[block].line as usize)
            .copied()
            .unwrap_or_default()
    };
    let indent = |block: usize| line(block).len() - line(block).trim_start().len();
    let heading_size = |block: usize| {
        (blocks[block].kind == BlockKind::Heading).then(|| {
            line(block)
                .trim_start()
                .chars()
                .take_while(|&c| c == '#')
                .count()
        })
    };
    let goes_along = |block: usize| match (blocks[first].kind, heading_size(first)) {
        (_, Some(size)) => heading_size(block).is_none_or(|other| other > size),
        (BlockKind::Bullet | BlockKind::Task | BlockKind::Done, _) => {
            matches!(
                blocks[block].kind,
                BlockKind::Bullet | BlockKind::Task | BlockKind::Done
            ) && indent(block) > indent(first)
        }
        _ => false,
    };
    (first + 1..blocks.len())
        .take_while(|&block| goes_along(block))
        .last()
        .unwrap_or(first)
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
        ("- [X] ", BlockKind::Done),
        ("- ", BlockKind::Bullet),
        ("* ", BlockKind::Bullet),
        ("# ", BlockKind::Heading),
        ("## ", BlockKind::Heading),
        ("### ", BlockKind::Heading),
    ]
    .into_iter()
    .find_map(|(mark, kind)| Some((kind, line.trim().strip_prefix(mark)?)))
}

fn code(lines: &[&str]) -> TextBlock {
    TextBlock {
        kind: BlockKind::Code,
        code: lines.join("\n").into(),
        text: StyledText::default(),
        ..Default::default()
    }
}

fn styled(kind: BlockKind, markdown: &str) -> TextBlock {
    let markdown = match kind {
        BlockKind::Heading => format!("**{markdown}**"),
        _ => markdown.into(),
    };
    TextBlock {
        kind,
        plain: cipo_core::plain(&markdown).into(),
        // Markdown that Slint doesn't know, such as an image, is shown as written.
        text: StyledText::from_markdown(&markdown)
            .unwrap_or_else(|_| StyledText::from_plain_text(&markdown)),
        ..Default::default()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_heading_moves_with_its_section_and_paragraphs_stay_apart() {
        let text = "# Plan\nIntro\n\n## One\nFirst\n\n### Detail\nDeep\n\n## Two\nSecond\n";
        assert_eq!(
            with_section_moved(text, 9, Some(3)).unwrap(),
            "# Plan\nIntro\n\n## Two\nSecond\n\n## One\nFirst\n\n### Detail\nDeep\n"
        );
        assert_eq!(
            with_section_moved(text, 3, None).unwrap(),
            "# Plan\nIntro\n\n## Two\nSecond\n\n## One\nFirst\n\n### Detail\nDeep\n"
        );
        // Into itself, or where it already is.
        assert_eq!(with_section_moved(text, 3, Some(6)), None);
        assert_eq!(with_section_moved(text, 3, Some(9)), None);
        assert_eq!(with_section_moved(text, 3, Some(3)), None);
        assert_eq!(with_section_moved(text, 9, None), None);
        // Only a block that starts there moves.
        assert_eq!(
            with_section_moved(text, 4, Some(0)),
            Some("First\n\n# Plan\nIntro\n\n## One\n\n### Detail\nDeep\n\n## Two\nSecond\n".into())
        );
        assert_eq!(with_section_moved(text, 5, Some(0)), None);
        let sections: Vec<_> = blocks(text)
            .iter()
            .map(|block| {
                (
                    block.line,
                    block.next_block_line,
                    block.first_line_after_section,
                )
            })
            .collect();
        assert_eq!(
            sections,
            [
                (0, 1, -1),
                (1, 3, 3),
                (3, 4, 9),
                (4, 6, 6),
                (6, 7, 9),
                (7, 9, 9),
                (9, 10, -1),
                (10, -1, -1)
            ]
        );
    }

    #[test]
    fn a_list_item_moves_with_the_items_under_it_and_stays_in_its_list() {
        let text = "- [ ] One\n  - a\n  - b\n- [x] Two\n- Three\n\nAfter";
        assert_eq!(
            with_section_moved(text, 0, Some(4)).unwrap(),
            "- [x] Two\n- [ ] One\n  - a\n  - b\n- Three\n\nAfter"
        );
        assert_eq!(
            with_section_moved(text, 4, None).unwrap(),
            "- [ ] One\n  - a\n  - b\n- [x] Two\n\nAfter\n\n- Three"
        );
        let code = "```\nfn a() {}\n```\n- Last\n";
        assert_eq!(
            with_section_moved(code, 3, Some(0)).unwrap(),
            "- Last\n\n```\nfn a() {}\n```\n"
        );
    }

    #[test]
    fn splits_a_recap_into_blocks() {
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
        let lines: Vec<_> = blocks.iter().map(|b| (b.line, b.lines)).collect();
        assert_eq!(lines, [(0, 1), (1, 1), (2, 1), (4, 2), (7, 3), (10, 1)]);
        assert_eq!(blocks[2].plain, "Two Card");
    }

    #[test]
    fn a_click_leads_to_the_end_of_its_line() {
        let text = "Ä first\nsecond\nthird\n\n```\ncode\n```";
        let at = |line, lines, share| {
            let line = clicked_line(&TextClick { line, lines, share });
            let end = end_of_line(text, Some(line));
            text[..end].lines().last().unwrap_or_default()
        };
        assert_eq!(at(0, 3, 0.), "Ä first");
        assert_eq!(at(0, 3, 0.5), "second");
        assert_eq!(at(0, 3, 1.), "third");
        assert_eq!(at(4, 3, 0.5), "code");
        assert_eq!(at(4, 3, 7.), "```");
        assert_eq!(end_of_line(text, None), text.len());
        assert_eq!(end_of_line("", Some(0)), 0);
        assert_eq!(end_of_line("a", Some(9)), 1);
        assert_eq!(line_number_at_byte_offset(text, 0), 0);
        assert_eq!(
            line_number_at_byte_offset(text, text.find("second").unwrap()),
            1
        );
        assert_eq!(line_number_at_byte_offset(text, 999), 6);
    }

    #[test]
    fn ticking_changes_one_mark() {
        let text = "[x] - [ ] no\n- [ ] One [x]\r\n  - [X] Twö\n- [x] Three\n- plain";
        let ticked = |line| ticked(text, line);
        assert_eq!(ticked(0), None);
        assert_eq!(ticked(1), Some(text.replace("- [ ] One", "- [x] One")));
        assert_eq!(ticked(2), Some(text.replace("- [X]", "- [ ]")));
        assert_eq!(ticked(3), Some(text.replace("- [x] T", "- [ ] T")));
        assert_eq!(ticked(4), None);
        assert_eq!(ticked(5), None);
    }
}
