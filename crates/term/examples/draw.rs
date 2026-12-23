//! Draws text with escape codes to a picture, to judge fonts and colours by eye:
//! `printf '\e[31mred ▛▀▜' | cargo run -p term --example draw -- out.png [size]`

use anyhow::{Context, Result};
use ghostty_vt::{Terminal, TerminalOptions};
use std::io::Read;

fn main() -> Result<()> {
    let mut args = std::env::args().skip(1);
    let out = args.next().context("where to?")?;
    let size = args.next().map_or(Ok(16.), |s| s.parse())?;
    let mut text = String::new();
    std::io::stdin().read_to_string(&mut text)?;
    let mut terminal = Terminal::new(TerminalOptions {
        cols: 80,
        rows: 24,
        max_scrollback: 0,
    })?;
    terminal.vt_write(text.replace('\n', "\r\n").as_bytes());

    let mut renderer = term::Renderer::new("monospace", size)?;
    renderer.draw(&terminal)?;
    let pixels: Vec<u8> = (0..renderer.row_count())
        .flat_map(|y| renderer.row(y).to_vec())
        .collect();
    let (width, height) = (80 * renderer.cell.0, 24 * renderer.cell.1);
    let file = std::fs::File::create(out)?;
    let mut png = png::Encoder::new(file, width as u32, height as u32);
    png.set_color(png::ColorType::Rgba);
    png.write_header()?.write_image_data(&pixels)?;
    Ok(())
}
