//! The terminal in Focus, drawn as the rows of pictures that the real one gets from ghostty: the lines
//! that `rex` keeps for the program, what's typed, and the question it waits on.

use crate::{
    rex::Rex,
    script::{Line, TEXT, YELLOW},
};
use app::{ConnectionNews, Focus, ProgramActivity, tell, ui::AppWindow};
use fontdue::{Font, FontSettings, Metrics};
use slint::{
    Image, ModelRc, Rgba8Pixel, SharedPixelBuffer, VecModel, Weak,
    language::{KeyEvent, PointerEvent, PointerScrollEvent},
};
use std::{cell::RefCell, collections::HashMap, rc::Rc};

const FONT: &[u8] = include_bytes!("../fonts/DejaVuSansMono.ttf");
/// Logical pixels, as in the real terminal.
const FONT_SIZE: f32 = 15.0;
const LINE_HEIGHT: f32 = 21.0;

pub struct Screen {
    _window: Weak<AppWindow>,
    rex: Rex,
    font: Font,
    rows: Rc<VecModel<Image>>,
    state: RefCell<State>,
}

#[derive(Default)]
struct State {
    showing: Option<String>,
    /// Physical pixels, and the scale.
    size: (f32, f32, f32),
    glyphs: HashMap<(char, u32), (Metrics, Vec<u8>)>,
}

impl Screen {
    pub fn new(window: Weak<AppWindow>, rex: Rex) -> Self {
        Self {
            _window: window,
            rex,
            font: Font::from_bytes(FONT, FontSettings::default()).expect("the font is broken"),
            rows: Rc::default(),
            state: RefCell::default(),
        }
    }

    /// Draws again what's showing.
    fn draw(&self) {
        let showing = self.state.borrow().showing.clone();
        let lines = showing.and_then(|id| self.lines(&id)).unwrap_or_default();
        let rows = self.pictures(&lines, &mut self.state.borrow_mut());
        self.rows.set_vec(rows);
    }

    /// The program's lines, then the prompt or the question.
    fn lines(&self, id: &str) -> Option<Vec<Line>> {
        let (mut lines, typed, doing) = self.rex.screen(id)?;
        let prompt = |text: String| Line { text, color: TEXT };
        match doing {
            ProgramActivity::NeedsYou(question) => {
                lines.push(Line {
                    text: format!("? {question}"),
                    color: YELLOW,
                });
                lines.push(prompt(format!("> {typed}")));
            }
            ProgramActivity::Idle => lines.push(prompt(format!("> {typed}"))),
            ProgramActivity::Working(what) if !what.is_empty() => lines.push(Line {
                text: format!("✻ {what}… (esc to interrupt)"),
                color: YELLOW,
            }),
            _ => lines.push(prompt(typed)),
        }
        Some(lines)
    }

    /// The last lines that fit, with the cursor after the last one.
    fn pictures(&self, lines: &[Line], state: &mut State) -> Vec<Image> {
        let (width, height, scale) = state.size;
        if lines.is_empty() || width < 1.0 || height < 1.0 {
            return vec![];
        }
        let row_height = (LINE_HEIGHT * scale).round().max(1.0) as u32;
        let size = FONT_SIZE * scale;
        let cell = self.font.metrics('M', size).advance_width.round().max(1.0) as u32;
        let count = (height as u32 / row_height).max(1) as usize;
        let shown = &lines[lines.len().saturating_sub(count)..];
        let cursor = shown.last().map(|line| line.text.chars().count() as u32);
        (0..count)
            .map(|i| {
                let line = shown.get(i);
                let cursor = cursor.filter(|_| i + 1 == shown.len());
                self.row(state, line, cursor, (width as u32, row_height, cell), size)
            })
            .collect()
    }

