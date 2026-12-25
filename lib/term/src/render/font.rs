//! The terminal's font: its cell, and the pictures of its glyphs.

use anyhow::{Context, Result};
use cosmic_text::{
    Attrs, Buffer, Family, FontSystem, Metrics, PhysicalGlyph, Shaping, Style, SwashCache,
    SwashImage, Weight,
};
use std::{collections::HashMap, process::Command};

/// Shaped text is kept, so an ordinary screen is only shaped once.
const MAX_SHAPED: usize = 20_000;

/// In physical pixels.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct CellSize {
    pub width: usize,
    pub height: usize,
}

/// One cell's text, with everything that changes its shape.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub(super) struct Letter {
    pub text: String,
    pub bold: bool,
    pub italic: bool,
    /// How many cells it has room for.
    pub span: usize,
}

pub(super) struct Font {
    pub cell: CellSize,
    /// From the top of the cell to the line that letters stand on.
    pub ascent: usize,
    family: String,
    size: f32,
    fonts: FontSystem,
    pictures: SwashCache,
    shaped: HashMap<Letter, Vec<PhysicalGlyph>>,
}

impl Font {
    pub(super) fn new(family: &str, size: f32) -> Result<Self> {
        let mut font = Self {
            cell: CellSize {
                width: 1,
                height: 1,
            },
            ascent: 0,
            family: installed_font(family),
            size,
            fonts: FontSystem::new(),
            pictures: SwashCache::new(),
            shaped: HashMap::new(),
        };
        font.set_size(size)?;
        Ok(font)
    }

    pub(super) fn set_size(&mut self, size: f32) -> Result<()> {
        self.size = size;
        self.shaped.clear();
        let glyph = shape(&mut self.fonts, &self.family, size, &Letter::plain("M"))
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
        self.cell = CellSize {
            width: (glyph.w.round() as usize).max(1),
            height: ((ascent + descent).round() as usize).max(1),
        };
        Ok(())
    }

    /// Hands each glyph's place in the cell and its picture to `draw`.
    pub(super) fn glyphs(
        &mut self,
        letter: &Letter,
        mut draw: impl FnMut(&PhysicalGlyph, &SwashImage),
    ) {
        if !self.shaped.contains_key(letter) {
            if self.shaped.len() >= MAX_SHAPED {
                self.shaped.clear();
            }
            let glyphs = self.fit(letter);
            self.shaped.insert(letter.clone(), glyphs);
        }
        for glyph in &self.shaped[letter] {
            if let Some(picture) = self.pictures.get_image(&mut self.fonts, glyph.cache_key) {
                draw(glyph, picture);
            }
        }
    }

    /// A glyph from another font can be wider than its cells, and then it's made smaller so it
    /// doesn't cover the next one.
    fn fit(&mut self, letter: &Letter) -> Vec<PhysicalGlyph> {
        let room = (self.cell.width * letter.span) as f32;
        let buffer = shape(&mut self.fonts, &self.family, self.size, letter);
        let width = buffer
            .layout_runs()
            .map(|run| run.line_w)
            .fold(0., f32::max);
        if width <= room + 1. {
            return placed(&buffer);
        }
        let smaller = self.size * room / width;
        placed(&shape(&mut self.fonts, &self.family, smaller, letter))
    }
}

impl Letter {
    fn plain(text: &str) -> Self {
        Self {
            text: text.into(),
            bold: false,
            italic: false,
            span: 1,
        }
    }
}

fn shape(fonts: &mut FontSystem, family: &str, size: f32, letter: &Letter) -> Buffer {
    let weight = if letter.bold {
        Weight::BOLD
    } else {
        Weight::NORMAL
    };
    let style = if letter.italic {
        Style::Italic
    } else {
        Style::Normal
    };
    let attrs = Attrs::new()
        .family(Family::Name(family))
        .weight(weight)
        .style(style);
    let mut buffer = Buffer::new(fonts, Metrics::new(size, size * 1.25));
    buffer.set_size(None, None);
    buffer.set_text(&letter.text, &attrs, Shaping::Advanced, None);
    buffer.shape_until_scroll(fonts, false);
    buffer
}

fn placed(buffer: &Buffer) -> Vec<PhysicalGlyph> {
    buffer
        .layout_runs()
        .flat_map(|run| run.glyphs.iter().map(|g| g.physical((0., 0.), 1.)))
        .collect()
}

/// The font the system has set for a generic name such as `monospace`. The font library doesn't read
/// that setting, and picks any face it likes when its own default isn't installed. Slint doesn't either,
/// and picks one with letters of any width.
pub fn installed_font(family: &str) -> String {
    Command::new("fc-match")
        .args(["-f", "%{family[0]}", family])
        .output()
        .ok()
        .filter(|answer| answer.status.success())
        .and_then(|answer| String::from_utf8(answer.stdout).ok())
        .filter(|name| !name.is_empty())
        .unwrap_or_else(|| family.to_owned())
}
