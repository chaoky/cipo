//! A stand-in for the terminal's search, which ghostty does in the real window (Ctrl+Shift+F): the same box,
//! keys and marks, over the stand-in's lines. As in ghostty, letters match in any case.

use crate::script::Line;

/// What's searched for while the box is open, and which match is selected.
#[derive(Default)]
pub struct StandInTerminalSearch {
    /// `Some` while the box is open, empty until something is typed. It stays when another terminal
    /// is shown, as in the real window.
    pub needle: Option<String>,
    /// Counted from the newest match, from 1. `None` until Enter, in a terminal shown since.
    pub selected_counted_from_newest: Option<usize>,
}

/// Where one match is: a line of the terminal, and the columns it covers there.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct MatchInLine {
    pub line: usize,
    pub first_column: usize,
    pub last_column: usize,
}

impl StandInTerminalSearch {
    /// Every match in `lines`, the oldest first. None while nothing is typed.
    pub fn matches(&self, lines: &[Line]) -> Vec<MatchInLine> {
        let needle: Vec<char> = match &self.needle {
            Some(needle) if !needle.is_empty() => lowered(needle),
            _ => return vec![],
        };
        lines
            .iter()
            .enumerate()
            .flat_map(|(line, text)| matches_in_one_line(line, &lowered(&text.text), &needle))
            .collect()
    }

    /// The selected match among `matches`, which are the oldest first.
    pub fn selected<'m>(&self, matches: &'m [MatchInLine]) -> Option<&'m MatchInLine> {
        let counted_from_newest = self.selected_counted_from_newest?;
        matches.iter().rev().nth(counted_from_newest - 1)
    }

    /// Selects the next older or newer match, going round at the end.
    pub fn go_to_next_match(&mut self, total: usize, older: bool) {
        self.selected_counted_from_newest = match (self.selected_counted_from_newest, total) {
            (_, 0) => None,
            (None, _) => Some(1),
            (Some(at), _) if older => Some(at % total + 1),
            (Some(at), _) => Some((at + total - 2) % total + 1),
        };
    }

    /// What the box says beside the text, as the real window words it.
    pub fn count_text(&self, total: usize) -> String {
        match (&self.needle, total, self.selected_counted_from_newest) {
            (None, _, _) => String::new(),
            (Some(needle), _, _) if needle.is_empty() => String::new(),
            (_, 0, _) => "No matches".into(),
            (_, total, Some(at)) => format!("{at} of {total}"),
            (_, total, None) => format!("{total} matches"),
        }
    }
}

fn lowered(text: &str) -> Vec<char> {
    text.chars().map(|c| c.to_ascii_lowercase()).collect()
}

fn matches_in_one_line(line: usize, text: &[char], needle: &[char]) -> Vec<MatchInLine> {
    let mut found = vec![];
    let mut column = 0;
    while column + needle.len() <= text.len() {
        if text[column..column + needle.len()] == *needle {
            found.push(MatchInLine {
                line,
                first_column: column,
                last_column: column + needle.len() - 1,
            });
            column += needle.len();
        } else {
            column += 1;
        }
    }
    found
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::script::TEXT;

    fn lines(texts: &[&str]) -> Vec<Line> {
        texts
            .iter()
            .map(|text| Line {
                text: (*text).into(),
                color: TEXT,
            })
            .collect()
    }

    fn searching(needle: &str) -> StandInTerminalSearch {
        StandInTerminalSearch {
            needle: Some(needle.into()),
            selected_counted_from_newest: None,
        }
    }

    #[test]
    fn finds_every_match_in_any_case() {
        let found = searching("tax").matches(&lines(&["Tax and tax", "none", "taxes"]));
        let places: Vec<_> = found.iter().map(|m| (m.line, m.first_column)).collect();
        assert_eq!(places, [(0, 0), (0, 8), (2, 0)]);
    }

    #[test]
    fn enter_goes_from_the_newest_to_older_matches_and_round_again() {
        let mut search = searching("ok");
        assert_eq!(search.count_text(3), "3 matches");
        search.go_to_next_match(3, true);
        assert_eq!(search.count_text(3), "1 of 3");
        search.go_to_next_match(3, true);
        search.go_to_next_match(3, true);
        search.go_to_next_match(3, true);
        assert_eq!(search.count_text(3), "1 of 3");
        search.go_to_next_match(3, false);
        assert_eq!(search.count_text(3), "3 of 3");
    }
}
