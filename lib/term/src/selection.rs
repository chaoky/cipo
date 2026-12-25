//! Selecting text with the mouse.

use crate::render::CellSize;
use anyhow::Result;
use ghostty_vt::{
    Terminal,
    selection::{FormatOptions, gesture::*},
    terminal::{Point, PointCoordinate},
};
use std::time::{Duration, Instant};

/// A second press within this time selects a word, and a third one the line.
const REPEAT: Duration = Duration::from_millis(400);

pub(crate) struct Selector {
    gesture: Gesture,
    clock: Instant,
    pressed: bool,
}

impl Selector {
    pub(crate) fn new() -> Result<Self> {
        Ok(Self {
            gesture: Gesture::new()?,
            clock: Instant::now(),
            pressed: false,
        })
    }

    pub(crate) fn press(
        &mut self,
        terminal: &mut Terminal,
        size: CellSize,
        x: f64,
        y: f64,
    ) -> Result<()> {
        let cell = terminal.grid_ref(cell_at(terminal, size, x, y)?)?;
        let mut event = PressEvent::new()?;
        event
            .set_position(x, y)?
            .set_time(self.clock.elapsed())?
            .set_repeat_distance(size.width as f64)?
            .set_repeat_interval(REPEAT)?;
        let selection = event.apply(&mut self.gesture, terminal, cell)?;
        terminal.set_selection(selection.as_ref())?;
        self.pressed = true;
        Ok(())
    }

    pub(crate) fn drag(
        &mut self,
        terminal: &mut Terminal,
        size: CellSize,
        x: f64,
        y: f64,
    ) -> Result<()> {
        if !self.pressed {
            return Ok(());
        }
        let cell = terminal.grid_ref(cell_at(terminal, size, x, y)?)?;
        let mut event = DragEvent::new()?;
        event.set_position(x, y)?;
        let geometry = Geometry {
            columns: terminal.cols()? as u32,
            cell_width: size.width as u32,
            padding_left: 0,
            screen_height: terminal.rows()? as u32 * size.height as u32,
        };
        let selection = event.apply(&mut self.gesture, terminal, cell, geometry)?;
        terminal.set_selection(selection.as_ref())?;
        Ok(())
    }
}

pub(crate) fn selected_text(terminal: &Terminal) -> Result<Option<String>> {
    let options = FormatOptions::new().with_trim(true).with_unwrap(true);
    let text = terminal.format_selection_alloc(options)?;
    Ok(text.map(|text| String::from_utf8_lossy(&text).into_owned()))
}

/// The cell under a position, kept inside the screen.
fn cell_at(terminal: &Terminal, size: CellSize, x: f64, y: f64) -> Result<Point> {
    let (cols, rows) = (terminal.cols()?, terminal.rows()?);
    Ok(Point::Viewport(PointCoordinate {
        x: ((x / size.width as f64).max(0.) as u16).min(cols - 1),
        y: ((y / size.height as f64).max(0.) as u32).min(rows as u32 - 1),
    }))
}
