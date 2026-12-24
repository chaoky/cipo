//! The terminal in Focus, on the window's side: rows of pixels in, keys and the mouse out.

mod grid;
mod input;
mod keys;

use crate::{
    programs::{Ask, View},
    ui::AppWindow,
    view::Focus,
};
use cipo_core::Node;
use input::{Act, Mode, Pointer, Wheel};
use rex::{Input, Place, Size};
use slint::{
    Image, Model, Rgba8Pixel, SharedPixelBuffer, VecModel, Weak,
    language::{KeyEvent, PointerEvent, PointerScrollEvent},
};
use std::{cell::RefCell, path::PathBuf, rc::Rc, sync::Arc};
use term::{Event, Frame, Screen};
use tokio::sync::mpsc::UnboundedSender;

const FONT: &str = "monospace";
/// Logical pixels.
const FONT_SIZE: f32 = 15.;

/// A node whose terminal can't be shown, for now.
pub(crate) struct Unreadable {
    pub node: String,
    pub reason: String,
    /// Of the stream, for [`Pane::retry`].
    pub number: u64,
}

pub(crate) struct Pane {
    window: Weak<AppWindow>,
    screen: Arc<Screen>,
    ask: UnboundedSender<Ask>,
    /// One picture per row.
    pub rows: Rc<VecModel<Image>>,
    state: RefCell<State>,
}

#[derive(Default)]
struct State {
    /// One cell and the space for all of them, in physical pixels. The first comes from the font.
    cell: Option<(u32, u32)>,
    area: (f32, f32),
    scale: f32,
    showing: Option<Showing>,
    /// Goes up with each terminal shown, so a late frame of the last one is recognised.
    number: u64,
    /// The size Rex was last told, for this terminal.
    sent: Option<Size>,
    mode: Mode,
    pointer: Pointer,
    wheel: Wheel,
}

#[derive(Clone)]
struct Showing {
    node: Node,
    dir: PathBuf,
    /// Whether its program may start now, if it isn't on.
    start: bool,
}

impl State {
    fn size(&self) -> Option<Size> {
        grid::fit(self.area, self.cell?)
    }

    fn place(&self, at: (f32, f32)) -> Place {
        self.size()
            .map_or_else(Place::default, |size| grid::place(size, at))
    }

    /// Forgets the terminal that was on the screen.
    fn begin(&mut self, showing: Option<Showing>) {
        self.showing = showing;
        self.number += 1;
        self.sent = None;
        self.mode = Mode::default();
        self.pointer = Pointer::default();
    }
}

