//! What the window shows, worked out from the model.

use crate::{
    model::Model,
    programs::Doing,
    text,
    ui::{self, Card, NodeInfo, Status, TextBlock, TreeRow},
};
use std::path::PathBuf;
use teia_core::{
    Kind, Node,
    layout::{self, Lines},
};

pub struct Shown {
    pub rows: Vec<TreeRow>,
    pub map: Map,
    /// How many nodes need the user.
    pub needing: usize,
    pub problem: String,
    pub selected: Option<NodeInfo>,
    /// What's open at full size, if anything is.
    pub focus: Option<Focus>,
}

pub struct Map {
    pub width: f32,
    pub height: f32,
    pub cards: Vec<Card>,
    pub lines: Lines,
}

pub enum Focus {
    Terminal {
        node: Node,
        dir: PathBuf,
        /// Its program is gone, and Enter starts a new one.
        ended: bool,
    },
    Text(Vec<TextBlock>),
}

pub fn view(model: &Model) -> Shown {
    let nodes = &model.project.nodes;
    Shown {
        rows: rows(model),
        map: map(model),
        needing: nodes.iter().filter(|n| model.needs_you(n)).count(),
        problem: model.problems.worst().unwrap_or_default().into(),
        selected: model.selected().map(|node| info(model, node)),
        focus: model
            .selected()
            .filter(|_| model.focus)
            .map(|node| focus(model, node)),
    }
}

fn rows(model: &Model) -> Vec<TreeRow> {
    layout::tree(&model.project, &model.collapsed)
        .into_iter()
        .map(|row| TreeRow {
            node: info(model, row.node),
            depth: row.depth as i32,
            inside: count_inside(model, row.node),
            collapsed: model.collapsed.contains(&row.node.id),
            selected: model.is_selected(row.node),
        })
        .collect()
}

fn map(model: &Model) -> Map {
    let map = layout::map(&model.project, &model.collapsed);
    Map {
        width: map.width,
        height: map.height,
        lines: layout::lines(&model.project, &map, model.selected.as_deref()),
        cards: map
            .cards
            .iter()
            .filter_map(|place| Some(card(model, model.project.get(&place.id)?, place)))
            .collect(),
    }
}

fn card(model: &Model, node: &Node, place: &layout::Card) -> Card {
    Card {
        node: info(model, node),
        x: place.x,
        y: place.y,
        leftward: place.leftward,
        inside: count_inside(model, node),
        collapsed: model.collapsed.contains(&node.id),
        selected: model.is_selected(node),
    }
}

fn count_inside(model: &Model, node: &Node) -> i32 {
    model.project.inside(&node.id).len() as i32
}

fn focus(model: &Model, node: &Node) -> Focus {
    if model.has_terminal(node) {
        Focus::Terminal {
            node: node.clone(),
            dir: model.project.dir_of(node),
            ended: model.programs.get(&node.id) == Some(&Doing::Ended),
        }
    } else {
        Focus::Text(text::blocks(&node.body))
    }
}

fn info(model: &Model, node: &Node) -> NodeInfo {
    let doing = model.doing(node);
    NodeInfo {
        id: node.id.as_str().into(),
        kind: kind(node.kind),
        title: node.title.as_str().into(),
        status: status(node.kind, doing),
        tip: tip(node, doing).into(),
        attention: attention(model, node).into(),
    }
}

fn kind(kind: Kind) -> ui::Kind {
    match kind {
        Kind::Agent => ui::Kind::Agent,
        Kind::Note => ui::Kind::Note,
        Kind::Terminal => ui::Kind::Terminal,
    }
}

fn status(kind: Kind, doing: Option<&Doing>) -> Status {
    match (kind, doing) {
        (Kind::Note, _) => Status::None,
        (Kind::Agent, None | Some(Doing::Ended)) => Status::Asleep,
        (Kind::Terminal, None | Some(Doing::Ended)) => Status::Off,
        (_, Some(Doing::Idle)) => Status::Idle,
        (_, Some(Doing::Working)) => Status::Working,
        (_, Some(Doing::NeedsYou(_))) => Status::NeedsYou,
    }
}

fn status_name(kind: Kind, status: Status) -> &'static str {
    match status {
        Status::None => "",
        Status::Asleep => "Asleep",
        Status::Off => "Off",
        Status::Idle => "Idle",
        Status::Working if kind == Kind::Terminal => "Running",
        Status::Working => "Working",
        Status::NeedsYou => "Needs you",
    }
}

/// The status, and below it the question or what the node says.
fn tip(node: &Node, doing: Option<&Doing>) -> String {
    let status = status_name(node.kind, status(node.kind, doing));
    let more = match doing {
        Some(Doing::NeedsYou(question)) => question.clone(),
        _ => node.gist(),
    };
    [status, &more]
        .into_iter()
        .filter(|line| !line.is_empty())
        .collect::<Vec<_>>()
        .join("\n")
}

/// Hidden nodes are counted on the one that hides them.
fn attention(model: &Model, node: &Node) -> String {
    let hidden = if model.collapsed.contains(&node.id) {
        let inside = model.project.inside(&node.id);
        inside.into_iter().filter(|n| model.needs_you(n)).count()
    } else {
        0
    };
    match hidden {
        0 if model.needs_you(node) => "Needs you".into(),
        0 => String::new(),
        1 => "1 needs you".into(),
        n => format!("{n} need you"),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::update::{
        Message,
        tests::{ask, sample},
        update,
    };

    fn row<'a>(shown: &'a Shown, id: &str) -> &'a NodeInfo {
        let row = shown.rows.iter().find(|row| row.node.id == id);
        &row.unwrap().node
    }

    #[test]
    fn a_question_shows_on_the_node_or_on_what_hides_it() {
        let mut model = sample();
        ask(&mut model, &["card", "mail", "dev"]);
        let open = view(&model);
        assert_eq!(open.needing, 3);
        assert_eq!(row(&open, "card").attention, "Needs you");
        assert_eq!(row(&open, "card").tip, "Needs you\nWhich?");
        assert_eq!(row(&open, "pay").attention, "");

        update(&mut model, Message::Toggle("pay".into()));
        let closed = view(&model);
        assert_eq!(closed.needing, 3);
        assert_eq!(row(&closed, "pay").attention, "2 need you");
        assert_eq!(row(&closed, "dev").attention, "Needs you");
    }

    #[test]
    fn programs_have_a_status_of_their_kind() {
        let doing = Some(&Doing::Working);
        let name = |kind, doing| status_name(kind, status(kind, doing));
        assert_eq!(name(Kind::Agent, doing), "Working");
        assert_eq!(name(Kind::Terminal, doing), "Running");
        assert_eq!(name(Kind::Agent, None), "Asleep");
        assert_eq!(name(Kind::Terminal, Some(&Doing::Ended)), "Off");
        assert_eq!(name(Kind::Note, None), "");
    }

    #[test]
    fn a_running_agent_shows_its_terminal_instead_of_its_summary() {
        let mut model = sample();
        update(&mut model, Message::Select("mail".into()));
        assert!(view(&model).focus.is_none());
        update(&mut model, Message::Open("mail".into()));
        assert!(matches!(view(&model).focus, Some(Focus::Text(_))));
        ask(&mut model, &["mail"]);
        assert!(matches!(
            view(&model).focus,
            Some(Focus::Terminal { ended: false, .. })
        ));
    }
}
