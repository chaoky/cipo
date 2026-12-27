//! The markdown source of a note in colours, for the copy under the text field. Slint's field has only one
//! colour, so it's see-through, and what the user sees is this. Every letter has to be in the same place, so
//! nothing but the colour changes: no bold, and nothing that markdown would take away. An underline is the
//! one exception, for the text of a link, because it moves no letter.
//!
//! The marks show fully only on the line with the cursor. On the other lines they're faint, so those lines
//! read nearly as they look. Obsidian's Live Preview hides them there; here they only fade, so the letters
//! stay where they are.

use crate::ui::Theme;
use slint::{Color, StyledText};
use std::iter;

/// What a piece of the source is, which gives its colour.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Ink {
    Plain,
    /// Dimmed, such as the stars around bold text.
    Mark,
    /// A mark on a line without the cursor, dimmed further.
    FaintMark,
    /// The text of a link, which is underlined too.
    LinkText,
    Heading,
    Bold,
    /// The start of a list item or an open task.
    Item,
    Done,
    DoneText,
    Code,
}

type Piece<'a> = (Ink, &'a str);

/// On which lines the marks show fully.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum LinesWithFullMarks {
    /// For a short text that's all being edited, such as one block.
    Every,
    /// The line with the cursor, by its number from 0.
    OnlyCursorLine(usize),
}

impl LinesWithFullMarks {
    fn shows_full_marks_on(self, line: usize) -> bool {
        match self {
            Self::Every => true,
            Self::OnlyCursorLine(cursor_line) => line == cursor_line,
        }
    }
}

pub(crate) fn styled(text: &str, theme: &Theme, full_marks: LinesWithFullMarks) -> StyledText {
    let markdown = markdown(text, &|ink| color(ink, theme), full_marks);
    // Without colours, but still the right text.
    StyledText::from_markdown(&markdown).unwrap_or_else(|_| StyledText::from_plain_text(text))
}

fn color(ink: Ink, theme: &Theme) -> Color {
    match ink {
        Ink::Plain => theme.get_terminal_text(),
        Ink::Mark => theme.get_mark(),
        // Half way to the surface the note is on, so it follows the theme.
        Ink::FaintMark => theme.get_mark().mix(&theme.get_card_asleep(), 0.45),
        Ink::LinkText => theme.get_accent(),
        Ink::Heading => theme.get_yellow(),
        Ink::Bold => theme.get_bright(),
        Ink::Item => theme.get_working(),
        Ink::Done => theme.get_done(),
        Ink::DoneText => theme.get_edge(),
        Ink::Code => theme.get_note(),
    }
}

fn markdown(text: &str, color: &impl Fn(Ink) -> Color, full_marks: LinesWithFullMarks) -> String {
    let mut in_code = false;
    let lines = text.split('\n').enumerate().map(|(number, line)| {
        let pieces = pieces(line, in_code);
        in_code ^= is_fence(line);
        let faint = !full_marks.shows_full_marks_on(number);
        let pieces = pieces.map(|piece| fainter_off_cursor_line(piece, faint));
        let line: String = pieces.map(|piece| colored(piece, color)).collect();
        // Markdown would end the paragraph at an empty line.
        if line.is_empty() {
            "&#32;".into()
        } else {
            line
        }
    });
    lines.collect::<Vec<_>>().join("\n")
}

fn fainter_off_cursor_line((ink, text): Piece, faint: bool) -> Piece {
    match ink {
        Ink::Mark if faint => (Ink::FaintMark, text),
        _ => (ink, text),
    }
}

fn colored((ink, text): Piece, color: &impl Fn(Ink) -> Color) -> String {
    let text: String = text.chars().map(literal).collect();
    match ink {
        _ if text.is_empty() => text,
        Ink::Plain => text,
        Ink::LinkText => format!("<u>{}</u>", in_color(&text, color(ink))),
        _ => in_color(&text, color(ink)),
    }
}

fn in_color(text: &str, color: Color) -> String {
    let (r, g, b) = (color.red(), color.green(), color.blue());
    format!("<font color=\"#{r:02x}{g:02x}{b:02x}\">{text}</font>")
}

