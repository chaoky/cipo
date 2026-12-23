//! The thread that owns the terminal's state.

use crate::{
    render::Renderer,
    stream::{Splitter, Step, apply_marker},
};
use anyhow::{Context, Result};
use ghostty_vt::{
    Terminal,
    screen::Screen as ActiveScreen,
    selection::{FormatOptions, gesture::*},
    snapshot::Decoder,
    terminal::{Point, PointCoordinate, ScrollViewport},
};
use std::{
    cell::RefCell,
    collections::VecDeque,
    io::Read,
    rc::Rc,
    sync::mpsc::{Receiver, RecvTimeoutError, Sender, channel},
    time::{Duration, Instant},
};

/// At most this often is a frame sent, however fast the program prints.
const FRAME: Duration = Duration::from_millis(8);

enum Command {
    /// A new stream. Its first bytes are a snapshot.
    Start {
        view: u64,
        nonce: u64,
    },
    Data(Vec<u8>),
    FontSize(f32),
    Focus(bool),
    /// Rows, up is negative.
    Scroll(isize),
    ScrollToBottom,
    /// Physical pixels.
    Press(f64, f64),
    Drag(f64, f64),
    Copy,
    Stop,
}

#[derive(Debug)]
pub enum Event {
    /// The size of a cell in physical pixels, once the font is loaded or resized.
    Cell {
        width: u32,
        height: u32,
    },
    Frame(Frame),
    Copied(String),
    /// The stream can't be read any more. Start a new one.
    Broken(String),
}

#[derive(Debug)]
pub struct Frame {
    /// The number given to [`Screen::start`], to tell a late frame of an earlier stream.
    pub view: u64,
    pub cols: u16,
    pub rows: u16,
    /// Of one row's image.
    pub width: u32,
    pub height: u32,
    /// Row number and RGBA pixels, for the rows that changed.
    pub changed: Vec<(u16, Vec<u8>)>,
    /// The program wants mouse events for itself.
    pub mouse: bool,
    /// A full-screen program is running, so there is no scrollback to move through.
    pub alternate: bool,
    /// Rows between the end of the output and what's showing.
    pub scrolled: u64,
}

/// A handle to the thread. Dropping it stops the thread.
pub struct Screen {
    commands: Sender<Command>,
}

impl Screen {
    /// `events` is called on the screen's own thread.
    pub fn new(family: String, size: f32, events: impl Fn(Event) + Send + 'static) -> Self {
        let (commands, receiver) = channel();
        std::thread::Builder::new()
            .name("terminal".into())
            .spawn(move || {
                let result =
                    Worker::new(&family, size, receiver, &events).and_then(|mut w| w.run());
                if let Err(error) = result {
                    events(Event::Broken(format!("{error:#}")));
                }
            })
            .expect("the system has no room for another thread");
        Self { commands }
    }

    fn send(&self, command: Command) {
        // Fails only once the thread has stopped, which it has reported itself.
        let _ = self.commands.send(command);
    }

    /// Follows a new stream, which begins with a snapshot. `view` comes back with each frame.
    pub fn start(&self, view: u64, nonce: u64) {
        self.send(Command::Start { view, nonce });
    }
    pub fn data(&self, bytes: Vec<u8>) {
        self.send(Command::Data(bytes));
    }
    pub fn font_size(&self, physical: f32) {
        self.send(Command::FontSize(physical));
    }
    pub fn focus(&self, focused: bool) {
        self.send(Command::Focus(focused));
    }
    pub fn scroll(&self, rows: isize) {
        self.send(Command::Scroll(rows));
    }
    pub fn scroll_to_bottom(&self) {
        self.send(Command::ScrollToBottom);
    }
    /// Starts a selection. A second and third press in the same place select the word and line.
    pub fn press(&self, x: f64, y: f64) {
        self.send(Command::Press(x, y));
    }
    pub fn drag(&self, x: f64, y: f64) {
        self.send(Command::Drag(x, y));
    }
    /// Answers with [`Event::Copied`] if something is selected.
    pub fn copy(&self) {
        self.send(Command::Copy);
    }
}

impl Drop for Screen {
    fn drop(&mut self) {
        self.send(Command::Stop);
    }
}

/// The commands, with what was read ahead of its turn. Shared with the snapshot decoder, which
/// waits for data by itself.
struct Queue {
    receiver: Receiver<Command>,
    /// Commands that arrived while the decoder was waiting for data.
    waiting: VecDeque<Command>,
    /// Bytes received but not used yet.
    bytes: Vec<u8>,
}

/// Feeds the decoder. The end of the file means the stream was replaced or stopped.
struct SnapshotReader(Rc<RefCell<Queue>>);

