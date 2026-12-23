//! The terminal in Focus, on the UI's side: rows of pixels in, keys and the mouse out.

use crate::{
    backend::{Ask, View},
    keys,
    ui::AppWindow,
};
use rex::{
    Size,
    input::{self, Action, Button, Mods, Place},
};
use slint::{
    Image, Model, Rgba8Pixel, SharedPixelBuffer, VecModel, Weak,
    platform::{Key, PointerEventButton},
    private_unstable_api::re_exports::PointerEventKind,
};
use std::{cell::RefCell, path::PathBuf, rc::Rc, sync::Arc};
use teia_core::Node;
use term::{Event, Frame, Screen};
use tokio::sync::mpsc::UnboundedSender;

const FONT: &str = "monospace";
/// Logical pixels.
const FONT_SIZE: f32 = 15.;
/// One notch of a mouse wheel is 60 and moves three rows.
const WHEEL_STEP: f32 = 20.;

pub struct Pane {
    window: Weak<AppWindow>,
    screen: Arc<Screen>,
    ask: UnboundedSender<Ask>,
    pub rows: Rc<VecModel<Image>>,
    state: RefCell<State>,
}

#[derive(Default)]
struct State {
    /// Physical pixels, as is everything here.
    cell: Option<(u32, u32)>,
    area: (f32, f32),
    scale: f32,
    showing: Option<(Node, PathBuf)>,
    /// Goes up with each terminal shown, so a late frame of the last one is recognised.
    number: u64,
    /// The size Rex was last told, for this terminal.
    sent: Option<Size>,
    mouse: bool,
    alternate: bool,
    wheel: f32,
    held: Option<Button>,
    last_cell: Option<(u16, u16)>,
}

impl State {
    fn size(&self) -> Option<Size> {
        let cell = self.cell?;
        let count = |space: f32, one: u32| (space / one as f32).floor();
        let (cols, rows) = (count(self.area.0, cell.0), count(self.area.1, cell.1));
        // Smaller than this is a layout that isn't done yet.
        (cols >= 4. && rows >= 2.).then_some(Size {
            cols: cols as u16,
            rows: rows as u16,
            cell,
        })
    }

    fn place(&self, x: f32, y: f32) -> Place {
        let Some(size) = self.size() else {
            return Place::default();
        };
        let (x, y) = (x.max(0.) as u32, y.max(0.) as u32);
        Place {
            cell: (
                (x / size.cell.0).min(size.cols as u32 - 1) as u16,
                (y / size.cell.1).min(size.rows as u32 - 1) as u16,
            ),
            pixel: (x, y),
        }
    }
}

impl Pane {
    pub fn new(
        window: Weak<AppWindow>,
        ask: UnboundedSender<Ask>,
        events: impl Fn(Event) + Send + 'static,
    ) -> Self {
        Self {
            window,
            screen: Arc::new(Screen::new(FONT.into(), FONT_SIZE, events)),
            ask,
            rows: Rc::default(),
            state: RefCell::new(State {
                scale: 1.,
                ..Default::default()
            }),
        }
    }

    fn ask(&self, ask: Ask) {
        let _ = self.ask.send(ask);
    }

    /// Shows a node's terminal, unless it's the one already there.
    pub fn show(&self, node: &Node, dir: PathBuf) {
        let mut state = self.state.borrow_mut();
        if state.showing.as_ref().is_some_and(|(n, _)| n.id == node.id) {
            return;
        }
        state.showing = Some((node.clone(), dir));
        drop(state);
        self.start();
    }

    /// Asks Rex for the terminal that should be showing, from the start.
    pub fn start(&self) {
        let mut state = self.state.borrow_mut();
        state.number += 1;
        state.sent = None;
        state.held = None;
        state.mouse = false;
        self.rows.set_vec(vec![]);
        drop(state);
        self.sync();
    }

    pub fn leave(&self) {
        let left = self.state.borrow_mut().showing.take();
        if left.is_some() {
            self.state.borrow_mut().number += 1;
            self.rows.set_vec(vec![]);
            self.ask(Ask::Leave);
        }
    }

    /// Tells Rex about the terminal or its size, once both are known.
    fn sync(&self) {
        let mut state = self.state.borrow_mut();
        let Some(size) = state.size() else { return };
        let Some((node, dir)) = state.showing.clone() else {
            return;
        };
        match state.sent.replace(size) {
            None => self.ask(Ask::View(Box::new(View {
                number: state.number,
                node,
                dir,
                size,
                screen: self.screen.clone(),
            }))),
            Some(old) if old != size => self.ask(Ask::Resize(size)),
            Some(_) => {}
        }
    }

    pub fn resized(&self, width: f32, height: f32, scale: f32) {
        let mut state = self.state.borrow_mut();
        state.area = (width, height);
        if state.scale != scale {
            state.scale = scale;
            // The new cell size follows as an event.
            state.cell = None;
            self.screen.font_size(FONT_SIZE * scale);
        }
        drop(state);
        self.sync();
    }

