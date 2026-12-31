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
        if matches!(
            blocks[block].kind,
            BlockKind::Bullet | BlockKind::Task | BlockKind::Done
        ) {
            let line = all
                .get(blocks[block].line as usize)
                .copied()
                .unwrap_or_default();
            let indent = line.len() - line.trim_start().len();
            let tabs = line[..indent].matches('\t').count();
            blocks[block].list_nesting_depth = (tabs + (indent - tabs) / 2) as i32;
        }
        if blocks[block].kind == BlockKind::Heading {
            let line = all
                .get(blocks[block].line as usize)
                .copied()
                .unwrap_or_default();
            blocks[block].heading_size =
                line.trim_start().chars().take_while(|&c| c == '#').count() as i32;
        }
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

/// Whether a block that's dragged keeps its level, or goes one level under the section above where it lands.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum NestingOfMovedSection {
    KeepLevel,
    /// A heading becomes one size smaller than the nearest heading above it, and a list item becomes an item
    /// of the list item just above it. What goes along with it moves in as far.
    NestUnderSectionAbove,
}

/// The text with the block that starts on `from_line` moved in front of the block that starts on
/// `before_line`, or to the end. A heading takes its section along: what's under it, up to the next heading
/// as big or bigger. A list item takes the items indented under it. The blank lines inside what moves stay as
/// they were; blocks that only now meet get one between them, so that two paragraphs never run into one,
/// unless both are list items. Nested, it can also stay where it is and only go a level deeper. `None` when
/// nothing would change.
pub(crate) fn with_section_moved(
    text: &str,
    from_line: usize,
    before_line: Option<usize>,
    nesting: NestingOfMovedSection,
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
    if (first + 1..=last).contains(&target) {
        return None;
    }
    let stays_in_place = target == first || target == last + 1;
    // In front of itself is in front of what comes after it.
    let target = if target == first { last + 1 } else { target };
    let section = first..=last;
    let mut order: Vec<usize> = (0..blocks.len())
        .filter(|block| !section.contains(block))
        .collect();
    let place = order
        .iter()
        .position(|&block| block == target)
        .unwrap_or(order.len());
    let deeper = match nesting {
        NestingOfMovedSection::KeepLevel => None,
        NestingOfMovedSection::NestUnderSectionAbove => {
            deeper_under_section_above(&blocks, &all, &order[..place], section.clone())
        }
    };
    if stays_in_place && deeper.is_none() {
        return None;
    }
    order.splice(place..place, section.clone());

    let is_list_item = |block: usize| {
        matches!(
            blocks[block].kind,
            BlockKind::Bullet | BlockKind::Task | BlockKind::Done
        )
    };
    let own_lines = |block: usize| -> Vec<String> {
        let lines = all[start_of(block)..end_of(block)].iter();
        match deeper {
            Some(change) if section.contains(&block) => lines
                .map(|line| change.applied_to(line, blocks[block].kind))
                .collect(),
            _ => lines.map(|line| line.to_string()).collect(),
        }
    };
    let mut lines: Vec<String> = all[..start_of(0)]
        .iter()
        .map(|line| line.to_string())
        .collect();
    for (place, &block) in order.iter().enumerate() {
        if let Some(&before) = place.checked_sub(1).and_then(|place| order.get(place)) {
            if block == before + 1 {
                lines.extend(
                    all[end_of(before)..start_of(block)]
                        .iter()
                        .map(|line| line.to_string()),
                );
            } else if !(is_list_item(before) && is_list_item(block)) {
                lines.push(String::new());
            }
        }
        lines.extend(own_lines(block));
    }
    lines.extend(
        all[end_of(blocks.len() - 1)..]
            .iter()
            .map(|line| line.to_string()),
    );
    let end = if text.ends_with('\n') { "\n" } else { "" };
    Some(lines.join("\n") + end)
}

