//! What each tool takes, as Claude Code sends it.

use cipo_core::{EdgeColor, EdgeLinePattern, Kind};
use rmcp::schemars;
use serde::Deserialize;

#[derive(Deserialize, schemars::JsonSchema)]
pub(crate) struct Program {
    /// The node's ID.
    pub(crate) id: String,
}

#[derive(Deserialize, schemars::JsonSchema)]
pub(crate) struct Search {
    /// Words to find in titles and text, in any case. Empty lists every node.
    #[serde(default)]
    pub(crate) query: String,
    /// Look in the archive instead.
    #[serde(default)]
    pub(crate) archived: bool,
}

#[derive(Deserialize, schemars::JsonSchema)]
pub(crate) struct Read {
    /// The node's ID. Leave it out for your own node.
    pub(crate) id: Option<String>,
}

#[derive(Clone, Copy, Deserialize, schemars::JsonSchema)]
#[serde(rename_all = "lowercase")]
pub(crate) enum NewKind {
    Agent,
    Note,
    Terminal,
}

impl From<NewKind> for Kind {
    fn from(kind: NewKind) -> Self {
        match kind {
            NewKind::Agent => Self::Agent,
            NewKind::Note => Self::Note,
            NewKind::Terminal => Self::Terminal,
        }
    }
}

#[derive(Deserialize, schemars::JsonSchema)]
pub(crate) struct Create {
    /// An agent is a Claude Code conversation, a note is markdown, and a terminal is a shell.
    pub(crate) kind: NewKind,
    /// A few words, on one line.
    pub(crate) title: String,
    /// A note's markdown. Leave it out for an agent or a terminal, which start empty.
    #[serde(default)]
    pub(crate) text: String,
    /// The ID of the node whose edge leads to it. Leave it out for your own.
    pub(crate) from: Option<String>,
    /// The kind of that edge, such as `branches`, `groups` or `depends on`. A new name makes a new
    /// kind. `branches` if you leave it out.
    pub(crate) edge: Option<String>,
}

#[derive(Deserialize, schemars::JsonSchema)]
pub(crate) struct Change {
    /// The node's ID.
    pub(crate) id: String,
    /// The version you read. If the node has changed since, nothing is changed.
    pub(crate) version: String,
    /// A new title: a few words, on one line.
    pub(crate) title: Option<String>,
    /// New markdown for a note, or an agent's recap. It replaces the whole text.
    pub(crate) text: Option<String>,
    /// The folder its program runs in, which must exist. Relative to the project's folder. What runs
    /// already stays where it is.
    pub(crate) dir: Option<String>,
}

#[derive(Deserialize, schemars::JsonSchema)]
pub(crate) struct Delete {
    /// The node's ID.
    pub(crate) id: String,
    /// The version you read. If the node has changed since, it isn't deleted. Leave it out to delete it
    /// as it is.
    pub(crate) version: Option<String>,
}

#[derive(Deserialize, schemars::JsonSchema)]
pub(crate) struct WithInside {
    /// The node's ID.
    pub(crate) id: String,
    /// The kind of edge that says what's inside it. `branches` if you leave it out.
    pub(crate) edge: Option<String>,
}

#[derive(Deserialize, schemars::JsonSchema)]
pub(crate) struct EdgeEnds {
    /// The ID of the node that the edge leads from. Leave it out for your own.
    pub(crate) from: Option<String>,
    /// The ID of the node that it leads to.
    pub(crate) to: String,
    /// Its kind, such as `branches`, `groups` or `depends on`. With add_edge, a new name makes a new kind.
    pub(crate) kind: String,
}

#[derive(Clone, Copy, Deserialize, schemars::JsonSchema)]
#[serde(rename_all = "kebab-case")]
pub(crate) enum LinePattern {
    Solid,
    Dashes,
    DashDot,
    ShortDashes,
    LongDashes,
    DenseDots,
    DashTwoDots,
    Dots,
}

impl From<LinePattern> for EdgeLinePattern {
    fn from(line: LinePattern) -> Self {
        match line {
            LinePattern::Solid => Self::Solid,
            LinePattern::Dashes => Self::Dashes,
            LinePattern::DashDot => Self::DashDot,
            LinePattern::ShortDashes => Self::ShortDashes,
            LinePattern::LongDashes => Self::LongDashes,
            LinePattern::DenseDots => Self::DenseDots,
            LinePattern::DashTwoDots => Self::DashTwoDots,
            LinePattern::Dots => Self::Dots,
        }
    }
}

/// The colours that every line can be read in, on Cipó's background.
#[derive(Clone, Copy, Deserialize, schemars::JsonSchema)]
#[serde(rename_all = "kebab-case")]
pub(crate) enum LineColor {
    Rose,
    Lavender,
    Orange,
    Green,
    Yellow,
    Pink,
    Blue,
}

impl From<LineColor> for EdgeColor {
    fn from(color: LineColor) -> Self {
        match color {
            LineColor::Rose => Self::Rose,
            LineColor::Lavender => Self::Lavender,
            LineColor::Orange => Self::Orange,
            LineColor::Green => Self::Green,
            LineColor::Yellow => Self::Yellow,
            LineColor::Pink => Self::Pink,
            LineColor::Blue => Self::Blue,
        }
    }
}

#[derive(Deserialize, schemars::JsonSchema)]
pub(crate) struct ChangeKind {
    /// The kind of edge, by its name now.
    pub(crate) kind: String,
    /// A new name. One that another kind has is refused.
    pub(crate) name: Option<String>,
    /// How its lines are drawn on the map.
    pub(crate) line: Option<LinePattern>,
    /// The colour of its lines on the map.
    pub(crate) color: Option<LineColor>,
}