    pub fn event(&self, event: Event) {
        match event {
            Event::Cell { width, height } => {
                self.state.borrow_mut().cell = Some((width, height));
                self.sync();
            }
            Event::Frame(frame) => self.frame(frame),
            Event::Copied(text) => {
                if let Some(window) = self.window.upgrade() {
                    window.invoke_copy(text.into());
                }
            }
            // The thread is gone, and with it every terminal. That's a bug worth a loud end.
            Event::Broken(reason) => panic!("the terminal can't be drawn: {reason}"),
        }
    }

    fn frame(&self, frame: Frame) {
        let mut state = self.state.borrow_mut();
        if frame.view != state.number || state.showing.is_none() {
            return;
        }
        state.mouse = frame.mouse;
        state.alternate = frame.alternate;
        drop(state);
        if self.rows.row_count() != frame.rows as usize {
            self.rows
                .set_vec(vec![Image::default(); frame.rows as usize]);
        }
        for (y, pixels) in frame.changed {
            let buffer = SharedPixelBuffer::<Rgba8Pixel>::clone_from_slice(
                &pixels,
                frame.width,
                frame.height,
            );
            self.rows
                .set_row_data(y as usize, Image::from_rgba8(buffer));
        }
    }

    pub fn focus(&self, focused: bool) {
        self.screen.focus(focused);
        self.input(input::focus(focused));
    }

    fn input(&self, event: serde_json::Value) {
        if self.state.borrow().showing.is_some() {
            self.ask(Ask::Input(event));
        }
    }

    /// `ended`: the program is gone, and Enter starts a new one.
    pub fn key(&self, text: &str, mods: Mods, action: Action, ended: bool) {
        let down = action != Action::Release;
        if ended {
            if down && keys::is(text, Key::Return) {
                self.start();
            }
            return;
        }
        if mods.ctrl && mods.shift && text.eq_ignore_ascii_case("c") {
            if down {
                self.screen.copy();
            }
            return;
        }
        let paste = mods.ctrl && mods.shift && text.eq_ignore_ascii_case("v");
        if paste || (mods.shift && keys::is(text, Key::Insert)) {
            if down && let Some(window) = self.window.upgrade() {
                let text = window.invoke_pasted();
                if !text.is_empty() {
                    self.screen.scroll_to_bottom();
                    self.input(input::paste(&text));
                }
            }
            return;
        }
        // As in other terminals, Shift with these moves through the history.
        if mods.shift && !self.state.borrow().alternate {
            let page = self.rows.row_count().max(2) as isize - 1;
            for (key, rows) in [(Key::PageUp, -page), (Key::PageDown, page)] {
                if keys::is(text, key) {
                    if down {
                        self.screen.scroll(rows);
                    }
                    return;
                }
            }
        }
        if let Some(event) = keys::event(text, mods, action) {
            if down {
                self.screen.scroll_to_bottom();
            }
            self.input(event);
        }
    }

    pub fn mouse(
        &self,
        kind: PointerEventKind,
        button: PointerEventButton,
        x: f32,
        y: f32,
        mods: Mods,
    ) {
        let button = match button {
            PointerEventButton::Left => Some(Button::Left),
            PointerEventButton::Middle => Some(Button::Middle),
            PointerEventButton::Right => Some(Button::Right),
            _ => None,
        };
        let mut state = self.state.borrow_mut();
        let place = state.place(x, y);
        let moved = state.last_cell.replace(place.cell) != Some(place.cell);
        let held = state.held;
        let (action, button) = match kind {
            PointerEventKind::Down => {
                state.held = button;
                ("press", button)
            }
            PointerEventKind::Up | PointerEventKind::Cancel => {
                state.held = None;
                ("release", button.or(held))
            }
            _ => ("motion", held),
        };
        // Shift selects text even in a program that wants the mouse.
        let forward = state.mouse && !mods.shift;
        drop(state);
        if forward {
            if action != "motion" || moved {
                self.input(input::mouse(action, button, place, mods));
            }
            return;
        }
        let (x, y) = (x as f64, y as f64);
        match (action, button) {
            ("press", Some(Button::Left)) => self.screen.press(x, y),
            ("motion", Some(Button::Left)) => self.screen.drag(x, y),
            _ => {}
        }
    }

    pub fn wheel(&self, delta: f32, x: f32, y: f32, mods: Mods) {
        let mut state = self.state.borrow_mut();
        state.wheel += delta;
        let steps = (state.wheel / WHEEL_STEP).trunc();
        state.wheel -= steps * WHEEL_STEP;
        let place = state.place(x, y);
        let (mouse, alternate) = (state.mouse, state.alternate);
        drop(state);
        // Positive is away from the user, towards older output.
        let (up, count) = (steps > 0., steps.abs() as usize);
        if mouse && !mods.shift {
            for _ in 0..count {
                self.input(input::wheel(!up, place, mods));
            }
        } else if alternate {
            // A full-screen program without mouse support gets arrow keys, as in other terminals.
            let name = if up { "arrow_up" } else { "arrow_down" };
            for action in [Action::Press, Action::Release].repeat(count) {
                self.input(input::key(Some(name), "", Mods::default(), action));
            }
        } else if count > 0 {
            self.screen.scroll(-steps as isize);
        }
    }
}
