//! Times drawing a full, dense screen, and one changed row:
//! `CARGO_PROFILE_DEV_OPT_LEVEL=3 cargo run -p term --example speed`

use anyhow::Result;
use ghostty_vt::{Terminal, TerminalOptions};
use std::time::{Duration, Instant};

const ROUNDS: usize = 200;

/// Every cell filled, with a new colour or style every few.
fn dense_line(row: usize) -> String {
    (0..50)
        .map(|word| {
            let style = [0, 1, 3, 4][(row + word) % 4];
            format!("\x1b[{style};38;5;{}mab{}▀", (row * word) % 256, word % 10)
        })
        .collect()
}

fn median(mut times: Vec<Duration>) -> Duration {
    times.sort();
    times[times.len() / 2]
}

fn main() -> Result<()> {
    let mut terminal = Terminal::new(TerminalOptions {
        cols: 200,
        rows: 60,
        max_scrollback: 0,
    })?;
    let screen: Vec<_> = (0..60).map(dense_line).collect();
    terminal.vt_write(screen.join("\r\n").as_bytes());
    let mut renderer = terminal_renderer::Renderer::new("monospace", 16.)?;
    renderer.draw(&terminal)?;

    let full = (0..ROUNDS).map(|_| {
        renderer.invalidate();
        let start = Instant::now();
        renderer.draw(&terminal).map(|_| start.elapsed())
    });
    let full = median(full.collect::<Result<_>>()?);
    let row = (0..ROUNDS).map(|n| {
        terminal.vt_write(format!("\x1b[30;1H{n}").as_bytes());
        let start = Instant::now();
        renderer.draw(&terminal).map(|_| start.elapsed())
    });
    let row = median(row.collect::<Result<_>>()?);
    println!("full screen {full:?}, one row {row:?}");
    Ok(())
}
