//! The edges table: the selected node's edges, and a last row that adds one. What the user types there is only
//! a wish until they pick something from the list. Nothing here touches the window or the files.

pub(crate) mod view;

use crate::{
    editing::NameProblem, editing::Named, editing::Naming, editing::update::leave_kind,
    model::Model, model::RenamedKind, search, update::Effect,
};
use cipo_core::{
    AppliedChange, Command, Edge, EdgeColor, EdgeDirection, EdgeLinePattern, EdgeStyle, Graph,
    Link, NewEdge, Node, OtherEnd, Project, is_same_kind, label, offers, renamed,
};

pub(crate) struct Table {
    /// Whether the user wants to see it. Without a selected node there's nothing to show.
    pub open: bool,
    pub link: NewLink,
}

/// The row that adds an edge.
pub(crate) struct NewLink {
    pub way: EdgeDirection,
    /// What's typed for the kind.
    pub kind: String,
    /// The kind that was picked: one in use, or a name for a new one.
    pub picked: Option<String>,
    /// The line of a new kind, if the user chose it.
    pub line: Option<EdgeLinePattern>,
    /// What's typed for the other node.
    pub node: String,
    /// The one that was picked, while the edge can't be added yet.
    pub chosen: Option<OtherEnd>,
    pub list: Option<List>,
}

/// What there is to pick from, below or above a field.
pub(crate) struct List {
    pub field: Field,
    /// It shows what goes with the text. Otherwise, it shows everything.
    pub typed: bool,
    /// What Enter picks. By what it is and not by its place, because the list changes with the files.
    pub marked: Option<Pick>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Field {
    Kind,
    Node,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) enum Pick {
    Kind(String),
    NewKind(String),
    Node(String),
    NewNote(String),
}

pub enum TableMessage {
    /// Shows or hides it, and leaves the keyboard where it is.
    Toggle,
    /// Shows it with the cursor in the last row.
    Enter,
    Close,
    KindTyped(String),
    NodeTyped(String),
    /// Everything for a field.
    OpenList(Field),
    /// With the arrow keys, by so many.
    Move(i32),
    /// The item with this key, or the marked one.
    Choose(Option<String>),
    CloseList,
    /// The keyboard has left this field.
    Left(Field),
    /// Turns the new edge round.
    Flip,
    /// The line for the new kind.
    ChooseLine(EdgeLinePattern),
    /// Another line for a kind in use.
    Restyle {
        kind: String,
        line: EdgeLinePattern,
    },
    /// Another colour for a kind in use, from the table or the settings.
    Recolor {
        kind: String,
        color: EdgeColor,
    },
    /// Removes the edge of the row with this key.
    Remove(String),
    /// Edits the name of a kind in the row with this key.
    Rename(String),
}

impl TableMessage {
    pub fn ends_typing(&self) -> bool {
        matches!(
            self,
            Self::Enter
                | Self::Restyle { .. }
                | Self::Recolor { .. }
                | Self::Remove(_)
                | Self::Rename(_)
        )
    }

