//! The thread that owns the terminal's state.

use crate::{
    queue::{Queue, SnapshotReader},
    render::Renderer,
    screen::{Colors, Command, Event, Frame, Grid},
    selection::{Selector, selected_text},
    stream::{Marker, Splitter, Step},
};
use anyhow::{Context, Error, Result, bail};
use ghostty_vt::{
    Terminal, TerminalOptions, screen::Screen as ActiveScreen, snapshot::Decoder, style::RgbColor,
    terminal::ScrollViewport,
};
use std::{
    cell::RefCell,
    rc::Rc,
    sync::mpsc::{Receiver, RecvTimeoutError},
    time::{Duration, Instant},
};

/// At most this often is a frame sent, however fast the program prints.
const FRAME: Duration = Duration::from_millis(8);

pub struct Worker<'a> {
    queue: Rc<RefCell<Queue>>,
    events: &'a dyn Fn(Event),
    renderer: Renderer,
    /// `None` until the first snapshot, and after a stream that can't be read.
    terminal: Option<Terminal>,
    splitter: Splitter,
    selector: Selector,
    view: u64,
    /// What's on the screen is only a text, and not a stream.
    is_replay: bool,
    /// For that.
    grid: Grid,
}

impl<'a> Worker<'a> {
    pub fn new(
        family: &str,
        size: f32,
        receiver: Receiver<Command>,
        events: &'a dyn Fn(Event),
    ) -> Result<Self> {
        let worker = Self {
            queue: Rc::new(RefCell::new(Queue::new(receiver))),
            events,
            renderer: Renderer::new(family, size)?,
            terminal: None,
            splitter: Splitter::new(0),
            selector: Selector::new()?,
            view: 0,
            is_replay: false,
            grid: Grid {
                cols: 80,
                rows: 24,
                cell: (0, 0),
            },
        };
        worker.report_cell();
        Ok(worker)
    }

    /// Until there is nobody left to give commands.
    pub fn run(mut self) {
        let mut dirty = false;
        let mut last = Instant::now() - FRAME;
        loop {
            let wait = dirty.then(|| FRAME.saturating_sub(last.elapsed()));
            let next = self.queue.borrow_mut().next(wait);
            match next {
                Ok(Command::Stop) | Err(RecvTimeoutError::Disconnected) => return,
                Ok(command) => match self.apply(command) {
                    Ok(changed) => dirty |= changed,
                    Err(error) => self.give_up(&error),
                },
                Err(RecvTimeoutError::Timeout) => {}
            }
            if dirty && last.elapsed() >= FRAME {
                if let Err(error) = self.draw() {
                    self.give_up(&error);
                }
                last = Instant::now();
                dirty = false;
            }
        }
    }

    fn draw(&mut self) -> Result<()> {
        match &self.terminal {
            Some(terminal) => send_frame(self.view, &mut self.renderer, terminal, self.events),
            None => Ok(()),
        }
    }

    /// Leaves out the rest of this stream, and waits for a new one.
    fn give_up(&mut self, error: &Error) {
        self.terminal = None;
        self.queue.borrow_mut().bytes.clear();
        (self.events)(Event::Unreadable {
            view: self.view,
            reason: format!("{error:#}"),
        });
    }

    /// Returns whether the screen may have changed.
    fn apply(&mut self, command: Command) -> Result<bool> {
        match command {
            Command::Start { view, nonce } => return self.start(view, nonce),
            Command::Replay { view, text, colors } => return self.replay(view, &text, colors),
            Command::Resize(grid) => return self.resize(grid),
            // The rest of a stream that isn't shown any more.
            Command::Data(_) if self.terminal.is_none() || self.is_replay => return Ok(false),
            Command::Data(bytes) => {
                self.queue.borrow_mut().bytes.extend(bytes);
                self.take_output()?;
            }
            Command::FontSize(size) => {
                self.renderer.set_size(size)?;
                self.report_cell();
            }
            Command::Focus(focused) => self.renderer.set_focused(focused),
            Command::Stop => {}
            command => {
                if let Some(terminal) = &mut self.terminal {
                    return use_terminal(command, terminal, &self.renderer, &mut self.selector)
                        .map(|done| self.finish(done));
                }
            }
        }
        Ok(true)
    }

    fn finish(&self, done: Done) -> bool {
        match done {
            Done::Changed => true,
            Done::Nothing => false,
            Done::Copied(text) => {
                (self.events)(Event::Copied(text));
                false
            }
        }
    }

    /// Shows a text, unless something newer is on the screen.
    fn replay(&mut self, view: u64, text: &str, colors: Colors) -> Result<bool> {
        if view < self.view {
            return Ok(false);
        }
        self.view = view;
        self.is_replay = true;
        self.queue.borrow_mut().bytes.clear();
        self.selector = Selector::new()?;
        self.renderer.invalidate();
        self.terminal = Some(printed(text, self.grid, colors)?);
        Ok(true)
    }

    fn resize(&mut self, grid: Grid) -> Result<bool> {
        self.grid = grid;
        let Some(terminal) = self.terminal.as_mut().filter(|_| self.is_replay) else {
            return Ok(false);
        };
        terminal.resize(grid.cols, grid.rows, grid.cell.0, grid.cell.1)?;
        Ok(true)
    }