impl Read for SnapshotReader {
    fn read(&mut self, out: &mut [u8]) -> std::io::Result<usize> {
        let queue = &mut *self.0.borrow_mut();
        while queue.bytes.is_empty() {
            match queue.receiver.recv() {
                Ok(Command::Data(bytes)) => queue.bytes = bytes,
                Ok(end @ (Command::Start { .. } | Command::Stop)) => {
                    queue.waiting.push_back(end);
                    return Ok(0);
                }
                Ok(other) => queue.waiting.push_back(other),
                Err(_) => return Ok(0),
            }
        }
        let n = out.len().min(queue.bytes.len());
        out[..n].copy_from_slice(&queue.bytes[..n]);
        queue.bytes.drain(..n);
        Ok(n)
    }
}

struct Worker<'a> {
    queue: Rc<RefCell<Queue>>,
    events: &'a dyn Fn(Event),
    renderer: Renderer,
    terminal: Option<Terminal>,
    splitter: Splitter,
    gesture: Gesture,
    started: Instant,
    pressed: bool,
    view: u64,
}

impl<'a> Worker<'a> {
    fn new(
        family: &str,
        size: f32,
        receiver: Receiver<Command>,
        events: &'a dyn Fn(Event),
    ) -> Result<Self> {
        let worker = Self {
            queue: Rc::new(RefCell::new(Queue {
                receiver,
                waiting: VecDeque::new(),
                bytes: vec![],
            })),
            events,
            renderer: Renderer::new(family, size)?,
            terminal: None,
            splitter: Splitter::new(0),
            gesture: Gesture::new()?,
            started: Instant::now(),
            pressed: false,
            view: 0,
        };
        worker.report_cell();
        Ok(worker)
    }

    fn report_cell(&self) {
        let (width, height) = self.renderer.cell;
        (self.events)(Event::Cell {
            width: width as u32,
            height: height as u32,
        });
    }

    fn next(&self, wait: Option<Duration>) -> Result<Command, RecvTimeoutError> {
        let mut queue = self.queue.borrow_mut();
        if let Some(command) = queue.waiting.pop_front() {
            return Ok(command);
        }
        match wait {
            Some(time) => queue.receiver.recv_timeout(time),
            None => queue
                .receiver
                .recv()
                .map_err(|_| RecvTimeoutError::Disconnected),
        }
    }

    fn run(&mut self) -> Result<()> {
        let mut dirty = false;
        let mut last = Instant::now() - FRAME;
        loop {
            let wait = dirty.then(|| FRAME.saturating_sub(last.elapsed()));
            match self.next(wait) {
                Ok(Command::Stop) | Err(RecvTimeoutError::Disconnected) => return Ok(()),
                Ok(command) => dirty |= self.apply(command)?,
                Err(RecvTimeoutError::Timeout) => {}
            }
            if dirty && last.elapsed() >= FRAME {
                self.draw()?;
                last = Instant::now();
                dirty = false;
            }
        }
    }

    /// Returns whether the screen may have changed.
    fn apply(&mut self, command: Command) -> Result<bool> {
        match command {
            Command::Start { view, nonce } => {
                self.view = view;
                self.splitter = Splitter::new(nonce);
                self.queue.borrow_mut().bytes.clear();
                return self.snapshot();
            }
            Command::Data(bytes) => {
                self.queue.borrow_mut().bytes.extend(bytes);
                self.output()?;
            }
            Command::FontSize(size) => {
                self.renderer.set_size(size)?;
                self.report_cell();
            }
            Command::Focus(focused) => self.renderer.set_focused(focused),
            Command::Scroll(rows) => {
                if let Some(terminal) = &mut self.terminal {
                    terminal.scroll_viewport(ScrollViewport::Delta(rows));
                }
            }
            Command::ScrollToBottom => {
                let Some(terminal) = &mut self.terminal else {
                    return Ok(false);
                };
                if terminal.is_viewport_active()? && terminal.selection()?.is_none() {
                    return Ok(false);
                }
                terminal.set_selection(None)?;
                terminal.scroll_viewport(ScrollViewport::Bottom);
            }
            Command::Press(x, y) => self.press(x, y)?,
            Command::Drag(x, y) => self.drag(x, y)?,
            Command::Copy => {
                self.copy()?;
                return Ok(false);
            }
            Command::Stop => {}
        }
        Ok(true)
    }