    /// The user goes on, so what went wrong before is read.
    pub fn is_next_step(&self) -> bool {
        !matches!(
            self,
            Self::Left(_) | Self::CloseList | Self::Toggle | Self::Close
        )
    }
}

impl TableMessage {
    /// A click on a row saves the name that's being typed first. So the row had the old one.
    pub fn with_new_name(self, renamed: Option<&RenamedKind>) -> Self {
        let Some(RenamedKind { from, to }) = renamed else {
            return self;
        };
        let now = |kind: String| if kind == *from { to.clone() } else { kind };
        let row = |key: String| match link_of(&key) {
            Some(link) => key_of(&Link {
                kind: now(link.kind),
                ..link
            }),
            None => key,
        };
        match self {
            Self::Restyle { kind, line } => Self::Restyle {
                kind: now(kind),
                line,
            },
            Self::Recolor { kind, color } => Self::Recolor {
                kind: now(kind),
                color,
            },
            Self::Remove(key) => Self::Remove(row(key)),
            Self::Rename(key) => Self::Rename(row(key)),
            other => other,
        }
    }
}

impl NewLink {
    fn new(followed: &str) -> Self {
        Self {
            way: EdgeDirection::Out,
            kind: label(followed),
            picked: Some(followed.into()),
            line: None,
            node: String::new(),
            chosen: None,
            list: None,
        }
    }
}

impl Table {
    pub(crate) fn new(followed: &str) -> Self {
        Self {
            open: false,
            link: NewLink::new(followed),
        }
    }
}

pub(crate) fn update(model: &mut Model, message: TableMessage) -> Vec<Effect> {
    match message {
        TableMessage::Toggle if model.table.open => return close(model),
        TableMessage::Toggle => open(model),
        TableMessage::Enter => return enter(model),
        TableMessage::Close => return close(model),
        TableMessage::KindTyped(text) => {
            let picked = find_kind(model, &text);
            let link = &mut model.table.link;
            (link.kind, link.picked) = (text, picked);
            list_typed(model, Field::Kind);
        }
        TableMessage::NodeTyped(text) => {
            let link = &mut model.table.link;
            (link.node, link.chosen) = (text, None);
            list_typed(model, Field::Node);
        }
        TableMessage::OpenList(field) => list_all(model, field),
        TableMessage::Move(by) => mark(model, by),
        TableMessage::Choose(key) => return choose(model, key),
        TableMessage::CloseList => model.table.link.list = None,
        TableMessage::Left(field) => {
            model.table.link.list.take_if(|list| list.field == field);
        }
        TableMessage::Flip => flip(model),
        TableMessage::ChooseLine(line) => model.table.link.line = Some(line),
        TableMessage::Restyle { kind, line } => {
            let (name, line, color) = (None, Some(line), None);
            let edit = Command::EditKind {
                kind,
                name,
                line,
                color,
            };
            return vec![Effect::Apply(edit)];
        }
        TableMessage::Recolor { kind, color } => {
            let (name, line, color) = (None, None, Some(color));
            let edit = Command::EditKind {
                kind,
                name,
                line,
                color,
            };
            return vec![Effect::Apply(edit)];
        }
        TableMessage::Remove(key) => {
            let remove = link_of(&key).map(Command::RemoveEdge);
            return remove.map(Effect::Apply).into_iter().collect();
        }
        TableMessage::Rename(key) => rename(model, &key),
    }
    vec![]
}

fn open(model: &mut Model) {
    model.table.open = true;
    reset(model);
}

/// Nothing changes about an archived node.
pub(crate) fn is_read_only(model: &Model) -> bool {
    model.selected().is_some_and(|node| model.is_archived(node))
}

/// Also when it's open already, for the keyboard.
pub(crate) fn enter(model: &mut Model) -> Vec<Effect> {
    if model.selected.is_none() {
        return vec![];
    }
    let was_open = model.table.open;
    if !was_open {
        open(model);
    }
    if is_read_only(model) {
        return match rows(model).first().map(key_of) {
            Some(first) => vec![Effect::FocusOther(first)],
            // Nothing in it takes the keyboard, so the same keys have to close it from outside.
            None if was_open => close(model),
            None => vec![],
        };
    }
    vec![Effect::FocusField(Field::Node)]
}

/// A name that's being typed in one of its rows is saved, or its reason shown.
fn close(model: &mut Model) -> Vec<Effect> {
    model.table.open = false;
    model.table.link.list = None;
    leave_kind(model)
}

/// The new edge starts anew, with the kind that's followed.
pub(crate) fn reset(model: &mut Model) {
    model.table.link = NewLink::new(&model.followed);
}

/// The kind that the user means: the followed one is there too when its last edge is gone.
fn find_kind(model: &Model, typed: &str) -> Option<String> {
    let known = model.project.find_kind(typed);
    let followed = Some(&model.followed[..]).filter(|kind| is_same_kind(kind, typed.trim()));
    known.or(followed).map(Into::into)
}

/// Whether the picked kind has no edges yet, and with which look it will start.
pub(crate) fn look(model: &Model) -> (bool, EdgeStyle) {
    let link = &model.table.link;
    let kind = link.picked.as_deref().unwrap_or(&link.kind);
    let is_new = model.project.find_kind(kind).is_none();
    let look = model.project.looks([kind]).of(kind);
    let line = link.line.filter(|_| is_new).unwrap_or(look.line);
    (is_new, EdgeStyle { line, ..look })
}

// Lists.

fn list_typed(model: &mut Model, field: Field) {
    model.table.link.list = Some(List {
        field,
        typed: true,
        marked: None,
    });
    mark_first(model);
}

fn list_all(model: &mut Model, field: Field) {
    model.table.link.list = Some(List {
        field,
        typed: false,
        marked: None,
    });
}

/// What goes best with the text. Without a text, Enter alone does nothing.
fn mark_first(model: &mut Model) {
    let link = &model.table.link;
    let Some(list) = &link.list else { return };
    let text = match list.field {
        Field::Kind => &link.kind,
        Field::Node => &link.node,
    };
    let wanted = list.typed && !text.trim().is_empty();
    let first = picks(model).into_iter().next().filter(|_| wanted);
    if let Some(list) = &mut model.table.link.list {
        list.marked = first;
    }
}

fn mark(model: &mut Model, by: i32) {
    let picks = picks(model);
    let count = picks.len() as i32;
    let Some(list) = &mut model.table.link.list else {
        return;
    };
    let now = picks
        .iter()
        .position(|pick| Some(pick) == list.marked.as_ref());
    let next = match now {
        Some(at) => at as i32 + by,
        None if by > 0 => 0,
        None => -1,
    };
    list.marked = (count > 0).then(|| picks[next.rem_euclid(count) as usize].clone());
}

fn flip(model: &mut Model) {
    let link = &mut model.table.link;
    link.way = match link.way {
        EdgeDirection::Out => EdgeDirection::In,
        EdgeDirection::In => EdgeDirection::Out,
    };
    mark_first(model);
}

/// What the open list holds, best first.
pub(crate) fn picks(model: &Model) -> Vec<Pick> {
    let link = &model.table.link;
    match &link.list {
        Some(List {
            field: Field::Kind,
            typed,
            ..
        }) => kinds(model, if *typed { link.kind.trim() } else { "" }),
        Some(List { typed, .. }) => nodes(model, if *typed { link.node.trim() } else { "" }),
        None => vec![],
    }
}

fn kinds(model: &Model, text: &str) -> Vec<Pick> {
    let known = model
        .kinds()
        .into_iter()
        .filter(|kind| contains(kind, text));
    let mut known: Vec<_> = known.collect();
    known.sort_by_key(|kind| !is_same_kind(kind, text));
    let is_new = !text.is_empty() && find_kind(model, text).is_none();
    let new = is_new.then(|| Pick::NewKind(text.into()));
    let known = known.into_iter().map(|kind| Pick::Kind(kind.into()));
    known.chain(new).collect()
}

fn nodes(model: &Model, text: &str) -> Vec<Pick> {
    let mut nodes = free_nodes(model);
    nodes.retain(|node| contains(&node.title, text));
    nodes.sort_by_key(|node| !is_same_kind(&node.title, text));
    let is_new = !text.is_empty() && titled(model, text).is_none();
    let new = is_new.then(|| Pick::NewNote(text.into()));
    let nodes = nodes.into_iter().map(|node| Pick::Node(node.id.clone()));
    nodes.chain(new).collect()
}

/// Those that the new edge could go to.
fn free_nodes(model: &Model) -> Vec<&Node> {
    let Some(node) = &model.selected else {
        return vec![];
    };
    let link = &model.table.link;
    offers(
        &model.project,
        &model.followed,
        node,
        link.way,
        link.picked.as_deref(),
    )
}

fn titled<'a>(model: &'a Model, title: &str) -> Option<&'a Node> {
    let mut nodes = model.project.nodes.iter();
    nodes.find(|node| is_same_kind(&node.title, title))
}

