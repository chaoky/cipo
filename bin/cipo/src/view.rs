//! What the window shows, worked out from the model.

use crate::{
    dragging::TreeRowDropRules,
    dragging::from_card_dot::NewEdgeRulesForCardDotDrop,
    edges,
    edges::Field,
    edges::view::{hue, kinds, pattern, table},
    editing::view::{conflict, editor, name},
    listening_ports::{listening_ports_line, listening_ports_of, listening_ports_shown},
    model::Model,
    model::OpenFailureReason,
    model::RenamedKind,
    programs::ProgramActivity,
    projects_in_sidebar::{ProjectSectionsShown, project_sections},
    search,
    search::Search,
    ui,
    ui::Card,
    ui::Conflict,
    ui::EdgeKind,
    ui::EdgeRow,
    ui::MapLine,
    ui::NodeAction,
    ui::NodeInfo,
    ui::Offer,
    ui::Status,
    ui::TextBlock,
    ui::Toast,
    ui::TreeRow,
    undo_toast::toast,
};
use cipo_core::hand_placed_cards::TopLeftCorner;
use cipo_core::{
    Graph, Kind, Link, Node, Refusal, Verb,
    layout::{self, Row},
};
use rex_client::ListeningPort;
use std::{
    collections::{HashMap, HashSet},
    path::PathBuf,
};

pub(crate) struct WindowContents {
    /// The kinds of edge to choose from, and the one that's followed.
    pub kinds: Vec<EdgeKind>,
    pub followed: EdgeKind,
    /// What's typed in the search field.
    pub search: String,
    pub no_matches: bool,
    /// How many matches are in the archive, while it isn't open.
    pub in_archive: usize,
    /// The tree shows the archive.
    pub archive: bool,
    /// The selected node is archived.
    pub read_only: bool,
    pub rows: Vec<TreeRow>,
    /// How many of the rows are pinned ones, flat at the top, apart from the rest of the tree.
    pub pinned_row_count: usize,
    /// Nodes without an edge of that kind.
    pub loose: Vec<TreeRow>,
    /// Where a dragged row would land, for the line the tree shows while it moves.
    pub tree_row_drop_rules: TreeRowDropRules,
    pub map: Map,
    /// How many nodes need the user.
    pub needing: usize,
    /// How many agents work, and how many the user wants at most.
    pub working: usize,
    pub max_working: usize,
    /// Minutes, or none.
    pub sleep_after: Option<u32>,
    pub color_theme: cipo_core::ColorThemeChoice,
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
    /// The edges of the selected node, if the user wants to see them.
    pub table: Option<Table>,
    pub renamed: Option<RenamedKind>,
    /// What's open at full size, if anything is.
    pub focus: Option<Focus>,
    /// A section for each project on this computer.
    pub project_sections: ProjectSectionsShown,
}

pub(crate) struct Table {
    pub rows: Vec<EdgeRow>,
    pub link: NewLink,
}

/// The row that adds an edge.
pub(crate) struct NewLink {
    pub out: bool,
    pub kind: String,
    pub node: String,
    pub look: EdgeKind,
    /// The kind has no edges yet, so its line can still be chosen.
    pub is_new: bool,
    pub list: Option<List>,
}

pub(crate) struct List {
    pub field: Field,
    pub offers: Vec<Offer>,
    /// The place of the one that Enter picks.
    pub marked: Option<usize>,
    /// What to show when there are none.
    pub nothing: String,
}

/// A name that's being edited.
pub(crate) struct Name {
    /// The key of the row it's in, unless it's in the bar.
    pub row: Option<String>,
    /// It's in the table of edges.
    pub of_kind: bool,
    pub text: String,
    /// It isn't the node's title any more.
    pub touched: bool,
    /// It couldn't be saved when the user left it.
    pub stuck: bool,
    pub new: bool,
}

