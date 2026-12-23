//! Draws a terminal to one RGBA image per row, and only the rows that changed.

use anyhow::{Context, Result};
use cosmic_text::{
    Attrs, Buffer, Family, FontSystem, Metrics, PhysicalGlyph, Shaping, Style as FontStyle,
    SwashCache, SwashContent, Weight,
};
use ghostty_vt::{
    RenderState, Terminal,
    render::{CellIterator, CursorVisualStyle, Dirty, RowIterator},
    screen::CellWide,
    style::{RgbColor, Underline},
};
use std::collections::HashMap;

type Rgb = [u8; 3];

/// Behind selected text.
const SELECTION: Rgb = [0x6b, 0x33, 0x49];
/// Shaped text is kept, so an ordinary screen is only shaped once.
const MAX_SHAPED: usize = 20_000;

#[derive(PartialEq, Eq, Hash)]
struct Key {
    text: String,
    bold: bool,
    italic: bool,
    span: usize,
}

pub struct Renderer {
    /// The size of one cell in pixels.
    pub cell: (usize, usize),
    pub cols: u16,
    rows: Vec<Vec<u8>>,
    ascent: usize,
    size: f32,
    family: String,
    fonts: FontSystem,
    glyphs: SwashCache,
    shaped: HashMap<Key, Vec<PhysicalGlyph>>,
    state: RenderState,
    row_iter: RowIterator,
    cell_iter: CellIterator,
    cursor_row: Option<u16>,
    focused: bool,
}

/// One row's pixels, with the drawing limited to its edges.
struct Canvas<'a> {
    px: &'a mut [u8],
    w: usize,
    h: usize,
}

impl Canvas<'_> {
    fn fill(&mut self, x: usize, y: usize, w: usize, h: usize, color: Rgb) {
        for row in y..(y + h).min(self.h) {
            for col in x..(x + w).min(self.w) {
                let i = (row * self.w + col) * 4;
                self.px[i..i + 3].copy_from_slice(&color);
            }
        }
    }

    fn blend(&mut self, x: i32, y: i32, color: Rgb, alpha: u8) {
        if x < 0 || y < 0 || x >= self.w as i32 || y >= self.h as i32 {
            return;
        }
        let i = (y as usize * self.w + x as usize) * 4;
        let under = [self.px[i], self.px[i + 1], self.px[i + 2]];
        self.px[i..i + 3].copy_from_slice(&mix(under, color, alpha));
    }
}

impl Renderer {
    /// `size` is in physical pixels.
    pub fn new(family: &str, size: f32) -> Result<Self> {
        let mut renderer = Self {
            cell: (1, 1),
            cols: 0,
            rows: vec![],
            ascent: 0,
            size,
            family: installed(family),
            fonts: FontSystem::new(),
            glyphs: SwashCache::new(),
            shaped: HashMap::new(),
            state: RenderState::new()?,
            row_iter: RowIterator::new()?,
            cell_iter: CellIterator::new()?,
            cursor_row: None,
            focused: true,
        };
        renderer.set_size(size)?;
        Ok(renderer)
    }

    pub fn set_size(&mut self, size: f32) -> Result<()> {
        self.size = size;
        self.shaped.clear();
        let buffer = shape(&mut self.fonts, &self.family, size, "M", false, false);
        let glyph = buffer
            .layout_runs()
            .next()
            .and_then(|run| run.glyphs.first().cloned())
            .context("no usable font")?;
        let font = self
            .fonts
            .get_font(glyph.font_id, glyph.font_weight)
            .context("the terminal font can't be read")?;
        // The cell is as high as the font's own ascent and descent, so that box-drawing lines
        // meet between rows.
        let metrics = font.metrics();
        let scale = size / metrics.units_per_em as f32;
        let (ascent, descent) = (metrics.ascent * scale, -metrics.descent * scale);
        self.ascent = ascent.round() as usize;
        self.cell = (
            (glyph.w.round() as usize).max(1),
            ((ascent + descent).round() as usize).max(1),
        );
        self.invalidate();
        Ok(())
    }