fn contains(name: &str, text: &str) -> bool {
    name.to_lowercase().contains(&text.to_lowercase())
}

/// Why the list is empty.
pub(crate) fn nothing(model: &Model) -> String {
    let text = model.table.link.node.trim();
    match titled(model, text) {
        Some(node) if model.is_selected(node) => "That's this node".into(),
        Some(_) => "Already has this edge".into(),
        None => "No matches".into(),
    }
}

impl Pick {
    /// Says which one it is, whatever its place in the list.
    pub(crate) fn key(&self) -> String {
        match self {
            Self::Kind(name) => format!("kind {name}"),
            Self::NewKind(name) => format!("new kind {name}"),
            Self::Node(id) => format!("node {id}"),
            Self::NewNote(title) => format!("new note {title}"),
        }
    }
}

// Adding.

/// An item that's no longer in the list isn't picked.
fn choose(model: &mut Model, key: Option<String>) -> Vec<Effect> {
    let picks = picks(model);
    let marked = model
        .table
        .link
        .list
        .as_ref()
        .and_then(|list| list.marked.as_ref());
    let pick = match &key {
        Some(key) => picks.iter().find(|pick| pick.key() == *key),
        None => picks.iter().find(|pick| Some(*pick) == marked),
    };
    let is_closed = model.table.link.list.is_none();
    match pick.cloned() {
        Some(Pick::Kind(name) | Pick::NewKind(name)) => pick_kind(model, name),
        Some(Pick::Node(id)) => pick_node(model, OtherEnd::Node(id)),
        Some(Pick::NewNote(title)) => pick_node(model, OtherEnd::NewNote(title)),
        // Once more, after it was refused.
        None if is_closed && key.is_none() => add(model),
        None => vec![],
    }
}

