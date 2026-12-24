use anyhow::{Context, Result, bail};
use serde::{Deserialize, Serialize};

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

impl Node {
    pub fn parse(id: &str, text: &str) -> Result<Self> {
        let (header, body) = split(text)?;
        // Blank lines stand in for the first fence, so that errors give the file's line numbers.
        let node: Self = toml::from_str(&format!("\n{header}"))?;
        Ok(Self {
            id: id.into(),
            body: body.trim().to_owned(),
            ..node
        })
    }

    pub fn to_text(&self) -> Result<String> {
        let header = toml::to_string(self)? + &edge_lines(&self.edges);
        let body = self.body.trim();
        let end = if body.is_empty() { "" } else { "\n" };
        Ok(format!("{FENCE}\n{header}{FENCE}\n{body}{end}"))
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
fn plain(line: &str) -> String {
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
    fn a_node_without_text_is_fine() {
        let node = Node::parse("a", "+++\nkind = \"note\"\ntitle = \"A\"\n+++\n").unwrap();
        assert_eq!(node.body, "");
        assert_eq!(node.version, 1);
    }
}