    /// Makes the next draw redo every row.
    pub fn invalidate(&mut self) {
        self.cols = 0;
    }

    /// The cursor is an outline while the terminal doesn't have the keyboard.
    pub fn set_focused(&mut self, focused: bool) {
        self.focused = focused;
        self.invalidate();
    }

    pub fn row(&self, y: u16) -> &[u8] {
        &self.rows[y as usize]
    }

    pub fn row_count(&self) -> u16 {
        self.rows.len() as u16
    }

    /// Redraws what changed and returns those row numbers.
    pub fn draw(&mut self, terminal: &Terminal) -> Result<Vec<u16>> {
        let (cw, ch) = self.cell;
        let snap = self.state.update(terminal)?;
        let (cols, rows) = (snap.cols()?, snap.rows()?);
        let colors = snap.colors()?;
        let (default_fg, default_bg) = (rgb(colors.foreground), rgb(colors.background));
        let cursor_color = colors.cursor.map(rgb).unwrap_or(default_fg);
        let cursor = snap.cursor()?;
        let cursor_at = cursor.viewport.filter(|_| cursor.visible);
        let width = cols as usize * cw;

        let mut full = snap.dirty()? == Dirty::Full;
        if self.cols != cols || self.rows.len() != rows as usize {
            full = true;
            self.cols = cols;
            self.rows = vec![vec![0; width * ch * 4]; rows as usize];
        }
        // The library reports rows whose text changed. The rows the cursor left and entered are
        // ours to add.
        let cursor_rows = [self.cursor_row, cursor_at.map(|c| c.y)];
        self.cursor_row = cursor_at.map(|c| c.y);
        if self.shaped.len() > MAX_SHAPED {
            self.shaped.clear();
        }

        let mut changed = vec![];
        let mut text = String::new();
        let mut iter = self.row_iter.update(&snap)?;
        let mut y = 0u16;
        while let Some(row) = iter.next() {
            let this = y;
            y += 1;
            if !(full || row.dirty()? || cursor_rows.contains(&Some(this))) {
                continue;
            }
            changed.push(this);
            let mut canvas = Canvas {
                px: &mut self.rows[this as usize],
                w: width,
                h: ch,
            };
            for p in canvas.px.as_chunks_mut::<4>().0 {
                p.copy_from_slice(&[default_bg[0], default_bg[1], default_bg[2], 255]);
            }
            let selected_row = row.selection()?.is_some();
            // Backgrounds first, so a glyph may reach over its neighbour's.
            for backgrounds in [true, false] {
                let mut cells = self.cell_iter.update(row)?;
                let mut col = 0usize;
                while let Some(cell) = cells.next() {
                    let x = col * cw;
                    let has_cursor = cursor_at.is_some_and(|c| c.y == this && c.x as usize == col);
                    col += 1;
                    let styled = cell.has_styling()?;
                    let len = cell.graphemes_len()?;
                    let mut bg = cell.bg_color()?.map(rgb);
                    if !styled && !has_cursor {
                        let nothing = if backgrounds {
                            bg.is_none() && !selected_row
                        } else {
                            len == 0
                        };
                        if nothing {
                            continue;
                        }
                    }
                    let style = cell.style()?;
                    let mut fg = cell.fg_color()?.map(rgb).unwrap_or(default_fg);
                    if style.inverse {
                        let old = bg.unwrap_or(default_bg);
                        bg = Some(fg);
                        fg = old;
                    }
                    if style.faint {
                        fg = mix(bg.unwrap_or(default_bg), fg, 140);
                    }
                    if cell.is_selected()? {
                        bg = Some(SELECTION);
                    }
                    let solid_cursor = has_cursor
                        && self.focused
                        && cursor.visual_style == CursorVisualStyle::Block;
                    if solid_cursor {
                        bg = Some(cursor_color);
                        fg = default_bg;
                    }
                    let wide = cell.raw_cell()?.wide()?;
                    let span = if wide == CellWide::Wide { 2 } else { 1 };
                    if backgrounds {
                        if let Some(bg) = bg {
                            canvas.fill(x, 0, cw * span, ch, bg);
                        }
                        continue;
                    }

                    let line = (ch / 16).max(1);
                    if style.underline != Underline::None {
                        let y = (self.ascent + 2 * line).min(ch - line);
                        canvas.fill(x, y, cw * span, line, fg);
                        if style.underline == Underline::Double {
                            canvas.fill(x, self.ascent.saturating_sub(line), cw * span, line, fg);
                        }
                    }
                    if style.strikethrough {
                        canvas.fill(x, self.ascent * 2 / 3, cw * span, line, fg);
                    }
                    if has_cursor && !solid_cursor {
                        let c = cursor_color;
                        match (self.focused, cursor.visual_style) {
                            (true, CursorVisualStyle::Bar) => canvas.fill(x, 0, 2 * line, ch, c),
                            (true, CursorVisualStyle::Underline) => {
                                canvas.fill(x, ch - 2 * line, cw, 2 * line, c)
                            }
                            _ => {
                                canvas.fill(x, 0, cw, line, c);
                                canvas.fill(x, ch - line, cw, line, c);
                                canvas.fill(x, 0, line, ch, c);
                                canvas.fill(x + cw - line, 0, line, ch, c);
                            }
                        }
                    }
                    if len == 0
                        || style.invisible
                        || matches!(wide, CellWide::SpacerTail | CellWide::SpacerHead)
                    {
                        continue;
                    }
                    text.clear();
                    cell.graphemes_utf8(&mut text)?;
                    if text == " " || block_element(&mut canvas, &text, x, cw, ch, fg) {
                        continue;
                    }
                    let key = Key {
                        text: text.clone(),
                        bold: style.bold,
                        italic: style.italic,
                        span,
                    };
                    let glyphs = self.shaped.entry(key).or_insert_with_key(|key| {
                        fit(&mut self.fonts, &self.family, self.size, key, cw)
                    });
                    for glyph in glyphs {
                        let Some(image) = self.glyphs.get_image(&mut self.fonts, glyph.cache_key)
                        else {
                            continue;
                        };
                        let left = x as i32 + glyph.x + image.placement.left;
                        let top = self.ascent as i32 + glyph.y - image.placement.top;
                        let (w, h) = (image.placement.width as i32, image.placement.height as i32);
                        for (j, i) in (0..h).flat_map(|j| (0..w).map(move |i| (j, i))) {
                            let at = (j * w + i) as usize;
                            let (color, alpha) = match image.content {
                                SwashContent::Color => {
                                    let p = &image.data[at * 4..at * 4 + 4];
                                    ([p[0], p[1], p[2]], p[3])
                                }
                                _ => (fg, image.data[at]),
                            };
                            canvas.blend(left + i, top + j, color, alpha);
                        }
                    }
                }
            }
        }
        snap.clean()?;
        Ok(changed)
    }
}