pub(crate) struct Map {
    pub width: f32,
    pub height: f32,
    pub cards: Vec<Card>,
    /// The faint ones come first.
    pub lines: Vec<MapLine>,
    /// For the menu of kinds that opens when a card's dot is let go on another card.
    pub new_edge_rules_for_card_dot_drop: NewEdgeRulesForCardDotDrop,
    /// Where the card that's being dragged would come to rest if it were let go now, when that isn't where it's
    /// drawn under the pointer: it's over another card, so it would go to the free spot beside it.
    pub card_drag_landing: Option<TopLeftCorner>,
    /// The card that's held, drawn on top of the others.
    pub card_held_on_map: Option<String>,
}

pub enum Focus {
    Terminal {
        node: Node,
        dir: PathBuf,
        /// Its program is gone or didn't start, and Enter starts a new one.
        ended: bool,
        /// The user has just opened it, so it may start.
        start: bool,
    },
    Text {
        blocks: Vec<TextBlock>,
        /// The markdown that the blocks are made from, for what a drag would do to it.
        markdown: String,
        /// It's a note's.
        editable: bool,
        /// What to know before the text, or why there's none. Often empty.
        about: String,
    },
    Editor {
        node: String,
        text: String,
        /// Where the cursor starts, in bytes.
        caret: usize,
        /// The line with the cursor, whose marks show fully.
        cursor_line: usize,
    },
}

pub(crate) fn view(model: &Model) -> WindowContents {
    let nodes = &model.project.nodes;
    let (graph, tree) = (model.graph(), model.tree());
    let search = model.search.as_ref();
    let unsaved = model.typing.problems(&model.project);
    let problems = model.problems.all(&unsaved);
    let inside = Descendants::new(model, &tree);
    let on_map = model.archive.then(|| Descendants::new(model, &graph));
    let on_map = on_map.as_ref().unwrap_or(&inside);
    let hides_tree = model
        .projects_in_sidebar
        .hides_tree_open_here(search.is_some());
    let (rows, loose) = if hides_tree {
        (vec![], vec![])
    } else {
        (
            layout::rows(&tree, &model.collapsed),
            layout::loose_rows(&tree),
        )
    };
    let selected = selected_row(model, rows.iter().chain(&loose));
    let map = layout::placed(layout::map(&graph, &model.collapsed), &model.local.places);
    let map = with_card_being_dragged_under_the_pointer(map, model);
    let kinds = kinds(model);
    let followed = kinds
        .iter()
        .find(|kind| kind.name == model.followed)
        .cloned();
    WindowContents {
        kinds,
        followed: followed.unwrap_or_default(),
        search: search.map(|search| search.text.clone()).unwrap_or_default(),
        no_matches: search.is_some_and(Search::finds_nothing),
        in_archive: search.map_or(0, Search::in_archive),
        archive: model.archive,
        read_only: edges::is_read_only(model),
        naming: name(model, &rows, &loose),
        rows: rows
            .iter()
            .map(|row| tree_row(model, &inside, &rows, row, selected))
            .collect(),
        pinned_row_count: rows.iter().filter(|row| row.is_in_pinned_section).count(),
        loose: loose
            .iter()
            .map(|row| tree_row(model, &inside, &[], row, selected))
            .collect(),
        tree_row_drop_rules: TreeRowDropRules::from_model(model),
        table: table(model, on_map, &map),
        renamed: model.renamed.clone(),
        map: self::map(model, on_map, map),
        needing: nodes.iter().filter(|n| model.needs_you(n)).count(),
        working: model.working(),
        max_working: model.project.settings.max_working_agents,
        sleep_after: model.project.settings.sleep_after_minutes,
        color_theme: model.local.color_theme,
        problem: summary(&problems),
        problems: problems.join("\n\n"),
        conflict: conflict(model),
        toast: model.notice.as_ref().map(|notice| toast(model, notice)),
        selected: model.selected().map(|node| info(model, on_map, node)),
        actions: model
            .selected()
            .map(|node| actions(model, node))
            .unwrap_or_default(),
        focus: editor(model).or_else(|| {
            let node = model.selected().filter(|_| model.focus);
            node.map(|node| focus(model, node))
        }),
        project_sections: project_sections(model),
    }
}

