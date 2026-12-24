//! What the window shows, worked out from the model.

use crate::{
    model::{Model, Notice},
    programs::Doing,
    text,
    typing::DraftState,
    ui::{
        self, Card, Conflict, EdgeKind, NodeAction, NodeInfo, Status, TextBlock, Toast, TreeRow,
    },
};
use std::path::PathBuf;
use teia_core::{
    Actor, Graph, Kind, Node, Undoable, Verb,
    layout::{self, Lines, Row},
};

pub struct Shown {
    /// The kinds of edge to choose from, and the one that's followed.
    pub kinds: Vec<EdgeKind>,
    pub followed: EdgeKind,
    pub rows: Vec<TreeRow>,
    /// Nodes without an edge of that kind.
    pub loose: Vec<TreeRow>,
    pub map: Map,
    /// How many nodes need the user.
    pub needing: usize,
    /// How many agents work, and how many the user wants at most.
    pub working: usize,
    pub max_working: usize,
    /// The first line of the worst one, and all of them in full.
    pub problem: String,
    pub problems: String,
    /// Something typed that the user has to choose about.
    pub conflict: Option<Conflict>,
    /// Something that has happened, for as long as it's news.
    pub toast: Option<Toast>,
    pub naming: Option<Name>,
    pub selected: Option<NodeInfo>,
    /// What the menu of the selected node holds.
    pub actions: Vec<NodeAction>,
    /// What's open at full size, if anything is.
    pub focus: Option<Focus>,
}

/// A name that's being edited.
pub struct Name {
    /// The key of the row it's in, unless it's in the bar.
    pub row: Option<String>,
    pub text: String,
    /// It isn't the node's title any more.
    pub touched: bool,
    /// It couldn't be saved when the user left it.
    pub stuck: bool,
    pub new: bool,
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
    Text {
        blocks: Vec<TextBlock>,
        /// It's a note's.
        editable: bool,
    },
    Editor {
        node: String,
        text: String,
        /// Where the cursor starts, in bytes.
        caret: usize,
    },
}

pub fn view(model: &Model) -> Shown {
    let nodes = &model.project.nodes;
    let graph = model.graph();
    let unsaved = model.typing.problems(&model.project);
    let problems = model.problems.all(&unsaved);
    let rows = layout::rows(&graph, &model.collapsed);
    let loose = layout::loose_rows(&graph);
    Shown {
        kinds: kinds(model),
        followed: edge_kind(&model.followed),
        naming: name(model, &rows, &loose),
        rows: rows
            .iter()
            .map(|row| tree_row(model, &graph, row))
            .collect(),
        loose: loose
            .iter()
            .map(|row| tree_row(model, &graph, row))
            .collect(),
        map: map(model, &graph),
        needing: nodes.iter().filter(|n| model.needs_you(n)).count(),
        working: model.working(),
        max_working: model.project.settings.max_working_agents,
        problem: summary(&problems),
        problems: problems.join("\n\n"),
        conflict: conflict(model),
        toast: model.notice.as_ref().map(|notice| toast(model, notice)),
        selected: model.selected().map(|node| info(model, &graph, node)),
        actions: model.selected().map(|node| actions(model, node)).unwrap_or_default(),
        focus: editor(model).or_else(|| {
            let node = model.selected().filter(|_| model.focus);
            node.map(|node| focus(model, node))
        }),
    }
}

fn name(model: &Model, rows: &[Row], loose: &[Row]) -> Option<Name> {
    let naming = model.typing.naming.as_ref()?;
    let is_shown = |key: &&String| rows.iter().chain(loose).any(|row| row.key == **key);
    Some(Name {
        row: naming.row.as_ref().filter(is_shown).cloned(),
        text: naming.text.clone(),
        touched: naming.text != naming.was,
        stuck: naming.problem.is_some(),
        new: naming.new,
    })
}

fn conflict(model: &Model) -> Option<Conflict> {
    let (id, draft) = model.typing.conflict(model.selected.as_deref())?;
    let as_new = ("Keep as a new note", "Drop it");
    let (what, (keep, drop)) = match draft.state {
        DraftState::Deleted => ("was deleted", as_new),
        DraftState::NotANote => ("stopped being a note", as_new),
        _ => ("was changed", ("Keep mine", "Use theirs")),
    };
    Some(Conflict {
        node: id.into(),
        text: format!("\"{}\" {what} while you typed", draft.title).into(),
        keep: keep.into(),
        drop: drop.into(),
    })
}

fn toast(model: &Model, notice: &Notice) -> Toast {
    match notice {
        Notice::Offer(change) => Toast {
            node: change.node.as_str().into(),
            text: what_happened(model, change).into(),
            can_undo: true,
        },
        Notice::BroughtBack(title) => Toast {
            node: "".into(),
            text: format!("Brought back \"{title}\"").into(),
            can_undo: false,
        },
    }
}

