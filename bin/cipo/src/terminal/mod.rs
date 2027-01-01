//! The terminal in Focus, on the window's side: rows of pixels in, keys and the mouse out.

mod grid;
mod input;
mod keys;
mod links;

use crate::{
    keybinds::KeybindsForWindow,
    programs::{ConnectionRequest, ShownTerminal},
    ui::AppWindow,
    view::Focus,
};
use cipo_core::Node;
use cipo_keybinds::{KeyScope, WindowCommand};
use input::{Mode, Pointer, TerminalAction, Wheel};
use links::{Opening, opening};
use rex_client::{CellPosition, Input, Size};
use slint::ComponentHandle;
use slint::{
    Image, Model, ModelRc, Rgba8Pixel, SharedPixelBuffer, VecModel, Weak,
    language::{KeyEvent, PointerEvent, PointerScrollEvent},
};
use std::{cell::RefCell, path::PathBuf, rc::Rc, sync::Arc};
use terminal_renderer::{Event, Frame, Link, SelectionAndMatchMarks, TerminalThread};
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
    screen: Arc<TerminalThread>,
    ask: UnboundedSender<ConnectionRequest>,
    /// One picture per row.
    pub rows: Rc<VecModel<Image>>,
    state: RefCell<State>,
    /// What the keys that the terminal keeps from its program call.
    keybinds: KeybindsForWindow,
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
    /// The links that Ctrl+Shift+O listed, while the list shows.
    links: Option<Listed>,
    /// What Ctrl+Shift+F searches for, while it does. It stays when another node's terminal is shown,
    /// which is searched for it too.
    finding: Option<String>,
}

struct Listed {
    links: Vec<Link>,
    /// The one that waits for Enter, because its text names another site.
    asking: Option<usize>,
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

