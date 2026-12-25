//! What follows the snapshot in Rex's terminal stream: the program's output, with Rex's own markers
//! in between.
//!
//! A marker is an escape sequence, `ESC _ rex1;<nonce>;<json> ESC \`. The nonce comes with the
//! connection, so a program can't fake one.

use anyhow::Result;
use serde_json::Value;

const END: &[u8] = b"\x1b\\";

/// What to do next with the buffered bytes.
#[derive(Debug, PartialEq)]
pub(crate) enum Step {
    /// This many bytes are plain output.
    Output(usize),
    /// This many bytes are a marker.
    Marker(usize, Marker),
    /// Nothing more until new bytes arrive.
    Wait,
}

#[derive(Debug, PartialEq)]
pub(crate) enum Marker {
    Resize {
        cols: u16,
        rows: u16,
        /// Of one cell, in pixels.
        cell: (u32, u32),
    },
    /// The terminal's state doesn't depend on it.
    Other,
}

pub(crate) struct Splitter {
    prefix: Vec<u8>,
}

impl Splitter {
    pub(crate) fn new(nonce: u64) -> Self {
        Self {
            prefix: format!("\x1b_rex1;{nonce};").into_bytes(),
        }
    }

    pub(crate) fn next(&self, bytes: &[u8]) -> Result<Step> {
        if let Some(rest) = bytes.strip_prefix(&self.prefix[..]) {
            return self.marker(rest);
        }
        let start = find(bytes, &self.prefix).unwrap_or_else(|| self.without_start(bytes));
        Ok(match start {
            0 => Step::Wait,
            count => Step::Output(count),
        })
    }

    fn marker(&self, rest: &[u8]) -> Result<Step> {
        let Some(length) = find(rest, END) else {
            return Ok(Step::Wait);
        };
        let marker = Marker::read(&serde_json::from_slice(&rest[..length])?);
        let whole = self.prefix.len() + length + END.len();
        Ok(Step::Marker(whole, marker))
    }

    /// How many bytes come before what may be the start of a marker, at the end.
    fn without_start(&self, bytes: &[u8]) -> usize {
        let longest = bytes.len().min(self.prefix.len() - 1);
        let start = (1..=longest)
            .rev()
            .find(|&count| bytes.ends_with(&self.prefix[..count]));
        bytes.len() - start.unwrap_or(0)
    }
}

impl Marker {
    fn read(json: &Value) -> Self {
        let number = |key: &str| json[key].as_u64().unwrap_or(0) as u32;
        match (number("cols") as u16, number("rows") as u16) {
            (cols @ 1.., rows @ 1..) if json["type"] == "resize" => Self::Resize {
                cols,
                rows,
                cell: (number("cell_width_px"), number("cell_height_px")),
            },
            _ => Self::Other,
        }
    }
}

fn find(haystack: &[u8], needle: &[u8]) -> Option<usize> {
    let mut starts = (0..haystack.len()).filter(|&at| haystack[at] == needle[0]);
    starts.find(|&at| haystack[at..].starts_with(needle))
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
            Step::Marker(26, Marker::Other)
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
