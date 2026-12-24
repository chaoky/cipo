//! What the window shows, worked out from the model.

use crate::{
    model::{Model, RenamedKind},
    notice::{Loss, Notice},
    programs::Doing,
    search::{self, Search},
    table::{self, Field, Pick},
    text,
    typing::{DraftState, Named},
    ui::{
        self, Card, Conflict, EdgeKind, EdgeRow, MapLine, NodeAction, NodeInfo, Offer, Status,
        TextBlock, Toast, TreeRow,
    },
};
use std::{
    collections::{HashMap, HashSet},
    path::PathBuf,
};
use teia_core::{
    Actor, Detail, Graph, Hue, Kind, Link, Look, Node, Pattern, Running, Summary, Undoable, Verb,
    Way, label,
    layout::{self, Row},
};

pub struct Shown {
    /// The kinds of edge to choose from, and the one that's followed.
    pub kinds: Vec<EdgeKind>,
    pub followed: EdgeKind,
    /// What's typed in the search field.
    pub search: String,
    pub no_matches: bool,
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
    /// The edges of the selected node, if the user wants to see them.
    pub table: Option<Table>,
    pub renamed: Option<RenamedKind>,
    /// What's open at full size, if anything is.
    pub focus: Option<Focus>,
}

pub struct Table {
    pub rows: Vec<EdgeRow>,
    pub link: NewLink,
}

/// The row that adds an edge.
pub struct NewLink {
    pub out: bool,
    pub kind: String,
    pub node: String,
    pub look: EdgeKind,
    /// The kind has no edges yet, so its line can still be chosen.
    pub is_new: bool,
    pub list: Option<List>,
}

pub struct List {
    pub field: Field,
    pub offers: Vec<Offer>,
    /// The place of the one that Enter picks.
    pub marked: Option<usize>,
    /// What to show when there are none.
    pub nothing: String,
}

