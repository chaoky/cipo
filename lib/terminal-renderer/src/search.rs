//! Ctrl+Shift+F's search of a terminal, like Find in a note in Obsidian: every match on the screen is
//! marked, and the selected one is the terminal's selection. The needle outlives the terminal, so
//! when another node's terminal is shown, it is searched for the same text.

use anyhow::Result;
use ghostty_vt::{
    Terminal,
    search::Search,
    terminal::{PointCoordinate, PointSpace},
};

pub(crate) struct TerminalSearch {
    /// What's searched for, until the search is stopped.
    needle: Option<String>,
    /// Made for the terminal that's showing, the first time it's searched. It can't serve another one.
    search_of_shown_terminal: Option<Search>,
    /// So that new output reports the count only when it changes.
    last_reported_match_count: Option<MatchCount>,
}

/// How many matches there are, and which one is selected.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct MatchCount {
    pub total: usize,
    /// Counted from the newest match, from 1. `None` while no match is selected.
    pub selected_counted_from_newest: Option<usize>,
}

/// The columns that one match covers on one row of the screen. A match that wraps to the next row has
/// one of these for each row.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct SearchMatchOnScreenRow {
    /// From the top of what's showing.
    pub row: u16,
    pub first_column: u16,
    pub last_column: u16,
}

impl SearchMatchOnScreenRow {
    pub(crate) fn covers_column(&self, column: u16) -> bool {
        (self.first_column..=self.last_column).contains(&column)
    }
}

impl TerminalSearch {
    pub(crate) fn new() -> Self {
        Self {
            needle: None,
            search_of_shown_terminal: None,
            last_reported_match_count: None,
        }
    }

    /// Searches for new text and selects its newest match, which scrolls into view.
    pub(crate) fn look_for(
        &mut self,
        terminal: &mut Terminal,
        needle: String,
    ) -> Result<MatchCount> {
        self.needle = Some(needle);
        self.search_shown_terminal(terminal)?;
        self.go_to_next_match(terminal, true)
            .map(|count| count.expect("the search was just made"))
    }

    /// Forgets the needle and takes the selection of the last match away.
    pub(crate) fn stop(&mut self, terminal: &mut Terminal) -> Result<()> {
        self.needle = None;
        self.search_of_shown_terminal = None;
        self.last_reported_match_count = None;
        terminal.set_selection(None)?;
        Ok(())
    }

    /// Selects the next older or newer match, going round at the end. `None` while nothing is searched.
    pub(crate) fn go_to_next_match(
        &mut self,
        terminal: &mut Terminal,
        older: bool,
    ) -> Result<Option<MatchCount>> {
        let Some(search) = &mut self.search_of_shown_terminal else {
            return Ok(None);
        };
        search.run(terminal)?;
        let moved = if older {
            search.select_next(terminal)?
        } else {
            search.select_prev(terminal)?
        };
        let selected = search.selected_match(terminal)?;
        terminal.set_selection(selected.filter(|_| moved).as_ref())?;
        let count = match_count(search)?;
        self.last_reported_match_count = Some(count);
        Ok(Some(count))
    }

    /// The terminal that was searched is gone, and another one comes.
    pub(crate) fn forget_shown_terminal(&mut self) {
        self.search_of_shown_terminal = None;
        self.last_reported_match_count = None;
    }

    /// Searches a newly shown terminal for the needle that's kept. Nothing is selected, so the terminal
    /// stays where it is until Enter goes to a match. `None` if nothing is searched for.
    pub(crate) fn search_newly_shown_terminal(
        &mut self,
        terminal: &Terminal,
    ) -> Result<Option<MatchCount>> {
        if self.needle.is_none() {
            return Ok(None);
        }
        self.search_shown_terminal(terminal)?;
        // Nothing was reported for this terminal yet, so this reports.
        self.catch_up_with_terminal(terminal)
    }

    /// Learns about new output and scrolling, before the screen is drawn. Returns the count if it
    /// changed since it was last reported.
    pub(crate) fn catch_up_with_terminal(
        &mut self,
        terminal: &Terminal,
    ) -> Result<Option<MatchCount>> {
        let Some(search) = &mut self.search_of_shown_terminal else {
            return Ok(None);
        };
        search.run(terminal)?;
        let count = match_count(search)?;
        if self.last_reported_match_count == Some(count) {
            return Ok(None);
        }
        self.last_reported_match_count = Some(count);
        Ok(Some(count))
    }

