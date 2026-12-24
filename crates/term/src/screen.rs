use crate::worker::Worker;
use std::{
    sync::mpsc::{Sender, channel},
    thread,
};

pub(crate) enum Command {
    /// A new stream. Its first bytes are a snapshot.
    Start {
        view: u64,
        nonce: u64,
    },
    Data(Vec<u8>),
    /// Something that was printed before, instead of a stream.
    Replay {
        view: u64,
        text: String,
        colors: Colors,
    },
    /// For what's replayed. A stream brings its own.
    Resize(Grid),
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

/// How many cells there are.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Grid {
    pub cols: u16,
    pub rows: u16,
    /// Of one cell, in pixels.
    pub cell: (u32, u32),
}

/// Those of a terminal that a program doesn't choose.
#[derive(Clone, Copy, Debug)]
pub struct Colors {
    pub foreground: [u8; 3],
    pub background: [u8; 3],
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
    /// This stream can't be read any more. Start a new one.
    Unreadable {
        view: u64,
        reason: String,
    },
    /// The thread can't go on, and nothing will be shown again.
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
        thread::Builder::new()
            .name("terminal".into())
            .spawn(
                move || match Worker::new(&family, size, receiver, &events) {
                    Ok(worker) => worker.run(),
                    Err(error) => events(Event::Broken(format!("{error:#}"))),
                },
            )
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
    /// Shows a text that no program adds to. It has as many cells as [`Screen::resize`] last said. `view` goes up
    /// each time, here and in [`Screen::start`], so one that comes too late is left out.
    pub fn replay(&self, view: u64, text: String, colors: Colors) {
        self.send(Command::Replay { view, text, colors });
    }
    pub fn resize(&self, grid: Grid) {
        self.send(Command::Resize(grid));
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
