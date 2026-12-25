//! U+2580 to U+259F, as rectangles that fill the cell exactly. A font's own glyphs leave thin gaps
//! between cells.

use super::{
    Rgb,
    canvas::{Area, Canvas},
};

pub(super) enum Block {
    Solid(Vec<Area>),
    /// The whole cell, this opaque.
    Shade(u8),
}

pub(super) fn draw(canvas: &mut Canvas, cell: Area, block: Block, color: Rgb) {
    match block {
        Block::Solid(areas) => areas.into_iter().for_each(|area| canvas.fill(area, color)),
        Block::Shade(alpha) => {
            for y in cell.y..cell.y + cell.height {
                for x in cell.x..cell.x + cell.width {
                    canvas.blend(x as i32, y as i32, color, alpha);
                }
            }
        }
    }
}

/// The block that a cell's text stands for, if it is one.
pub(super) fn block(text: &str, cell: Area) -> Option<Block> {
    let mut chars = text.chars();
    let (Some(c @ '\u{2580}'..='\u{259f}'), None) = (chars.next(), chars.next()) else {
        return None;
    };
    let high = |eighths| part(cell.height, eighths);
    let wide = |eighths| part(cell.width, eighths);
    let code = c as usize;
    let area = match code {
        0x2580 => cell.top(high(4)),
        // What the upper half leaves, so the two meet when the height is odd.
        0x2584 => cell.bottom(cell.height - high(4)),
        0x2581..=0x2588 => cell.bottom(high(code - 0x2580)),
        0x2589..=0x258f => cell.left(wide(0x2590 - code)),
        0x2590 => cell.right(cell.width - wide(4)),
        0x2591..=0x2593 => return Some(Block::Shade((code - 0x2590) as u8 * 64)),
        0x2594 => cell.top(high(1)),
        0x2595 => cell.right(wide(1)),
        _ => return Some(Block::Solid(quarters(QUARTERS[code - 0x2596], cell))),
    };
    Some(Block::Solid(vec![area]))
}

/// Which quarters U+2596 and those after it fill: upper left, upper right, lower left, lower right.
const QUARTERS: [[bool; 4]; 10] = {
    const O: bool = false;
    const X: bool = true;
    [
        [O, O, X, O],
        [O, O, O, X],
        [X, O, O, O],
        [X, O, X, X],
        [X, O, O, X],
        [X, X, X, O],
        [X, X, O, X],
        [O, X, O, O],
        [O, X, X, O],
        [O, X, X, X],
    ]
};

fn quarters(filled: [bool; 4], cell: Area) -> Vec<Area> {
    let (width, height) = (part(cell.width, 4), part(cell.height, 4));
    let (left, right) = (cell.left(width), cell.right(cell.width - width));
    let rest = cell.height - height;
    [
        left.top(height),
        right.top(height),
        left.bottom(rest),
        right.bottom(rest),
    ]
    .into_iter()
    .zip(filled)
    .filter_map(|(area, filled)| filled.then_some(area))
    .collect()
}

/// Rounded, and never nothing.
fn part(size: usize, eighths: usize) -> usize {
    ((size * eighths + 4) / 8).max(1)
}

#[cfg(test)]
mod tests {
    use super::*;

    const CELL: Area = Area {
        x: 9,
        y: 0,
        width: 9,
        height: 19,
    };

    fn covered(text: &str) -> usize {
        match block(text, CELL) {
            Some(Block::Solid(areas)) => areas.iter().map(|a| a.width * a.height).sum(),
            _ => 0,
        }
    }

    #[test]
    fn halves_and_quarters_leave_no_gap() {
        let whole = covered("█");
        assert_eq!(whole, CELL.width * CELL.height);
        for (one, other) in [("▀", "▄"), ("▌", "▐"), ("▚", "▞"), ("▛", "▗"), ("▜", "▖")]
        {
            assert_eq!(covered(one) + covered(other), whole, "{one} and {other}");
        }
    }

    #[test]
    fn other_text_is_left_to_the_font() {
        for text in ["", "a", "─", "██"] {
            assert!(block(text, CELL).is_none(), "{text}");
        }
    }
}
