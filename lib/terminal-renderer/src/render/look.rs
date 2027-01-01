//! What each cell looks like: its style, the selection, the search's matches and the cursor, worked out
//! into colours.

use super::{Rgb, canvas::mix, font::Letter};
use crate::search::SearchMatchOnScreenRow;
use anyhow::Result;
use ghostty_vt::{
    render::{CellIteration, CellIterator, CursorVisualStyle, RowIteration, Snapshot},
    screen::CellWide,
    style::{RgbColor, Style, Underline},
};

/// Behind selected text.
const SELECTION: Rgb = [0x6b, 0x33, 0x49];
/// Behind the match of a search that Enter went to: the theme's yellow, with the letters in the
/// terminal's background colour, so it stands out from the other matches.
const SELECTED_SEARCH_MATCH: Rgb = [0xff, 0xd8, 0x4a];
/// Behind every other match of a search: the same yellow, faded into the terminal's background.
const SEARCH_MATCH: Rgb = [0x63, 0x45, 0x23];
/// How much of its colour faint text keeps.
const FAINT: u8 = 140;

/// How the selection and a search's matches are marked, which follows the window's theme.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum SelectionAndMatchMarks {
    /// In colour, behind the text: the selection in rose, the matches in yellow.
    #[default]
    InColour,
    /// With no colour, for the black and white theme: the selection is inverted, the other matches are
    /// underlined twice, and the selected match is both.
    InBlackAndWhite,
}

/// What all cells share.
pub(super) struct Scene {
    foreground: Rgb,
    pub background: Rgb,
    pub cursor_color: Rgb,
    pub cursor: Option<Cursor>,
    marks: SelectionAndMatchMarks,
}

#[derive(Clone, Copy)]
pub(super) struct Cursor {
    pub row: u16,
    col: u16,
    shape: CursorShape,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum CursorShape {
    Block,
    Outline,
    Bar,
    Underline,
}

/// Cells of one row, without those that show nothing.
#[derive(Default)]
pub(super) struct Row(pub Vec<CellAppearance>);

#[derive(Debug)]
pub(super) struct CellAppearance {
    pub col: usize,
    pub foreground: Rgb,
    /// Only if it isn't the terminal's own.
    pub background: Option<Rgb>,
    pub underline: Underline,
    pub strikethrough: bool,
    /// Unless it's a block, which is in the colours already.
    pub cursor: Option<CursorShape>,
    pub letter: Letter,
}

impl Scene {
    pub(super) fn read(
        snapshot: &Snapshot,
        focused: bool,
        marks: SelectionAndMatchMarks,
    ) -> Result<Self> {
        let colors = snapshot.colors()?;
        let foreground = rgb(colors.foreground);
        let cursor = snapshot.cursor()?;
        let shape = match cursor.visual_style {
            _ if !focused => CursorShape::Outline,
            CursorVisualStyle::Block => CursorShape::Block,
            CursorVisualStyle::Bar => CursorShape::Bar,
            CursorVisualStyle::Underline => CursorShape::Underline,
            _ => CursorShape::Outline,
        };
        let place = cursor.viewport.filter(|_| cursor.visible);
        Ok(Self {
            foreground,
            background: rgb(colors.background),
            cursor_color: colors.cursor.map_or(foreground, rgb),
            cursor: place.map(|place| Cursor {
                row: place.y,
                col: place.x,
                shape,
            }),
            marks,
        })
    }