    fn place(&self, at: (f32, f32)) -> CellPosition {
        self.size()
            .map_or_else(CellPosition::default, |size| grid::place(size, at))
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
        ask: UnboundedSender<ConnectionRequest>,
        keybinds: KeybindsForWindow,
        events: impl Fn(Event) + Send + 'static,
    ) -> Self {
        Self {
            keybinds,
            window,
            screen: Arc::new(TerminalThread::new(FONT.into(), FONT_SIZE, events)),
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
                self.ask(ConnectionRequest::Leave);
            }
            _ => {}
        }
    }

    fn begin(&self, showing: Option<Showing>) {
        self.state.borrow_mut().begin(showing);
        self.rows.set_vec(vec![]);
        // The count was the last terminal's. The next one's follows once it's searched.
        self.show_found("");
        self.sync();
    }

    /// Tells Rex about the terminal or its size, once both are known.
    fn sync(&self) {
        let mut state = self.state.borrow_mut();
        let (Some(size), Some(showing)) = (state.size(), state.showing.clone()) else {
            return;
        };
        match state.sent.replace(size) {
            None => self.ask(ConnectionRequest::View(Box::new(ShownTerminal {
                number: state.number,
                node: showing.node,
                dir: showing.dir,
                start: showing.start,
                size,
                screen: self.screen.clone(),
            }))),
            Some(old) if old != size => self.ask(ConnectionRequest::Resize(size)),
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
            Event::Links(links) => {
                self.state.borrow_mut().links = Some(Listed {
                    links,
                    asking: None,
                });
                self.show_links("");
            }
            Event::Found { total, at } => self.show_found(&match (total, at) {
                (0, _) => "No matches".to_owned(),
                (total, Some(at)) => format!("{at} of {total}"),
                (total, None) => format!("{total} matches"),
            }),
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

    pub(crate) fn mark_in_black_and_white(&self, black_and_white: bool) {
        self.screen
            .mark_selection_and_matches(match black_and_white {
                true => SelectionAndMatchMarks::InBlackAndWhite,
                false => SelectionAndMatchMarks::InColour,
            });
    }

    pub(crate) fn key(&self, event: &KeyEvent, down: bool) {
        if self.state.borrow().finding.is_some() {
            if down {
                self.find_key(event);
            }
            return;
        }
        if self.state.borrow().links.is_some() {
            if down {
                self.link_key(event);
            }
            return;
        }
        let mode = self.state.borrow().mode;
        self.run(input::key(event, down, mode, &self.keybinds), (0., 0.));
    }

    /// Text that an input method or a dead key put together, which no single key typed. It goes where a
    /// typed letter would.
    pub(crate) fn text_from_input_method(&self, text: &str) {
        if self.state.borrow().links.is_some() {
            return;
        }
        if self.state.borrow().finding.is_some() {
            self.add_to_search(text);
            return;
        }
        let mode = self.state.borrow().mode;
        self.run(input::text_from_input_method(text, mode), (0., 0.));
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

    fn run(&self, act: Option<TerminalAction>, at: (f32, f32)) {
        let (x, y) = (at.0 as f64, at.1 as f64);
        match act {
            None => {}
            Some(TerminalAction::Type(input)) => {
                self.screen.scroll_to_bottom();
                self.send(input);
            }
            Some(TerminalAction::Send(inputs)) => {
                inputs.into_iter().for_each(|input| self.send(input))
            }
            Some(TerminalAction::Copy) => self.screen.copy(),
            Some(TerminalAction::Paste) => self.paste(),
            Some(TerminalAction::Scroll(rows)) => self.screen.scroll(rows),
            Some(TerminalAction::Press) => self.screen.press(x, y),
            Some(TerminalAction::Drag) => self.screen.drag(x, y),
            Some(TerminalAction::Restart) => self.show_again(true),
            Some(TerminalAction::Links) => self.screen.links(),
            Some(TerminalAction::Find) => {
                self.state.borrow_mut().finding = Some(String::new());
                self.show_found("");
            }
        }
    }

    /// While searching, the keys are for the search: letters change it, and the keybind layer says which
    /// go to the next older match or the newer one, and which stops. By default Enter, Shift+Enter and Escape.
    fn find_key(&self, event: &KeyEvent) {
        use slint::platform::Key as Named;
        match self.keybinds.command_for(KeyScope::TerminalSearch, event) {
            Some(WindowCommand::CloseTerminalSearch) => return self.close_terminal_search(),
            Some(WindowCommand::GoToOlderTerminalMatch) => {
                return self.go_to_terminal_search_match(true);
            }
            Some(WindowCommand::GoToNewerTerminalMatch) => {
                return self.go_to_terminal_search_match(false);
            }
            _ => {}
        }
        let text = event.text.as_str();
        let mut state = self.state.borrow_mut();
        let Some(needle) = &mut state.finding else {
            return;
        };
        if keys::is(text, Named::Backspace) {
            needle.pop();
            drop(state);
            self.search_again();
        } else if !event.modifiers.control {
            drop(state);
            self.add_to_search(text);
        }
    }

    fn close_terminal_search(&self) {
        self.state.borrow_mut().finding = None;
        self.screen.find(None);
        self.show_found("");
    }

    /// To the next older match, or the next newer one, while a search is open.
    pub(crate) fn go_to_terminal_search_match(&self, older: bool) {
        if self.state.borrow().finding.is_some() {
            self.screen.find_next(older);
        }
    }

    /// Letters typed into the search, by a key or by an input method.
    fn add_to_search(&self, text: &str) {
        if text.is_empty() || text.chars().any(keys::is_unnamed) {
            return;
        }
        if let Some(needle) = &mut self.state.borrow_mut().finding {
            needle.push_str(text);
        }
        self.search_again();
    }

    fn search_again(&self) {
        let needle = self.state.borrow().finding.clone();
        self.show_found("");
        self.screen.find(needle.filter(|needle| !needle.is_empty()));
    }

    fn show_found(&self, count: &str) {
        let Some(window) = self.window.upgrade() else {
            return;
        };
        let cipo = window.global::<crate::ui::Cipo>();
        let finding = self.state.borrow().finding.clone();
        cipo.set_find_shown(finding.is_some());
        cipo.set_find_text(finding.unwrap_or_default().into());
        cipo.set_find_count(count.into());
    }

    /// While the list of links shows, the keys are for it: a number opens its link, and the keybind layer
    /// says which key opens one that was asked about and which closes the list. By default Enter and Escape.
    fn link_key(&self, event: &KeyEvent) {
        let text = event.text.as_str();
        let asking = self
            .state
            .borrow()
            .links
            .as_ref()
            .and_then(|listed| listed.asking);
        let command = self.keybinds.command_for(KeyScope::TerminalLinks, event);
        match (text.parse::<usize>(), asking, command) {
            (Ok(number), _, _) => self.open_link(number),
            (_, Some(number), Some(WindowCommand::OpenTerminalLinkAnyway)) => {
                self.open_anyway(number)
            }
            (_, _, Some(WindowCommand::CloseTerminalLinks)) => self.close_links(),
            _ => {}
        }
    }

    /// By its number in the list, counted from 1.
    pub(crate) fn open_link(&self, number: usize) {
        let link = self
            .state
            .borrow()
            .links
            .as_ref()
            .and_then(|l| l.links.get(number.wrapping_sub(1)).cloned());
        let Some(link) = link else {
            return;
        };
        match opening(&link) {
            Opening::Open(url) => self.open_anyway_url(&url),
            Opening::Ask { named, goes } => {
                if let Some(listed) = &mut self.state.borrow_mut().links {
                    listed.asking = Some(number);
                }
                self.show_links(&format!(
                    "{number} says {named}, but it opens {goes}. Enter opens it anyway."
                ));
            }
            Opening::Refused(why) => self.show_links(&why),
        }
    }

    fn open_anyway(&self, number: usize) {
        let link = self
            .state
            .borrow()
            .links
            .as_ref()
            .and_then(|l| l.links.get(number - 1).cloned());
        if let Some(link) = link {
            self.open_anyway_url(&link.url);
        }
    }

    fn open_anyway_url(&self, url: &str) {
        match links::open(url) {
            Ok(()) => self.close_links(),
            Err(error) => self.show_links(&format!("It didn't open: {error}")),
        }
    }

    fn close_links(&self) {
        self.state.borrow_mut().links = None;
        self.show_links("");
    }

    fn show_links(&self, question: &str) {
        let Some(window) = self.window.upgrade() else {
            return;
        };
        let state = self.state.borrow();
        let listed = state
            .links
            .as_ref()
            .map_or(&[][..], |listed| &listed.links[..]);
        let items: Vec<_> = listed
            .iter()
            .take(9)
            .enumerate()
            .map(|(at, link)| crate::ui::TermLink {
                number: at as i32 + 1,
                text: link.text.as_str().into(),
                site: links::site(&link.url).into(),
            })
            .collect();
        let cipo = window.global::<crate::ui::Cipo>();
        let none = state
            .links
            .as_ref()
            .is_some_and(|listed| listed.links.is_empty());
        let question = if none {
            "No links on the screen."
        } else {
            question
        };
        let items = if none {
            vec![crate::ui::TermLink {
                number: 0,
                text: question.into(),
                site: "".into(),
            }]
        } else {
            items
        };
        cipo.set_terminal_links(ModelRc::new(VecModel::from(items)));
        cipo.set_link_question(if none { "".into() } else { question.into() });
    }

    fn paste(&self) {
        let text = self.window.upgrade().map(|window| window.invoke_pasted());
        if let Some(text) = text.filter(|text| !text.is_empty()) {
            self.run(
                Some(TerminalAction::Type(Input::Paste(text.into()))),
                (0., 0.),
            );
        }
    }

    fn show_again(&self, start: bool) {
        let showing = self.state.borrow().showing.clone();
        self.begin(showing.map(|showing| Showing { start, ..showing }));
    }

    fn send(&self, input: Input) {
        if self.state.borrow().showing.is_some() {
            self.ask(ConnectionRequest::Input(input));
        }
    }

    fn ask(&self, ask: ConnectionRequest) {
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

    fn mark_in_black_and_white(&self, black_and_white: bool) {
        self.mark_in_black_and_white(black_and_white);
    }

    fn key(&self, event: &KeyEvent, down: bool) {
        self.key(event, down);
    }

    fn text_from_input_method(&self, text: &str) {
        self.text_from_input_method(text);
    }

    fn mouse(&self, event: &PointerEvent, at: (f32, f32)) {
        self.mouse(event, at);
    }

    fn wheel(&self, event: &PointerScrollEvent, at: (f32, f32)) {
        self.wheel(event, at);
    }

    fn open_link(&self, number: usize) {
        Pane::open_link(self, number);
    }

    fn go_to_terminal_search_match(&self, older: bool) {
        Pane::go_to_terminal_search_match(self, older);
    }
}
