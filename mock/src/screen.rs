//! The terminal in Focus, drawn as the rows of pictures that the real one gets from ghostty: the lines
//! that `rex` keeps for the program, what's typed, and the question it waits on. Ctrl+Shift+F searches
//! them, as `search` says.

use crate::{
    rex::Rex,
    script::{Line, TEXT, YELLOW},
    search::{MatchInLine, StandInTerminalSearch},
};
use app::{ConnectionNews, Focus, ProgramActivity, tell, ui::AppWindow};
use fontdue::{Font, FontSettings, Metrics};
use slint::{
    ComponentHandle, Image, ModelRc, Rgba8Pixel, SharedPixelBuffer, VecModel, Weak,
    language::{KeyEvent, PointerEvent, PointerScrollEvent},
};
use std::{cell::RefCell, collections::HashMap, rc::Rc};

/// The real terminal's colours behind the selected match, and behind every other one. The selected
/// one's letters take the terminal's background colour.
const SELECTED_MATCH: [u8; 3] = [0xff, 0xd8, 0x4a];
const SEARCH_MATCH: [u8; 3] = [0x63, 0x45, 0x23];
const LETTERS_ON_SELECTED_MATCH: [u8; 3] = [0x21, 0x06, 0x12];
/// The black and white theme's terminal: white on black, and the selected match inverted.
const BLACK: [u8; 3] = [0, 0, 0];
const WHITE: [u8; 3] = [0xff, 0xff, 0xff];

const FONT: &[u8] = include_bytes!("../fonts/DejaVuSansMono.ttf");
/// Logical pixels, as in the real terminal.
const FONT_SIZE: f32 = 15.0;
const LINE_HEIGHT: f32 = 21.0;

pub struct Screen {
    window: Weak<AppWindow>,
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
    search: StandInTerminalSearch,
    /// Marks matches as the real terminal does without colour: the selected one inverted, and all of them
    /// underlined twice.
    black_and_white: bool,
}

/// A match on one line, and whether it's the selected one.
#[derive(Clone, Copy)]
struct MarkedMatch {
    found: MatchInLine,
    selected: bool,
}

impl Screen {
    pub fn new(window: Weak<AppWindow>, rex: Rex) -> Self {
        Self {
            window,
            rex,
            font: Font::from_bytes(FONT, FontSettings::default()).expect("the font is broken"),
            rows: Rc::default(),
            state: RefCell::default(),
        }
    }

    /// Draws again what's showing, with the search's marks and its box.
    fn draw(&self) {
        let showing = self.state.borrow().showing.clone();
        let lines = showing.and_then(|id| self.lines(&id)).unwrap_or_default();
        let mut state = self.state.borrow_mut();
        let found = state.search.matches(&lines);
        let selected = state.search.selected(&found).copied();
        let marks: Vec<MarkedMatch> = found
            .iter()
            .map(|found| MarkedMatch {
                found: *found,
                selected: Some(*found) == selected,
            })
            .collect();
        let rows = self.pictures(&lines, &marks, &mut state);
        let count = state.search.count_text(found.len());
        let needle = state.search.needle.clone();
        drop(state);
        self.rows.set_vec(rows);
        self.show_search_box(needle, &count);
    }

    fn show_search_box(&self, needle: Option<String>, count: &str) {
        let Some(window) = self.window.upgrade() else {
            return;
        };
        let cipo = window.global::<app::ui::Cipo>();
        cipo.set_find_shown(needle.is_some());
        cipo.set_find_text(needle.unwrap_or_default().into());
        cipo.set_find_count(count.into());
    }