    /// Reads the snapshot. The visible screen comes first and is shown at once, because a long
    /// history can take a while.
    fn snapshot(&mut self) -> Result<bool> {
        let mut decoder = Decoder::new(SnapshotReader(self.queue.clone()))?;
        if decoder.ready().is_err() {
            // Replaced by a newer stream before it was complete. Anything else is broken.
            return match self.queue.borrow().waiting.back() {
                Some(Command::Start { .. } | Command::Stop) => Ok(false),
                _ => anyhow::bail!("Rex sent a screen that can't be read"),
            };
        }
        self.renderer.invalidate();
        self.gesture = Gesture::new()?;
        let terminal = decoder.terminal_mut().context("no terminal")?;
        send_frame(self.view, &mut self.renderer, terminal, self.events)?;
        // What was already restored stays usable if the rest never comes.
        while let Ok(Some(_)) = decoder.next_page() {}
        self.terminal = decoder.into_terminal();
        self.renderer.invalidate();
        self.output()?;
        Ok(true)
    }

    fn output(&mut self) -> Result<()> {
        let mut queue = self.queue.borrow_mut();
        let Some(terminal) = &mut self.terminal else {
            return Ok(());
        };
        let mut used = 0;
        loop {
            match self.splitter.next(&queue.bytes[used..])? {
                Step::Output(n) => {
                    terminal.vt_write(&queue.bytes[used..used + n]);
                    // Rex has already answered the program's questions.
                    terminal.events().for_each(drop);
                    used += n;
                }
                Step::Marker(n, marker) => {
                    apply_marker(terminal, &marker)?;
                    used += n;
                }
                Step::Wait => break,
            }
        }
        queue.bytes.drain(..used);
        Ok(())
    }

    fn draw(&mut self) -> Result<()> {
        match &self.terminal {
            Some(terminal) => send_frame(self.view, &mut self.renderer, terminal, self.events),
            None => Ok(()),
        }
    }

    /// The cell under a position, kept inside the screen.
    fn cell_at(&self, terminal: &Terminal, x: f64, y: f64) -> Result<Point> {
        let (cw, ch) = self.renderer.cell;
        let (cols, rows) = (terminal.cols()?, terminal.rows()?);
        Ok(Point::Viewport(PointCoordinate {
            x: ((x / cw as f64).max(0.) as u16).min(cols - 1),
            y: ((y / ch as f64).max(0.) as u32).min(rows as u32 - 1),
        }))
    }

    fn press(&mut self, x: f64, y: f64) -> Result<()> {
        let Some(terminal) = &self.terminal else {
            return Ok(());
        };
        let cell = terminal.grid_ref(self.cell_at(terminal, x, y)?)?;
        let mut event = PressEvent::new()?;
        event
            .set_position(x, y)?
            .set_time(self.started.elapsed())?
            .set_repeat_distance(self.renderer.cell.0 as f64)?
            .set_repeat_interval(Duration::from_millis(400))?;
        let selection = event.apply(&mut self.gesture, terminal, cell)?;
        terminal.set_selection(selection.as_ref())?;
        self.pressed = true;
        Ok(())
    }

    fn drag(&mut self, x: f64, y: f64) -> Result<()> {
        let Some(terminal) = self.terminal.as_ref().filter(|_| self.pressed) else {
            return Ok(());
        };
        let (cw, ch) = self.renderer.cell;
        let cell = terminal.grid_ref(self.cell_at(terminal, x, y)?)?;
        let mut event = DragEvent::new()?;
        event.set_position(x, y)?;
        let geometry = Geometry {
            columns: terminal.cols()? as u32,
            cell_width: cw as u32,
            padding_left: 0,
            screen_height: terminal.rows()? as u32 * ch as u32,
        };
        let selection = event.apply(&mut self.gesture, terminal, cell, geometry)?;
        terminal.set_selection(selection.as_ref())?;
        Ok(())
    }

    fn copy(&self) -> Result<()> {
        let Some(terminal) = &self.terminal else {
            return Ok(());
        };
        let options = FormatOptions::new().with_trim(true).with_unwrap(true);
        if let Some(text) = terminal.format_selection_alloc(options)? {
            (self.events)(Event::Copied(String::from_utf8_lossy(&text).into_owned()));
        }
        Ok(())
    }
}

fn send_frame(
    view: u64,
    renderer: &mut Renderer,
    terminal: &Terminal,
    events: &dyn Fn(Event),
) -> Result<()> {
    let changed = renderer.draw(terminal)?;
    let bar = terminal.scrollbar()?;
    events(Event::Frame(Frame {
        view,
        cols: renderer.cols,
        rows: renderer.row_count(),
        width: renderer.cols as u32 * renderer.cell.0 as u32,
        height: renderer.cell.1 as u32,
        changed: changed
            .into_iter()
            .map(|y| (y, renderer.row(y).to_vec()))
            .collect(),
        mouse: terminal.is_mouse_tracking()?,
        alternate: terminal.active_screen()? == ActiveScreen::Alternate,
        scrolled: bar.total.saturating_sub(bar.offset + bar.len),
    }));
    Ok(())
}