    /// Follows a new stream, unless something newer is on the screen.
    fn start(&mut self, view: u64, nonce: u64) -> Result<bool> {
        if view < self.view {
            return Ok(false);
        }
        self.view = view;
        self.is_replay = false;
        self.splitter = Splitter::new(nonce);
        self.queue.borrow_mut().bytes.clear();
        let complete = self.read_snapshot()?;
        if complete {
            self.take_output()?;
        }
        Ok(complete)
    }

    /// The visible screen comes first and is shown at once, because a long history can take a
    /// while. Returns `false` if a newer stream came in between.
    fn read_snapshot(&mut self) -> Result<bool> {
        let mut decoder = Decoder::new(SnapshotReader(self.queue.clone()))?;
        if decoder.ready().is_err() {
            return match self.queue.borrow().waiting.back() {
                Some(Command::Start { .. } | Command::Replay { .. } | Command::Stop) => Ok(false),
                _ => bail!("Rex sent a screen that can't be read"),
            };
        }
        self.selector = Selector::new()?;
        self.renderer.invalidate();
        let terminal = decoder.terminal_mut().context("no terminal")?;
        send_frame(self.view, &mut self.renderer, terminal, self.events)?;

        // What was already restored stays usable if the rest never comes.
        while let Ok(Some(_)) = decoder.next_page() {}
        self.terminal = decoder.into_terminal();
        self.renderer.invalidate();
        Ok(true)
    }

    /// Gives the terminal the bytes that have arrived, as far as they're complete.
    fn take_output(&mut self) -> Result<()> {
        let Some(terminal) = &mut self.terminal else {
            return Ok(());
        };
        let mut queue = self.queue.borrow_mut();
        let mut rest = &queue.bytes[..];
        loop {
            match self.splitter.next(rest)? {
                Step::Output(count) => {
                    terminal.vt_write(&rest[..count]);
                    // Rex has already answered the program's questions.
                    terminal.events().for_each(drop);
                    rest = &rest[count..];
                }
                Step::Marker(count, marker) => {
                    obey(terminal, marker)?;
                    rest = &rest[count..];
                }
                Step::Wait => break,
            }
        }
        let used = queue.bytes.len() - rest.len();
        queue.bytes.drain(..used);
        Ok(())
    }

    fn report_cell(&self) {
        let cell = self.renderer.cell();
        (self.events)(Event::Cell {
            width: cell.width as u32,
            height: cell.height as u32,
        });
    }
}

/// As much of a text as fits in the memory that's meant for it.
const SCROLLBACK: usize = 64 * 1024 * 1024;

/// A terminal in which this was printed. It has no cursor, because nobody can type there.
fn printed(text: &str, grid: Grid, colors: Colors) -> Result<Terminal> {
    let mut terminal = Terminal::new(TerminalOptions {
        cols: grid.cols,
        rows: grid.rows,
        max_scrollback: SCROLLBACK,
    })?;
    let color = |[r, g, b]: [u8; 3]| Some(RgbColor { r, g, b });
    terminal.set_default_fg_color(color(colors.foreground))?;
    terminal.set_default_bg_color(color(colors.background))?;
    terminal.resize(grid.cols, grid.rows, grid.cell.0, grid.cell.1)?;
    terminal.vt_write(text.as_bytes());
    terminal.vt_write(b"\x1b[?25l");
    terminal.events().for_each(drop);
    Ok(terminal)
}

/// What came of a command.
enum Done {
    Changed,
    Nothing,
    Copied(String),
}

/// The commands that need a terminal.
fn use_terminal(
    command: Command,
    terminal: &mut Terminal,
    renderer: &Renderer,
    selector: &mut Selector,
) -> Result<Done> {
    let cell = renderer.cell();
    match command {
        Command::Scroll(rows) => terminal.scroll_viewport(ScrollViewport::Delta(rows)),
        Command::ScrollToBottom => {
            if terminal.is_viewport_active()? && terminal.selection()?.is_none() {
                return Ok(Done::Nothing);
            }
            terminal.set_selection(None)?;
            terminal.scroll_viewport(ScrollViewport::Bottom);
        }
        Command::Press(x, y) => selector.press(terminal, cell, x, y)?,
        Command::Drag(x, y) => selector.drag(terminal, cell, x, y)?,
        Command::Copy => {
            return Ok(selected_text(terminal)?.map_or(Done::Nothing, Done::Copied));
        }
        _ => {}
    }
    Ok(Done::Changed)
}

fn obey(terminal: &mut Terminal, marker: Marker) -> Result<()> {
    match marker {
        Marker::Resize { cols, rows, cell } => terminal.resize(cols, rows, cell.0, cell.1)?,
        Marker::Other => {}
    }
    Ok(())
}

fn send_frame(
    view: u64,
    renderer: &mut Renderer,
    terminal: &Terminal,
    events: &dyn Fn(Event),
) -> Result<()> {
    let changed = renderer.draw(terminal)?;
    let (images, cell) = (renderer.images(), renderer.cell());
    let bar = terminal.scrollbar()?;
    events(Event::Frame(Frame {
        view,
        cols: renderer.cols(),
        rows: images.len() as u16,
        width: renderer.cols() as u32 * cell.width as u32,
        height: cell.height as u32,
        changed: changed
            .into_iter()
            .map(|y| (y, images[y as usize].clone()))
            .collect(),
        mouse: terminal.is_mouse_tracking()?,
        alternate: terminal.active_screen()? == ActiveScreen::Alternate,
        scrolled: bar.total.saturating_sub(bar.offset + bar.len),
    }));
    Ok(())
}
