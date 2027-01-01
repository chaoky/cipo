//! Draws a terminal to one RGBA image per row, and only the rows that changed.
//!
//! For each of those rows, [`look`] works out what every cell looks like, and [`paint`] puts that on
//! the row's [`canvas`](Canvas).

mod blocks;
mod canvas;
mod font;
mod look;
mod paint;

pub use font::{CellSize, installed_font};

use crate::search::SearchMatchOnScreenRow;
use anyhow::Result;
use canvas::Canvas;
use font::Font;
use ghostty_vt::{
    RenderState, Terminal,
    render::{CellIterator, Dirty, RowIterator},
};
pub use look::SelectionAndMatchMarks;
use look::{Row, Scene};
use std::mem;

type Rgb = [u8; 3];

pub struct Renderer {
    font: Font,
    focused: bool,
    selection_and_match_marks: SelectionAndMatchMarks,
    cols: u16,
    /// RGBA, one image for each row.
    images: Vec<Vec<u8>>,
    /// Where the cursor was drawn last.
    cursor_row: Option<u16>,
    /// Marked behind their text, all of them at once.
    search_matches: Vec<SearchMatchOnScreenRow>,
    /// Rows that gain or lose a mark of a match, to be drawn again.
    rows_whose_search_matches_changed: Vec<u16>,
    state: RenderState,
    rows: RowIterator,
    cells: CellIterator,
}

impl Renderer {
    /// `size` is in physical pixels.
    pub fn new(family: &str, size: f32) -> Result<Self> {
        Ok(Self {
            font: Font::new(family, size)?,
            focused: true,
            selection_and_match_marks: SelectionAndMatchMarks::default(),
            cols: 0,
            images: vec![],
            cursor_row: None,
            search_matches: vec![],
            rows_whose_search_matches_changed: vec![],
            state: RenderState::new()?,
            rows: RowIterator::new()?,
            cells: CellIterator::new()?,
        })
    }

    /// Redraws what changed and returns those row numbers.
    pub fn draw(&mut self, terminal: &Terminal) -> Result<Vec<u16>> {
        let snapshot = self.state.update(terminal)?;
        let scene = Scene::read(&snapshot, self.focused, self.selection_and_match_marks)?;
        let (cols, rows) = (snapshot.cols()?, snapshot.rows()?);
        let resized = self.cols != cols || self.images.len() != rows as usize;
        if resized {
            self.cols = cols;
            self.images = vec![vec![0; image_size(cols, self.font.cell)]; rows as usize];
        }
        let everything = resized || snapshot.dirty()? == Dirty::Full;
        // The library reports rows whose text changed. The rows the cursor left and entered are
        // ours to add.
        let entered = scene.cursor.map(|cursor| cursor.row);
        let left = mem::replace(&mut self.cursor_row, entered);

        let mut changed = vec![];
        let mut cells = Row::default();
        let mut lines = self.rows.update(&snapshot)?;
        for (y, image) in (0..).zip(&mut self.images) {
            let Some(line) = lines.next() else { break };
            let marks_changed = self.rows_whose_search_matches_changed.contains(&y);
            if everything || line.dirty()? || marks_changed || [left, entered].contains(&Some(y)) {
                let matches_on_row = self.search_matches.iter().filter(|found| found.row == y);
                let matches_on_row: Vec<_> = matches_on_row.copied().collect();
                cells.read(line, &mut self.cells, &scene, y, &matches_on_row)?;
                let mut canvas = Canvas::new(image, self.font.cell.height);
                paint::row(&mut canvas, &cells, &scene, &mut self.font);
                changed.push(y);
            }
        }
        snapshot.clean()?;
        self.rows_whose_search_matches_changed.clear();
        Ok(changed)
    }

    /// Marks these matches of the search on the next draw, in place of the ones before.
    pub(crate) fn show_search_matches(&mut self, matches: Vec<SearchMatchOnScreenRow>) {
        if matches == self.search_matches {
            return;
        }
        let rows_before_and_after = self.search_matches.iter().chain(&matches);
        let rows = rows_before_and_after.map(|found| found.row);
        self.rows_whose_search_matches_changed.extend(rows);
        self.search_matches = matches;
    }

    pub fn set_size(&mut self, size: f32) -> Result<()> {
        self.font.set_size(size)?;
        self.invalidate();
        Ok(())
    }

    /// The cursor is an outline while the terminal doesn't have the keyboard.
    pub(crate) fn set_focused(&mut self, focused: bool) {
        self.focused = focused;
        self.invalidate();
    }

    /// Follows the window's theme.
    pub(crate) fn set_selection_and_match_marks(&mut self, marks: SelectionAndMatchMarks) {
        if self.selection_and_match_marks != marks {
            self.selection_and_match_marks = marks;
            self.invalidate();
        }
    }

    /// Makes the next draw redo every row.
    pub fn invalidate(&mut self) {
        self.images.clear();
    }

    pub fn cell(&self) -> CellSize {
        self.font.cell
    }

    pub fn cols(&self) -> u16 {
        self.cols
    }

    pub fn images(&self) -> &[Vec<u8>] {
        &self.images
    }
}

fn image_size(cols: u16, cell: CellSize) -> usize {
    cols as usize * cell.width * cell.height * canvas::PIXEL
}
