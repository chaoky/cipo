//! The terminal in Focus, on the window's side: rows of pixels in, keys and the mouse out.

mod grid;
mod input;
mod keys;

use crate::{
    programs::{Ask, View, read_only},
    ui::AppWindow,
    view::Focus,
    window::Window,
};
use input::{Act, Mode, Pointer, Wheel};
use rex::{Input, Place, Size};
use slint::{
    ComponentHandle, Image, Model, Rgba8Pixel, SharedPixelBuffer, VecModel, Weak,
    language::{KeyEvent, PointerEvent, PointerScrollEvent},
};
use std::{cell::RefCell, path::PathBuf, rc::Rc, sync::Arc, thread};
use teia_core::{Node, output};
use term::{Colors, Event, Frame, Grid, Screen};
use tokio::sync::mpsc::UnboundedSender;

const FONT: &str = "monospace";
/// Logical pixels.
const FONT_SIZE: f32 = 15.;

/// A node whose terminal can't be shown, for now.
pub struct Unreadable {
    pub node: String,
    pub reason: String,
    /// Of the stream, for [`Pane::retry`].
    pub number: u64,
}

pub struct Pane {
    window: Weak<AppWindow>,
    screen: Arc<Screen>,
    ask: UnboundedSender<Ask>,
    /// Where saved output is.
    project: PathBuf,
    colors: Colors,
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
enum Showing {
    Live(Live),
    /// What the terminal of the node with this ID has printed before.
    Saved(String),
}

#[derive(Clone)]
struct Live {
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
        self.mode = Mode {
            read_only: matches!(showing, Some(Showing::Saved(_))),
            ..Mode::default()
        };
        self.showing = showing;
        self.number += 1;
        self.sent = None;
        self.pointer = Pointer::default();
    }
}

impl State {
    fn live(&self) -> Option<&Live> {
        match &self.showing {
            Some(Showing::Live(live)) => Some(live),
            _ => None,
        }
    }
}

impl Pane {
    pub fn new(
        window: &Window,
        ask: UnboundedSender<Ask>,
        project: PathBuf,
        events: impl Fn(Event) + Send + 'static,
    ) -> Self {
        let theme = window.terminal_theme();
        Self {
            window: window.ui.as_weak(),
            screen: Arc::new(Screen::new(FONT.into(), FONT_SIZE, events)),
            ask,
            project,
            colors: Colors {
                foreground: theme.foreground,
                background: theme.background,
            },
            rows: Rc::default(),
            state: RefCell::new(State {
                scale: 1.,
                ..Default::default()
            }),
        }
    }

    /// Shows the terminal that's in Focus, or leaves when there is none.
    pub fn follow(&self, focus: Option<&Focus>) {
        let current = self.state.borrow().showing.clone();
        let live = self.state.borrow().live().map(|live| live.node.id.clone());
        match focus {
            Some(Focus::Terminal {
                node,
                dir,
                ended,
                start,
            }) => {
                if live.as_ref() != Some(&node.id) {
                    self.begin(Some(Showing::Live(Live {
                        node: node.clone(),
                        dir: dir.clone(),
                        start: *start,
                    })));
                }
                self.state.borrow_mut().mode.ended = *ended;
            }
            Some(Focus::Output { node }) => {
                if live.is_some() {
                    self.ask(Ask::Leave);
                }
                if !matches!(current, Some(Showing::Saved(shown)) if shown == *node) {
                    self.begin(Some(Showing::Saved(node.clone())));
                }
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

    /// Tells Rex about the terminal or its size, once both are known. Saved output needs no Rex.
    fn sync(&self) {
        let mut state = self.state.borrow_mut();
        let (Some(size), Some(showing)) = (state.size(), state.showing.clone()) else {
            return;
        };
        let sent = state.sent.replace(size);
        let showing = match showing {
            Showing::Live(live) => live,
            Showing::Saved(node) => {
                self.screen.resize(Grid {
                    cols: size.cols,
                    rows: size.rows,
                    cell: size.cell,
                });
                if sent.is_none() {
                    self.read(node, state.number);
                }
                return;
            }
        };
        match sent {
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

    /// Shows saved output as soon as it's read, which can take a moment.
    fn read(&self, node: String, number: u64) {
        let (project, colors) = (self.project.clone(), self.colors);
        let screen = self.screen.clone();
        thread::spawn(move || {
            let text = read_only(output::load(&project, &node));
            screen.replay(number, text, colors);
        });
    }

    pub fn resized(&self, area: (f32, f32), scale: f32) {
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
    pub fn event(&self, event: Event) -> Option<Unreadable> {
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
        let live = state.live().filter(|_| state.number == number)?;
        Some(Unreadable {
            node: live.node.id.clone(),
            reason,
            number,
        })
    }

    /// Asks for a new stream, unless there is one already. An ended program would start again.
    pub fn retry(&self, number: u64) {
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

    pub fn focus(&self, focused: bool) {
        self.screen.focus(focused);
        self.send(Input::Focus(focused));
    }

    pub fn key(&self, event: &KeyEvent, down: bool) {
        let mode = self.state.borrow().mode;
        self.run(input::key(event, down, mode), (0., 0.));
    }

    pub fn mouse(&self, event: &PointerEvent, at: (f32, f32)) {
        let mut state = self.state.borrow_mut();
        let (place, mode) = (state.place(at), state.mode);
        let act = state.pointer.follow(event, place, mode);
        drop(state);
        self.run(act, at);
    }

    pub fn wheel(&self, event: &PointerScrollEvent, at: (f32, f32)) {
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
        let live = self.state.borrow().live().cloned();
        if let Some(live) = live {
            self.begin(Some(Showing::Live(Live { start, ..live })));
        }
    }

    fn send(&self, input: Input) {
        if self.state.borrow().live().is_some() {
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