/// The rows of a project that isn't open in this window, for its section of the sidebar: its tree as its own window
/// would show it, with nothing selected, and then the nodes without edges.
pub(crate) fn tree_rows_of_project_in_other_section(model: &Model) -> Vec<TreeRow> {
    let tree = model.tree();
    let inside = Descendants::new(model, &tree);
    let rows = layout::rows(&tree, &model.collapsed);
    let loose = layout::loose_rows(&tree);
    let in_tree = rows
        .iter()
        .map(|row| tree_row(model, &inside, &rows, row, None));
    let without_edges = loose
        .iter()
        .map(|row| tree_row(model, &inside, &[], row, None));
    in_tree.chain(without_edges).collect()
}

/// Creating has a button of its own, and editing happens in place.
fn actions(model: &Model, node: &Node) -> Vec<NodeAction> {
    let actions = model.actions(node).into_iter();
    let count = model.project.with_inside(node, &model.followed).len() - 1;
    let with_inside = |label: &str| match count {
        0 => label.to_owned(),
        _ => format!("{label} with {count} inside"),
    };
    let named = actions.filter_map(|action| {
        let (verb, label) = match action.verb {
            Verb::Archive => (ui::Verb::Archive, &with_inside("Archive")[..]),
            Verb::Restore => (ui::Verb::Restore, &with_inside("Restore")[..]),
            Verb::Resume => (ui::Verb::Resume, "Resume"),
            Verb::Fork => (ui::Verb::Fork, "Fork"),
            Verb::Worktree => (ui::Verb::Worktree, "Own worktree"),
            Verb::Sleep => (ui::Verb::Sleep, "Sleep"),
            Verb::Recap => (ui::Verb::Recap, "Recap"),
            Verb::Delete => (ui::Verb::Delete, "Delete"),
            _ => return None,
        };
        let refused = action.refused.map(|refusal| refusal.to_string());
        Some(NodeAction {
            verb,
            label: label.into(),
            refused: refused.unwrap_or_default().into(),
        })
    });
    back_to_layout_for_hand_placed_card(model, node)
        .into_iter()
        .chain(named)
        .collect()
}