/// Nothing that means something in markdown, and no space that it would drop.
fn literal(letter: char) -> String {
    match letter {
        '\r' => String::new(),
        ' ' | '\t' => format!("&#{};", letter as u32),
        _ if letter.is_ascii_punctuation() => format!("&#{};", letter as u32),
        _ => letter.into(),
    }
}

fn is_fence(line: &str) -> bool {
    line.trim().starts_with("```")
}

fn pieces(line: &str, in_code: bool) -> Box<dyn Iterator<Item = Piece<'_>> + '_> {
    if is_fence(line) {
        return Box::new(iter::once((Ink::Mark, line)));
    }
    if in_code {
        return Box::new(iter::once((Ink::Code, line)));
    }
    let (marks, rest, ink) = start(line);
    Box::new(marks.into_iter().chain(inline(rest, ink)))
}

/// What a line starts with, and the ink of what follows.
fn start(line: &str) -> (Vec<Piece<'_>>, &str, Ink) {
    let content = line.trim_start();
    let cut = |marks: usize| line.split_at(line.len() - content.len() + marks);
    let level = content.len() - content.trim_start_matches('#').len();
    if level > 0 && content[level..].starts_with(' ') {
        let (mark, rest) = cut(level + 1);
        return (vec![(Ink::Mark, mark)], rest, Ink::Heading);
    }
    if !content.starts_with("- ") && !content.starts_with("* ") {
        return (vec![], line, Ink::Plain);
    }
    let (dash, rest) = cut(2);
    let (dash, rest_ink) = ((Ink::Item, dash), Ink::Plain);
    for (mark, ink, rest_ink) in [
        ("[ ] ", Ink::Item, Ink::Plain),
        ("[x] ", Ink::Done, Ink::DoneText),
        ("[X] ", Ink::Done, Ink::DoneText),
    ] {
        if rest.starts_with(mark) {
            let (mark, rest) = rest.split_at(mark.len());
            return (vec![dash, (ink, mark)], rest, rest_ink);
        }
    }
    (vec![dash], rest, rest_ink)
}