/// Whether dragging the block that starts on `from_line` to `before_line` can nest it under the section
/// above, which the window shows by moving the drop line in.
pub(crate) fn moved_section_can_nest(
    text: &str,
    from_line: usize,
    before_line: Option<usize>,
) -> bool {
    let nested = with_section_moved(
        text,
        from_line,
        before_line,
        NestingOfMovedSection::NestUnderSectionAbove,
    );
    nested.is_some()
        && nested
            != with_section_moved(
                text,
                from_line,
                before_line,
                NestingOfMovedSection::KeepLevel,
            )
}

/// How much deeper the lines of a moved section go.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum DeeperSection {
    /// Headings get this many more `#`.
    Headings(isize),
    /// Every line moves in, or out, by this many spaces.
    Indent(isize),
}

impl DeeperSection {
    fn applied_to(self, line: &str, kind: BlockKind) -> String {
        match self {
            Self::Headings(more) if kind == BlockKind::Heading => {
                let content = line.trim_start();
                let indent = &line[..line.len() - content.len()];
                let size = content.chars().take_while(|&c| c == '#').count();
                let size = (size as isize + more).max(1) as usize;
                format!(
                    "{indent}{}{}",
                    "#".repeat(size),
                    content.trim_start_matches('#')
                )
            }
            Self::Headings(_) => line.into(),
            Self::Indent(more) if more >= 0 => format!("{}{line}", " ".repeat(more as usize)),
            Self::Indent(less) => {
                let indent = line.len() - line.trim_start().len();
                line[indent.min(less.unsigned_abs())..].into()
            }
        }
    }
}

/// The biggest heading that the window shows as one, `###`.
const SMALLEST_HEADING_SIZE: usize = 3;