    /// While the box is open, the keys are for it, as in the real window. Returns whether they were.
    fn search_key(&self, event: &KeyEvent) -> bool {
        use slint::platform::Key;
        let is = |key: Key| event.text.chars().eq([char::from(key)]);
        let (ctrl, shift) = (event.modifiers.control, event.modifiers.shift);
        let mut state = self.state.borrow_mut();
        let search = &mut state.search;
        let Some(needle) = &mut search.needle else {
            if ctrl && shift && event.text.to_lowercase() == "f" {
                search.needle = Some(String::new());
                return true;
            }
            return false;
        };
        if is(Key::Escape) {
            *search = StandInTerminalSearch::default();
        } else if is(Key::Return) {
            drop(state);
            self.go_to_match(!shift);
        } else if is(Key::Backspace) {
            needle.pop();
            search.selected_counted_from_newest = None;
            drop(state);
            self.go_to_match(true);
        } else if !ctrl && !event.text.chars().any(|c| c.is_control() || is_private(c)) {
            needle.push_str(&event.text);
            search.selected_counted_from_newest = None;
            drop(state);
            self.go_to_match(true);
        }
        true
    }

    fn go_to_match(&self, older: bool) {
        let showing = self.showing();
        let lines = showing.and_then(|id| self.lines(&id)).unwrap_or_default();
        let mut state = self.state.borrow_mut();
        let total = state.search.matches(&lines).len();
        state.search.go_to_next_match(total, older);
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

    /// The last lines that fit, with the cursor after the last one. A selected match further up scrolls
    /// into view.
    fn pictures(&self, lines: &[Line], marks: &[MarkedMatch], state: &mut State) -> Vec<Image> {
        let (width, height, scale) = state.size;
        if lines.is_empty() || width < 1.0 || height < 1.0 {
            return vec![];
        }
        let row_height = (LINE_HEIGHT * scale).round().max(1.0) as u32;
        let size = FONT_SIZE * scale;
        let cell = self.font.metrics('M', size).advance_width.round().max(1.0) as u32;
        let count = (height as u32 / row_height).max(1) as usize;
        let selected_line = marks.iter().find(|mark| mark.selected);
        let first = lines.len().saturating_sub(count);
        let first = selected_line.map_or(first, |mark| first.min(mark.found.line));
        let shown = &lines[first..(first + count).min(lines.len())];
        let at_the_end = first + shown.len() == lines.len();
        let cursor = shown.last().map(|line| line.text.chars().count() as u32);
        (0..count)
            .map(|i| {
                let line = shown.get(i);
                let cursor = cursor.filter(|_| at_the_end && i + 1 == shown.len());
                let on_line: Vec<MarkedMatch> = marks
                    .iter()
                    .filter(|mark| mark.found.line == first + i)
                    .copied()
                    .collect();
                let place = (width as u32, row_height, cell);
                self.row(state, line, cursor, &on_line, place, size)
            })
            .collect()
    }

    fn row(
        &self,
        state: &mut State,
        line: Option<&Line>,
        cursor: Option<u32>,
        marks: &[MarkedMatch],
        (width, height, cell): (u32, u32, u32),
        size: f32,
    ) -> Image {
        let mut pixels = SharedPixelBuffer::<Rgba8Pixel>::new(width.max(1), height);
        let baseline = (height as f32 * 0.75) as i32;
        let black_and_white = state.black_and_white;
        for mark in marks {
            let (first, last) = (mark.found.first_column, mark.found.last_column);
            let left = first as u32 * cell;
            let across = (last - first + 1) as u32 * cell;
            match (black_and_white, mark.selected) {
                (false, true) => fill(&mut pixels, (left, across), SELECTED_MATCH),
                (false, false) => fill(&mut pixels, (left, across), SEARCH_MATCH),
                (true, true) => fill(&mut pixels, (left, across), WHITE),
                (true, false) => {}
            }
        }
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
            let on_selected_match = marks.iter().any(|mark| {
                mark.selected
                    && (mark.found.first_column..=mark.found.last_column).contains(&column)
            });
            let color = match (on_selected_match, black_and_white) {
                (true, false) => LETTERS_ON_SELECTED_MATCH,
                (true, true) => BLACK,
                (false, _) => line.map_or(TEXT, |l| l.color),
            };
            paint(
                &mut pixels,
                (left + metrics.xmin, top),
                metrics,
                coverage,
                color,
            );
        }
        if black_and_white {
            for mark in marks {
                let ink = if mark.selected {
                    BLACK
                } else {
                    line.map_or(TEXT, |l| l.color)
                };
                let columns = (mark.found.first_column, mark.found.last_column);
                underline_twice(&mut pixels, columns, (cell, baseline), ink);
            }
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
                if black_and_white { WHITE } else { YELLOW },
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
        if changed {
            // The search stays, and the next terminal is searched for it, with nothing selected.
            self.state.borrow_mut().search.selected_counted_from_newest = None;
        }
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

    fn mark_in_black_and_white(&self, black_and_white: bool) {
        self.state.borrow_mut().black_and_white = black_and_white;
        self.draw();
    }

    fn key(&self, event: &KeyEvent, down: bool) {
        let Some(id) = self.showing().filter(|_| down) else {
            return;
        };
        if self.search_key(event) {
            self.draw();
            return;
        }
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
        let mut state = self.state.borrow_mut();
        if let Some(needle) = &mut state.search.needle {
            needle.push_str(text);
            state.search.selected_counted_from_newest = None;
            drop(state);
            self.go_to_match(true);
            self.draw();
            return;
        }
        drop(state);
        self.rex.typed(&id, text);
        self.draw();
    }

    fn mouse(&self, _event: &PointerEvent, _at: (f32, f32)) {}

    fn wheel(&self, _event: &PointerScrollEvent, _at: (f32, f32)) {}

    /// The stand-in's terminals list no links.
    fn open_link(&self, _number: usize) {}

    fn go_to_terminal_search_match(&self, older: bool) {
        if self.state.borrow().search.needle.is_some() {
            self.go_to_match(older);
            self.draw();
        }
    }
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
            if pixel.a == 255 {
                // Over a match's background: blended into it, which stays opaque.
                let over = |below: u8, above: u8| {
                    ((below as u32 * (255 - a as u32) + above as u32 * a as u32) / 255) as u8
                };
                *pixel = Rgba8Pixel {
                    r: over(pixel.r, r),
                    g: over(pixel.g, g),
                    b: over(pixel.b, b),
                    a: 255,
                };
            } else if a > pixel.a {
                *pixel = Rgba8Pixel { r, g, b, a };
            }
        }
    }
}