/// For a card that the user has put somewhere on the map themselves. It's first, because it's about where the
/// card is shown, not about the node.
fn back_to_layout_for_hand_placed_card(model: &Model, node: &Node) -> Option<NodeAction> {
    let is_hand_placed = model.local.places.contains_key(&node.id);
    is_hand_placed.then(|| NodeAction {
        verb: ui::Verb::BackToLayout,
        label: "Back to layout".into(),
        refused: "".into(),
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

/// How many nodes have each title, in any case.
pub(crate) struct Titles(HashMap<String, usize>);

impl Titles {
    pub(crate) fn new(model: &Model) -> Self {
        let nodes = model.project.nodes.iter();
        let counts = nodes.fold(HashMap::new(), |mut counts, node| {
            *counts.entry(node.title.to_lowercase()).or_default() += 1;
            counts
        });
        Self(counts)
    }

    /// What tells a node from others with its title: what it's in, its ID, or both.
    pub(crate) fn more(&self, model: &Model, node: &Node) -> String {
        if self
            .0
            .get(&node.title.to_lowercase())
            .is_none_or(|count| *count < 2)
        {
            return String::new();
        }
        let id = &node.id;
        let Some(source) = source(model, node) else {
            return id.clone();
        };
        let mut others = model.project.nodes.iter().filter(|other| other.id != *id);
        let is_same = |a: &str, b: &str| a.to_lowercase() == b.to_lowercase();
        let looks_same = |other: &Node| {
            is_same(&other.title, &node.title)
                && self::source(model, other).is_some_and(|other| is_same(other, source))
        };
        if others.any(looks_same) {
            format!("{source}, {id}")
        } else {
            source.into()
        }
    }
}

/// The title of the first node that this one is in.
fn source<'a>(model: &'a Model, node: &'a Node) -> Option<&'a str> {
    let mut sources = model.project.incoming(&node.id);
    let (source, _) = sources.find(|(_, edge)| edge.kind == model.followed)?;
    Some(&source.title)
}

/// What each node leads to, at any distance.
pub(crate) struct Descendants<'a>(HashMap<&'a str, HashSet<&'a str>>);

impl<'a> Descendants<'a> {
    fn new(model: &'a Model, graph: &Graph<'a>) -> Self {
        let nodes = model.project.all();
        Self(
            nodes
                .map(|node| (&node.id[..], graph.inside(node)))
                .collect(),
        )
    }

    fn of(&self, node: &Node) -> impl Iterator<Item = &'a str> {
        self.0.get(&node.id[..]).into_iter().flatten().copied()
    }
}

/// The one of the selected node's rows that the user selected it with. Otherwise the one that lists what's
/// inside it, as the map would have it.
fn selected_row<'a, 'b: 'a>(
    model: &Model,
    rows: impl Iterator<Item = &'a Row<'b>>,
) -> Option<&'a str> {
    let rows = rows.filter(|row| model.is_selected(row.node));
    let is_clicked = |row: &Row| model.selected_row.as_ref() == Some(&row.key);
    let row = rows.min_by_key(|row| (!is_clicked(row), row.repeated))?;
    Some(&row.key)
}

fn tree_row(
    model: &Model,
    inside: &Descendants,
    rows: &[Row],
    row: &Row,
    selected: Option<&str>,
) -> TreeRow {
    let is_clicked = selected == Some(&row.key);
    let count = inside.of(row.node).count();
    let node = info(model, inside, row.node);
    let node = if row.repeated {
        // What's hidden inside it is counted at its main place.
        NodeInfo {
            attention: own_attention(model, row.node).into(),
            ..node
        }
    } else {
        node
    };
    let born = model.born.as_ref();
    let born = born.is_some_and(|born| is_row_of(born, &row.key));
    // In the archive, a node that isn't archived is only there for its edge.
    let is_guest = model.archive && !model.is_archived(row.node) && !model.is_selected(row.node);
    TreeRow {
        key: row.key.as_str().into(),
        node,
        depth: row.depth as i32,
        inside: count as i32,
        inside_tip: if row.repeated {
            format!(
                "{count} inside, shown {}",
                main_place(model, rows, row.node)
            )
            .into()
        } else {
            format!("{count} inside").into()
        },
        repeated: row.repeated,
        pinned: model.local.is_pinned(&row.node.id),
        collapsed: model.collapsed.contains(&row.node.id),
        selected: is_clicked,
        also: !is_clicked && model.is_selected(row.node),
        born,
        dim: !born && (is_guest || search::is_dim(model, row.node)),
    }
}

fn main_place(model: &Model, rows: &[Row], node: &Node) -> String {
    let mut rows = rows.iter();
    let main = rows.find(|row| row.node.id == node.id && !row.repeated);
    let above = main.and_then(|main| model.project.node(main.key.rsplit('/').nth(1)?));
    match above {
        Some(above) => format!("under \"{}\"", above.title),
        None => "at the top level".into(),
    }
}

/// Whether a row is where this edge leads.
fn is_row_of(link: &Link, key: &str) -> bool {
    let mut way = key.rsplit('/');
    way.next() == Some(&link.to) && way.next() == Some(&link.from)
}