fn rgb(c: RgbColor) -> Rgb {
    [c.r, c.g, c.b]
}

fn mix(under: Rgb, over: Rgb, alpha: u8) -> Rgb {
    let alpha = alpha as u32;
    std::array::from_fn(|i| {
        ((under[i] as u32 * (255 - alpha) + over[i] as u32 * alpha) / 255) as u8
    })
}

/// The font the system has set for a generic name such as `monospace`. The font library doesn't read
/// that setting, and picks any face it likes when its own default isn't installed.
fn installed(family: &str) -> String {
    std::process::Command::new("fc-match")
        .args(["-f", "%{family[0]}", family])
        .output()
        .ok()
        .filter(|answer| answer.status.success())
        .and_then(|answer| String::from_utf8(answer.stdout).ok())
        .filter(|name| !name.is_empty())
        .unwrap_or_else(|| family.to_owned())
}

fn shape(
    fonts: &mut FontSystem,
    family: &str,
    size: f32,
    text: &str,
    bold: bool,
    italic: bool,
) -> Buffer {
    let mut buffer = Buffer::new(fonts, Metrics::new(size, size * 1.25));
    buffer.set_size(None, None);
    let attrs = Attrs::new()
        .family(Family::Name(family))
        .weight(if bold { Weight::BOLD } else { Weight::NORMAL })
        .style(if italic {
            FontStyle::Italic
        } else {
            FontStyle::Normal
        });
    buffer.set_text(text, &attrs, Shaping::Advanced, None);
    buffer.shape_until_scroll(fonts, false);
    buffer
}