/// A whole-height band of the row, behind the letters.
fn fill(
    pixels: &mut SharedPixelBuffer<Rgba8Pixel>,
    (left, across): (u32, u32),
    [r, g, b]: [u8; 3],
) {
    let (width, height) = (pixels.width(), pixels.height());
    let buffer = pixels.make_mut_slice();
    for y in 0..height {
        for x in left..(left + across).min(width) {
            buffer[(y * width + x) as usize] = Rgba8Pixel { r, g, b, a: 255 };
        }
    }
}

/// Two thin lines under a match, below the letters, as the real terminal draws a double underline.
fn underline_twice(
    pixels: &mut SharedPixelBuffer<Rgba8Pixel>,
    (first, last): (usize, usize),
    (cell, baseline): (u32, i32),
    [r, g, b]: [u8; 3],
) {
    let (width, height) = (pixels.width(), pixels.height());
    let thin = (height / 16).max(1);
    let buffer = pixels.make_mut_slice();
    let below_letters = [baseline as u32 + thin, baseline as u32 + 3 * thin];
    for top in below_letters {
        for y in top..(top + thin).min(height) {
            for x in first as u32 * cell..((last + 1) as u32 * cell).min(width) {
                buffer[(y * width + x) as usize] = Rgba8Pixel { r, g, b, a: 255 };
            }
        }
    }
}

/// Slint keeps keys it can't name, such as arrows, in Unicode's private area.
fn is_private(c: char) -> bool {
    ('\u{f700}'..='\u{f8ff}').contains(&c)
}
