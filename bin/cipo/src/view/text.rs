//! Markdown as blocks. Slint's styled text draws what's within a paragraph; headings, checkboxes and
//! code are drawn by the UI.

use crate::{
    model::update::Place,
    ui::{BlockKind, TextBlock},
};
use slint::StyledText;
use std::{
    iter::{self, Enumerate, Peekable},
    str::Lines,
};

pub(crate) fn blocks(markdown: &str) -> Vec<TextBlock> {
    let mut lines = markdown.lines().enumerate().peekable();
    iter::from_fn(|| next_block(&mut lines)).collect()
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
pub(crate) fn clicked_line(place: &Place) -> usize {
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
            let line = clicked_line(&Place { line, lines, share });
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
