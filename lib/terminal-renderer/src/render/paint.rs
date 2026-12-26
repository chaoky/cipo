//! Puts a row's cells on its canvas.

use super::{
    Rgb, blocks,
    canvas::{Area, Canvas},
    font::Font,
    look::{CellAppearance, CursorShape, Row, Scene},
};
use cosmic_text::{PhysicalGlyph, SwashContent, SwashImage};
use ghostty_vt::style::Underline;

pub(super) fn row(canvas: &mut Canvas, row: &Row, scene: &Scene, font: &mut Font) {
    canvas.clear(scene.background);
    // Backgrounds first, so a glyph may reach over its neighbour's.
    for look in &row.0 {
        if let Some(color) = look.background {
            canvas.fill(area(look, font), color);
        }
    }
    for look in &row.0 {
        lines(canvas, look, font);
        if let Some(shape) = look.cursor {
            cursor(canvas, area(look, font).left(font.cell.width), shape, scene);
        }
        text(canvas, look, font);
    }
}

fn area(look: &CellAppearance, font: &Font) -> Area {
    Area {
        x: look.col * font.cell.width,
        y: 0,
        width: look.letter.span * font.cell.width,
        height: font.cell.height,
    }
}

/// The thickness of lines, in proportion to the text.
fn thin(height: usize) -> usize {
    (height / 16).max(1)
}

fn lines(canvas: &mut Canvas, look: &CellAppearance, font: &Font) {
    let area = area(look, font);
    let thin = thin(area.height);
    let mut line = |y| {
        canvas.fill(
            Area {
                y,
                ..area.top(thin)
            },
            look.foreground,
        )
    };
    if look.underline != Underline::None {
        line((font.ascent + 2 * thin).min(area.height - thin));
    }
    if look.underline == Underline::Double {
        line(font.ascent.saturating_sub(thin));
    }
    if look.strikethrough {
        line(font.ascent * 2 / 3);
    }
}

fn cursor(canvas: &mut Canvas, cell: Area, shape: CursorShape, scene: &Scene) {
    let thin = thin(cell.height);
    let areas = match shape {
        CursorShape::Block => vec![cell],
        CursorShape::Bar => vec![cell.left(2 * thin)],
        CursorShape::Underline => vec![cell.bottom(2 * thin)],
        CursorShape::Outline => vec![
            cell.top(thin),
            cell.bottom(thin),
            cell.left(thin),
            cell.right(thin),
        ],
    };
    for area in areas {
        canvas.fill(area, scene.cursor_color);
    }
}

fn text(canvas: &mut Canvas, look: &CellAppearance, font: &mut Font) {
    let text = look.letter.text.as_str();
    if text.is_empty() || text == " " {
        return;
    }
    let cell = area(look, font).left(font.cell.width);
    if let Some(block) = blocks::block(text, cell) {
        blocks::draw(canvas, cell, block, look.foreground);
        return;
    }
    let (left, baseline) = (cell.x as i32, font.ascent as i32);
    font.glyphs(&look.letter, |glyph, image| {
        picture(canvas, glyph, image, (left, baseline), look.foreground);
    });
}

fn picture(
    canvas: &mut Canvas,
    glyph: &PhysicalGlyph,
    image: &SwashImage,
    (left, baseline): (i32, i32),
    color: Rgb,
) {
    let place = image.placement;
    let left = left + glyph.x + place.left;
    let top = baseline + glyph.y - place.top;
    let places = (0..place.height as i32)
        .flat_map(|y| (0..place.width as i32).map(move |x| (left + x, top + y)));
    match image.content {
        // An emoji brings its own colours.
        SwashContent::Color => {
            for ((x, y), [r, g, b, alpha]) in places.zip(image.data.as_chunks().0) {
                canvas.blend(x, y, [*r, *g, *b], *alpha);
            }
        }
        _ => {
            for ((x, y), alpha) in places.zip(&image.data) {
                canvas.blend(x, y, color, *alpha);
            }
        }
    }
}