fn lines(model: &Model, map: &layout::Map) -> Vec<MapLine> {
    let looks = model.project.looks(model.kinds());
    let selected = model.selected.as_deref();
    let lines = layout::lines(
        &model.project,
        &model.followed,
        map,
        &model.collapsed,
        selected,
    );
    let line = |line: layout::Line| {
        let look = looks.of(&line.kind);
        MapLine {
            kind: line.kind.into(),
            pattern: pattern(look.line),
            hue: hue(look.color),
            strong: line.strong,
            length: line.paths.length,
            line: line.paths.lines.into(),
            arrows: line.paths.arrows.into(),
        }
    };
    lines.into_iter().map(line).collect()
}

/// The card that's held is drawn where the pointer has it, with its lines, instead of in its place.
fn with_card_being_dragged_under_the_pointer(mut map: layout::Map, model: &Model) -> layout::Map {
    let Some(dragged) = &model.card_being_dragged else {
        return map;
    };
    if let Some(card) = map.cards.iter_mut().find(|card| card.id == dragged.node) {
        (card.x, card.y) = (dragged.drawn_at.x, dragged.drawn_at.y);
    }
    map
}

fn dragged_card_comes_to_rest_where_drawn(model: &Model) -> bool {
    model.card_being_dragged.as_ref().is_none_or(|dragged| {
        let (drawn, rest) = (dragged.drawn_at, dragged.comes_to_rest_at);
        (drawn.x - rest.x).abs() < 1. && (drawn.y - rest.y).abs() < 1.
    })
}

fn map(model: &Model, inside: &Descendants, map: layout::Map) -> Map {
    Map {
        width: map.width,
        height: map.height,
        lines: lines(model, &map),
        cards: map
            .cards
            .iter()
            .filter_map(|place| Some(card(model, inside, model.project.get(&place.id)?, place)))
            .collect(),
        new_edge_rules_for_card_dot_drop: NewEdgeRulesForCardDotDrop::from_model(model),
        card_drag_landing: model
            .card_being_dragged
            .as_ref()
            .map(|dragged| dragged.comes_to_rest_at)
            .filter(|_| !dragged_card_comes_to_rest_where_drawn(model)),
        card_held_on_map: model
            .card_being_dragged
            .as_ref()
            .map(|dragged| dragged.node.clone()),
    }
}

fn card(model: &Model, inside: &Descendants, node: &Node, place: &layout::Card) -> Card {
    Card {
        node: info(model, inside, node),
        x: place.x,
        y: place.y,
        leftward: place.leftward,
        inside: inside.of(node).count() as i32,
        collapsed: model.collapsed.contains(&node.id),
        selected: model.is_selected(node),
        dim: search::is_dim(model, node),
        // In the archive, nodes are only read, restored or deleted.
        can_get_new_edges: !model.is_archived(node),
    }
}

fn focus(model: &Model, node: &Node) -> Focus {
    if model.has_terminal(node) {
        Focus::Terminal {
            node: node.clone(),
            dir: model.project.dir_of(node),
            ended: ended(model, node),
            start: model.opening.as_ref() == Some(&node.id),
        }
    } else {
        // A text that isn't saved yet is still the user's.
        let draft = model.typing.drafts.get(&node.id);
        let text = draft.map_or(&node.body, |draft| &draft.text);
        Focus::Text {
            blocks: crate::editing::text::blocks(text),
            markdown: text.clone(),
            editable: node.kind == Kind::Note && !model.is_archived(node),
            about: about(model, node),
        }
    }
}

/// What a text doesn't say by itself, because Focus has no buttons.
fn about(model: &Model, node: &Node) -> String {
    match node.kind {
        Kind::Agent if model.is_archived(node) => match node.body.is_empty() {
            true => "Empty".into(),
            false => String::new(),
        },
        Kind::Agent => about_agent(model, node),
        Kind::Note | Kind::Terminal if node.body.is_empty() => "Empty".into(),
        Kind::Note | Kind::Terminal => String::new(),
    }
}