    fn cursor_at(&self, row: u16, col: usize) -> Option<CursorShape> {
        self.cursor
            .filter(|cursor| cursor.row == row && cursor.col as usize == col)
            .map(|cursor| cursor.shape)
    }
}

impl Row {
    /// Replaces the cells with those of another row.
    pub(super) fn read(
        &mut self,
        line: &RowIteration,
        cells: &mut CellIterator,
        scene: &Scene,
        row: u16,
        search_matches_on_row: &[SearchMatchOnScreenRow],
    ) -> Result<()> {
        self.0.clear();
        let has_selection = line.selection()?.is_some();
        let has_search_match = !search_matches_on_row.is_empty();
        let mut cells = cells.update(line)?;
        let mut cols = 0..;
        while let (Some(cell), Some(col)) = (cells.next(), cols.next()) {
            let cursor = scene.cursor_at(row, col);
            if cursor.is_some() || has_selection || has_search_match || shows_something(cell)? {
                let covering = search_matches_on_row
                    .iter()
                    .filter(|found| found.covers_column(col as u16));
                let (mut inside_search_match, mut inside_selected_search_match) = (false, false);
                for found in covering {
                    inside_search_match = true;
                    inside_selected_search_match |= found.is_the_selected_match;
                }
                let marks = Marks {
                    selected: cell.is_selected()?,
                    inside_search_match,
                    inside_selected_search_match,
                    cursor,
                };
                self.0.push(CellAppearance::read(cell, col, marks, scene)?);
            }
        }
        Ok(())
    }
}

/// Most of a screen is empty, so this comes before anything slower.
fn shows_something(cell: &CellIteration) -> Result<bool> {
    Ok(cell.graphemes_len()? > 0 || cell.has_styling()? || cell.bg_color()?.is_some())
}

/// What lies on top of a cell's own colours, the topmost first: the cursor, the selected match of a
/// search, the selection, any other match.
#[derive(Clone, Copy, Default)]
struct Marks {
    cursor: Option<CursorShape>,
    inside_selected_search_match: bool,
    selected: bool,
    inside_search_match: bool,
}

impl CellAppearance {
    fn read(cell: &CellIteration, col: usize, marks: Marks, scene: &Scene) -> Result<Self> {
        let style = cell.style()?;
        let wide = cell.raw_cell()?.wide()?;
        let own = Colors {
            foreground: cell.fg_color()?.map_or(scene.foreground, rgb),
            background: cell.bg_color()?.map(rgb),
        };
        let colors = own.styled(&style, scene).marked(marks, scene);
        Ok(Self {
            col,
            foreground: colors.foreground,
            background: colors.background,
            underline: underline_with_marks(style.underline, marks, scene),
            strikethrough: style.strikethrough,
            cursor: marks.cursor.filter(|shape| *shape != CursorShape::Block),
            letter: Letter {
                text: text(cell, &style, wide)?,
                bold: style.bold,
                italic: style.italic,
                span: if wide == CellWide::Wide { 2 } else { 1 },
            },
        })
    }
}

/// Empty for the second half of a wide character.
fn text(cell: &CellIteration, style: &Style, wide: CellWide) -> Result<String> {
    let mut text = String::new();
    if !style.invisible && !matches!(wide, CellWide::SpacerTail | CellWide::SpacerHead) {
        cell.graphemes_utf8(&mut text)?;
    }
    Ok(text)
}

#[derive(Clone, Copy, Debug, PartialEq)]
struct Colors {
    foreground: Rgb,
    background: Option<Rgb>,
}

impl Colors {
    fn styled(self, style: &Style, scene: &Scene) -> Self {
        let inverted = if style.inverse {
            Self {
                foreground: self.background.unwrap_or(scene.background),
                background: Some(self.foreground),
            }
        } else {
            self
        };
        if !style.faint {
            return inverted;
        }
        let behind = inverted.background.unwrap_or(scene.background);
        Self {
            foreground: mix(behind, inverted.foreground, FAINT),
            ..inverted
        }
    }

    /// The cursor is on top of everything, then the selected match, the selection and any other match.
    fn marked(self, marks: Marks, scene: &Scene) -> Self {
        match scene.marks {
            SelectionAndMatchMarks::InColour => self.marked_in_colour(marks, scene),
            SelectionAndMatchMarks::InBlackAndWhite => self.marked_in_black_and_white(marks, scene),
        }
    }

    fn marked_in_colour(self, marks: Marks, scene: &Scene) -> Self {
        match marks.cursor {
            Some(CursorShape::Block) => Self {
                foreground: scene.background,
                background: Some(scene.cursor_color),
            },
            _ if marks.inside_selected_search_match => Self {
                foreground: scene.background,
                background: Some(SELECTED_SEARCH_MATCH),
            },
            _ if marks.selected => Self {
                background: Some(SELECTION),
                ..self
            },
            _ if marks.inside_search_match => Self {
                background: Some(SEARCH_MATCH),
                ..self
            },
            _ => self,
        }
    }

