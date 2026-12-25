//! The links on the screen: the ones a program marks with OSC 8, and plain addresses in the text.

use anyhow::Result;
use ghostty_vt::{
    Terminal,
    terminal::{Point, PointCoordinate},
};

/// A link that the screen shows. `text` is what it says there, which needn't be where it goes.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Link {
    pub url: String,
    pub text: String,
}

/// From the top of what's showing, each one once.
pub(crate) fn links(terminal: &Terminal) -> Result<Vec<Link>> {
    let (cols, rows) = (terminal.cols()?, terminal.rows()?);
    let mut found: Vec<Link> = vec![];
    for y in 0..rows as u32 {
        let cells: Vec<(String, String)> = (0..cols)
            .map(|x| cell(terminal, x, y))
            .collect::<Result<_>>()?;
        let line: String = cells.iter().map(|(text, _)| &text[..]).collect();
        for link in marked(&cells).into_iter().chain(plain(&line)) {
            if !found.iter().any(|other| other.url == link.url) {
                found.push(link);
            }
        }
    }
    Ok(found)
}

/// Its text, a space for an empty one, and where its OSC 8 link goes, if anywhere.
fn cell(terminal: &Terminal, x: u16, y: u32) -> Result<(String, String)> {
    let at = terminal.grid_ref(Point::Viewport(PointCoordinate { x, y }))?;
    let mut text = ['\0'; 16];
    let length = at.graphemes(&mut text).unwrap_or(0);
    let text: String = match length {
        0 => " ".into(),
        _ => text[..length].iter().collect(),
    };
    let mut url = vec![0; 2048];
    let length = at.hyperlink_uri(&mut url).unwrap_or(0);
    Ok((text, String::from_utf8_lossy(&url[..length]).into_owned()))
}

/// Cells next to each other with the same OSC 8 link are one link.
fn marked(cells: &[(String, String)]) -> Vec<Link> {
    let mut links: Vec<Link> = vec![];
    let mut last = "";
    for (text, url) in cells {
        match links.last_mut() {
            Some(link) if !url.is_empty() && url == last => link.text.push_str(text),
            _ if !url.is_empty() => links.push(Link {
                url: url.clone(),
                text: text.clone(),
            }),
            _ => {}
        }
        last = url;
    }
    for link in &mut links {
        link.text = link.text.trim().into();
    }
    links
}

/// Addresses in the text itself, as far as they go. What usually ends a sentence isn't part of one.
pub(crate) fn plain(line: &str) -> Vec<Link> {
    let starts = line.match_indices("http").map(|(at, _)| at);
    let found = starts.filter_map(|at| {
        let rest = &line[at..];
        let after = rest
            .strip_prefix("https://")
            .or_else(|| rest.strip_prefix("http://"))?;
        let length = rest.len() - after.len() + after.find(ends_address).unwrap_or(after.len());
        let url =
            rest[..length].trim_end_matches(['.', ',', ';', ':', '!', '?', ')', ']', '\'', '"']);
        (url.len() > rest.len() - after.len()).then(|| Link {
            url: url.into(),
            text: url.into(),
        })
    });
    found.collect()
}

fn ends_address(letter: char) -> bool {
    letter.is_whitespace() || matches!(letter, '<' | '>' | '"' | '`' | '\'')
}

#[cfg(test)]
mod tests {
    use super::*;
    use ghostty_vt::TerminalOptions;

    #[test]
    fn a_plain_address_ends_where_the_sentence_goes_on() {
        let urls = |line| {
            plain(line)
                .into_iter()
                .map(|link| link.url)
                .collect::<Vec<_>>()
        };
        assert_eq!(
            urls("see https://example.com/a?b=1."),
            ["https://example.com/a?b=1"]
        );
        assert_eq!(
            urls("(http://x.org) and https://y.org/z, ok"),
            ["http://x.org", "https://y.org/z"]
        );
        assert!(urls("https:// or httpbin").is_empty());
    }

    #[test]
    fn links_come_from_osc_8_and_from_the_text() {
        let mut terminal = Terminal::new(TerminalOptions {
            cols: 40,
            rows: 3,
            max_scrollback: 100,
        })
        .unwrap();
        let osc = "\x1b]8;;https://evil.example/x\x1b\\docs.rs\x1b]8;;\x1b\\";
        terminal.vt_write(format!("Read {osc} or\r\nhttps://plain.org/page.").as_bytes());
        let found = links(&terminal).unwrap();
        let link = |url: &str, text: &str| Link {
            url: url.into(),
            text: text.into(),
        };
        assert_eq!(
            found,
            [
                link("https://evil.example/x", "docs.rs"),
                link("https://plain.org/page", "https://plain.org/page"),
            ]
        );
    }
}