/// Its icon says that it's asleep, so a recap needs no words, unless the agent can't go on from there.
fn about_agent(model: &Model, node: &Node) -> String {
    let resume = model.action(Verb::Resume, &node.id);
    match resume.and_then(|action| action.refused) {
        // The bar says it already.
        Some(Refusal::Broken(_)) => String::new(),
        Some(why) => format!("Can't resume: {why}."),
        None if node.body.is_empty() => "Asleep.".into(),
        None => String::new(),
    }
}

/// As last told, because without Rex a terminal that ended is still gone.
fn ended(model: &Model, node: &Node) -> bool {
    let has_ended = model.programs.get(&node.id);
    let has_ended = has_ended.is_some_and(|seen| seen.doing == ProgramActivity::Ended);
    let mut unopened = model.problems.unopened.iter();
    let has_failed = unopened
        .any(|unopened| unopened.node == node.id && unopened.why == OpenFailureReason::DidNotStart);
    has_ended || has_failed && !model.is_on(&node.id)
}

pub(crate) fn info(model: &Model, inside: &Descendants, node: &Node) -> NodeInfo {
    let doing = model.doing(node);
    let ports = listening_ports_of(model, node);
    let shown_ports = listening_ports_shown(ports);
    NodeInfo {
        id: node.id.as_str().into(),
        kind: kind(node.kind),
        title: node.title.as_str().into(),
        status: status(node.kind, doing),
        tip: tip(node, doing, model.is_archived(node), ports).into(),
        attention: attention(model, inside, node).into(),
        first_listening_port: shown_ports.first,
        second_listening_port: shown_ports.second,
        more_listening_ports: shown_ports.more as i32,
    }
}

pub(crate) fn kind(kind: Kind) -> ui::Kind {
    match kind {
        Kind::Agent => ui::Kind::Agent,
        Kind::Note => ui::Kind::Note,
        Kind::Terminal => ui::Kind::Terminal,
    }
}

fn status(kind: Kind, doing: Option<&ProgramActivity>) -> Status {
    match (kind, doing) {
        (Kind::Note, _) => Status::None,
        (_, None | Some(ProgramActivity::Ended)) => Status::Resting,
        (_, Some(ProgramActivity::Idle)) => Status::Idle,
        (_, Some(ProgramActivity::Working(_) | ProgramActivity::Starting)) => Status::Working,
        (_, Some(ProgramActivity::NeedsYou(_))) => Status::NeedsYou,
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

/// The status, and below it the question, what it's at, or what the node says, and the ports it listens on.
fn tip(
    node: &Node,
    doing: Option<&ProgramActivity>,
    is_archived: bool,
    ports: &[ListeningPort],
) -> String {
    let status = match is_archived {
        true => "Archived",
        false => status_name(node.kind, status(node.kind, doing)),
    };
    let more = match doing {
        Some(ProgramActivity::NeedsYou(on) | ProgramActivity::Working(on)) if !on.is_empty() => {
            on.clone()
        }
        _ => node.gist(),
    };
    let ports = listening_ports_line(ports);
    let lines = [status, &more, &ports].into_iter();
    let lines: Vec<_> = lines.filter(|line| !line.is_empty()).collect();
    lines.join("\n")
}

fn own_attention(model: &Model, node: &Node) -> &'static str {
    if model.needs_you(node) {
        "Needs you"
    } else {
        ""
    }
}

/// Hidden nodes are counted on the one that hides them.
fn attention(model: &Model, inside: &Descendants, node: &Node) -> String {
    let hidden = if model.collapsed.contains(&node.id) {
        inside
            .of(node)
            .filter_map(|id| model.project.get(id))
            .filter(|n| model.needs_you(n))
            .count()
    } else {
        0
    };
    match hidden {
        0 => own_attention(model, node).into(),
        1 => "1 needs you".into(),
        n => format!("{n} need you"),
    }
}

#[cfg(test)]
mod tests;