fn pick_kind(model: &mut Model, name: String) -> Vec<Effect> {
    let link = &mut model.table.link;
    if link.picked.as_ref() != Some(&name) {
        link.line = None;
    }
    link.kind = label(&name);
    link.picked = Some(name);
    link.list = None;
    if link.chosen.is_some() {
        return add(model)
            .into_iter()
            .chain([Effect::FocusField(Field::Node)])
            .collect();
    }
    list_all(model, Field::Node);
    vec![Effect::FocusField(Field::Node)]
}

fn pick_node(model: &mut Model, other: OtherEnd) -> Vec<Effect> {
    let title = match &other {
        OtherEnd::Node(id) => model.project.get(id).map(|node| node.title.clone()),
        OtherEnd::NewNote(title) => Some(title.clone()),
    };
    let link = &mut model.table.link;
    link.node = title.unwrap_or_default();
    link.chosen = Some(other);
    link.list = None;
    add(model)
}

/// Text that was only typed is no kind yet, so the user picks one first.
fn add(model: &mut Model) -> Vec<Effect> {
    let link = &model.table.link;
    let (Some(node), Some(other)) = (&model.selected, &link.chosen) else {
        return vec![];
    };
    let Some(kind) = link.picked.clone() else {
        list_typed(model, Field::Kind);
        return vec![Effect::FocusField(Field::Kind)];
    };
    let (is_new, look) = look(model);
    vec![Effect::Apply(Command::AddEdge(NewEdge {
        node: node.clone(),
        way: link.way,
        other: other.clone(),
        kind,
        line: is_new.then_some(look.line),
    }))]
}

/// The row is ready for the next one, and the new edge shows in the table and in the tree.
pub(crate) fn added(model: &mut Model, before: &Project) -> Vec<Effect> {
    let link = &mut model.table.link;
    link.node.clear();
    (link.chosen, link.list, link.line) = (None, None, None);
    let known = link
        .picked
        .as_ref()
        .and_then(|kind| model.project.find_kind(kind));
    if let Some(known) = known {
        link.picked = Some(known.into());
    }
    let Some(new) = new_link(before, &model.project) else {
        return vec![];
    };
    let show = Effect::ShowEdge(key_of(&new));
    if new.kind != model.followed {
        return vec![show];
    }
    let graph = Graph::new(&model.project, &model.followed);
    let way = graph
        .way_to(&new.from, &Default::default())
        .unwrap_or_default();
    let way: Vec<_> = way.into_iter().map(|node| node.id.clone()).collect();
    for id in way {
        model.collapsed.remove(&id);
        search::toggled(model, &id);
    }
    model.born = Some(new);
    vec![show, Effect::SettleSoon]
}

fn new_link(before: &Project, after: &Project) -> Option<Link> {
    let old: Vec<_> = links(before).collect();
    links(after).find(|link| !old.contains(link))
}

fn links(project: &Project) -> impl Iterator<Item = Link> {
    let nodes = project.nodes.iter();
    nodes.flat_map(|node| node.edges.iter().map(|edge| link(node, edge)))
}

