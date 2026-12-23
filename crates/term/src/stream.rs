//! What follows the snapshot in Rex's terminal stream: the program's output, with Rex's own markers
//! in between.
//!
//! A marker is an escape sequence, `ESC _ rex1;<nonce>;<json> ESC \`. The nonce comes with the
//! connection, so a program can't fake one.

use anyhow::Result;
use ghostty_vt::Terminal;
use serde_json::Value;

const END: &[u8] = b"\x1b\\";

/// What to do next with the buffered bytes.
#[derive(Debug, PartialEq)]
pub enum Step {
    /// This many bytes are plain output.
    Output(usize),
    /// A marker of this many bytes.
    Marker(usize, Value),
    /// Nothing more until new bytes arrive.
    Wait,
}

pub struct Splitter {
    prefix: Vec<u8>,
}

impl Splitter {
    pub fn new(nonce: u64) -> Self {
        Self {
            prefix: format!("\x1b_rex1;{nonce};").into_bytes(),
        }
    }

    pub fn next(&self, buf: &[u8]) -> Result<Step> {
        if buf.is_empty() {
            return Ok(Step::Wait);
        }
        match find(buf, &self.prefix) {
            Some(0) => match find(buf, END) {
                Some(end) => Ok(Step::Marker(
                    end + END.len(),
                    serde_json::from_slice(&buf[self.prefix.len()..end])?,
                )),
                None => Ok(Step::Wait),
            },
            Some(at) => Ok(Step::Output(at)),
            None => {
                // The end of the buffer may hold the start of a marker.
                let keep = (1..self.prefix.len().min(buf.len() + 1))
                    .rev()
                    .find(|&n| buf.ends_with(&self.prefix[..n]))
                    .unwrap_or(0);
                Ok(match buf.len() - keep {
                    0 => Step::Wait,
                    n => Step::Output(n),
                })
            }
        }
    }
}

fn find(haystack: &[u8], needle: &[u8]) -> Option<usize> {
    let mut from = 0;
    while let Some(at) = haystack[from..].iter().position(|b| *b == needle[0]) {
        if haystack[from + at..].starts_with(needle) {
            return Some(from + at);
        }
        from += at + 1;
    }
    None
}

/// Applies a marker. Of those, only a resize changes the terminal's state.
pub fn apply_marker(terminal: &mut Terminal, marker: &Value) -> Result<()> {
    if marker["type"] == "resize" {
        let number = |key: &str| marker[key].as_u64().unwrap_or(0) as u32;
        let (cols, rows) = (number("cols") as u16, number("rows") as u16);
        if cols > 0 && rows > 0 {
            terminal.resize(
                cols,
                rows,
                number("cell_width_px"),
                number("cell_height_px"),
            )?;
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn splits_output_and_markers() {
        let s = Splitter::new(7);
        assert_eq!(s.next(b"hello").unwrap(), Step::Output(5));
        assert_eq!(s.next(b"hi\x1b_rex1;7;{}\x1b\\").unwrap(), Step::Output(2));
        assert_eq!(
            s.next(b"\x1b_rex1;7;{\"type\":\"exit\"}\x1b\\rest")
                .unwrap(),
            Step::Marker(26, serde_json::json!({"type": "exit"}))
        );
    }

    #[test]
    fn a_marker_cut_in_two_is_never_shown_as_output() {
        let s = Splitter::new(7);
        assert_eq!(s.next(b"abc\x1b_re").unwrap(), Step::Output(3));
        assert_eq!(s.next(b"\x1b_re").unwrap(), Step::Wait);
        assert_eq!(s.next(b"\x1b_rex1;7;{\"ty").unwrap(), Step::Wait);
    }

    #[test]
    fn another_nonce_is_plain_output() {
        let s = Splitter::new(7);
        let fake = b"\x1b_rex1;8;{}\x1b\\";
        assert_eq!(s.next(fake).unwrap(), Step::Output(fake.len()));
    }
}