    /// Without colour, a mark can only swap the two there are. The other matches keep their colours,
    /// and are underlined (`underline_with_marks`).
    fn marked_in_black_and_white(self, marks: Marks, scene: &Scene) -> Self {
        match marks.cursor {
            Some(CursorShape::Block) => Self {
                foreground: scene.background,
                background: Some(scene.cursor_color),
            },
            _ if marks.inside_selected_search_match => Self {
                foreground: scene.background,
                background: Some(scene.foreground),
            },
            _ if marks.selected => Self {
                foreground: self.background.unwrap_or(scene.background),
                background: Some(self.foreground),
            },
            _ => self,
        }
    }
}

/// In black and white, every match is underlined twice, so that the other matches show without a colour
/// behind them, and the selected one still differs from a selection.
fn underline_with_marks(own: Underline, marks: Marks, scene: &Scene) -> Underline {
    match scene.marks {
        SelectionAndMatchMarks::InBlackAndWhite if marks.inside_search_match => Underline::Double,
        _ => own,
    }
}

fn rgb(color: RgbColor) -> Rgb {
    [color.r, color.g, color.b]
}

#[cfg(test)]
mod tests {
    use super::*;

    const SCENE: Scene = Scene {
        foreground: [200; 3],
        background: [10; 3],
        cursor_color: [255, 200, 0],
        cursor: None,
        marks: SelectionAndMatchMarks::InColour,
    };
    const BLACK_AND_WHITE_SCENE: Scene = Scene {
        foreground: [255; 3],
        background: [0; 3],
        cursor_color: [255; 3],
        cursor: None,
        marks: SelectionAndMatchMarks::InBlackAndWhite,
    };
    const PLAIN: Colors = Colors {
        foreground: SCENE.foreground,
        background: None,
    };

    #[test]
    fn inverse_swaps_with_the_terminals_own_background() {
        let style = Style {
            inverse: true,
            ..Default::default()
        };
        let colors = PLAIN.styled(&style, &SCENE);
        assert_eq!(colors.foreground, SCENE.background);
        assert_eq!(colors.background, Some(SCENE.foreground));
    }

    #[test]
    fn the_cursor_covers_the_selection() {
        let selected = Marks {
            selected: true,
            ..Marks::default()
        };
        assert_eq!(PLAIN.marked(selected, &SCENE).background, Some(SELECTION));
        let block = Marks {
            cursor: Some(CursorShape::Block),
            ..selected
        };
        let cursor = PLAIN.marked(block, &SCENE);
        assert_eq!(cursor.background, Some(SCENE.cursor_color));
        assert_eq!(cursor.foreground, SCENE.background);
        let outline = Marks {
            cursor: Some(CursorShape::Outline),
            ..Marks::default()
        };
        assert_eq!(PLAIN.marked(outline, &SCENE), PLAIN);
    }

    #[test]
    fn the_selected_match_stands_out_from_the_other_matches() {
        let other_match = Marks {
            inside_search_match: true,
            ..Marks::default()
        };
        let other = PLAIN.marked(other_match, &SCENE);
        assert_eq!(other.background, Some(SEARCH_MATCH));
        assert_eq!(other.foreground, PLAIN.foreground);
        let selected_match = Marks {
            selected: true,
            inside_selected_search_match: true,
            ..other_match
        };
        let selected = PLAIN.marked(selected_match, &SCENE);
        assert_eq!(selected.background, Some(SELECTED_SEARCH_MATCH));
        assert_eq!(
            selected.foreground, SCENE.background,
            "dark letters on the yellow"
        );
    }

    #[test]
    fn in_black_and_white_the_selection_is_inverted_and_every_match_underlined_twice() {
        let scene = &BLACK_AND_WHITE_SCENE;
        let plain = Colors {
            foreground: scene.foreground,
            background: None,
        };
        let selected = Marks {
            selected: true,
            ..Marks::default()
        };
        let inverted = plain.marked(selected, scene);
        assert_eq!(inverted.foreground, scene.background);
        assert_eq!(inverted.background, Some(scene.foreground));
        assert_eq!(
            underline_with_marks(Underline::None, selected, scene),
            Underline::None
        );

        let other_match = Marks {
            inside_search_match: true,
            ..Marks::default()
        };
        assert_eq!(
            plain.marked(other_match, scene),
            plain,
            "no colour behind it"
        );
        assert_eq!(
            underline_with_marks(Underline::None, other_match, scene),
            Underline::Double
        );

        let selected_match = Marks {
            inside_selected_search_match: true,
            ..other_match
        };
        let selected_match_colors = plain.marked(selected_match, scene);
        assert_eq!(selected_match_colors.background, Some(scene.foreground));
        assert_eq!(
            underline_with_marks(Underline::None, selected_match, scene),
            Underline::Double
        );
        assert_eq!(
            underline_with_marks(Underline::Single, other_match, &SCENE),
            Underline::Single,
            "in colour, a match keeps the text's own underline"
        );
    }
}
