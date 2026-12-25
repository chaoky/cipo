//! What Claude Code's screen shows, as text with its escape codes. Seen with version 2.1.355.

use std::str::Chars;

/// Between the prompt's sign and what's typed there. Past prompts have an ordinary space.
const GAP: char = '\u{a0}';
/// The second one is for a shell command.
const SIGNS: [char; 2] = ['❯', '!'];
/// The prompt is between two lines of these.
const BORDER: char = '─';
const ESCAPE: char = '\u{1b}';

/// Whether the user has typed something in the prompt and not sent it. Without a prompt, as while it asks a
/// question, there's nothing. If another version of Claude Code looks different, this says no.
pub(crate) fn has_unsent_text(screen: &str) -> bool {
    let lines: Vec<_> = screen.lines().map(letters).collect();
    let Some(start) = lines.iter().rposition(|line| is_prompt(line)) else {
        return false;
    };
    let below = &lines[start + 1..];
    let border = below.iter().position(|line| starts_with(line, BORDER));
    let first = is_text(&lines[start][2..]);
    first
        || below[..border.unwrap_or(0)]
            .iter()
            .any(|line| is_text(line))
}

fn is_prompt(line: &[Letter]) -> bool {
    let is_gap = line.get(1).is_some_and(|letter| letter.is == GAP);
    is_gap && SIGNS.iter().any(|sign| starts_with(line, *sign))
}

fn starts_with(line: &[Letter], is: char) -> bool {
    line.first().is_some_and(|letter| letter.is == is)
}

/// Not a placeholder, which is dim. While the cursor is on its first letter, that one isn't.
fn is_text(line: &[Letter]) -> bool {
    let mut seen = line.iter().filter(|letter| !letter.is.is_whitespace());
    let is_placeholder = |first: &Letter| first.inverse && line.iter().any(|letter| letter.dim);
    match seen.next() {
        Some(first) if first.dim || is_placeholder(first) => seen.any(|letter| !letter.dim),
        first => first.is_some(),
    }
}

#[derive(Clone, Copy)]
struct Letter {
    is: char,
    dim: bool,
    inverse: bool,
}

/// A line without its escape codes. Rex writes several blanks as a move to the right, which is left out.
fn letters(line: &str) -> Vec<Letter> {
    let mut letters = vec![];
    let (mut dim, mut inverse) = (false, false);
    let mut rest = line.chars();
    while let Some(is) = rest.next() {
        if is != ESCAPE {
            letters.push(Letter { is, dim, inverse });
        } else if let Some(code) = take_style(&mut rest) {
            (dim, inverse) = style(&code, (dim, inverse));
        }
    }
    letters
}

/// Goes past an escape code. If it's about style, this is what it says.
fn take_style(rest: &mut Chars) -> Option<String> {
    match rest.next()? {
        '[' => {
            let (code, _) = rest.as_str().split_once(|c| ('@'..='~').contains(&c))?;
            let end = rest.nth(code.chars().count());
            (end == Some('m')).then(|| code.to_owned())
        }
        // A link or a title, up to its end.
        ']' => {
            let mut before = ' ';
            rest.find(|c| {
                let is_end = *c == '\u{7}' || (before, *c) == (ESCAPE, '\\');
                before = *c;
                is_end
            });
            None
        }
        _ => None,
    }
}

/// Whether letters are dim and inverse from here on.
fn style(code: &str, before: (bool, bool)) -> (bool, bool) {
    let (mut dim, mut inverse) = before;
    let mut parts = code.split(';');
    while let Some(part) = parts.next() {
        match part {
            "" | "0" => (dim, inverse) = (false, false),
            "2" => dim = true,
            "22" => dim = false,
            "7" => inverse = true,
            "27" => inverse = false,
            // A colour, whose own numbers mean something else.
            "38" | "48" | "58" => match parts.next() {
                Some("2") => drop(parts.nth(2)),
                Some("5") => drop(parts.next()),
                _ => {}
            },
            _ => {}
        }
    }
    (dim, inverse)
}

#[cfg(test)]
mod tests {
    use super::*;

    const LINE: &str = "\u{1b}[0m\u{1b}[38;2;136;136;136m──────\u{1b}[0m";

    fn unsent(prompt: &str) -> bool {
        let old = "\u{1b}[48;5;236m❯ an old prompt\u{1b}[0m\r\n● Its answer\r\n!  careful";
        let below = "\u{1b}[2C\u{1b}[38;2;255;193;7m⏵⏵ auto mode on\u{1b}[0m";
        has_unsent_text(&format!("{old}\r\n{LINE}\r\n{prompt}\r\n{LINE}\r\n{below}"))
    }

    #[test]
    fn an_empty_prompt_has_none() {
        for empty in [
            "❯\u{a0}\u{1b}[0m\u{1b}[7m \u{1b}[0m",
            // Without the keyboard, it has no cursor.
            "❯\u{a0}",
            "\u{1b}[38;2;253;93;177m!\u{a0}\u{1b}[0m\u{1b}[7m \u{1b}[0m",
            "\u{1b}[38;2;253;93;177m!\u{a0}\u{1b}[0m",
            "❯\u{a0}\r\n  \u{1b}[0m\u{1b}[7m \u{1b}[0m",
        ] {
            assert!(!unsent(empty), "{empty:?}");
        }
    }

    #[test]
    fn a_placeholder_is_not_the_users() {
        assert!(!unsent(
            "❯\u{a0}\u{1b}[7mT\u{1b}[0m\u{1b}[2mry\u{1b}[1C\"fix it\"\u{1b}[0m"
        ));
        assert!(!unsent("❯\u{a0}\u{1b}[2mTry \"fix it\"\u{1b}[0m"));
    }

    #[test]
    fn what_was_typed_counts_wherever_it_is() {
        for typed in [
            "❯\u{a0}hello\u{1b}[0m\u{1b}[7m \u{1b}[0m",
            "❯\u{a0}hello",
            "❯\u{a0}\u{1b}[7mx\u{1b}[0m",
            "❯\u{a0}\u{1b}[7mh\u{1b}[0mello",
            "❯\u{a0}[Pasted\u{1b}[1Ctext\u{1b}[1C#1]\u{1b}[0m\u{1b}[7m \u{1b}[0m",
            "❯\u{a0}\r\n  second\u{1b}[0m\u{1b}[7m \u{1b}[0m",
            "\u{1b}[38;2;253;93;177m!\u{a0}\u{1b}[0mls\u{1b}[0m",
            // A colour with a 2 in it isn't dim.
            "❯\u{a0}\u{1b}[38;2;2;2;2m/model\u{1b}[0m",
        ] {
            assert!(unsent(typed), "{typed:?}");
        }
    }

    #[test]
    fn without_a_prompt_there_is_nothing_unsent() {
        assert!(!has_unsent_text(""));
        assert!(!has_unsent_text(
            "❯ an old prompt\r\n\r\n Do you want to go on?\r\n ❯ 1. Yes\r\n   2. No"
        ));
        assert!(!has_unsent_text("❯\u{a0}"));
    }
}