    /// Where the matches are on what's showing, as of the last catch-up.
    pub(crate) fn matches_on_screen(
        &self,
        terminal: &Terminal,
    ) -> Result<Vec<SearchMatchOnScreenRow>> {
        let Some(search) = &self.search_of_shown_terminal else {
            return Ok(vec![]);
        };
        let screen = ScreenSize {
            columns: terminal.cols()?,
            rows: terminal.rows()?,
        };
        let mut found = vec![];
        for matched in search.viewport_matches(terminal)? {
            let start = terminal.point_from_grid_ref(&matched.start(), PointSpace::Viewport)?;
            let end = terminal.point_from_grid_ref(&matched.end(), PointSpace::Viewport)?;
            found.extend(rows_that_a_match_covers(start, end, screen));
        }
        Ok(found)
    }

    fn search_shown_terminal(&mut self, terminal: &Terminal) -> Result<()> {
        let search = match &mut self.search_of_shown_terminal {
            Some(search) => search,
            None => self.search_of_shown_terminal.insert(Search::new(terminal)?),
        };
        search.set_needle(terminal, self.needle.as_deref())?;
        Ok(())
    }
}

fn match_count(search: &Search) -> Result<MatchCount> {
    Ok(MatchCount {
        total: search.total_matches()?,
        selected_counted_from_newest: search.selected_index()?.map(|index| index + 1),
    })
}

#[derive(Clone, Copy)]
struct ScreenSize {
    columns: u16,
    rows: u16,
}

/// A match's start or end is `None` where it lies above or below what's showing. Then the match is
/// marked from the top or to the bottom of the screen. One that lies wholly outside isn't marked.
fn rows_that_a_match_covers(
    start: Option<PointCoordinate>,
    end: Option<PointCoordinate>,
    screen: ScreenSize,
) -> Vec<SearchMatchOnScreenRow> {
    if (start.is_none() && end.is_none()) || screen.columns == 0 || screen.rows == 0 {
        return vec![];
    }
    let last_column = screen.columns - 1;
    let top_left = PointCoordinate { x: 0, y: 0 };
    let bottom_right = PointCoordinate {
        x: last_column,
        y: u32::from(screen.rows - 1),
    };
    let (start, end) = (start.unwrap_or(top_left), end.unwrap_or(bottom_right));
    let (start, end) = if (start.y, start.x) <= (end.y, end.x) {
        (start, end)
    } else {
        (end, start)
    };
    (start.y..=end.y)
        .map(|row| SearchMatchOnScreenRow {
            row: row as u16,
            first_column: if row == start.y { start.x } else { 0 },
            last_column: if row == end.y { end.x } else { last_column },
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    const SCREEN: ScreenSize = ScreenSize {
        columns: 20,
        rows: 4,
    };

    fn at(x: u16, y: u32) -> Option<PointCoordinate> {
        Some(PointCoordinate { x, y })
    }

    fn on_row(row: u16, first_column: u16, last_column: u16) -> SearchMatchOnScreenRow {
        SearchMatchOnScreenRow {
            row,
            first_column,
            last_column,
        }
    }

    #[test]
    fn a_match_on_one_row_covers_its_own_columns() {
        let covered = rows_that_a_match_covers(at(3, 1), at(5, 1), SCREEN);
        assert_eq!(covered, [on_row(1, 3, 5)]);
        assert!(covered[0].covers_column(4));
        assert!(!covered[0].covers_column(6));
    }

    #[test]
    fn a_match_that_wraps_covers_the_end_of_one_row_and_the_start_of_the_next() {
        let covered = rows_that_a_match_covers(at(18, 0), at(1, 1), SCREEN);
        assert_eq!(covered, [on_row(0, 18, 19), on_row(1, 0, 1)]);
    }

    #[test]
    fn a_match_cut_off_by_the_top_or_bottom_is_marked_up_to_the_edge() {
        let from_above = rows_that_a_match_covers(None, at(2, 0), SCREEN);
        assert_eq!(from_above, [on_row(0, 0, 2)]);
        let below = rows_that_a_match_covers(at(17, 3), None, SCREEN);
        assert_eq!(below, [on_row(3, 17, 19)]);
        assert!(rows_that_a_match_covers(None, None, SCREEN).is_empty());
    }
}