fn link(from: &Node, edge: &Edge) -> Link {
    Link {
        from: from.id.clone(),
        to: edge.to.clone(),
        kind: edge.kind.clone(),
    }
}

// Rows.

/// The selected node's edges: first those that go out from it, in the order of its file, and then those that
/// come in, by title. One that leads nowhere is there too, so the user can remove it. One between an archived node
/// and another only shows in the archive.
pub(crate) fn rows(model: &Model) -> Vec<Link> {
    let Some(node) = model.selected().filter(|_| model.table.open) else {
        return vec![];
    };
    let edges = node.edges.iter().enumerate();
    let once = edges.filter(|(at, edge)| !node.edges[..*at].contains(edge));
    let project = &model.project;
    let is_told = |id: &str| project.node(id).is_none() && project.flaw(id).is_some();
    let is_shown = |other: &str| is_read_only(model) || project.archived(other).is_none();
    let out = once.filter(|(_, edge)| !is_told(&edge.to) && is_shown(&edge.to));
    let out = out.map(|(_, edge)| link(node, edge));
    let into = project.incoming(&node.id);
    let into = into.filter(|(source, _)| is_shown(&source.id));
    out.chain(into.map(|(source, edge)| link(source, edge)))
        .collect()
}

/// A row is about one edge, wherever it is in the table. The kind is last, because it can hold any letter.
pub(crate) fn key_of(link: &Link) -> String {
    format!("{}\n{}\n{}", link.from, link.to, link.kind)
}

pub(crate) fn link_of(key: &str) -> Option<Link> {
    let mut parts = key.splitn(3, '\n').map(str::to_owned);
    Some(Link {
        from: parts.next()?,
        to: parts.next()?,
        kind: parts.next()?,
    })
}

/// The row that takes the place of one that was just removed. Without any, the field for the next edge.
pub(crate) fn removed(model: &Model, done: &AppliedChange) -> Vec<Effect> {
    let now: Vec<_> = links(&done.loaded.project).collect();
    let Some(gone) = links(&done.before).find(|link| !now.contains(link)) else {
        return vec![];
    };
    let rows = rows(model);
    let after = rows.iter().skip_while(|row| **row != gone).nth(1);
    vec![Effect::GoOn {
        gone: key_of(&gone),
        next: after.map(key_of),
    }]
}

fn rename(model: &mut Model, key: &str) {
    let link = link_of(key).filter(|link| rows(model).contains(link));
    if let (Some(link), None) = (link, &model.typing.naming) {
        model.typing.naming = Some(Naming::kind_at(link));
    }
}

/// Takes in how the project is now. What the user chose stays, or goes if it's gone.
pub(crate) fn follow(model: &mut Model, before: &Project) {
    let project = &model.project;
    let link = &mut model.table.link;
    let new_name = |kind: &String| renamed(before, project, kind);
    if let Some(name) = link.picked.as_ref().and_then(new_name) {
        if link
            .picked
            .as_deref()
            .is_some_and(|old| link.kind == label(old))
        {
            link.kind = label(&name);
        }
        link.picked = Some(name);
    }
    link.chosen.take_if(|chosen| match chosen {
        OtherEnd::Node(id) => project.get(id).is_none(),
        OtherEnd::NewNote(_) => false,
    });
    let has = |link: &Link| links(project).any(|other| other == *link);
    model.born.take_if(|born| !has(born));
}

/// A name that waits for Enter, because somebody else has renamed the kind, has nowhere to wait once its row is
/// out of sight. Gives the reason that it's lost.
pub(crate) fn drop_renamed(model: &mut Model) -> Option<String> {
    let link = model.typing.named_kind()?.clone();
    if rows(model).contains(&link) {
        return None;
    }
    let naming = &mut model.typing.naming;
    let lost = naming.take_if(|naming| matches!(naming.problem, Some(NameProblem::Renamed)))?;
    let now = label(&link.kind);
    Some(format!(
        "\"{}\" isn't renamed: it's now called \"{now}\".",
        lost.was
    ))
}