/// Shapes one cell's text. A glyph from another font can be wider than the cell, and then it's
/// made smaller so it doesn't cover the next one.
fn fit(
    fonts: &mut FontSystem,
    family: &str,
    size: f32,
    key: &Key,
    cell_width: usize,
) -> Vec<PhysicalGlyph> {
    let room = (cell_width * key.span) as f32;
    let mut buffer = shape(fonts, family, size, &key.text, key.bold, key.italic);
    let width = buffer
        .layout_runs()
        .map(|run| run.line_w)
        .fold(0., f32::max);
    if width > room + 1. {
        let smaller = size * room / width;
        buffer = shape(fonts, family, smaller, &key.text, key.bold, key.italic);
    }
    buffer
        .layout_runs()
        .flat_map(|run| run.glyphs.iter().map(|g| g.physical((0., 0.), 1.)))
        .collect()
}

/// Draws U+2580 to U+259F as rectangles that fill the cell exactly. A font's own glyphs leave thin
/// gaps between cells.
fn block_element(
    canvas: &mut Canvas,
    text: &str,
    x: usize,
    w: usize,
    h: usize,
    color: Rgb,
) -> bool {
    let mut chars = text.chars();
    let (Some(c @ '\u{2580}'..='\u{259f}'), None) = (chars.next(), chars.next()) else {
        return false;
    };
    let part = |size: usize, eighths: usize| ((size * eighths + 4) / 8).max(1);
    let (half_w, half_h) = (part(w, 4), part(h, 4));
    match c as u32 {
        0x2580 => canvas.fill(x, 0, w, half_h, color),
        n @ 0x2581..=0x2588 => {
            let filled = part(h, (n - 0x2580) as usize);
            canvas.fill(x, h - filled, w, filled, color);
        }
        n @ 0x2589..=0x258f => canvas.fill(x, 0, part(w, (0x2590 - n) as usize), h, color),
        0x2590 => canvas.fill(x + half_w, 0, w - half_w, h, color),
        n @ 0x2591..=0x2593 => {
            let alpha = (n - 0x2590) as u8 * 64;
            for (row, col) in (0..h).flat_map(|row| (x..x + w).map(move |col| (row, col))) {
                canvas.blend(col as i32, row as i32, color, alpha);
            }
        }
        0x2594 => canvas.fill(x, 0, w, part(h, 1), color),
        0x2595 => canvas.fill(x + w - part(w, 1), 0, part(w, 1), h, color),
        n => {
            // Quarters, as bits: upper left, upper right, lower left, lower right.
            const QUARTERS: [u8; 10] = [
                0b0010, 0b0001, 0b1000, 0b1011, 0b1001, 0b1110, 0b1101, 0b0100, 0b0110, 0b0111,
            ];
            let bits = QUARTERS[(n - 0x2596) as usize];
            for (bit, left, top) in [
                (8, true, true),
                (4, false, true),
                (2, true, false),
                (1, false, false),
            ] {
                if bits & bit != 0 {
                    let (cx, cw) = if left {
                        (x, half_w)
                    } else {
                        (x + half_w, w - half_w)
                    };
                    let (cy, ch) = if top {
                        (0, half_h)
                    } else {
                        (half_h, h - half_h)
                    };
                    canvas.fill(cx, cy, cw, ch, color);
                }
            }
        }
    }
    true
}