/// A name that's being edited.
pub struct Name {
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

pub struct Map {
    pub width: f32,
    pub height: f32,
    pub cards: Vec<Card>,
    /// The faint ones come first.
    pub lines: Vec<MapLine>,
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
    /// What a terminal has printed before, because it can't run now.
    Output { node: String },
    Text {
        blocks: Vec<TextBlock>,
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
    },
}

pub fn view(model: &Model) -> Shown {
    let nodes = &model.project.nodes;
    let graph = model.graph();
    let search = model.search.as_ref();
    let unsaved = model.typing.problems(&model.project);
    let problems = model.problems.all(&unsaved);
    let inside = Inside::new(model, &graph);
    let rows = layout::rows(&graph, &model.collapsed);
    let loose = layout::loose_rows(&graph);
    let selected = selected_row(model, rows.iter().chain(&loose));
    let map = layout::map(&graph, &model.collapsed);
    let kinds = kinds(model);
    let followed = kinds
        .iter()
        .find(|kind| kind.name == model.followed)
        .cloned();
    Shown {
        kinds,
        followed: followed.unwrap_or_default(),
        search: search.map(|search| search.text.clone()).unwrap_or_default(),
        no_matches: search.is_some_and(Search::finds_nothing),
        naming: name(model, &rows, &loose),
        rows: rows
            .iter()
            .map(|row| tree_row(model, &inside, &rows, row, selected))
            .collect(),
        loose: loose
            .iter()
            .map(|row| tree_row(model, &inside, &[], row, selected))
            .collect(),
        table: table(model, &inside, &map),
        renamed: model.renamed.clone(),
        map: self::map(model, &inside, map),
        needing: nodes.iter().filter(|n| model.needs_you(n)).count(),
        working: model.working(),
        max_working: model.project.settings.max_working_agents,
        problem: summary(&problems),
        problems: problems.join("\n\n"),
        conflict: conflict(model),
        toast: model.notice.as_ref().map(|notice| toast(model, notice)),
        selected: model.selected().map(|node| info(model, &inside, node)),
        actions: model
            .selected()
            .map(|node| actions(model, node))
            .unwrap_or_default(),
        focus: editor(model).or_else(|| {
            let node = model.selected().filter(|_| model.focus);
            node.map(|node| focus(model, node))
        }),
    }
}

fn name(model: &Model, rows: &[Row], loose: &[Row]) -> Option<Name> {
    let naming = model.typing.naming.as_ref()?;
    let is_shown = |key: &&String| rows.iter().chain(loose).any(|row| row.key == **key);
    let (row, of_kind) = match &naming.what {
        Named::Node { row, .. } => (row.as_ref().filter(is_shown).cloned(), false),
        Named::Kind(link) => (Some(table::key_of(link)), true),
    };
    Some(Name {
        row,
        of_kind,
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
    let (text, more, can_undo) = match notice {
        Notice::Lost(losses) => {
            let latest = losses.first().map(|loss| what_happened(model, loss));
            let more = losses.len().saturating_sub(1);
            (latest.unwrap_or_default(), more, true)
        }
        Notice::Undone(change) => (what_was_undone(change), 0, false),
    };
    Toast {
        text: text.into(),
        more: more as i32,
        can_undo,
    }
}

fn what_happened(model: &Model, loss: &Loss) -> String {
    let change = match loss {
        Loss::Change(change) => change,
        Loss::Text(text) => return format!("Dropped your text of \"{}\"", text.draft.title),
    };
    let what = what_changed(change);
    match &change.by {
        Actor::User => label(&what),
        Actor::Agent(id) => match model.project.get(id) {
            Some(agent) => format!("\"{}\" {what}", agent.title),
            None => format!("An agent {what}"),
        },
    }
}

fn what_changed(change: &Undoable) -> String {
    let title = &change.title;
    match (&change.detail, change.did) {
        (Some(Detail::Edge { from, to }), _) => {
            format!("removed the edge \"{from}\" to \"{to}\"")
        }
        (Some(Detail::Renamed { from, to }), did) => {
            let (from, to) = (name_of(did, from), name_of(did, to));
            format!("renamed \"{from}\" to \"{to}\"")
        }
        (_, Verb::Delete) => format!("deleted \"{title}\""),
        (_, Verb::EditKind) => format!("changed the line of \"{title}\""),
        _ => format!("changed \"{title}\""),
    }
}

/// A kind of edge is shown with a capital letter, and a node's title as it is.
fn name_of(did: Verb, name: &str) -> String {
    if did == Verb::EditKind {
        label(name)
    } else {
        name.into()
    }
}

fn what_was_undone(change: &Undoable) -> String {
    let title = &change.title;
    match (&change.detail, change.did) {
        (Some(Detail::NewNote { title }), _) => format!("Took back \"{title}\""),
        (Some(Detail::Renamed { from, .. }), did) => {
            format!("The name is \"{}\" again", name_of(did, from))
        }
        (_, Verb::AddEdge) => "Took back the new edge".into(),
        (_, Verb::RemoveEdge) => "Brought back the edge".into(),
        (_, Verb::EditKind) => format!("\"{title}\" has its old line again"),
        (_, Verb::Edit) => format!("\"{title}\" is as it was"),
        _ => format!("Brought back \"{title}\""),
    }
}

/// Creating has a button of its own, and editing happens in place.
fn actions(model: &Model, node: &Node) -> Vec<NodeAction> {
    let actions = model.actions(node).into_iter();
    let named = actions.filter_map(|action| {
        let (verb, label) = match action.verb {
            Verb::Resume => (ui::Verb::Resume, "Resume"),
            Verb::Sleep => (ui::Verb::Sleep, "Sleep"),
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

fn kinds(model: &Model) -> Vec<EdgeKind> {
    let kinds = model.kinds();
    let looks = model.project.looks(kinds.iter().copied());
    kinds
        .iter()
        .map(|kind| edge_kind(kind, looks.of(kind)))
        .collect()
}

fn edge_kind(name: &str, look: Look) -> EdgeKind {
    EdgeKind {
        name: name.into(),
        label: label(name).into(),
        pattern: pattern(look.line),
        hue: hue(look.color),
    }
}

fn pattern(pattern: Pattern) -> ui::Pattern {
    match pattern {
        Pattern::Solid => ui::Pattern::Solid,
        Pattern::Dashes => ui::Pattern::Dashes,
        Pattern::DashDot => ui::Pattern::DashDot,
        Pattern::ShortDashes => ui::Pattern::ShortDashes,
        Pattern::LongDashes => ui::Pattern::LongDashes,
        Pattern::DenseDots => ui::Pattern::DenseDots,
        Pattern::DashTwoDots => ui::Pattern::DashTwoDots,
        Pattern::Dots => ui::Pattern::Dots,
    }
}

fn hue(hue: Hue) -> ui::Hue {
    match hue {
        Hue::Rose => ui::Hue::Rose,
        Hue::Lavender => ui::Hue::Lavender,
        Hue::Orange => ui::Hue::Orange,
        Hue::Green => ui::Hue::Green,
        Hue::Yellow => ui::Hue::Yellow,
        Hue::Pink => ui::Hue::Pink,
        Hue::Blue => ui::Hue::Blue,
    }
}

fn table(model: &Model, inside: &Inside, map: &layout::Map) -> Option<Table> {
    let node = model.selected().filter(|_| model.table.open)?;
    let looks = model.project.looks([]);
    let rows = table::rows(model);
    let rows = rows.iter().filter_map(|link| {
        let kind = edge_kind(&link.kind, looks.of(&link.kind));
        edge_row(model, inside, map, node, link, kind)
    });
    Some(Table {
        rows: rows.collect(),
        link: new_link(model),
    })
}

fn edge_row(
    model: &Model,
    inside: &Inside,
    map: &layout::Map,
    node: &Node,
    link: &Link,
    kind: EdgeKind,
) -> Option<EdgeRow> {
    let (from, to) = (model.project.get(&link.from)?, model.project.get(&link.to)?);
    let out = from.id == node.id;
    // A card that a collapsed node hides has no line.
    let line = layout::line_of(&model.project, &model.followed, map, link, &node.id);
    let line = line.unwrap_or_default();
    Some(EdgeRow {
        key: table::key_of(link).into(),
        out,
        tip: format!("{} → {}", from.title, to.title).into(),
        other: info(model, inside, if out { to } else { from }),
        line: line.lines.into(),
        arrows: line.arrows.into(),
        kind,
    })
}

fn new_link(model: &Model) -> NewLink {
    let link = &model.table.link;
    let (is_new, look) = table::look(model);
    let kind = link.picked.as_deref().unwrap_or(&link.kind);
    NewLink {
        out: link.way == Way::Out,
        kind: link.kind.clone(),
        node: link.node.clone(),
        look: edge_kind(kind, look),
        // Text that was only typed can still become any kind.
        is_new: is_new && link.picked.is_some(),
        list: link.list.as_ref().map(|list| {
            let picks = table::picks(model);
            List {
                field: list.field,
                offers: offers(model, &picks),
                marked: picks
                    .iter()
                    .position(|pick| Some(pick) == list.marked.as_ref()),
                nothing: table::nothing(model),
            }
        }),
    }
}

fn offers(model: &Model, picks: &[Pick]) -> Vec<Offer> {
    let looks = model.project.looks(model.kinds());
    let titles = Titles::new(model);
    let offer = |pick: &Pick| {
        let offer = Offer {
            key: pick.key().into(),
            ..Default::default()
        };
        match pick {
            Pick::Kind(name) => Offer {
                label: label(name).into(),
                look: edge_kind(name, looks.of(name)),
                has_look: true,
                ..offer
            },
            Pick::Node(id) => {
                let node = model.project.get(id);
                Offer {
                    label: node
                        .map(|node| node.title.as_str().into())
                        .unwrap_or_default(),
                    more: node
                        .map(|node| titles.more(model, node).into())
                        .unwrap_or_default(),
                    node: node.map(|node| kind(node.kind)).unwrap_or_default(),
                    has_node: true,
                    ..offer
                }
            }
            Pick::NewKind(name) => Offer {
                label: format!("Create \"{}\"", label(name)).into(),
                ..offer
            },
            Pick::NewNote(title) => Offer {
                label: format!("Create note \"{title}\"").into(),
                ..offer
            },
        }
    };
    picks.iter().map(offer).collect()
}

/// How many nodes have each title, in any case.
struct Titles(HashMap<String, usize>);

impl Titles {
    fn new(model: &Model) -> Self {
        let nodes = model.project.nodes.iter();
        let counts = nodes.fold(HashMap::new(), |mut counts, node| {
            *counts.entry(node.title.to_lowercase()).or_default() += 1;
            counts
        });
        Self(counts)
    }

    /// What tells a node from others with its title: what it's in, its ID, or both.
    fn more(&self, model: &Model, node: &Node) -> String {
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
struct Inside<'a>(HashMap<&'a str, HashSet<&'a str>>);

impl<'a> Inside<'a> {
    fn new(model: &'a Model, graph: &Graph<'a>) -> Self {
        let nodes = model.project.nodes.iter();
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
    inside: &Inside,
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
        collapsed: model.collapsed.contains(&row.node.id),
        selected: is_clicked,
        also: !is_clicked && model.is_selected(row.node),
        born,
        dim: !born && search::is_dim(model, row.node),
    }
}

fn main_place(model: &Model, rows: &[Row], node: &Node) -> String {
    let mut rows = rows.iter();
    let main = rows.find(|row| row.node.id == node.id && !row.repeated);
    let above = main.and_then(|main| model.project.get(main.key.rsplit('/').nth(1)?));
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

fn map(model: &Model, inside: &Inside, map: layout::Map) -> Map {
    Map {
        width: map.width,
        height: map.height,
        lines: lines(model, &map),
        cards: map
            .cards
            .iter()
            .filter_map(|place| Some(card(model, inside, model.project.get(&place.id)?, place)))
            .collect(),
    }
}

fn card(model: &Model, inside: &Inside, node: &Node, place: &layout::Card) -> Card {
    Card {
        node: info(model, inside, node),
        x: place.x,
        y: place.y,
        leftward: place.leftward,
        inside: inside.of(node).count() as i32,
        collapsed: model.collapsed.contains(&node.id),
        selected: model.is_selected(node),
        dim: search::is_dim(model, node),
    }
}

fn focus(model: &Model, node: &Node) -> Focus {
    if model.is_out_of_reach(node) {
        Focus::Output {
            node: node.id.clone(),
        }
    } else if model.has_terminal(node) {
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
            blocks: text::blocks(text),
            editable: node.kind == Kind::Note,
            about: about(model, node),
        }
    }
}

/// An agent's state and how it can go on, in words, because Focus has no buttons.
fn about(model: &Model, node: &Node) -> String {
    match node.kind {
        Kind::Agent if model.is_summarised(node) => "Writing its summary…".into(),
        Kind::Agent => format!("{}\n{}", asleep(model, node), way_on(model, node)),
        Kind::Note | Kind::Terminal if node.body.is_empty() => "Nothing here yet".into(),
        Kind::Note | Kind::Terminal => String::new(),
    }
}

fn asleep(model: &Model, node: &Node) -> String {
    match missing(model, node) {
        Some(missing) => format!("Asleep. {}", sentence(&missing)),
        None if node.body.is_empty() => "Asleep. It has no summary.".into(),
        None => "Asleep. This is its summary.".into(),
    }
}

fn way_on(model: &Model, node: &Node) -> String {
    let resume = model.action(Verb::Resume, &node.id);
    match resume.and_then(|action| action.refused) {
        Some(why) => sentence(&format!("It can't resume: {why}")),
        None => "Resume is in the … menu, beside its name.".into(),
    }
}

/// A reason from elsewhere can have its full stop already.
fn sentence(text: &str) -> String {
    let is_whole = text.ends_with(['.', '!', '?', '…']);
    format!("{text}{}", if is_whole { "" } else { "." })
}

/// As last told, because without Rex a terminal that ended is still gone.
fn ended(model: &Model, node: &Node) -> bool {
    let has_ended = model.programs.get(&node.id);
    let has_ended = has_ended.is_some_and(|seen| seen.doing == Doing::Ended);
    let mut unopened = model.problems.unopened.iter();
    let has_failed = unopened.any(|unopened| unopened.node == node.id && unopened.is_off);
    // Somebody else has closed it, such as an agent with `stop_node`.
    let is_closed = node.kind == Kind::Terminal && model.shown.as_ref() == Some(&node.id);
    has_ended || (has_failed || is_closed) && !model.is_on(&node.id)
}

fn info(model: &Model, inside: &Inside, node: &Node) -> NodeInfo {
    let doing = model.doing(node);
    NodeInfo {
        id: node.id.as_str().into(),
        kind: kind(node.kind),
        title: node.title.as_str().into(),
        status: match model.is_summarised(node) {
            true => Status::Working,
            false => status(node.kind, doing),
        },
        tip: tip(model, node, doing).into(),
        attention: attention(model, inside, node).into(),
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
        (_, Some(Doing::Working(_) | Doing::Starting)) => Status::Working,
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

/// The status, and below it the question, what it's at, or what the node says.
fn tip(model: &Model, node: &Node, doing: Option<&Doing>) -> String {
    if model.is_summarised(node) {
        return "Working\nWriting its summary".into();
    }
    let status = status_name(node.kind, status(node.kind, doing));
    let more = match doing {
        Some(Doing::NeedsYou(on) | Doing::Working(on)) if !on.is_empty() => on.clone(),
        _ => node.gist(),
    };
    let missing = missing(model, node).unwrap_or_default();
    [status, &missing, &more]
        .into_iter()
        .filter(|line| !line.is_empty())
        .collect::<Vec<_>>()
        .join("\n")
}

/// What a sleeping agent's summary lacks, and why.
fn missing(model: &Model, node: &Node) -> Option<String> {
    let running = model.running(node);
    let is_owed = node.outdated || running.is_some_and(Running::owes_summary);
    if node.kind != Kind::Agent || model.is_on(&node.id) || !is_owed {
        return None;
    }
    let what = match node.body.is_empty() {
        true => "It has no summary",
        false => "Its summary is out of date",
    };
    Some(match running.and_then(|running| running.summary.as_ref()) {
        Some(Summary::Failed(reason) | Summary::Rejected(reason)) => format!("{what}: {reason}"),
        _ => what.into(),
    })
}

fn own_attention(model: &Model, node: &Node) -> &'static str {
    if model.needs_you(node) {
        "Needs you"
    } else {
        ""
    }
}

/// Hidden nodes are counted on the one that hides them.
fn attention(model: &Model, inside: &Inside, node: &Node) -> String {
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
mod tests {
    use super::*;
    use crate::{
        programs::News,
        update::{
            Effect, Message,
            tests::{ask, sample, says, terminal_of},
            update,
        },
    };
    use teia_core::{Edge, Local, Running};

    fn row<'a>(shown: &'a Shown, id: &str) -> &'a NodeInfo {
        let row = shown.rows.iter().find(|row| row.node.id == id);
        &row.unwrap().node
    }

    #[test]
    fn without_rex_a_terminal_shows_its_saved_output_unless_it_is_on_the_screen() {
        let mut model = sample();
        let offline = || Message::News(News::Offline("gone".into()));
        update(&mut model, Message::Open("dev".into()));
        update(&mut model, Message::News(News::Opened("dev".into())));
        update(&mut model, offline());
        assert!(matches!(view(&model).focus, Some(Focus::Terminal { .. })));
        update(&mut model, Message::Deselect);
        update(&mut model, Message::Open("dev".into()));
        let focus = view(&model).focus;
        assert!(matches!(focus, Some(Focus::Output { node }) if node == "dev"));
        update(&mut model, Message::News(News::Online));
        assert!(matches!(view(&model).focus, Some(Focus::Terminal { .. })));
    }

    #[test]
    fn a_terminal_that_somebody_else_closed_can_start_again() {
        let mut model = sample();
        let has_ended = |model: &Model| match view(model).focus {
            Some(Focus::Terminal { ended, .. }) => ended,
            _ => panic!("no terminal"),
        };
        update(&mut model, Message::Open("dev".into()));
        assert!(!has_ended(&model), "it's starting");
        update(&mut model, says([("dev", Doing::Idle)]));
        update(&mut model, Message::News(News::Opened("dev".into())));
        assert!(!has_ended(&model));
        update(&mut model, says([]));
        assert!(has_ended(&model));
    }

    #[test]
    fn nodes_with_one_title_are_told_apart() {
        let mut model = sample();
        let mail = model.project.get("mail").unwrap().clone();
        let source = source(&model, &mail).unwrap().to_owned();
        model.project.nodes.push(Node {
            id: "mail2".into(),
            title: mail.title.to_uppercase(),
            edges: vec![],
            ..mail
        });
        let titles = |model: &Model| {
            let titles = Titles::new(model);
            ["mail", "mail2", "sale"].map(|id| titles.more(model, model.project.get(id).unwrap()))
        };
        assert_eq!(
            titles(&model),
            [source.clone(), "mail2".into(), String::new()]
        );

        // Once they're in the same node, that's not enough.
        let mut nodes = model.project.nodes.iter_mut();
        let above = nodes.find(|node| {
            node.edges
                .iter()
                .any(|edge| edge.to == "mail" && edge.kind == model.followed)
        });
        above.unwrap().edges.push(Edge {
            to: "mail2".into(),
            kind: model.followed.clone(),
        });
        let both = ["mail", "mail2"].map(|id| format!("{source}, {id}"));
        assert_eq!(titles(&model)[..2], both);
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
            ("card", Doing::Working(String::new())),
            ("cart", Doing::Working(String::new())),
            ("mail", Doing::Idle),
            ("pay", Doing::NeedsYou("Which?".into())),
            ("dev", Doing::Working(String::new())),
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
            let mut actions = shown.actions.iter();
            let delete = actions.find(|action| action.label == "Delete");
            delete.unwrap().refused.to_string()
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
        update(&mut model, says([("card", Doing::Working(String::new()))]));
        assert!(refused(&model).starts_with("\"Card provider setup\" is working"));
        update(&mut model, says([("card", Doing::Idle)]));
        assert_eq!(refused(&model), "");
        update(&mut model, Message::News(News::Offline("gone".into())));
        assert!(refused(&model).starts_with("Rex isn't answering"));
    }

    fn menu(model: &Model) -> Vec<(String, String)> {
        let actions = view(model).actions.into_iter();
        actions
            .map(|action| (action.label.into(), action.refused.into()))
            .collect()
    }

    fn change_running(model: &mut Model, id: &str, change: impl FnOnce(&mut Running)) {
        let mut local = model.local.clone();
        change(local.nodes.entry(id.into()).or_default());
        update(model, Message::Local(local));
    }

    fn told(model: &Model, id: &str) -> (Status, String) {
        let shown = view(model);
        let node = row(&shown, id);
        (node.status, node.tip.to_string())
    }

    #[test]
    fn a_menu_has_sleep_or_resume_or_the_reason_against_it() {
        let mut model = sample();
        update(&mut model, Message::Select("mail".into()));
        let pair = |label: &str, refused: &str| (label.to_owned(), refused.to_owned());
        let delete = || pair("Delete", "");
        let elsewhere = pair("Resume", "transcript not on this computer");
        assert_eq!(menu(&model), [elsewhere, delete()]);
        change_running(&mut model, "mail", |mail| {
            mail.claude_session = Some("talk".into());
        });
        let expired = pair("Resume", "transcript expired");
        assert_eq!(menu(&model), [expired, delete()]);
        update(&mut model, Message::Transcripts(["talk".into()].into()));
        assert_eq!(menu(&model), [pair("Resume", ""), delete()]);
        update(&mut model, Message::News(News::Offline("gone".into())));
        assert_eq!(menu(&model)[0], pair("Resume", "Rex isn't running"));
        update(&mut model, Message::News(News::Online));

        change_running(&mut model, "mail", |mail| {
            mail.terminal = Some(terminal_of("mail"));
        });
        update(&mut model, says([("mail", Doing::Idle)]));
        assert_eq!(menu(&model), [pair("Sleep", ""), delete()]);
        let on = "1 shell still running".to_owned();
        update(&mut model, says([("mail", Doing::Working(on))]));
        let why =
            "\"Email receipts\" is working: 1 shell still running. Wait for it, or interrupt it.";
        assert_eq!(menu(&model)[0], pair("Sleep", why));
        update(&mut model, Message::Select("dev".into()));
        assert_eq!(menu(&model), [delete()], "a terminal doesn't sleep");
    }

    #[test]
    fn a_sleeping_agent_says_what_its_summary_lacks() {
        let mut model = sample();
        let (asleep, before) = told(&model, "mail");
        assert_eq!(asleep, Status::Resting);
        let gist = before.strip_prefix("Asleep\n").unwrap().to_owned();
        change_running(&mut model, "mail", |mail| {
            mail.prompted = Some(1);
            mail.summary = Some(Summary::Writing);
        });
        assert_eq!(
            told(&model, "mail"),
            (Status::Working, "Working\nWriting its summary".into())
        );
        assert_eq!(view(&model).working, 1);
        change_running(&mut model, "mail", |mail| {
            mail.summary = Some(Summary::Failed("Not logged in".into()));
        });
        let failed = format!("Asleep\nIts summary is out of date: Not logged in\n{gist}");
        assert_eq!(told(&model, "mail"), (Status::Resting, failed));
        change_running(&mut model, "mail", |mail| mail.summary = None);
        let owed = format!("Asleep\nIts summary is out of date\n{gist}");
        assert_eq!(told(&model, "mail").1, owed);

        // While it's on, that's nothing to say.
        update(&mut model, says([("mail", Doing::Idle)]));
        assert_eq!(told(&model, "mail").1, format!("Idle\n{gist}"));
        update(&mut model, says([("mail", Doing::Starting)]));
        assert_eq!(told(&model, "mail").0, Status::Working);
        assert_eq!(view(&model).working, 0, "it isn't at work yet");
        update(&mut model, says([("mail", Doing::Working("Tests".into()))]));
        assert_eq!(told(&model, "mail").1, "Working\nTests");
    }

    #[test]
    fn enter_tries_again_after_a_failed_start() {
        let mut model = sample();
        update(&mut model, Message::Open("dev".into()));
        let ended = |model: &Model| match view(model).focus {
            Some(Focus::Terminal { ended, .. }) => ended,
            _ => panic!("a terminal is open"),
        };
        assert!(!ended(&model));
        let (node, reason) = ("dev".to_owned(), "no folder".to_owned());
        update(&mut model, Message::News(News::Failed { node, reason }));
        assert!(ended(&model));
        update(&mut model, says([("dev", Doing::Idle)]));
        assert!(!ended(&model), "somebody else has started it");

        // One that only can't be shown is tried again by itself.
        update(&mut model, says([]));
        let (node, reason) = ("dev".to_owned(), "nonsense".to_owned());
        update(&mut model, Message::Unreadable { node, reason });
        assert!(!ended(&model));
    }

    #[test]
    fn without_a_summary_an_agent_says_why() {
        let mut model = sample();
        let mail = |model: &mut Model| {
            let mut nodes = model.project.nodes.iter_mut();
            nodes.find(|node| node.id == "mail").unwrap().body = String::new();
        };
        mail(&mut model);
        let about = |model: &Model| match view(model).focus {
            Some(Focus::Text { about, .. }) => about,
            Some(Focus::Terminal { start: true, .. }) => "a new start".into(),
            _ => "something else".into(),
        };
        let resume = "Resume is in the … menu, beside its name.";
        update(&mut model, Message::Open("mail".into()));
        assert_eq!(about(&model), "a new start");
        update(&mut model, says([("mail", Doing::Idle)]));
        assert_eq!(about(&model), "something else");

        // It goes to sleep, or Rex restarts. Either way it isn't started again.
        change_running(&mut model, "mail", |mail| {
            mail.prompted = Some(1);
            mail.claude_session = Some("talk".into());
            mail.summary = Some(Summary::Writing);
        });
        update(&mut model, Message::Transcripts(["talk".into()].into()));
        update(&mut model, says([]));
        assert_eq!(about(&model), "Writing its summary…");
        change_running(&mut model, "mail", |mail| {
            mail.summary = Some(Summary::Failed("No network".into()));
        });
        assert_eq!(
            about(&model),
            format!("Asleep. It has no summary: No network.\n{resume}")
        );
        let tip = told(&model, "mail").1;
        assert_eq!(tip, "Asleep\nIt has no summary: No network");

        update(&mut model, Message::Select("card".into()));
        update(&mut model, Message::Select("mail".into()));
        assert_eq!(about(&model), "a new start");
        update(&mut model, Message::Transcripts([].into()));
        assert_eq!(
            about(&model),
            "Asleep. It has no summary: No network.\nIt can't resume: transcript expired."
        );
        assert_eq!(menu(&model)[0].1, "transcript expired");
    }

    #[test]
    fn a_summary_says_that_its_agent_is_asleep() {
        let mut model = sample();
        let about = |model: &Model| match view(model).focus {
            Some(Focus::Text { about, .. }) => about,
            _ => panic!("a text is open"),
        };
        update(&mut model, Message::Open("mail".into()));
        assert_eq!(
            about(&model),
            "Asleep. This is its summary.\nIt can't resume: transcript not on this computer."
        );
        change_running(&mut model, "mail", |mail| {
            mail.claude_session = Some("talk".into());
        });
        update(&mut model, Message::Transcripts(["talk".into()].into()));
        assert!(about(&model).ends_with("\nResume is in the … menu, beside its name."));
        update(&mut model, Message::Select("sale".into()));
        assert_eq!(about(&model), "", "a note's text needs no words");
    }

    #[test]
    fn of_a_nodes_rows_only_the_clicked_one_is_selected() {
        let mut model = sample();
        update(&mut model, Message::Follow("groups".into()));
        let marked = |model: &Model| {
            let rows = view(model)
                .rows
                .into_iter()
                .filter(|row| row.node.id == "mail");
            rows.map(|row| (row.key.to_string(), row.selected, row.also))
                .collect::<Vec<_>>()
        };
        let keys: Vec<_> = marked(&model).into_iter().map(|(key, ..)| key).collect();
        let [first, second] = &keys[..] else {
            panic!("it's in two groups: {keys:?}");
        };
        let only = |clicked: &String| {
            let rows = keys.iter();
            rows.map(|key| (key.clone(), key == clicked, key != clicked))
                .collect::<Vec<_>>()
        };
        update(&mut model, Message::Select("mail".into()));
        assert_eq!(marked(&model), only(first));

        let (node, row) = ("mail".to_owned(), second.clone());
        let effects = update(&mut model, Message::SelectRow { node, row });
        assert!(matches!(&effects[..], [Effect::Reveal]), "{effects:?}");
        assert_eq!(marked(&model), only(second));
        update(&mut model, Message::Open("mail".into()));
        assert_eq!(marked(&model), only(second), "it's opened from there");
        update(&mut model, Message::GoToMain("mail".into()));
        assert_eq!(marked(&model), only(first));

        // Its row goes, and with it what the user chose.
        model.selected_row = Some("gone".into());
        assert_eq!(marked(&model), only(first));
        update(&mut model, Message::Deselect);
        assert!(
            marked(&model)
                .iter()
                .all(|(_, selected, also)| !selected && !also)
        );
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
            model.notice = Some(Notice::Lost(vec![Loss::Change(Undoable {
                id: 1,
                by,
                did: Verb::Delete,
                node: "mail".into(),
                title: "Email receipts".into(),
                detail: None,
            })]));
            let toast = view(&model).toast.unwrap();
            assert_eq!((&toast.text[..], toast.can_undo), (text, true));
        }
    }

    #[test]
    fn programs_have_a_status_of_their_kind() {
        let doing = Some(&Doing::Working(String::new()));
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
        assert!(matches!(
            view(&model).focus,
            Some(Focus::Text {
                editable: false,
                ..
            })
        ));
        ask(&mut model, &["mail"]);
        assert!(matches!(
            view(&model).focus,
            Some(Focus::Terminal { ended: false, .. })
        ));
    }
}
