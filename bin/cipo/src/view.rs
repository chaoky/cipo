//! What the window shows, worked out from the model.

use crate::{
    edges,
    edges::Field,
    edges::view::{hue, kinds, pattern, table},
    editing::view::{conflict, editor, name},
    model::Model,
    model::NotOpen,
    model::RenamedKind,
    programs::Doing,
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
    undo::toast,
};
use cipo_core::{
    Graph, Kind, Link, Node, Refusal, Verb,
    layout::{self, Row},
};
use std::{
    collections::{HashMap, HashSet},
    path::PathBuf,
};

pub(crate) struct Shown {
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
}

pub(crate) enum Focus {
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

pub(crate) fn view(model: &Model) -> Shown {
    let nodes = &model.project.nodes;
    let (graph, tree) = (model.graph(), model.tree());
    let search = model.search.as_ref();
    let unsaved = model.typing.problems(&model.project);
    let problems = model.problems.all(&unsaved);
    let inside = Inside::new(model, &tree);
    let on_map = model.archive.then(|| Inside::new(model, &graph));
    let on_map = on_map.as_ref().unwrap_or(&inside);
    let rows = layout::rows(&tree, &model.collapsed);
    let loose = layout::loose_rows(&tree);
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
        in_archive: search.map_or(0, Search::in_archive),
        archive: model.archive,
        read_only: edges::is_read_only(model),
        naming: name(model, &rows, &loose),
        rows: rows
            .iter()
            .map(|row| tree_row(model, &inside, &rows, row, selected))
            .collect(),
        loose: loose
            .iter()
            .map(|row| tree_row(model, &inside, &[], row, selected))
            .collect(),
        table: table(model, on_map, &map),
        renamed: model.renamed.clone(),
        map: self::map(model, on_map, map),
        needing: nodes.iter().filter(|n| model.needs_you(n)).count(),
        working: model.working(),
        max_working: model.project.settings.max_working_agents,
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
    }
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
    named.collect()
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
pub(crate) struct Inside<'a>(HashMap<&'a str, HashSet<&'a str>>);

impl<'a> Inside<'a> {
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
    let has_ended = has_ended.is_some_and(|seen| seen.doing == Doing::Ended);
    let mut unopened = model.problems.unopened.iter();
    let has_failed =
        unopened.any(|unopened| unopened.node == node.id && unopened.why == NotOpen::DidNotStart);
    has_ended || has_failed && !model.is_on(&node.id)
}

pub(crate) fn info(model: &Model, inside: &Inside, node: &Node) -> NodeInfo {
    let doing = model.doing(node);
    NodeInfo {
        id: node.id.as_str().into(),
        kind: kind(node.kind),
        title: node.title.as_str().into(),
        status: status(node.kind, doing),
        tip: tip(node, doing, model.is_archived(node)).into(),
        attention: attention(model, inside, node).into(),
    }
}

pub(crate) fn kind(kind: Kind) -> ui::Kind {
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
fn tip(node: &Node, doing: Option<&Doing>, is_archived: bool) -> String {
    let status = match is_archived {
        true => "Archived",
        false => status_name(node.kind, status(node.kind, doing)),
    };
    let more = match doing {
        Some(Doing::NeedsYou(on) | Doing::Working(on)) if !on.is_empty() => on.clone(),
        _ => node.gist(),
    };
    let lines = [status, &more].into_iter();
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
        programs::News, update::Effect, update::Message, update::tests::ask, update::tests::sample,
        update::tests::says, update::tests::terminal_of, update::update,
    };
    use cipo_core::{Edge, Local, Running};

    fn row<'a>(shown: &'a Shown, id: &str) -> &'a NodeInfo {
        let row = shown.rows.iter().find(|row| row.node.id == id);
        &row.unwrap().node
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
            summary(&["cipo.toml: line 1\n  | max = 3"]),
            "cipo.toml: line 1"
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
    fn a_menu_has_sleep_and_recap_or_resume_or_the_reason_against_it() {
        let mut model = sample();
        update(&mut model, Message::Select("mail".into()));
        let pair = |label: &str, refused: &str| (label.to_owned(), refused.to_owned());
        let archive = || pair("Archive", "");
        let delete = || pair("Delete", "");
        let elsewhere = pair("Resume", "transcript not on this computer");
        assert_eq!(menu(&model), [elsewhere, archive(), delete()]);
        change_running(&mut model, "mail", |mail| {
            mail.claude_session = Some("talk".into());
        });
        let expired = pair("Resume", "transcript expired");
        assert_eq!(menu(&model), [expired, archive(), delete()]);
        update(&mut model, Message::Transcripts(["talk".into()].into()));
        assert_eq!(menu(&model), [pair("Resume", ""), archive(), delete()]);
        update(&mut model, Message::News(News::Offline("gone".into())));
        assert_eq!(menu(&model)[0], pair("Resume", "Rex isn't running"));
        update(&mut model, Message::News(News::Online));

        change_running(&mut model, "mail", |mail| {
            mail.terminal = Some(terminal_of("mail"));
            mail.socket = Some("/tmp/1.sock".into());
        });
        update(&mut model, says([("mail", Doing::Idle)]));
        let recap = || pair("Recap", "");
        assert_eq!(
            menu(&model),
            [pair("Sleep", ""), recap(), archive(), delete()]
        );
        let on = "1 shell still running".to_owned();
        update(&mut model, says([("mail", Doing::Working(on))]));
        let why = "\"Email receipts\" is working: 1 shell still running.";
        assert_eq!(menu(&model)[..2], [pair("Sleep", why), recap()]);
        update(
            &mut model,
            says([("mail", Doing::NeedsYou("Which?".into()))]),
        );
        assert_eq!(menu(&model)[1], recap());
        update(&mut model, says([("mail", Doing::Ended)]));
        assert_eq!(menu(&model), [pair("Sleep", ""), archive(), delete()]);
        update(&mut model, Message::Select("dev".into()));
        assert_eq!(
            menu(&model),
            [archive(), delete()],
            "a terminal doesn't sleep"
        );
    }