impl Pane {
    pub(crate) fn new(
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

    /// Shows the terminal that's in Focus, or leaves when there is none.
    pub(crate) fn follow(&self, focus: Option<&Focus>) {
        let current = self.state.borrow().showing.clone().map(|s| s.node.id);
        match focus {
            Some(Focus::Terminal {
                node,
                dir,
                ended,
                start,
            }) => {
                if current.as_ref() != Some(&node.id) {
                    self.begin(Some(Showing {
                        node: node.clone(),
                        dir: dir.clone(),
                        start: *start,
                    }));
                }
                self.state.borrow_mut().mode.ended = *ended;
            }
            _ if current.is_some() => {
                self.begin(None);
                self.ask(Ask::Leave);
            }
            _ => {}
        }
    }

    fn begin(&self, showing: Option<Showing>) {
        self.state.borrow_mut().begin(showing);
        self.rows.set_vec(vec![]);
        self.sync();
    }

    /// Tells Rex about the terminal or its size, once both are known.
    fn sync(&self) {
        let mut state = self.state.borrow_mut();
        let (Some(size), Some(showing)) = (state.size(), state.showing.clone()) else {
            return;
        };
        match state.sent.replace(size) {
            None => self.ask(Ask::View(Box::new(View {
                number: state.number,
                node: showing.node,
                dir: showing.dir,
                start: showing.start,
                size,
                screen: self.screen.clone(),
            }))),
            Some(old) if old != size => self.ask(Ask::Resize(size)),
            Some(_) => {}
        }
    }

    pub(crate) fn resized(&self, area: (f32, f32), scale: f32) {
        let mut state = self.state.borrow_mut();
        state.area = area;
        if state.scale != scale {
            state.scale = scale;
            // The new cell size follows as an event.
            state.cell = None;
            self.screen.font_size(FONT_SIZE * scale);
        }
        drop(state);
        self.sync();
    }

    /// Something from the screen's own thread.
    pub(crate) fn event(&self, event: Event) -> Option<Unreadable> {
        match event {
            Event::Cell { width, height } => {
                self.state.borrow_mut().cell = Some((width, height));
                self.sync();
            }
            Event::Frame(frame) => self.draw(frame),
            Event::Copied(text) => {
                if let Some(window) = self.window.upgrade() {
                    window.invoke_copy(text.into());
                }
            }
            Event::Unreadable { view, reason } => return self.unreadable(view, reason),
            // The thread is gone, and with it every terminal. That's a bug worth a loud end.
            Event::Broken(reason) => panic!("the terminal can't be drawn: {reason}"),
        }
        None
    }

    /// Nothing, if another terminal has taken its place.
    fn unreadable(&self, number: u64, reason: String) -> Option<Unreadable> {
        let state = self.state.borrow();
        let showing = state.showing.as_ref().filter(|_| state.number == number)?;
        Some(Unreadable {
            node: showing.node.id.clone(),
            reason,
            number,
        })
    }

    /// Asks for a new stream, unless there is one already. An ended program would start again.
    pub(crate) fn retry(&self, number: u64) {
        let state = self.state.borrow();
        let wanted = state.number == number && !state.mode.ended;
        drop(state);
        if wanted {
            self.show_again(false);
        }
    }

    fn draw(&self, frame: Frame) {
        let mut state = self.state.borrow_mut();
        if frame.view != state.number || state.showing.is_none() {
            return;
        }
        let rows = frame.rows as usize;
        state.mode = Mode {
            mouse: frame.mouse,
            alternate: frame.alternate,
            rows,
            ..state.mode
        };
        drop(state);
        if self.rows.row_count() != rows {
            self.rows.set_vec(vec![Image::default(); rows]);
        }
        for (y, pixels) in frame.changed {
            let picture = picture(&pixels, frame.width, frame.height);
            self.rows.set_row_data(y as usize, picture);
        }
    }

    pub(crate) fn focus(&self, focused: bool) {
        self.screen.focus(focused);
        self.send(Input::Focus(focused));
    }

    pub(crate) fn key(&self, event: &KeyEvent, down: bool) {
        let mode = self.state.borrow().mode;
        self.run(input::key(event, down, mode), (0., 0.));
    }

    pub(crate) fn mouse(&self, event: &PointerEvent, at: (f32, f32)) {
        let mut state = self.state.borrow_mut();
        let (place, mode) = (state.place(at), state.mode);
        let act = state.pointer.follow(event, place, mode);
        drop(state);
        self.run(act, at);
    }

    pub(crate) fn wheel(&self, event: &PointerScrollEvent, at: (f32, f32)) {
        let mut state = self.state.borrow_mut();
        let steps = state.wheel.turn(event.delta_y);
        let act = input::wheel(steps, state.place(at), &event.modifiers, state.mode);
        drop(state);
        self.run(act, at);
    }

    fn run(&self, act: Option<Act>, at: (f32, f32)) {
        let (x, y) = (at.0 as f64, at.1 as f64);
        match act {
            None => {}
            Some(Act::Type(input)) => {
                self.screen.scroll_to_bottom();
                self.send(input);
            }
            Some(Act::Send(inputs)) => inputs.into_iter().for_each(|input| self.send(input)),
            Some(Act::Copy) => self.screen.copy(),
            Some(Act::Paste) => self.paste(),
            Some(Act::Scroll(rows)) => self.screen.scroll(rows),
            Some(Act::Press) => self.screen.press(x, y),
            Some(Act::Drag) => self.screen.drag(x, y),
            Some(Act::Restart) => self.show_again(true),
        }
    }

    fn paste(&self) {
        let text = self.window.upgrade().map(|window| window.invoke_pasted());
        if let Some(text) = text.filter(|text| !text.is_empty()) {
            self.run(Some(Act::Type(Input::Paste(text.into()))), (0., 0.));
        }
    }

    fn show_again(&self, start: bool) {
        let showing = self.state.borrow().showing.clone();
        self.begin(showing.map(|showing| Showing { start, ..showing }));
    }

    fn send(&self, input: Input) {
        if self.state.borrow().showing.is_some() {
            self.ask(Ask::Input(input));
        }
    }

    fn ask(&self, ask: Ask) {
        // Fails only once the thread has stopped, which happens when the app does.
        let _ = self.ask.send(ask);
    }
}

fn picture(pixels: &[u8], width: u32, height: u32) -> Image {
    Image::from_rgba8(SharedPixelBuffer::<Rgba8Pixel>::clone_from_slice(
        pixels, width, height,
    ))
}

impl crate::backend::Screen for Pane {
    fn rows(&self) -> slint::ModelRc<Image> {
        slint::ModelRc::from(self.rows.clone())
    }

    fn follow(&self, focus: Option<&Focus>) {
        self.follow(focus);
    }

    fn resized(&self, area: (f32, f32), scale: f32) {
        self.resized(area, scale);
    }

    fn focus(&self, focused: bool) {
        self.focus(focused);
    }

    fn key(&self, event: &KeyEvent, down: bool) {
        self.key(event, down);
    }

    fn mouse(&self, event: &PointerEvent, at: (f32, f32)) {
        self.mouse(event, at);
    }

    fn wheel(&self, event: &PointerScrollEvent, at: (f32, f32)) {
        self.wheel(event, at);
    }
}