/// The row whose kind is being renamed can go, with an edge that somebody else removed. Then another row of
/// that kind gets the field. If there's none, gives the name that's lost.
pub(crate) fn keep_name(model: &mut Model) -> Option<String> {
    let named = model.typing.named_kind()?;
    let rows = rows(model);
    if rows.contains(named) {
        return None;
    }
    let other = rows.into_iter().find(|row| row.kind == named.kind);
    let naming = model.typing.naming.take()?;
    let Some(other) = other else {
        return Some(naming.was);
    };
    model.typing.naming = Some(Naming {
        what: Named::Kind(other),
        ..naming
    });
    None
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{update::Failed, update::Message, update::tests::sample, update::update};
    use cipo_core::{LoadedProject, LocalRunningState, Verb};

    fn open_at(id: &str) -> Model {
        let mut model = sample();
        update(&mut model, Message::Select(id.into()));
        send(&mut model, TableMessage::Enter);
        model
    }

    fn send(model: &mut Model, message: TableMessage) -> Vec<Effect> {
        update(model, Message::Table(message))
    }

    fn titles(model: &Model) -> Vec<String> {
        let title = |pick: &Pick| match pick {
            Pick::Node(id) => model.project.get(id).unwrap().title.clone(),
            other => other.key(),
        };
        picks(model).iter().map(title).collect()
    }

    fn loaded(project: Project) -> LoadedProject {
        LoadedProject {
            project,
            local: LocalRunningState::default(),
            undo: vec![],
            at: 0,
        }
    }

    /// As the files would be after it.
    fn with_edge(model: &Model, from: &str, to: &str, kind: &str) -> Project {
        let mut project = model.project.clone();
        let node = project
            .nodes
            .iter_mut()
            .find(|node| node.id == from)
            .unwrap();
        let (to, kind) = (to.into(), kind.into());
        node.edges.push(Edge { to, kind });
        project
    }

    fn renamed_everywhere(project: &Project, from: &str, to: &str) -> Project {
        let mut project = project.clone();
        let edges = project.nodes.iter_mut().flat_map(|node| &mut node.edges);
        edges
            .filter(|edge| edge.kind == from)
            .for_each(|edge| edge.kind = to.into());
        project
    }

    fn apply(model: &mut Model, verb: Verb, project: Project) -> Vec<Effect> {
        let done = AppliedChange {
            loaded: loaded(project),
            verb,
            node: model.selected.clone().unwrap(),
            effects: vec![],
            before: model.project.clone(),
            warning: None,
        };
        update(model, Message::Applied(Ok(done)))
    }

    #[test]
    fn an_exact_title_comes_first_and_everything_is_listed_without_a_mark() {
        let mut model = open_at("money");
        send(&mut model, TableMessage::OpenList(Field::Node));
        assert_eq!(titles(&model).len(), model.project.nodes.len() - 1);
        assert_eq!(model.table.link.list.as_ref().unwrap().marked, None);
        let hours = model
            .project
            .nodes
            .iter_mut()
            .find(|node| node.id == "hours");
        hours.unwrap().title = "Stock".into();
        send(&mut model, TableMessage::NodeTyped("stock".into()));
        assert_eq!(titles(&model), ["Stock", "Stock sync"]);
        let marked = &model.table.link.list.as_ref().unwrap().marked;
        assert_eq!(*marked, Some(Pick::Node("hours".into())));
    }

    #[test]
    fn a_list_without_matches_says_why() {
        let mut model = open_at("root");
        for (text, why) in [
            ("Checkout", "Already has this edge"),
            ("Bike shop site", "That's this node"),
        ] {
            send(&mut model, TableMessage::NodeTyped(text.into()));
            assert!(titles(&model).is_empty());
            assert_eq!(nothing(&model), why);
        }
        // The other way round, there's no such edge yet.
        send(&mut model, TableMessage::NodeTyped("Checkout".into()));
        send(&mut model, TableMessage::Flip);
        assert_eq!(titles(&model), ["Checkout"]);
        let effects = send(&mut model, TableMessage::Choose(None));
        let [Effect::Apply(Command::AddEdge(edge))] = &effects[..] else {
            panic!("{effects:?}");
        };
        assert_eq!((edge.node.as_str(), edge.way), ("root", EdgeDirection::In));
        assert_eq!(edge.other, OtherEnd::Node("pay".into()));
    }

    #[test]
    fn after_an_add_only_the_node_field_is_empty_and_after_a_refusal_nothing_is() {
        let mut model = open_at("pay");
        send(&mut model, TableMessage::KindTyped("DEPENDS ON".into()));
        send(&mut model, TableMessage::Choose(None));
        send(&mut model, TableMessage::Flip);
        send(&mut model, TableMessage::NodeTyped("Holiday sale".into()));
        send(&mut model, TableMessage::Choose(None));

        let failed = Failed::Broken("No room left".into());
        update(&mut model, Message::Applied(Err(failed)));
        assert_eq!(model.table.link.node, "Holiday sale");
        assert!(model.table.link.chosen.is_some());

        let after = with_edge(&model, "sale", "pay", "depends on");
        apply(&mut model, Verb::AddEdge, after);
        let link = &model.table.link;
        assert_eq!((link.node.as_str(), link.kind.as_str()), ("", "Depends on"));
        assert_eq!((link.way, link.chosen.clone()), (EdgeDirection::In, None));
        assert_eq!(model.born, None, "the tree follows another kind");
    }

    #[test]
    fn a_new_edge_of_the_followed_kind_shows_in_the_tree() {
        let mut model = open_at("card");
        model
            .collapsed
            .extend(["root".into(), "pay".into(), "card".into()]);
        let after = with_edge(&model, "card", "codes", "branches");
        let effects = apply(&mut model, Verb::AddEdge, after);
        assert!(
            effects
                .iter()
                .any(|effect| matches!(effect, Effect::SettleSoon))
        );
        for id in ["root", "pay", "card"] {
            assert!(!model.collapsed.contains(id), "{id}");
        }
        let shown = crate::view::view(&model);
        let born: Vec<_> = shown.rows.iter().filter(|row| row.born).collect();
        assert_eq!(born.len(), 1);
        assert_eq!(born[0].node.id, "codes");
        update(&mut model, Message::Settled);
        assert!(crate::view::view(&model).rows.iter().all(|row| !row.born));
    }

    #[test]
    fn the_new_edge_starts_anew_for_another_node_or_followed_kind() {
        let mut model = open_at("pay");
        let type_both = |model: &mut Model| {
            send(model, TableMessage::KindTyped("Blocks".into()));
            send(model, TableMessage::NodeTyped("dep".into()));
        };
        type_both(&mut model);
        update(&mut model, Message::Select("pay".into()));
        assert_eq!(model.table.link.node, "dep", "it's the same node");
        update(&mut model, Message::Select("card".into()));
        assert_eq!(
            (&model.table.link.kind[..], &model.table.link.node[..]),
            ("Branches", "")
        );
        type_both(&mut model);
        update(&mut model, Message::Follow("groups".into()));
        assert_eq!(
            (&model.table.link.kind[..], &model.table.link.node[..]),
            ("Groups", "")
        );
    }

    #[test]
    fn a_kind_that_claude_renames_stays_followed_and_picked() {
        let mut model = open_at("pay");
        send(&mut model, TableMessage::NodeTyped("dep".into()));
        let before = model.project.clone();
        let after = renamed_everywhere(&before, "branches", "holds");
        update(&mut model, Message::Loaded(Ok(loaded(after))));
        assert_eq!(model.followed, "holds");
        assert_eq!(model.table.link.picked.as_deref(), Some("holds"));
        assert_eq!(
            (&model.table.link.kind[..], &model.table.link.node[..]),
            ("Holds", "dep")
        );
        update(&mut model, Message::Loaded(Ok(loaded(before))));
        assert_eq!(model.followed, "branches");
    }

    #[test]
    fn a_new_name_is_dropped_with_a_reason_when_its_kind_is_gone_from_the_table() {
        let mut model = open_at("sale");
        let key = key_of(&rows(&model)[0]);
        send(&mut model, TableMessage::Rename(key));
        assert!(model.typing.named_kind().is_some());
        let mut after = model.project.clone();
        let sale = after
            .nodes
            .iter_mut()
            .find(|node| node.id == "sale")
            .unwrap();
        sale.edges.clear();
        update(&mut model, Message::Loaded(Ok(loaded(after))));
        assert!(model.typing.naming.is_none());
        let refused = model.problems.refused.as_deref().unwrap();
        assert!(
            refused.starts_with("\"Groups\" isn't renamed: "),
            "{refused}"
        );
    }
}