/// How the section goes a level under what's above where it lands, given as the blocks above it there.
/// `None` when it can't, or is already there.
fn deeper_under_section_above(
    blocks: &[TextBlock],
    all: &[&str],
    above: &[usize],
    section: std::ops::RangeInclusive<usize>,
) -> Option<DeeperSection> {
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
    let is_list_item = |block: usize| {
        matches!(
            blocks[block].kind,
            BlockKind::Bullet | BlockKind::Task | BlockKind::Done
        )
    };
    let first = *section.start();
    let change = if let Some(own_size) = heading_size(first) {
        let parent_size = above.iter().rev().find_map(|&block| heading_size(block))?;
        let more = (parent_size + 1) as isize - own_size as isize;
        let deepest = section
            .clone()
            .filter_map(heading_size)
            .max()
            .unwrap_or(own_size);
        if deepest as isize + more > SMALLEST_HEADING_SIZE as isize {
            return None;
        }
        DeeperSection::Headings(more)
    } else if is_list_item(first) {
        let parent = *above.last().filter(|&&block| is_list_item(block))?;
        // Two spaces nest an item under a `- ` item, as markdown reads it.
        DeeperSection::Indent((indent(parent) + 2) as isize - indent(first) as isize)
    } else {
        return None;
    };
    match change {
        DeeperSection::Headings(0) | DeeperSection::Indent(0) => None,
        change => Some(change),
    }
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

    fn with_section_moved_keeping_levels(
        text: &str,
        from_line: usize,
        before_line: Option<usize>,
    ) -> Option<String> {
        with_section_moved(
            text,
            from_line,
            before_line,
            NestingOfMovedSection::KeepLevel,
        )
    }

    fn with_section_nested(
        text: &str,
        from_line: usize,
        before_line: Option<usize>,
    ) -> Option<String> {
        let nesting = NestingOfMovedSection::NestUnderSectionAbove;
        with_section_moved(text, from_line, before_line, nesting)
    }

    #[test]
    fn a_heading_dropped_nested_becomes_a_smaller_heading_under_the_one_above() {
        let text = "# Plan\nIntro\n\n## One\nFirst\n\n### Detail\nDeep\n\n## Two\nSecond\n";
        assert_eq!(
            with_section_nested(text, 9, Some(6)).unwrap(),
            "# Plan\nIntro\n\n## One\nFirst\n\n### Two\nSecond\n\n### Detail\nDeep\n"
        );
        assert!(moved_section_can_nest(text, 9, Some(6)));
        // Already one size under # Plan, so nesting it there changes nothing.
        assert_eq!(with_section_nested(text, 3, Some(3)), None);
        assert!(!moved_section_can_nest(text, 3, Some(3)));
        // Under ### Detail it would be ####, which isn't shown as a heading.
        assert!(!moved_section_can_nest(text, 9, None));
        // A heading with a ### under it can't go under a ## either.
        assert!(!moved_section_can_nest(text, 3, None));
        // Without nesting it keeps its size.
        assert!(
            with_section_moved_keeping_levels(text, 9, Some(6))
                .unwrap()
                .contains("## Two\nSecond\n\n### Detail")
        );
    }

    #[test]
    fn a_list_item_dropped_nested_becomes_an_item_of_the_one_above() {
        let text = "- [ ] One\n- [x] Two\n- Three";
        assert_eq!(
            with_section_nested(text, 1, Some(1)).unwrap(),
            "- [ ] One\n  - [x] Two\n- Three"
        );
        assert_eq!(
            with_section_nested(text, 2, Some(1)).unwrap(),
            "- [ ] One\n  - Three\n- [x] Two"
        );
        assert!(!moved_section_can_nest(text, 0, Some(0)), "nothing above");
        let depths: Vec<_> = blocks("- a\n  - b\n\t- c\n    - d")
            .iter()
            .map(|block| block.list_nesting_depth)
            .collect();
        assert_eq!(depths, [0, 1, 1, 2]);
        assert!(
            !moved_section_can_nest("Para\n\nOther", 2, Some(0)),
            "a paragraph"
        );
    }

    #[test]
    fn a_heading_moves_with_its_section_and_paragraphs_stay_apart() {
        let text = "# Plan\nIntro\n\n## One\nFirst\n\n### Detail\nDeep\n\n## Two\nSecond\n";
        assert_eq!(
            with_section_moved_keeping_levels(text, 9, Some(3)).unwrap(),
            "# Plan\nIntro\n\n## Two\nSecond\n\n## One\nFirst\n\n### Detail\nDeep\n"
        );
        assert_eq!(
            with_section_moved_keeping_levels(text, 3, None).unwrap(),
            "# Plan\nIntro\n\n## Two\nSecond\n\n## One\nFirst\n\n### Detail\nDeep\n"
        );
        // Into itself, or where it already is.
        assert_eq!(with_section_moved_keeping_levels(text, 3, Some(6)), None);
        assert_eq!(with_section_moved_keeping_levels(text, 3, Some(9)), None);
        assert_eq!(with_section_moved_keeping_levels(text, 3, Some(3)), None);
        assert_eq!(with_section_moved_keeping_levels(text, 9, None), None);
        // Only a block that starts there moves.
        assert_eq!(
            with_section_moved_keeping_levels(text, 4, Some(0)),
            Some("First\n\n# Plan\nIntro\n\n## One\n\n### Detail\nDeep\n\n## Two\nSecond\n".into())
        );
        assert_eq!(with_section_moved_keeping_levels(text, 5, Some(0)), None);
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
            with_section_moved_keeping_levels(text, 0, Some(4)).unwrap(),
            "- [x] Two\n- [ ] One\n  - a\n  - b\n- Three\n\nAfter"
        );
        assert_eq!(
            with_section_moved_keeping_levels(text, 4, None).unwrap(),
            "- [ ] One\n  - a\n  - b\n- [x] Two\n\nAfter\n\n- Three"
        );
        let code = "```\nfn a() {}\n```\n- Last\n";
        assert_eq!(
            with_section_moved_keeping_levels(code, 3, Some(0)).unwrap(),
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