    #[test]
    fn a_tip_has_the_status_and_the_gist_or_what_the_agent_is_at() {
        let mut model = sample();
        let (asleep, before) = told(&model, "mail");
        assert_eq!(asleep, Status::Resting);
        let gist = before.strip_prefix("Asleep\n").unwrap().to_owned();
        update(&mut model, says([("mail", Doing::Idle)]));
        assert_eq!(told(&model, "mail").1, format!("Idle\n{gist}"));
        update(&mut model, says([("mail", Doing::Starting)]));
        assert_eq!(told(&model, "mail").0, Status::Working);
        assert_eq!(view(&model).working, 0, "it isn't at work yet");
        update(&mut model, says([("mail", Doing::Working("Tests".into()))]));
        assert_eq!(told(&model, "mail").1, "Working\nTests");
        assert_eq!(view(&model).working, 1);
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
    fn without_a_recap_an_agent_says_that_it_sleeps() {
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
        update(&mut model, Message::Open("mail".into()));
        assert_eq!(about(&model), "a new start");
        update(&mut model, says([("mail", Doing::Idle)]));
        assert_eq!(about(&model), "something else");

        // It goes to sleep, or Rex restarts. Either way it isn't started again.
        change_running(&mut model, "mail", |mail| {
            mail.claude_session = Some("talk".into());
        });
        update(&mut model, Message::Transcripts(["talk".into()].into()));
        update(&mut model, says([]));
        assert_eq!(about(&model), "Asleep.");
        assert_eq!(told(&model, "mail").1, "Asleep");

        update(&mut model, Message::Select("card".into()));
        update(&mut model, Message::Select("mail".into()));
        assert_eq!(about(&model), "a new start");
        update(&mut model, Message::Transcripts([].into()));
        assert_eq!(about(&model), "Can't resume: transcript expired.");
        assert_eq!(menu(&model)[0].1, "transcript expired");
    }

    #[test]
    fn a_recap_stands_alone_unless_its_agent_cannot_resume() {
        let mut model = sample();
        let about = |model: &Model| match view(model).focus {
            Some(Focus::Text { about, .. }) => about,
            _ => panic!("a text is open"),
        };
        update(&mut model, Message::Open("mail".into()));
        assert_eq!(
            about(&model),
            "Can't resume: transcript not on this computer."
        );
        change_running(&mut model, "mail", |mail| {
            mail.claude_session = Some("talk".into());
        });
        update(&mut model, Message::Transcripts(["talk".into()].into()));
        assert_eq!(about(&model), "");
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
    fn a_running_agent_shows_its_terminal_instead_of_its_recap() {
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