/// Bold, code and links.
fn inline(text: &str, ink: Ink) -> Vec<Piece<'_>> {
    let bold = if ink == Ink::Heading { ink } else { Ink::Bold };
    let link = if ink == Ink::DoneText {
        ink
    } else {
        Ink::LinkText
    };
    let marks = [("`", "`", Ink::Code), ("**", "**", bold), ("[", "](", link)];
    let found = marks.iter().filter_map(|(open, close, inner)| {
        let from = text.find(open)?;
        let inside = from + open.len();
        let to = inside + text[inside..].find(close).filter(|length| *length > 0)?;
        let end = to + close.len();
        let end = match *open {
            "[" => end + text[end..].find(')')? + 1,
            _ => end,
        };
        Some((from, inside, to, end, *inner))
    });
    let Some((from, inside, to, end, inner)) = found.min_by_key(|(from, ..)| *from) else {
        return vec![(ink, text)];
    };
    let pieces = [
        (ink, &text[..from]),
        (Ink::Mark, &text[from..inside]),
        (inner, &text[inside..to]),
        (Ink::Mark, &text[to..end]),
    ];
    pieces
        .into_iter()
        .chain(inline(&text[end..], ink))
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use slint::{ComponentHandle, LogicalSize};

    slint::slint! {
        #[edition = "1.19"]
        // Laid out as in the editor.
        export component Layers inherits Window {
            in property <string> source;
            in property <styled-text> colors;
            out property <length> field-height: field.preferred-height;
            out property <length> copy-height: copy.preferred-height;

            copy := StyledText {
                width: 100%;
                text: root.colors;
                default-font-size: 15px;
            }

            field := TextInput {
                width: 100%;
                single-line: false;
                wrap: word-wrap;
                text: root.source;
                font-size: 15px;
            }
        }
    }

    fn is_read(text: &str) -> bool {
        let markdown = markdown(
            text,
            &|_| Color::from_rgb_u8(1, 2, 3),
            LinesWithFullMarks::Every,
        );
        StyledText::from_markdown(&markdown).is_ok()
    }

    fn shown(line: &str, in_code: bool) -> Vec<Piece<'_>> {
        pieces(line, in_code)
            .filter(|(_, text)| !text.is_empty())
            .collect()
    }

    #[test]
    fn every_source_can_be_coloured() {
        let all: String = (' '..='~').collect();
        for text in [
            "",
            "\n\n",
            &all,
            "<b>bold</b> & <font color=\"red\"> &#32; &amp;",
            "[a](b) [a]: x ![i](j) <http://x.y>",
            "```\n  code\n```\n~~~\n    four\n\ttab",
            "| a | b |\n|---|---|\n===\n---\n> q\n1. one\n+ plus",
            "\n  - [ ] **a** `b` → 🚲 é\r\n",
        ] {
            assert!(is_read(text), "{text}");
        }
    }

    #[test]
    fn colours_show_what_the_source_means() {
        use Ink::*;
        assert_eq!(
            shown("## At **launch**", false),
            [
                (Mark, "## "),
                (Heading, "At "),
                (Mark, "**"),
                (Heading, "launch"),
                (Mark, "**")
            ]
        );
        assert_eq!(
            shown("  - [ ] See [Card](node:c) `x`", false),
            [
                (Item, "  - "),
                (Item, "[ ] "),
                (Plain, "See "),
                (Mark, "["),
                (LinkText, "Card"),
                (Mark, "](node:c)"),
                (Plain, " "),
                (Mark, "`"),
                (Code, "x"),
                (Mark, "`"),
            ]
        );
        assert_eq!(
            shown("- [x] Done", false),
            [(Item, "- "), (Done, "[x] "), (DoneText, "Done")]
        );
        assert_eq!(shown("a ** b [c] `", false), [(Plain, "a ** b [c] `")]);
        assert_eq!(shown("# no", true), [(Code, "# no")]);
        assert_eq!(shown("```rust", true), [(Mark, "```rust")]);
    }

    #[test]
    fn marks_are_faint_off_the_line_with_the_cursor() {
        let color_of = |ink| match ink {
            Ink::Mark => Color::from_rgb_u8(1, 1, 1),
            Ink::FaintMark => Color::from_rgb_u8(2, 2, 2),
            Ink::LinkText => Color::from_rgb_u8(3, 3, 3),
            _ => Color::from_rgb_u8(9, 9, 9),
        };
        let text = "**One**\n[Two](node:b)";
        let on_first_line = markdown(text, &color_of, LinesWithFullMarks::OnlyCursorLine(0));
        let (first, second) = on_first_line.split_once('\n').unwrap();
        assert!(
            first.contains("#010101") && !first.contains("#020202"),
            "{first}"
        );
        assert!(
            second.contains("#020202") && !second.contains("#010101"),
            "{second}"
        );
        assert!(
            second.contains("<u><font color=\"#030303\">Two</font></u>"),
            "{second}"
        );
        let everywhere = markdown(text, &color_of, LinesWithFullMarks::Every);
        assert!(!everywhere.contains("#020202"), "{everywhere}");
        assert!(StyledText::from_markdown(&on_first_line).is_ok());
    }

    #[test]
    fn nothing_of_the_source_is_lost() {
        for line in ["#x **a** [b](c) `d` **", "- [ ] ", "  * é [", "####", ""] {
            let text: String = pieces(line, false).map(|(_, text)| text).collect();
            assert_eq!(text, line);
        }
    }

    #[test]
    fn the_field_and_its_copy_are_equally_high() {
        i_slint_backend_testing::init_no_event_loop();
        let long = "- [ ] **Cards** with `code` and a [link](node:card), on and on. ".repeat(4);
        let source = format!("# Title\n\n  {long}\n\n\n```\nfn a() {{}}\n```\n{long}\nEnd\n");
        let cursor_on_title = LinesWithFullMarks::OnlyCursorLine(0);
        let markdown = markdown(&source, &|_| Color::from_rgb_u8(1, 2, 3), cursor_on_title);
        let layers = Layers::new().unwrap();
        layers.set_source(source.into());
        layers.set_colors(StyledText::from_markdown(&markdown).unwrap());
        layers.show().unwrap();
        let heights = [300., 450., 660.].map(|width| {
            layers.window().set_size(LogicalSize::new(width, 900.));
            let (field, copy) = (layers.get_field_height(), layers.get_copy_height());
            assert!((field - copy).abs() < 0.5, "{width}: {field} and {copy}");
            field
        });
        assert!(heights[0] > heights[2], "lines wrap: {heights:?}");
    }
}