fn what_happened(model: &Model, change: &Undoable) -> String {
    let done = match change.did {
        Verb::Create => "created",
        Verb::Edit => "changed",
        Verb::Delete => "deleted",
        Verb::Undo => "brought back",
    };
    let what = format!("{done} \"{}\"", change.title);
    match &change.by {
        Actor::User => capitalized(&what),
        Actor::Agent(id) => match model.project.get(id) {
            Some(agent) => format!("\"{}\" {what}", agent.title),
            None => format!("An agent {what}"),
        },
    }
}

/// Creating has a button of its own, and editing happens in place.
fn actions(model: &Model, node: &Node) -> Vec<NodeAction> {
    let actions = model.actions(node).into_iter();
    let named = actions.filter_map(|action| {
        let (verb, label) = match action.verb {
            Verb::Delete => (ui::Verb::Delete, "Delete"),
            Verb::Create | Verb::Edit | Verb::Undo => return None,
        };
        let refused = action.refused.map(|refusal| refusal.to_string());
        Some(NodeAction {
            verb,
            label: label.into(),
            refused: refused.unwrap_or_default().into(),
        })
    });
    named.collect()
}

/// Also for a note that was deleted while the user typed.
fn editor(model: &Model) -> Option<Focus> {
    let (editing, draft) = model.typing.open_draft().filter(|_| model.focus)?;
    Some(Focus::Editor {
        node: editing.node.clone(),
        text: draft.text.clone(),
        caret: editing.caret,
    })
}

/// One line, for the bar.
fn summary(problems: &[&str]) -> String {
    let worst = problems.first().and_then(|worst| worst.lines().next());
    match (worst, problems.len()) {
        (Some(worst), 2..) => format!("{} problems: {worst}", problems.len()),
        (worst, _) => worst.unwrap_or_default().into(),
    }
}

/// The followed kind is there too when its last edge is gone.
fn kinds(model: &Model) -> Vec<EdgeKind> {
    let used = model.project.edge_kinds();
    let gone = Some(&model.followed[..]).filter(|kind| !used.contains(kind));
    used.iter().copied().chain(gone).map(edge_kind).collect()
}

fn edge_kind(name: &str) -> EdgeKind {
    EdgeKind {
        name: name.into(),
        label: capitalized(name).into(),
    }
}

fn capitalized(text: &str) -> String {
    let mut rest = text.chars();
    let first = rest.next().into_iter().flat_map(char::to_uppercase);
    first.chain(rest.clone()).collect()
}

fn tree_row(model: &Model, graph: &Graph, row: &Row) -> TreeRow {
    TreeRow {
        key: row.key.as_str().into(),
        node: info(model, graph, row.node),
        depth: row.depth as i32,
        inside: graph.inside(row.node).len() as i32,
        collapsed: model.collapsed.contains(&row.node.id),
        selected: model.is_selected(row.node),
    }
}

fn map(model: &Model, graph: &Graph) -> Map {
    let map = layout::map(graph, &model.collapsed);
    let selected = model.selected.as_deref();
    Map {
        width: map.width,
        height: map.height,
        lines: layout::lines(graph, &map, &model.collapsed, selected),
        cards: map
            .cards
            .iter()
            .filter_map(|place| Some(card(model, graph, model.project.get(&place.id)?, place)))
            .collect(),
    }
}

fn card(model: &Model, graph: &Graph, node: &Node, place: &layout::Card) -> Card {
    Card {
        node: info(model, graph, node),
        x: place.x,
        y: place.y,
        leftward: place.leftward,
        inside: graph.inside(node).len() as i32,
        collapsed: model.collapsed.contains(&node.id),
        selected: model.is_selected(node),
    }
}

fn focus(model: &Model, node: &Node) -> Focus {
    if model.has_terminal(node) {
        Focus::Terminal {
            node: node.clone(),
            dir: model.project.dir_of(node),
            ended: ended(model, node),
        }
    } else {
        // A text that isn't saved yet is still the user's.
        let draft = model.typing.drafts.get(&node.id);
        let text = draft.map_or(&node.body, |draft| &draft.text);
        Focus::Text {
            blocks: text::blocks(text),
            editable: node.kind == Kind::Note,
        }
    }
}

/// As last told, because without Rex a terminal that ended is still gone.
fn ended(model: &Model, node: &Node) -> bool {
    let seen = model.programs.get(&node.id);
    seen.is_some_and(|seen| seen.doing == Doing::Ended)
}

fn info(model: &Model, graph: &Graph, node: &Node) -> NodeInfo {
    let doing = model.doing(node);
    NodeInfo {
        id: node.id.as_str().into(),
        kind: kind(node.kind),
        title: node.title.as_str().into(),
        status: status(node.kind, doing),
        tip: tip(node, doing).into(),
        attention: attention(model, graph, node).into(),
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
        (_, None | Some(Doing::Ended)) => Status::Resting,
        (_, Some(Doing::Idle)) => Status::Idle,
        (_, Some(Doing::Working)) => Status::Working,
        (_, Some(Doing::NeedsYou(_))) => Status::NeedsYou,
    }
}

