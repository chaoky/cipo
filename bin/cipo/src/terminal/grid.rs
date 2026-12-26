//! Between pixels and cells. All sizes are in physical pixels.

use rex_client::{CellPosition, Size};

/// How many cells fit, or `None` for an area too small to be laid out yet.
pub(super) fn fit(area: (f32, f32), cell: (u32, u32)) -> Option<Size> {
    let count = |space: f32, one: u32| (space / one as f32).floor() as u16;
    let (cols, rows) = (count(area.0, cell.0), count(area.1, cell.1));
    (cols >= 4 && rows >= 2).then_some(Size { cols, rows, cell })
}

/// The cell under a position, kept inside the screen.
pub(super) fn place(size: Size, (x, y): (f32, f32)) -> CellPosition {
    let (x, y) = (x.max(0.) as u32, y.max(0.) as u32);
    CellPosition {
        cell: (
            (x / size.cell.0).min(size.cols as u32 - 1) as u16,
            (y / size.cell.1).min(size.rows as u32 - 1) as u16,
        ),
        pixel: (x, y),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_whole_cells_count() {
        let size = fit((99., 59.), (10, 20)).unwrap();
        assert_eq!((size.cols, size.rows), (9, 2));
        assert_eq!(fit((0., 0.), (10, 20)), None);
        assert_eq!(place(size, (25., 39.)).cell, (2, 1));
        assert_eq!(place(size, (-5., 500.)).cell, (0, 1));
    }
}
