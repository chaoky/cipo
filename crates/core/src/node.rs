use crate::{header, mistake::read_toml};
use anyhow::{Context, Result, bail, ensure};
use serde::{Deserialize, Serialize};
use std::{fmt, str::FromStr};

const FENCE: &str = "+++";

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Kind {
    Agent,
    Note,
    Terminal,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Edge {
    pub to: String,
    /// Its name, such as "depends on". Any name will do, and they all work alike.
    pub kind: String,
}

/// A file of the project: a header between `+++` lines, and markdown below it.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Node {
    /// The name of its file.
    #[serde(skip)]
    pub id: String,
    pub kind: Kind,
    pub title: String,
    /// Where its program runs. Relative to the project's folder.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub dir: Option<String>,
    #[serde(default = "first_version")]
    pub version: u64,
    /// An agent's summary is older than its conversation. Only for people, git and other computers.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub outdated: bool,
    /// In the order they're shown. Written by `edge_lines`, because `toml` would spread each one
    /// over several lines.
    #[serde(default, skip_serializing)]
    pub edges: Vec<Edge>,
    /// A note's text, or an agent's summary once it has one.
    #[serde(skip)]
    pub body: String,
}

fn first_version() -> u64 {
    1
}

/// Which state of a node somebody has read, written as `12-3fa9c1d2`. The number is for people. It stays
/// the same when a file is edited by hand, and git can bring an old one back, so only the content is
/// compared. Edges aren't part of it, because Claude adding a node shouldn't get in the user's way.
#[derive(Clone, Copy, Debug)]
pub struct Version {
    number: u64,
    content: u32,
}

impl Version {
    pub fn same_content(self, other: Self) -> bool {
        self.content == other.content
    }
}

impl fmt::Display for Version {
    fn fmt(&self, f: &mut fmt::Formatter) -> fmt::Result {
        write!(f, "{}-{:08x}", self.number, self.content)
    }
}

impl FromStr for Version {
    type Err = anyhow::Error;

    fn from_str(text: &str) -> Result<Self> {
        let parts = text.trim().split_once('-');
        let version = parts.and_then(|(number, content)| {
            Some(Self {
                number: number.parse().ok()?,
                content: u32::from_str_radix(content, 16).ok()?,
            })
        });
        version.with_context(|| format!("\"{text}\" isn't a version"))
    }
}

/// FNV-1a. By hand, because the standard library's hash may change with the compiler.
fn hash(bytes: impl Iterator<Item = u8>) -> u32 {
    bytes.fold(0x811c_9dc5, |hash, byte| {
        (hash ^ u32::from(byte)).wrapping_mul(0x0100_0193)
    })
}

impl Node {
    pub fn parse(id: &str, text: &str) -> Result<Self> {
        let (header, body) = split(text)?;
        // Blank lines stand in for the first fence, so that errors give the file's line numbers.
        let node: Self = read_toml(&format!("\n{header}"))?;
        ensure!(
            !node.outdated || node.kind == Kind::Agent,
            "only an agent can be outdated"
        );
        Ok(Self {
            id: id.into(),
            body: body.trim().to_owned(),
            ..node
        })
    }

    pub fn to_text(&self) -> Result<String> {
        let header = toml::to_string(self)? + &edge_lines(&self.edges);
        Ok(with_fences(&header, &file_body(&self.body)))
    }

    /// Changes only what differs in the text of its file, so that the user's comments in the header stay.
    pub fn to_text_over(&self, old: &str) -> Result<String> {
        let (header, body) = split(old)?;
        let before = Self::parse(&self.id, old)?;
        let header = header::with_changes(header, &before, self)?;
        let body = if self.body.trim() == before.body {
            body.into()
        } else {
            file_body(&self.body)
        };
        Ok(with_fences(&header, &body))
    }

    pub fn version(&self) -> Version {
        // No text holds a zero byte, so the parts can't run into each other.
        let dir = self.dir.as_ref().map(|dir| ["\0", dir]);
        let parts = [&self.title[..], "\0", self.body.trim()];
        let parts = parts.into_iter().chain(dir.into_iter().flatten());
        Version {
            number: self.version,
            content: hash(parts.flat_map(str::bytes)),
        }
    }

    /// The first line of its text worth showing in a hover tip: the next step if it names any.
    pub fn gist(&self) -> String {
        let next_steps = self.body.split_once("## What's next");
        next_steps
            .map_or(&self.body[..], |(_, steps)| steps)
            .lines()
            .map(str::trim)
            .find(|line| says_something(line))
            .map(plain)
            .unwrap_or_default()
    }
}

fn with_fences(header: &str, body: &str) -> String {
    format!("{FENCE}\n{header}{FENCE}\n{body}")
}

fn file_body(text: &str) -> String {
    let text = text.trim();
    let end = if text.is_empty() { "" } else { "\n" };
    format!("{text}{end}")
}

/// One edge per line, which keeps diffs small.
fn edge_lines(edges: &[Edge]) -> String {
    if edges.is_empty() {
        return String::new();
    }
    let quoted = |text: &str| toml::Value::from(text).to_string();
    let lines: String = edges
        .iter()
        .map(|e| {
            format!(
                "  {{ to = {}, kind = {} }},\n",
                quoted(&e.to),
                quoted(&e.kind)
            )
        })
        .collect();
    format!("edges = [\n{lines}]\n")
}