fn status_name(kind: Kind, status: Status) -> &'static str {
    match status {
        Status::None => "",
        Status::Resting if kind == Kind::Terminal => "Off",
        Status::Resting => "Asleep",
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
fn attention(model: &Model, graph: &Graph, node: &Node) -> String {
    let hidden = if model.collapsed.contains(&node.id) {
        let inside = graph.inside(node).into_iter();
        inside
            .filter_map(|id| model.project.get(id))
            .filter(|n| model.needs_you(n))
            .count()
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
    use crate::{
        programs::News,
        update::{
            Message,
            tests::{ask, sample, says, terminal_of},
            update,
        },
    };
    use teia_core::{Local, Running};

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
    fn the_bar_has_one_line_for_every_problem() {
        assert_eq!(summary(&[]), "");
        assert_eq!(
            summary(&["teia.toml: line 1\n  | max = 3"]),
            "teia.toml: line 1"
        );
        assert_eq!(
            summary(&["Rex is away", "pay.md"]),
            "2 problems: Rex is away"
        );
    }

    #[test]
    fn only_agents_at_work_count_and_there_can_be_more_than_the_limit() {
        let mut model = sample();
        model.project.settings.max_working_agents = 1;
        let doing = [
            ("card", Doing::Working),
            ("cart", Doing::Working),
            ("mail", Doing::Idle),
            ("pay", Doing::NeedsYou("Which?".into())),
            ("dev", Doing::Working),
        ];
        update(&mut model, says(doing));
        let shown = view(&model);
        assert_eq!((shown.working, shown.max_working), (2, 1));
    }

    #[test]
    fn each_kind_of_edge_makes_its_own_tree() {
        let mut model = sample();
        let labels = |shown: &Shown| -> Vec<String> {
            shown.kinds.iter().map(|k| k.label.to_string()).collect()
        };
        let branches = view(&model);
        assert_eq!(labels(&branches), ["Branches", "Depends on", "Groups"]);
        assert_eq!((branches.rows.len(), branches.loose.len()), (22, 0));

        update(&mut model, Message::Follow("groups".into()));
        let groups = view(&model);
        let mail = |rows: &[TreeRow]| rows.iter().filter(|r| r.node.id == "mail").count();
        assert_eq!((mail(&groups.rows), mail(&groups.loose)), (2, 0));
        assert_eq!(groups.map.cards.len(), 22);

        model.followed = "blocks".into();
        assert_eq!(view(&model).loose.len(), 22);
        assert_eq!(labels(&view(&model)).last().unwrap(), "Blocks");
    }

    #[test]
    fn an_action_that_is_impossible_says_why() {
        let mut model = sample();
        let refused = |model: &Model| {
            let shown = view(model);
            let labels: Vec<_> = shown.actions.iter().map(|a| a.label.as_str()).collect();
            assert_eq!(labels, ["Delete"]);
            shown.actions[0].refused.to_string()
        };
        assert!(view(&model).actions.is_empty(), "nothing is selected");
        update(&mut model, Message::Select("card".into()));
        assert_eq!(refused(&model), "");

        let running = Running {
            terminal: Some(terminal_of("card")),
            ..Default::default()
        };
        let local = Local {
            nodes: [("card".into(), running)].into(),
            ..Default::default()
        };
        update(&mut model, Message::Local(local));
        assert!(refused(&model).starts_with("Rex isn't answering"));
        update(&mut model, says([("card", Doing::Working)]));
        assert!(refused(&model).starts_with("\"Card provider setup\" is working"));
        update(&mut model, says([("card", Doing::Idle)]));
        assert_eq!(refused(&model), "");
        update(&mut model, Message::News(News::Offline("gone".into())));
        assert!(refused(&model).starts_with("Rex isn't answering"));
    }

    #[test]
    fn a_toast_says_who_did_it() {
        let mut model = sample();
        for (by, text) in [
            (Actor::User, "Deleted \"Email receipts\""),
            (
                Actor::Agent("pay".into()),
                "\"Checkout\" deleted \"Email receipts\"",
            ),
            (
                Actor::Agent("gone".into()),
                "An agent deleted \"Email receipts\"",
            ),
        ] {
            model.notice = Some(Notice::Offer(Undoable {
                at: 1,
                by,
                did: Verb::Delete,
                node: "mail".into(),
                title: "Email receipts".into(),
            }));
            let toast = view(&model).toast.unwrap();
            assert_eq!((&toast.text[..], toast.can_undo), (text, true));
        }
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
        assert!(matches!(view(&model).focus, Some(Focus::Text {
                editable: false,
                ..
            })));
        ask(&mut model, &["mail"]);
        assert!(matches!(
            view(&model).focus,
            Some(Focus::Terminal { ended: false, .. })
        ));
    }
}