    fn row(
        &self,
        state: &mut State,
        line: Option<&Line>,
        cursor: Option<u32>,
        (width, height, cell): (u32, u32, u32),
        size: f32,
    ) -> Image {
        let mut pixels = SharedPixelBuffer::<Rgba8Pixel>::new(width.max(1), height);
        let baseline = (height as f32 * 0.75) as i32;
        for (column, ch) in line.iter().flat_map(|l| l.text.chars()).enumerate() {
            let left = column as i32 * cell as i32;
            if left >= width as i32 {
                break;
            }
            let font = &self.font;
            let (metrics, coverage) = state
                .glyphs
                .entry((ch, size.to_bits()))
                .or_insert_with(|| font.rasterize(ch, size));
            let top = baseline - metrics.height as i32 - metrics.ymin;
            let color = line.map_or(TEXT, |l| l.color);
            paint(
                &mut pixels,
                (left + metrics.xmin, top),
                metrics,
                coverage,
                color,
            );
        }
        if let Some(column) = cursor {
            let block = vec![255; (cell * height) as usize];
            let metrics = Metrics {
                width: cell as usize,
                height: height as usize,
                ..Metrics::default()
            };
            paint(
                &mut pixels,
                ((column * cell) as i32, 0),
                &metrics,
                &block,
                YELLOW,
            );
        }
        Image::from_rgba8(pixels)
    }

    fn showing(&self) -> Option<String> {
        self.state.borrow().showing.clone()
    }
}

impl app::Screen for Screen {
    fn rows(&self) -> ModelRc<Image> {
        ModelRc::from(self.rows.clone())
    }

    fn follow(&self, focus: Option<&Focus>) {
        let wanted = match focus {
            Some(Focus::Terminal { node, start, .. }) => {
                if *start && !self.rex.is_on(&node.id) {
                    app::Rex::ask(&self.rex, app::ConnectionRequest::Start(node.id.clone()));
                }
                Some(node.id.clone())
            }
            _ => None,
        };
        let changed = self.state.borrow().showing != wanted;
        self.state.borrow_mut().showing = wanted.clone();
        if changed && let Some(id) = wanted {
            tell(ConnectionNews::Opened(id));
        }
        self.draw();
    }

    fn resized(&self, area: (f32, f32), scale: f32) {
        self.state.borrow_mut().size = (area.0, area.1, scale);
        self.draw();
    }

    fn focus(&self, _focused: bool) {}

    fn key(&self, event: &KeyEvent, down: bool) {
        let Some(id) = self.showing().filter(|_| down) else {
            return;
        };
        match event.text.as_str() {
            "\n" | "\r" => self.rex.enter(&id),
            text => self.rex.typed(&id, text),
        }
        self.draw();
    }

    fn text_from_input_method(&self, text: &str) {
        let Some(id) = self.showing() else {
            return;
        };
        self.rex.typed(&id, text);
        self.draw();
    }

    fn mouse(&self, _event: &PointerEvent, _at: (f32, f32)) {}

    fn wheel(&self, _event: &PointerScrollEvent, _at: (f32, f32)) {}

    /// The stand-in's terminals list no links.
    fn open_link(&self, _number: usize) {}

    /// The stand-in's terminals can't be searched.
    fn go_to_terminal_search_match(&self, _older: bool) {}
}

fn paint(
    pixels: &mut SharedPixelBuffer<Rgba8Pixel>,
    (x, y): (i32, i32),
    metrics: &Metrics,
    coverage: &[u8],
    [r, g, b]: [u8; 3],
) {
    let (width, height) = (pixels.width() as i32, pixels.height() as i32);
    let buffer = pixels.make_mut_slice();
    for gy in 0..metrics.height as i32 {
        for gx in 0..metrics.width as i32 {
            let (px, py) = (x + gx, y + gy);
            if px < 0 || py < 0 || px >= width || py >= height {
                continue;
            }
            let a = coverage[(gy * metrics.width as i32 + gx) as usize];
            let pixel = &mut buffer[(py * width + px) as usize];
            if a > pixel.a {
                *pixel = Rgba8Pixel { r, g, b, a };
            }
        }
    }
}
