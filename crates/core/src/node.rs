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

impl Kind {
    pub fn name(self) -> &'static str {
        match self {
            Self::Agent => "Agent",
            Self::Note => "Note",
            Self::Terminal => "Terminal",
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Summary {
    Current,
    Outdated,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Edge {
    pub to: String,
    pub kind: String,
}

/// The header of a node's file, between `+++` lines, and the markdown below it.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Node {
    pub id: String,
    pub kind: Kind,
    pub title: String,
    /// Only the root has none.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub parent: Option<String>,
    /// Where its program runs. Relative to the project's folder.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub dir: Option<String>,
    /// The place among its siblings.
    #[serde(default)]
    pub order: i64,
    /// Without it, an agent's body is still its brief.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub summary: Option<Summary>,
    #[serde(default = "first_version")]
    pub version: u64,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub edges: Vec<Edge>,
    #[serde(skip)]
    pub body: String,
}

fn first_version() -> u64 {
    1
}

impl Node {
    pub fn parse(text: &str) -> Result<Self> {
        let rest = text
            .strip_prefix(FENCE)
            .and_then(|t| t.strip_prefix('\n'))
            .context("the file must start with a `+++` line")?;
        let (header, body) = rest
            .split_once("\n+++")
            .context("the header has no closing `+++` line")?;
        let body = match body.split_once('\n') {
            Some(("", body)) => body,
            None if body.is_empty() => "",
            _ => bail!("the closing `+++` must be alone on its line"),
        };
        // Blank lines stand in for the first fence, so that errors give the file's line numbers.
        let mut node: Node = toml::from_str(&format!("\n{header}"))?;
        node.body = body.trim().to_owned();
        Ok(node)
    }

    pub fn to_text(&self) -> Result<String> {
        let header = toml::to_string(self)?;
        let body = self.body.trim();
        let end = if body.is_empty() { "" } else { "\n" };
        Ok(format!("{FENCE}\n{header}{FENCE}\n{body}{end}"))
    }

    /// The first line of its text worth showing in a hover tip: the next step of a summary, or what
    /// a note says.
    pub fn gist(&self) -> String {
        let text = match self.summary {
            Some(_) => self
                .body
                .split_once("## What's next")
                .map_or(self.body.as_str(), |(_, next)| next),
            None => &self.body,
        };
        text.lines()
            .map(str::trim)
            .find(|l| !l.is_empty() && !["#", "```", "- [x]"].iter().any(|p| l.starts_with(p)))
            .map(plain)
            .unwrap_or_default()
    }
}

/// A line of markdown without its marks.
fn plain(line: &str) -> String {
    let line = ["- [ ] ", "- "]
        .iter()
        .find_map(|p| line.strip_prefix(p))
        .unwrap_or(line);
    let mut out = String::new();
    let mut rest = line;
    while let Some((before, after)) = rest.split_once('[') {
        let Some((label, end)) = after.split_once("](") else {
            break;
        };
        out += before;
        out += label;
        rest = end.split_once(')').map_or("", |(_, rest)| rest);
    }
    out += rest;
    out.replace(['*', '`'], "")
}

#[cfg(test)]
mod tests {
    use super::*;

    const FILE: &str = r#"+++
id = "7f3a"
kind = "agent"
title = "Email receipts"
parent = "21bc"
dir = "~/bike-shop"
order = 3
summary = "current"
version = 12
edges = [
  { to = "9d04", kind = "needs" },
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
        let node = Node::parse(FILE).unwrap();
        assert_eq!(node.kind, Kind::Agent);
        assert_eq!(node.summary, Some(Summary::Current));
        assert_eq!(node.edges[0].to, "9d04");
        assert!(node.body.starts_with("## Where it stopped"));
        assert_eq!(Node::parse(&node.to_text().unwrap()).unwrap(), node);
    }

    #[test]
    fn the_gist_is_the_first_open_step() {
        let node = Node::parse(FILE).unwrap();
        assert_eq!(node.gist(), "Connect it once Card setup is done");
    }

    #[test]
    fn mistakes_name_the_line() {
        for (wrong, right) in [
            ("kind = \"agnet\"", "kind = \"agent\""),
            ("colour = \"red\"", "dir = \"~/bike-shop\""),
            ("id = 1234", "id = \"7f3a\""),
        ] {
            let error = Node::parse(&FILE.replace(right, wrong)).unwrap_err();
            let line = FILE.lines().position(|l| l == right).unwrap() + 1;
            let text = error.to_string();
            assert!(text.contains(&format!("line {line}")), "{text}");
        }
    }

    #[test]
    fn a_node_without_text_is_fine() {
        let node = Node::parse("+++\nid = \"a\"\nkind = \"note\"\ntitle = \"A\"\n+++\n").unwrap();
        assert_eq!(node.body, "");
        assert_eq!(node.version, 1);
    }
}