/// A file's header, without its fences, and the text below.
fn split(text: &str) -> Result<(&str, &str)> {
    let rest = text
        .strip_prefix(FENCE)
        .and_then(|t| t.strip_prefix('\n'))
        .context("the file must start with a `+++` line")?;
    let (header, rest) = rest
        .split_once("\n+++")
        .context("the header has no closing `+++` line")?;
    match rest.split_once('\n') {
        Some(("", body)) => Ok((header, body)),
        None if rest.is_empty() => Ok((header, "")),
        _ => bail!("the closing `+++` must be alone on its line"),
    }
}

/// Not a heading, code or a step that's done.
fn says_something(line: &str) -> bool {
    !line.is_empty() && !["#", "```", "- [x]"].iter().any(|p| line.starts_with(p))
}

/// A line of markdown without its marks.
pub fn plain(line: &str) -> String {
    let line = ["- [ ] ", "- "]
        .iter()
        .find_map(|p| line.strip_prefix(p))
        .unwrap_or(line);
    without_links(line).replace(['*', '`'], "")
}

/// `[label](target)` becomes `label`.
fn without_links(line: &str) -> String {
    let link = line.split_once('[').and_then(|(before, rest)| {
        let (label, rest) = rest.split_once("](")?;
        let after = rest.split_once(')').map_or("", |(_, after)| after);
        Some((before, label, after))
    });
    match link {
        Some((before, label, after)) => format!("{before}{label}{}", without_links(after)),
        None => line.to_owned(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const FILE: &str = r#"+++
kind = "agent"
title = "Email receipts"
dir = "~/bike-shop"
version = 12
edges = [
  { to = "c81e", kind = "branches" },
  { to = "9d04", kind = "depends on" },
]
+++
## Where it stopped
The template is ready. **Nothing sends yet.**

## What's next
- [x] Write the template
- [ ] Connect it once [Card setup](node:9d04) is **done**
"#;

    #[test]
    fn reads_the_design_example_and_writes_it_back() {
        let node = Node::parse("7f3a", FILE).unwrap();
        assert_eq!(node.kind, Kind::Agent);
        assert_eq!(node.edges[1].kind, "depends on");
        assert!(node.body.starts_with("## Where it stopped"));
        assert_eq!(node.to_text().unwrap(), FILE);
    }

    #[test]
    fn saving_over_a_file_keeps_everything_that_did_not_change() {
        let node = Node::parse("7f3a", FILE).unwrap();
        assert_eq!(node.to_text_over(FILE).unwrap(), FILE);
        let file = FILE
            .replace("title =", "# Ask Ana first\n  title  =")
            .replace("receipts\"", "receipts\" # or invoices")
            .replace("done**\n", "done**\n\n\n");
        let edited = Node {
            title: "Say \"hi\"".into(),
            version: 13,
            ..node.clone()
        };
        let expected = file
            .replace("\"Email receipts\"", "'Say \"hi\"'")
            .replace("version = 12", "version = 13");
        assert_eq!(edited.to_text_over(&file).unwrap(), expected);

        let rewritten = Node {
            body: "New\n\n".into(),
            ..node
        };
        let text = rewritten.to_text_over(&file).unwrap();
        assert!(text.starts_with(file.split_once("## Where").unwrap().0));
        assert!(text.ends_with("+++\nNew\n"));
    }

    #[test]
    fn a_version_can_be_written_down_and_read_again() {
        assert_eq!(hash(b"foobar".iter().copied()), 0xbf9c_f968, "FNV-1a");
        let node = Node::parse("7f3a", FILE).unwrap();
        let text = node.version().to_string();
        assert!(text.starts_with("12-") && text.len() == 11, "{text}");
        let read: Version = text.parse().unwrap();
        assert!(read.same_content(node.version()));
        assert_eq!(read.to_string(), text);
        for wrong in ["", "12", "12-", "x-1", "12-xyz", "12-123456789"] {
            assert!(wrong.parse::<Version>().is_err(), "{wrong}");
        }
    }

    #[test]
    fn the_gist_is_the_first_open_step() {
        let node = Node::parse("7f3a", FILE).unwrap();
        assert_eq!(node.gist(), "Connect it once Card setup is done");
    }

    #[test]
    fn mistakes_name_the_line() {
        for (wrong, right) in [
            ("kind = \"agnet\"", "kind = \"agent\""),
            ("colour = \"red\"", "dir = \"~/bike-shop\""),
            ("title = 1234", "title = \"Email receipts\""),
        ] {
            let error = Node::parse("7f3a", &FILE.replace(right, wrong)).unwrap_err();
            let line = FILE.lines().position(|l| l == right).unwrap() + 1;
            let text = error.to_string();
            assert!(text.contains(&format!("line {line}")), "{text}");
        }
    }

    #[test]
    fn only_a_summary_can_be_outdated() {
        let node = Node::parse("7f3a", FILE).unwrap();
        let marked = Node {
            outdated: true,
            ..node.clone()
        };
        let text = marked.to_text_over(FILE).unwrap();
        assert!(text.contains("\noutdated = true\n"), "{text}");
        assert_eq!(Node::parse("7f3a", &text).unwrap(), marked);
        assert_eq!(node.to_text_over(&text).unwrap(), FILE);
        assert_eq!(
            Node::parse("7f3a", &marked.to_text().unwrap()).unwrap(),
            marked
        );
        assert!(marked.version().same_content(node.version()));
        let note = text.replace("\"agent\"", "\"note\"");
        assert!(Node::parse("7f3a", &note).is_err());
    }

    #[test]
    fn a_node_without_text_is_fine() {
        let node = Node::parse("a", "+++\nkind = \"note\"\ntitle = \"A\"\n+++\n").unwrap();
        assert_eq!(node.body, "");
        assert_eq!(node.version, 1);
    }
}
