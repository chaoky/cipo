//! What each message changes. Nothing here touches the window, the files or Rex.

use crate::{
    model::notice,
    model::search,
    model::table::{self, Field, TableMessage},
    model::typing::{KindName, Leave, Naming, NewName, Save, TextProblem},
    model::{Closing, LostName, Model, NotOpen, RenamedKind, Unopened, mistakes},
    programs::News,
    view::text,
};
use cipo_core::{
    Collapsed, Command, Done, Edit, Effect as Outside, Flaw, Graph, Kind, Loaded, Local, NewNode,
    Node, Programs, Project, Refusal, Source, Terminal, Undoable, Verb, layout, renamed,
};
use std::{collections::BTreeSet, fmt, mem};

pub enum Message {
    Select(String),
    /// Selects a node by one of its rows in the tree.
    SelectRow {
        node: String,
        row: String,
    },
    Deselect,
    /// Selects a node and shows it at full size.
    Open(String),
    /// Hides or shows what's inside a node.
    Toggle(String),
    SwitchView,
    /// Swaps the tree for the archive, or back.
    ToggleArchive,
    /// Goes to the next node that needs the user.
    NextNeeding,
    /// Looks for this text in every node.
    Search(String),
    /// Goes to the next node with that text, or to the one before.
    NextMatch {
        back: bool,
    },
    ClearSearch,
    Create {
        kind: Kind,
        /// The node whose edge leads to it, of the kind that's followed. A node can do without.
        from: Option<String>,
    },
    /// Does something with a node, from its menu.
    Do {
        verb: Verb,
        node: String,
    },
    /// Takes back what the toast is about, whoever did it. Without a toast, shows one about the latest change.
    Undo,
    /// The toast has been there for long enough.
    HideNotice,
    /// Something in the table of the selected node's edges.
    Table(TableMessage),
    /// The new edge has shown for long enough in the tree.
    Settled,
    /// The files have been like this for a moment, so nobody is saving them now.
    FilesSettled,
    /// Goes to the row of a node that has what's inside it.
    GoToMain(String),
    /// Goes to the node that a link in a text names.
    GoTo(String),
    /// Shows another kind of edge in the tree and on the map.
    Follow(String),
    /// Edits a node's name in the row with this key, or in the bar.
    Rename {
        node: String,
        row: Option<String>,
    },
    NameTyped(String),
    /// With Enter.
    NameDone,
    NameCancelled,
    /// The keyboard went from the name to the text.
    NameLeft,
    /// Edits the text of the selected note, from a place in it or its end.
    EditText(Option<Place>),
    TextTyped(String),
    TextDone,
    /// The user turns to something else, so what they typed is saved.
    StopTyping,
    /// Some time has passed since the user typed.
    Save,
    /// Saves the text that was typed in the note with this ID, whatever happened to its file.
    KeepMine(String),
    /// Gives it up.
    UseTheirs(String),
    /// Ticks the task on this line of the selected note, or unticks it.
    Tick(usize),
    /// The user closes the window.
    Closing,
    /// The project's files were read again.
    Loaded(Result<Loaded, String>),
    /// What only this computer knows was read again.
    Local(Local),
    /// The conversations that Claude Code still has.
    Transcripts(BTreeSet<String>),
    /// What became of a command.
    Applied(Result<Done, Failed>),
    /// What became of taking back this change.
    Undone(Undoable, Result<Done, Failed>),
    /// What became of something that was typed.
    Saved(Save, Result<Done, Failed>),
    News(News),
    /// What Rex sends for a node's terminal can't be shown.
    Unreadable {
        node: String,
        reason: String,
    },
}

/// Where the user clicked in a text.
pub struct Place {
    /// The lines of the block they clicked.
    pub line: usize,
    pub lines: usize,
    /// How far down in the block, from 0 to 1.
    pub share: f32,
}

pub enum Failed {
    /// The rules say no, and nothing changed.
    Refused(Refusal),
    /// The files can't be read or written.
    Broken(String),
}

/// What's left to do outside the model, in this order.
#[derive(Debug)]
pub(crate) enum Effect {
    Apply(Command),
    /// The same, for what depends on these programs.
    ApplyKnowing(Command, Programs),
    /// Ask what the programs of these nodes are doing, and then do this.
    LookFirst {
        command: Command,
        nodes: Vec<String>,
    },
    /// Take back this change.
    Undo(Undoable),
    /// Hide the toast in a moment, counted from now.
    HideNoticeSoon,
    /// Save what was typed. The answer is `Message::Saved`.
    Save(Save),
    /// Save the texts in a moment, unless that's planned already.
    SaveSoon,
    /// Try again later, unless something is saved sooner.
    SaveLater,
    /// End the program of a node that was deleted or archived.
    Close(Terminal),
    /// Start the program of the node with this ID, without opening it.
    Start(String),
    /// End it.
    Sleep(String),
    /// Ask its agent to write a recap.
    Recap(String),
    /// Bring the selected node into view on the map.
    Reveal,
    /// Bring its row into view in the tree.
    RevealRow,
    /// Undo has brought the selected node back. It gets the keyboard, unless the user is typing somewhere.
    HandToRestored,
    /// Bring the node with this ID into view in the tree and on the map, for a search.
    ShowMatch(String),
    /// The search is over, and the tree and the map go back to where they were.
    GoBack,
    /// It's over, but they stay where they are, with this node in view.
    StayAt(Option<String>),
    /// Bring the tree row with this key into view.
    ShowRow(String),
    /// Give the keyboard to a field for a new edge.
    FocusField(Field),
    /// Give it to the kind in the row with this key.
    FocusKind(String),
    /// Give it to the other node in the row with this key.
    FocusOther(String),
    /// Bring the row with this key into view.
    ShowEdge(String),
    /// The row with the first key is gone. If it had the keyboard, the next one gets it, or the field for a new
    /// edge.
    GoOn {
        gone: String,
        next: Option<String>,
    },
    /// Stop marking the new edge in a moment, counted from now.
    SettleSoon,
    /// Send `Message::FilesSettled` in a moment, counted from now.
    FilesSettleSoon,
}

pub(crate) fn update(model: &mut Model, message: Message) -> Vec<Effect> {
    if message.is_next_step() {
        model.problems.go_on();
        model.closing = Closing::No;
    }
    let renamed = model.renamed.take();
    let message = match message {
        Message::Table(message) => Message::Table(message.with_new_name(renamed.as_ref())),
        other => other,
    };
    let effects = take(model, message);
    end_opening(model);
    if let Some(reason) = table::drop_renamed(model) {
        model.problems.lost_name = Some(LostName::Left(reason));
    }
    effects
}

fn take(model: &mut Model, message: Message) -> Vec<Effect> {
    match message {
        Message::Select(id) => return select(model, &id),
        Message::SelectRow { node, row } => return select_row(model, &node, row),
        Message::Deselect => deselect(model),
        Message::Open(id) => {
            let effects = select(model, &id);
            model.focus = model.selected.is_some();
            open(model);
            return effects;
        }
        Message::Toggle(id) => {
            toggle(&mut model.collapsed, id.clone());
            search::toggled(model, &id);
        }
        Message::SwitchView => {
            model.focus = !model.focus && model.selected.is_some();
            open(model);
        }
        Message::ToggleArchive => return toggle_archive(model),
        Message::NextNeeding => {
            let next = search::next(model, &model.graph(), false, |node| model.needs_you(node));
            if let Some(id) = next {
                return select(model, &id);
            }
        }
        Message::Search(text) => return search::typed(model, text),
        Message::NextMatch { back } => return search::next_match(model, back),
        Message::ClearSearch => return search::clear(model),
        Message::Create { kind, from } => {
            let from = from.map(|node| Source {
                node,
                kind: model.followed.clone(),
            });
            // The new node wouldn't match, and be dim while the user types its name.
            let mut effects = search::clear(model);
            effects.push(Effect::Apply(Command::Create(new_node(kind, from))));
            return effects;
        }
        Message::Do { verb, node } => return act(model, verb, node),
        Message::Undo => return notice::undo(model),
        Message::HideNotice => model.notice = None,
        Message::Table(message) => return table::update(model, message),
        Message::Settled => model.born = None,
        Message::FilesSettled => model.problems.mistakes = mistakes(&model.project),
        Message::GoToMain(id) => return go_to_main(model, &id),
        Message::GoTo(link) => {
            if let Some(id) = link.strip_prefix("node:") {
                return select(model, id);
            }
        }
        Message::Follow(kind) => {
            model.followed = kind;
            model.born = None;
            table::reset(model);
            search::follow(model);
            show_selected(model);
        }
        Message::Rename { node, row } => return rename(model, &node, row),
        Message::NameTyped(name) => {
            if let Some(naming) = &mut model.typing.naming {
                naming.text = name;
            }
        }
        Message::NameDone => return leave_name(model, Leave::Enter),
        Message::NameCancelled => {
            let kind = model.typing.named_kind().map(table::key_of);
            model.typing.naming = None;
            return kind.map(Effect::FocusKind).into_iter().collect();
        }
        Message::NameLeft => return leave_name(model, Leave::Elsewhere),
        Message::EditText(place) => edit_text(model, place),
        Message::TextTyped(text) => {
            let unsaved = model.typing.type_text(text);
            return unsaved.then_some(Effect::SaveSoon).into_iter().collect();
        }
        Message::TextDone | Message::StopTyping => return stop_typing(model),
        Message::Save => return save(model, None),
        Message::KeepMine(node) => {
            let new = model.typing.keep_mine(&model.project, &node);
            return new.map_or_else(|| save(model, None), |new| vec![Effect::Save(new)]);
        }
        Message::UseTheirs(node) => {
            let told = notice::dropped(model, &node);
            model.typing.use_theirs(&model.project, &node);
            close_missing(model);
            return told.into_iter().collect();
        }
        Message::Tick(line) => return tick(model, line),
        Message::Closing => return close(model),
        Message::Loaded(Ok(loaded)) => {
            // Left by a program that deleted a node and was stopped before it could close them.
            let left = loaded.local.to_close(&loaded.project);
            let news = use_loaded(model, loaded);
            let again = model.typing.is_waiting().then_some(Effect::SaveSoon);
            let left = left.into_iter().map(Effect::Close);
            return left.chain(again).chain(news).collect();
        }
        Message::Loaded(Err(reason)) => {
            let shown = "Showing the last good version.";
            model.problems.files = Some(format!("{reason}\n{shown}"));
        }
        Message::Local(local) => model.local = local,
        Message::Transcripts(transcripts) => model.transcripts = transcripts,
        Message::Applied(Ok(done)) => return applied(model, done),
        Message::Undone(change, Ok(done)) => return undone(model, change, done),
        Message::Applied(Err(failed)) | Message::Undone(_, Err(failed)) => match failed {
            Failed::Refused(refusal) => model.problems.refused = Some(refusal.to_string()),
            Failed::Broken(reason) => model.problems.broken = Some(reason),
        },
        Message::Saved(save, result) => return saved(model, save, result),
        Message::News(News::Looked { command, programs }) => {
            return vec![Effect::ApplyKnowing(command, programs)];
        }
        Message::News(news) => take_in(model, news),
        Message::Unreadable { node, reason } => unopened(model, node, NotOpen::Unreadable, &reason),
    }
    vec![]
}

impl Message {
    /// The user goes on to something else, so `StopTyping` comes first. It's a message of its own,
    /// because saving can fail, and what's next depends on that.
    pub fn ends_typing(&self) -> bool {
        match self {
            Self::Select(_)
            | Self::SelectRow { .. }
            | Self::Deselect
            | Self::Open(_)
            | Self::Toggle(_)
            | Self::SwitchView
            | Self::ToggleArchive
            | Self::NextNeeding
            | Self::NextMatch { .. }
            | Self::Create { .. }
            | Self::Do { .. }
            | Self::GoTo(_)
            | Self::GoToMain(_)
            | Self::Follow(_)
            | Self::Rename { .. }
            | Self::EditText(_)
            | Self::Tick(_)
            | Self::Closing => true,
            Self::Table(message) => message.ends_typing(),
            Self::NameTyped(_)
            | Self::NameDone
            | Self::NameCancelled
            | Self::NameLeft
            | Self::TextTyped(_)
            | Self::TextDone
            | Self::StopTyping
            // The user can go on typing after it.
            | Self::Undo
            | Self::HideNotice
            | Self::Settled
            | Self::FilesSettled
            // Its field ends typing as soon as it has the keyboard.
            | Self::Search(_)
            | Self::ClearSearch
            | Self::Save
            | Self::KeepMine(_)
            | Self::UseTheirs(_)
            | Self::Loaded(_)
            | Self::Local(_)
            | Self::Transcripts(_)
            | Self::Applied(_)
            | Self::Undone(..)
            | Self::Saved(..)
            | Self::News(_)
            | Self::Unreadable { .. } => false,
        }
    }

    /// What it does depends on which conversations can go on, so they're looked up first.
    pub fn needs_transcripts(&self) -> bool {
        matches!(
            self,
            Self::Select(_)
                | Self::SelectRow { .. }
                | Self::Open(_)
                | Self::GoTo(_)
                | Self::GoToMain(_)
                | Self::NextNeeding
                | Self::NextMatch { .. }
                | Self::SwitchView
                | Self::ToggleArchive
                | Self::Do { .. }
        )
    }

    /// The user has read what went wrong with the last thing they did.
    fn is_next_step(&self) -> bool {
        if let Self::Table(message) = self {
            return message.is_next_step();
        }
        let answers = matches!(
            self,
            Self::NameTyped(_)
                | Self::TextTyped(_)
                | Self::KeepMine(_)
                | Self::UseTheirs(_)
                | Self::Undo
        );
        answers || self.ends_typing() && !matches!(self, Self::Closing)
    }
}

/// What a menu does with a node.
fn act(model: &mut Model, verb: Verb, node: String) -> Vec<Effect> {
    match verb {
        // It can be undone, so nobody is asked. Its text was saved just now, so its version isn't what
        // the user saw.
        Verb::Delete => {
            let nodes = vec![node.clone()];
            vec![look_first(
                model,
                Command::Delete { node, seen: None },
                nodes,
            )]
        }
        Verb::Create
        | Verb::Edit
        | Verb::AddEdge
        | Verb::RemoveEdge
        | Verb::EditKind
        | Verb::Undo => vec![],
        Verb::Archive => {
            let effect = archive(model, node.clone());
            if_possible(model, verb, node, |_| effect)
        }
        Verb::Restore => {
            let kind = model.followed.clone();
            vec![Effect::Apply(Command::Restore { node, kind })]
        }
        Verb::Resume => if_possible(model, verb, node, Effect::Start),
        Verb::Recap => if_possible(model, verb, node, Effect::Recap),
        Verb::Sleep => {
            model.opening = None;
            if_possible(model, verb, node, Effect::Sleep)
        }
    }
}

/// The node and everything inside it, by the kind that the tree follows.
fn archive(model: &Model, node: String) -> Effect {
    let inside = model.project.get(&node);
    let inside = inside.map(|node| model.project.with_inside(node, &model.followed));
    let ids = inside.into_iter().flatten().map(|node| node.id.clone());
    let nodes = ids.collect();
    let kind = model.followed.clone();
    look_first(model, Command::Archive { node, kind }, nodes)
}

/// Whether somebody has typed in an agent and not sent it is only looked up now. Without a program, Rex isn't
/// needed.
fn look_first(model: &Model, command: Command, nodes: Vec<String>) -> Effect {
    let has_program = |id: &String| {
        let running = model.local.nodes.get(id);
        running.is_some_and(|running| running.terminal.is_some())
    };
    if nodes.iter().any(has_program) {
        Effect::LookFirst { command, nodes }
    } else {
        Effect::Apply(command)
    }
}

/// The menu can have been open for a while.
fn if_possible(
    model: &mut Model,
    verb: Verb,
    node: String,
    effect: impl FnOnce(String) -> Effect,
) -> Vec<Effect> {
    match model.action(verb, &node) {
        Some(action) if action.refused.is_none() => return vec![effect(node)],
        Some(action) => model.problems.refused = action.refused.map(|why| why.to_string()),
        None => {}
    }
    vec![]
}

fn applied(model: &mut Model, mut done: Done) -> Vec<Effect> {
    // Otherwise a node with a broken file would look new.
    done.before = done.before.keep_last_good(&model.project);
    let Done { verb, node, .. } = &done;
    let (verb, node) = (*verb, node.clone());
    let source = source_of(model, &done.before, &node);
    let outside = done.effects.iter().cloned();
    let mut effects: Vec<_> = outside
        .map(|Outside::Close(terminal)| Effect::Close(terminal))
        .collect();
    if matches!(verb, Verb::Delete | Verb::Archive) {
        // A name that couldn't be saved goes with its node.
        model.typing.drop_name_of(&node);
    }
    if verb == Verb::RemoveEdge {
        effects.extend(table::removed(model, &done));
    }
    let before = done.before.clone();
    effects.extend(use_done(model, done));
    match verb {
        Verb::Create => {
            effects.extend(select(model, &node));
            let row = main_row(model, &node);
            start_naming(model, &node, row, true);
            if let Some(naming) = &mut model.typing.naming {
                naming.alone = model.project.incoming(&node).next().is_none();
            }
        }
        Verb::Delete | Verb::Archive => effects.extend(show_on_map(model, source.as_deref())),
        Verb::Restore => effects.extend(show_back(model, &node)),
        Verb::AddEdge => {
            search::added(model, &before);
            effects.extend(table::added(model, &before));
        }
        Verb::RemoveEdge | Verb::EditKind => {}
        // The others aren't the window's commands, or have an answer of their own.
        Verb::Undo | Verb::Edit | Verb::Resume | Verb::Recap | Verb::Sleep => {}
    }
    effects
}

fn undone(model: &mut Model, change: Undoable, done: Done) -> Vec<Effect> {
    let node = done.node.clone();
    let mut effects = use_done(model, done);
    if matches!(change.did, Verb::Delete | Verb::Archive) {
        effects.extend(stop_typing(model));
        effects.extend(show_back(model, &node));
        effects.push(Effect::HandToRestored);
    } else if model.selected.is_none() && model.project.get(&node).is_some() {
        effects.extend(select(model, &node));
    }
    // The next one gets its whole time.
    effects.extend(model.notice.is_some().then_some(Effect::HideNoticeSoon));
    effects
}

/// The node that the tree has this one under.
fn source_of(model: &Model, project: &Project, id: &str) -> Option<String> {
    let graph = match project.archived(id) {
        Some(_) => Graph::archive(project, &model.followed),
        None => Graph::new(project, &model.followed),
    };
    let way = graph.way_to(id, &model.collapsed);
    let way = way.or_else(|| graph.way_to(id, &Collapsed::new()))?;
    let source = way.iter().rev().nth(1)?;
    Some(source.id.clone())
}

/// Not in Focus, because that would start its program.
fn show_on_map(model: &mut Model, id: Option<&str>) -> Vec<Effect> {
    deselect(model);
    id.map_or(vec![], |id| select(model, id))
}

/// A node that has just come back, in the tree it's in now.
fn show_back(model: &mut Model, id: &str) -> Vec<Effect> {
    model.archive = false;
    show_on_map(model, Some(id))
}

/// Keeps the search, so that its matches there show. What's selected may have no place there.
fn toggle_archive(model: &mut Model) -> Vec<Effect> {
    model.archive = !model.archive;
    close_missing(model);
    search::swapped(model)
}

fn go_to_main(model: &mut Model, id: &str) -> Vec<Effect> {
    let mut effects = select(model, id);
    model.selected_row = None;
    effects.extend(main_row(model, id).map(Effect::ShowRow));
    effects
}

/// A node can have several rows. This one has what's inside it.
fn main_row(model: &Model, id: &str) -> Option<String> {
    let graph = model.tree();
    let rows = layout::rows(&graph, &model.collapsed).into_iter();
    let mut rows = rows.chain(layout::loose_rows(&graph));
    let row = rows.find(|row| row.node.id == id && !row.repeated);
    row.map(|row| row.key)
}

fn rename(model: &mut Model, node: &str, row: Option<String>) -> Vec<Effect> {
    // The bar shows the selected node.
    let effects = match row {
        Some(_) => vec![],
        None => select(model, node),
    };
    start_naming(model, node, row, false);
    effects
}

/// A name that couldn't be saved keeps its field, or it would be lost.
fn start_naming(model: &mut Model, node: &str, row: Option<String>, new: bool) {
    let node = model.project.get(node);
    if let (Some(node), None) = (node, &model.typing.naming) {
        model.typing.naming = Some(Naming {
            new,
            ..Naming::node_at(node, row)
        });
    }
}

fn leave_name(model: &mut Model, leave: Leave) -> Vec<Effect> {
    let alone = model
        .typing
        .naming
        .as_ref()
        .is_some_and(|naming| naming.alone);
    let kind = model.typing.named_kind().map(table::key_of);
    match model.typing.finish_name(&model.project, leave) {
        Some(NewName::Node(name)) => save(model, Some(name)),
        Some(NewName::Kind(name)) => {
            let kind = Effect::Save(Save::Kind(name));
            save(model, None).into_iter().chain([kind]).collect()
        }
        None => {
            let mut effects = save(model, None);
            // The field has closed, because it has the old name.
            if leave == Leave::Enter && model.typing.naming.is_none() {
                effects.extend(kind.map(Effect::FocusKind));
                if alone {
                    effects.extend(table::enter(model));
                }
            }
            effects
        }
    }
}

/// The row with the field is about to go.
pub(crate) fn leave_kind(model: &mut Model) -> Vec<Effect> {
    if model.typing.named_kind().is_some() {
        leave_name(model, Leave::Elsewhere)
    } else {
        vec![]
    }
}

fn stop_typing(model: &mut Model) -> Vec<Effect> {
    model.typing.editing = None;
    model.typing.tidy();
    close_missing(model);
    leave_name(model, Leave::Elsewhere)
}

/// Saves every text that can be, and this name.
fn save(model: &mut Model, name: Option<String>) -> Vec<Effect> {
    let edits = model.typing.edits(&model.project, name);
    let edits = edits.into_iter().map(Save::Edit);
    edits.map(Effect::Save).collect()
}

fn edit_text(model: &mut Model, place: Option<Place>) {
    let line = place.map(|place| text::clicked_line(&place));
    if let Some(node) = model
        .project
        .get(model.selected.as_deref().unwrap_or_default())
        && node.kind == Kind::Note
    {
        model.typing.edit(node, line);
    }
}

fn open(model: &mut Model) {
    model.opening = model.selected.clone();
    open_empty(model);
}

/// The program that was to start is there, or the user has left.
fn end_opening(model: &mut Model) {
    let is_open = model.focus && model.opening == model.selected;
    let is_on = |id: &String| model.is_on(id);
    if !is_open || model.opening.as_ref().is_some_and(is_on) {
        model.opening = None;
    }
}

/// There's nothing to see in an empty note, so it opens for writing.
fn open_empty(model: &mut Model) {
    let empty = |node: &Node| node.body.is_empty() && !model.typing.drafts.contains_key(&node.id);
    if model.focus && model.selected().is_some_and(empty) {
        edit_text(model, None);
    }
}

fn tick(model: &mut Model, line: usize) -> Vec<Effect> {
    let Some(id) = &model.selected else {
        return vec![];
    };
    if let Some(draft) = model.typing.drafts.get_mut(id) {
        if let Some(text) = text::ticked(&draft.text, line) {
            draft.text = text;
        }
        return save(model, None);
    }
    let node = model.project.get(id).filter(|node| node.kind == Kind::Note);
    let edit = node.and_then(|node| {
        Some(Effect::Apply(Command::Edit(Edit {
            node: node.id.clone(),
            seen: node.version(),
            title: None,
            text: Some(text::ticked(&node.body, line)?),
            dir: None,
        })))
    });
    edit.into_iter().collect()
}

/// Stays open once if something typed isn't saved, and shows it.
fn close(model: &mut Model) -> Vec<Effect> {
    let text = model.typing.unsaved();
    let text = text.map(|(id, draft)| (id.to_owned(), draft.title.clone()));
    let name = model.typing.naming.as_ref().map(|name| &name.was);
    let Some(title) = text.as_ref().map(|(_, title)| title).or(name) else {
        model.closing = Closing::Yes;
        return vec![];
    };
    if model.closing == Closing::Warned {
        model.closing = Closing::Yes;
        return vec![];
    }
    model.closing = Closing::Warned;
    model.problems.refused = Some(format!("\"{title}\" isn't saved. Close again to lose it."));
    let there = text.filter(|(id, _)| model.project.get(id).is_some());
    let Some((id, _)) = there else {
        return vec![];
    };
    let effects = select(model, &id);
    model.focus = true;
    effects
}

fn saved(model: &mut Model, save: Save, result: Result<Done, Failed>) -> Vec<Effect> {
    match (save, result) {
        (Save::Edit(edit), Ok(done)) => {
            let naming = model
                .typing
                .naming
                .as_ref()
                .filter(|_| edit.title.is_some());
            let goes_on = naming.is_some_and(|n| n.alone && n.left == Some(Leave::Enter));
            model.typing.saved(&edit);
            let mut effects = use_done(model, done);
            if goes_on {
                effects.extend(table::enter(model));
            }
            effects
        }
        (Save::Kind(name), Ok(done)) => {
            model.typing.naming = None;
            model.renamed = Some(RenamedKind {
                from: name.link.kind.clone(),
                to: name.name.clone(),
            });
            let mut effects = use_done(model, done);
            if name.left == Leave::Enter {
                effects.push(Effect::FocusKind(new_row(name)));
            }
            effects
        }
        // The user is somewhere else already, and there's no field for it any more.
        (Save::Kind(name), Err(failed)) if name.left == Leave::Elsewhere => {
            model.typing.naming = None;
            model.problems.lost_name = Some(LostName::Leaving(failed.to_string()));
            vec![]
        }
        (Save::New { lost, .. }, Ok(done)) => {
            model.typing.drafts.remove(&lost);
            let was_open = model.typing.editing.take_if(|open| open.node == lost);
            let id = done.node.clone();
            let mut effects = use_done(model, done);
            if model.typing.editing.is_some() {
                // The user is writing in another note.
                return effects;
            }
            effects.extend(select(model, &id));
            if was_open.is_some() {
                model.focus = true;
                edit_text(model, None);
            }
            effects
        }
        // The newer files are here by now, so what still fits is sent once more.
        (Save::Edit(edit), Err(Failed::Refused(Refusal::Changed { .. })))
            if is_newer(model, &edit) =>
        {
            match edit.title {
                Some(_) => leave_name(model, Leave::Elsewhere),
                None => self::save(model, None),
            }
        }
        (save, Err(failed)) => {
            let problem = TextProblem {
                reason: failed.to_string(),
                can_pass: !matches!(failed, Failed::Refused(Refusal::Wrong(_))),
            };
            model.typing.not_saved(&save, problem);
            let later = model.typing.is_waiting().then_some(Effect::SaveLater);
            later.into_iter().collect()
        }
    }
}

fn use_done(model: &mut Model, done: Done) -> Vec<Effect> {
    let effects = use_loaded(model, done.loaded);
    model.problems.refused = done.warning;
    effects
}

/// The key that a row has once its kind has another name.
fn new_row(KindName { link, name, .. }: KindName) -> String {
    table::key_of(&cipo_core::Link { kind: name, ..link })
}

/// Whether the node isn't as it was for this edit.
fn is_newer(model: &Model, edit: &Edit) -> bool {
    let node = model.project.get(&edit.node);
    node.is_none_or(|node| !node.version().same_content(edit.seen))
}

impl fmt::Display for Failed {
    fn fmt(&self, f: &mut fmt::Formatter) -> fmt::Result {
        match self {
            Self::Refused(refusal) => refusal.fmt(f),
            Self::Broken(reason) => f.write_str(reason),
        }
    }
}

/// Selects a node, or nothing when there is none with this ID.
pub(crate) fn select(model: &mut Model, id: &str) -> Vec<Effect> {
    if let Some(search) = &mut model.search {
        search.go();
    }
    let Some(node) = model.project.node(id) else {
        deselect(model);
        return vec![];
    };
    let was_archived = model.selected().is_some_and(|node| model.is_archived(node));
    let is_archived = model.is_archived(node);
    let id = Some(node.id.clone());
    if !has_row(model, node) {
        model.archive = is_archived;
        search::reload(model);
    }
    // An archived node has no card, and there's nothing to start in it. The next one may have a program.
    model.focus = is_archived || model.focus && !was_archived;
    if model.selected != id {
        model.selected = id;
        model.selected_row = None;
        model.opening = model.selected.clone();
        table::reset(model);
    }
    show_selected(model);
    open_empty(model);
    vec![Effect::Reveal, Effect::RevealRow]
}

fn has_row(model: &Model, node: &Node) -> bool {
    let nodes = model.tree().in_order();
    nodes.into_iter().any(|other| other.id == node.id)
}

/// Slint itself brings a row into view when it gets the keyboard. Together they'd scroll too far, and the second
/// click of a double click would land on another row.
fn select_row(model: &mut Model, id: &str, row: String) -> Vec<Effect> {
    let mut effects = select(model, id);
    model.selected_row = Some(row);
    effects.retain(|effect| !matches!(effect, Effect::RevealRow));
    effects
}

/// Opens what hides the selected node, if nothing else leads to it.
pub(crate) fn show_selected(model: &mut Model) {
    let Some(id) = &model.selected else { return };
    let graph = model.tree();
    let mut hiding = vec![];
    if graph.way_to(id, &model.collapsed).is_none() {
        let way = graph.way_to(id, &Collapsed::new());
        let way = way.into_iter().flatten().filter(|node| node.id != *id);
        hiding.extend(way.map(|node| node.id.clone()));
    }
    for id in hiding {
        model.collapsed.remove(&id);
    }
}

fn deselect(model: &mut Model) {
    model.selected = None;
    model.focus = false;
}

fn toggle(collapsed: &mut Collapsed, id: String) {
    if !collapsed.remove(&id) {
        collapsed.insert(id);
    }
}

fn new_node(kind: Kind, from: Option<Source>) -> NewNode {
    let title = match kind {
        Kind::Agent => "New agent",
        Kind::Note => "New note",
        Kind::Terminal => "New terminal",
    };
    NewNode {
        kind,
        title: title.into(),
        text: String::new(),
        from,
    }
}

fn use_loaded(model: &mut Model, loaded: Loaded) -> Vec<Effect> {
    let again = use_project(model, loaded.project);
    model.local = loaded.local;
    let told = notice::follow(model, loaded.undo, loaded.at);
    again.into_iter().chain(told).collect()
}

fn use_project(model: &mut Model, project: Project) -> Option<Effect> {
    let mut project = project.keep_last_good(&model.project);
    if project.settings_problem.is_some() {
        project.settings = model.project.settings.clone();
    }
    let again = follow_mistakes(model, &project);
    let problems = &mut model.problems;
    if problems.files.take().is_some() {
        problems.broken = None;
    }
    problems.unopened.retain(|u| project.get(&u.node).is_some());
    let before = mem::replace(&mut model.project, project);
    if let Some(gone) = model.typing.follow(&before, &model.project) {
        let what = what_became_of(&model.project, gone.node().unwrap_or_default());
        problems.refused = Some(format!("\"{}\" {what}.", gone.was));
    }
    if let Some(name) = renamed(&before, &model.project, &model.followed) {
        model.followed = name;
    }
    table::follow(model, &before);
    leave_restored(model, &before);
    close_missing(model);
    search::reload(model);
    if let Some(kind) = table::keep_name(model) {
        let reason = format!("\"{kind}\" isn't renamed: its edge is gone.");
        model.problems.refused = Some(reason);
    }
    again
}

/// A file can be read while it's only half saved. So something new is only told once the files stay as they are,
/// but what was told already follows them.
fn follow_mistakes(model: &mut Model, project: &Project) -> Option<Effect> {
    let told = mem::take(&mut model.problems.mistakes);
    let is_told = |flaw: &Flaw| told.iter().any(|told| told.place == flaw.place);
    let (told, new): (Vec<_>, Vec<_>) = mistakes(project).into_iter().partition(is_told);
    model.problems.mistakes = told;
    (!new.is_empty()).then_some(Effect::FilesSettleSoon)
}

/// For a node that's no longer on the map.
pub(crate) fn what_became_of(project: &Project, id: &str) -> &'static str {
    match project.archived(id) {
        Some(_) => "was archived",
        None => "was deleted",
    }
}

/// Somebody else has restored the node that the user reads. Opening it there would start its program.
fn leave_restored(model: &mut Model, before: &Project) {
    let id = model.selected.as_deref().unwrap_or_default();
    if before.archived(id).is_some() && model.project.archived(id).is_none() {
        model.focus = false;
    }
}

/// An archived node is only there in the archive. The text of a deleted note stays open while the user still has to
/// choose what becomes of it.
fn close_missing(model: &mut Model) {
    let is_shown = |node: &Node| model.archive || !model.is_archived(node);
    if !model.selected().is_some_and(is_shown) && !model.typing.is_orphan() {
        deselect(model);
    }
}

fn take_in(model: &mut Model, news: News) {
    match news {
        News::Online => model.problems.offline = None,
        News::Offline(reason) => model.problems.offline = Some(reason),
        News::Doing(programs) => model.programs = programs,
        // It has an effect, so `take` does it.
        News::Looked { .. } => {}
        News::Refused(reason) => model.problems.refused = Some(reason),
        News::Unreached(node) => {
            let title = title_of(model, &node);
            let why = format!("\"{title}\" can't take messages. Sleep and resume it.");
            model.problems.refused = Some(why);
        }
        News::Opened(node) => opened(model, &node),
        News::Failed { node, reason } => unopened(model, node, NotOpen::DidNotStart, &reason),
        News::StillOpen(reason) => {
            let problem = format!("A terminal is still open: {reason}");
            model.problems.refused = Some(problem);
        }
    }
}

/// Stays until the node opens after all, or is gone.
fn unopened(model: &mut Model, node: String, why: NotOpen, reason: &str) {
    opened(model, &node);
    let title = title_of(model, &node);
    let what = match why {
        NotOpen::DidNotStart => "didn't start",
        NotOpen::Unreadable => "can't be shown",
    };
    let problem = format!("{title} {what}: {reason}");
    let unopened = Unopened { node, why, problem };
    model.problems.unopened.insert(0, unopened);
}

fn title_of<'a>(model: &'a Model, node: &'a str) -> &'a str {
    model.project.node(node).map_or(node, |node| &node.title)
}

fn opened(model: &mut Model, node: &str) {
    model.problems.unopened.retain(|u| u.node != node);
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;
    use crate::model::notice::Loss;
    use crate::programs::{Doing, Seen};
    use cipo_core::{Actor, Program, Running};
    use std::{iter, path::Path};

    pub(crate) fn sample() -> Model {
        let folder = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../examples/bike-shop");
        Model::new(loaded(Project::load(&folder).unwrap()))
    }

    pub(crate) fn loaded(project: Project) -> Loaded {
        Loaded {
            project,
            local: Local::default(),
            undo: vec![],
            at: 0,
        }
    }

    fn done(verb: Verb, node: &str, project: Project) -> Message {
        Message::Applied(Ok(Done {
            loaded: loaded(project),
            verb,
            node: node.into(),
            effects: vec![],
            before: sample().project,
            warning: None,
        }))
    }

    pub(crate) fn ask(model: &mut Model, nodes: &[&str]) {
        let asks = nodes
            .iter()
            .map(|id| (*id, Doing::NeedsYou("Which?".into())));
        update(model, says(asks));
    }

    pub(crate) fn terminal_of(node: &str) -> Terminal {
        ("s".to_owned(), format!("of {node}")).into()
    }

    /// What Rex tells of some nodes.
    pub(crate) fn says<'a>(doing: impl IntoIterator<Item = (&'a str, Doing)>) -> Message {
        let seen = |(id, doing): (&str, Doing)| {
            let terminal = terminal_of(id);
            (id.to_owned(), Seen { doing, terminal })
        };
        Message::News(News::Doing(doing.into_iter().map(seen).collect()))
    }

    /// "mail" with a conversation that can go on.
    fn asleep() -> Model {
        let mut model = sample();
        let mail = Running {
            claude_session: Some("talk".into()),
            socket: Some("/tmp/1.sock".into()),
            ..Default::default()
        };
        model.local.nodes.insert("mail".into(), mail);
        update(&mut model, Message::Transcripts(["talk".into()].into()));
        model
    }

    #[test]
    fn a_menu_acts_on_its_own_node_and_only_if_that_still_fits() {
        let mut model = asleep();
        let act = |model: &mut Model, verb| {
            let node = "mail".into();
            let effects = update(model, Message::Do { verb, node });
            assert!(effects.len() < 2);
            match effects.into_iter().next() {
                Some(Effect::Start(node)) => format!("start {node}"),
                Some(Effect::Sleep(node)) => format!("sleep {node}"),
                Some(Effect::Recap(node)) => format!("recap {node}"),
                None => model.problems.refused.clone().unwrap_or_default(),
                _ => "something else".into(),
            }
        };
        // The selection can have moved on by itself.
        update(&mut model, Message::Select("card".into()));
        assert_eq!(act(&mut model, Verb::Resume), "start mail");
        assert_eq!(act(&mut model, Verb::Sleep), "", "it sleeps already");
        assert_eq!(act(&mut model, Verb::Recap), "", "nobody would hear it");

        let mail = model.local.nodes.get_mut("mail").unwrap();
        mail.terminal = Some(terminal_of("mail"));
        update(&mut model, says([("mail", Doing::Idle)]));
        assert_eq!(act(&mut model, Verb::Resume), "", "it's on already");
        assert_eq!(act(&mut model, Verb::Sleep), "sleep mail");
        update(&mut model, says([("mail", Doing::Working("Tests".into()))]));
        assert!(act(&mut model, Verb::Sleep).contains("is working: Tests"));
        assert_eq!(act(&mut model, Verb::Recap), "recap mail");
    }

    #[test]
    fn an_agent_that_does_not_hear_is_named_until_the_next_step() {
        let mut model = asleep();
        update(&mut model, Message::News(News::Unreached("mail".into())));
        let why = "\"Email receipts\" can't take messages. Sleep and resume it.";
        assert_eq!(model.problems.refused.as_deref(), Some(why));
        update(&mut model, Message::Select("card".into()));
        assert_eq!(model.problems.refused, None);
    }

    #[test]
    fn going_to_a_node_looks_up_its_conversation() {
        let id = || "mail".to_owned();
        for message in [
            Message::Select(id()),
            Message::GoTo(id()),
            Message::GoToMain(id()),
            Message::NextNeeding,
            Message::NextMatch { back: false },
            Message::NextMatch { back: true },
        ] {
            assert!(message.needs_transcripts());
        }
        assert!(!Message::Search(id()).needs_transcripts(), "with every key");
    }

    #[test]
    fn next_needing_goes_round() {
        let mut model = sample();
        assert!(update(&mut model, Message::NextNeeding).is_empty());
        ask(&mut model, &["dev", "card"]);
        let mut visit = || {
            update(&mut model, Message::NextNeeding);
            model.selected.clone().unwrap()
        };
        assert_eq!([visit(), visit(), visit()], ["card", "dev", "card"]);
    }

    #[test]
    fn selecting_opens_what_hides_the_node() {
        let mut model = sample();
        update(&mut model, Message::Toggle("root".into()));
        update(&mut model, Message::Toggle("pay".into()));
        update(&mut model, Message::Select("card".into()));
        assert!(model.collapsed.is_empty());
        update(&mut model, Message::GoTo("node:nobody".into()));
        assert_eq!(model.selected, None);
    }

    #[test]
    fn a_node_that_two_lead_to_stays_in_sight() {
        let mut model = sample();
        update(&mut model, Message::Follow("groups".into()));
        update(&mut model, Message::Toggle("sale".into()));
        update(&mut model, Message::Select("mail".into()));
        assert!(model.collapsed.contains("sale"), "Payments leads to it too");
        update(&mut model, Message::Select("stock".into()));
        assert!(model.collapsed.is_empty());
    }

    #[test]
    fn a_new_node_gets_an_edge_of_the_followed_kind() {
        let mut model = sample();
        update(&mut model, Message::Follow("groups".into()));
        let mut create = |from: Option<&str>| {
            let from = from.map(Into::into);
            let kind = Kind::Note;
            match &update(&mut model, Message::Create { kind, from })[..] {
                [Effect::Apply(Command::Create(node))] => {
                    node.from.clone().map(|from| (from.node, from.kind))
                }
                _ => panic!("nothing to create"),
            }
        };
        assert_eq!(create(Some("sale")), Some(("sale".into(), "groups".into())));
        assert_eq!(create(None), None);
    }

    #[test]
    fn a_node_that_disappears_is_closed() {
        let mut model = sample();
        update(&mut model, Message::Open("mail".into()));
        let mut project = model.project.clone();
        project.nodes.retain(|n| n.id != "mail");
        update(&mut model, Message::Loaded(Ok(loaded(project))));
        assert!(model.selected.is_none() && !model.focus);
    }

    #[test]
    fn a_node_that_did_not_open_is_reported_until_it_does() {
        let mut model = sample();
        let fail = |model: &mut Model, node: &str, reason: &str| {
            let (node, reason) = (node.into(), reason.into());
            update(model, Message::News(News::Failed { node, reason }));
        };
        fail(&mut model, "dev", "no folder");
        fail(&mut model, "card", "no shell");
        fail(&mut model, "dev", "no room");
        ask(&mut model, &["mail", "card"]);
        let [dev, card] = model.problems.all(&[])[..] else {
            panic!("one for each node");
        };
        assert!(dev.ends_with("didn't start: no room"), "{dev}");
        assert!(card.ends_with("didn't start: no shell"), "{card}");

        update(&mut model, Message::News(News::Opened("dev".into())));
        assert_eq!(model.problems.all(&[]).len(), 1);
        let mut project = model.project.clone();
        project.nodes.retain(|n| n.id != "card");
        update(&mut model, Message::Loaded(Ok(loaded(project))));
        assert!(model.problems.all(&[]).is_empty());
    }

    #[test]
    fn files_that_kept_a_command_from_working_are_reported_until_mended_or_the_next_try() {
        let mut model = sample();
        let project = model.project.clone();
        let fail = || Message::Applied(Err(Failed::Broken("the disk is full".into())));
        update(&mut model, fail());
        update(&mut model, Message::Loaded(Ok(loaded(project.clone()))));
        ask(&mut model, &["dev"]);
        assert_eq!(model.problems.all(&[]), ["the disk is full"]);
        create(&mut model);
        update(&mut model, done(Verb::Create, "dev", project.clone()));
        assert!(model.problems.all(&[]).is_empty());

        // The files were the reason, so mending them is enough.
        update(&mut model, Message::Loaded(Err("pay.md".into())));
        update(&mut model, fail());
        update(&mut model, Message::Loaded(Ok(loaded(project))));
        assert!(model.problems.all(&[]).is_empty());
    }

    fn create(model: &mut Model) {
        let (kind, from) = (Kind::Note, None);
        update(model, Message::Create { kind, from });
    }

    #[test]
    fn a_refusal_comes_first_and_stays_until_the_user_goes_on() {
        let mut model = sample();
        let away = News::Offline("Rex isn't running".into());
        update(&mut model, Message::News(away));
        let refuse = |model: &mut Model| {
            let refusal = Refusal::NoNode("x".into());
            update(model, Message::Applied(Err(Failed::Refused(refusal))));
        };
        refuse(&mut model);
        ask(&mut model, &["dev"]);
        let project = model.project.clone();
        update(&mut model, Message::Loaded(Ok(loaded(project))));
        let both = ["There is no node \"x\".", "Rex isn't running"];
        assert_eq!(model.problems.all(&[]), both);
        update(&mut model, Message::Select("dev".into()));
        assert_eq!(model.problems.all(&[]), ["Rex isn't running"]);

        refuse(&mut model);
        create(&mut model);
        assert_eq!(model.problems.all(&[]), ["Rex isn't running"]);
        update(&mut model, Message::News(News::StillOpen("no".into())));
        let still_open = "A terminal is still open: no";
        assert_eq!(model.problems.all(&[])[0], still_open);
    }

    #[test]
    fn a_deleted_nodes_terminal_is_closed_and_it_is_no_longer_open() {
        let mut model = sample();
        update(&mut model, Message::Open("dev".into()));
        let project = without(&model, "dev", Actor::User).project;
        let terminal: Terminal = ("s".to_owned(), "b".to_owned()).into();
        let deleted = Done {
            loaded: loaded(project),
            verb: Verb::Delete,
            node: "dev".into(),
            effects: vec![Outside::Close(terminal.clone())],
            before: model.project.clone(),
            warning: Some("no log".into()),
        };
        let effects = update(&mut model, Message::Applied(Ok(deleted)));
        assert!(
            matches!(&effects[..], [Effect::Close(t), Effect::Reveal, Effect::RevealRow] if *t == terminal)
        );
        assert!(model.selected.as_deref() != Some("dev") && !model.focus);
        assert_eq!(model.problems.all(&[]), ["no log"]);
    }

    #[test]
    fn programs_are_asked_before_archiving_and_nobody_without_one() {
        let mut model = sample();
        let archive = |node: &str| {
            let node = node.into();
            let verb = Verb::Archive;
            Message::Do { verb, node }
        };
        let effects = update(&mut model, archive("dev"));
        assert!(matches!(
            &effects[..],
            [Effect::Apply(Command::Archive { .. })]
        ));

        let mut local = model.local.clone();
        local.nodes.entry("mail".into()).or_default().terminal = Some(terminal_of("mail"));
        update(&mut model, Message::Local(local));
        assert!(update(&mut model, archive("mail")).is_empty());
        assert!(
            model.problems.refused.is_some(),
            "nobody knows what it does"
        );
        update(&mut model, says([("mail", Doing::Idle)]));
        let effects = update(&mut model, archive("mail"));
        let [Effect::LookFirst { command, nodes }] = &effects[..] else {
            panic!("it isn't asked");
        };
        assert!(nodes.contains(&"mail".into()));
        let (command, programs) = (command.clone(), Programs::new());
        let looked = Message::News(News::Looked { command, programs });
        let effects = update(&mut model, looked);
        assert!(matches!(&effects[..], [Effect::ApplyKnowing(..)]));
    }

    #[test]
    fn programs_are_asked_before_deleting_and_nobody_without_one() {
        let mut model = sample();
        let delete = |node: &str| {
            let node = node.into();
            let verb = Verb::Delete;
            Message::Do { verb, node }
        };
        let effects = update(&mut model, delete("dev"));
        assert!(matches!(
            &effects[..],
            [Effect::Apply(Command::Delete { .. })]
        ));

        let mut local = model.local.clone();
        local.nodes.entry("mail".into()).or_default().terminal = Some(terminal_of("mail"));
        update(&mut model, Message::Local(local));
        let effects = update(&mut model, delete("mail"));
        let [Effect::LookFirst { command, nodes }] = &effects[..] else {
            panic!("unsent text would be lost: {effects:?}");
        };
        assert!(matches!(command, Command::Delete { node, seen: None } if node == "mail"));
        assert_eq!(nodes, &["mail"]);
    }

    /// What the window hears once a node is gone.
    fn without(model: &Model, id: &str, by: Actor) -> Loaded {
        let title = model.project.get(id).unwrap().title.clone();
        let mut project = model.project.clone();
        project.nodes.retain(|node| node.id != id);
        for node in &mut project.nodes {
            node.edges.retain(|edge| edge.to != id);
        }
        let offer = Undoable {
            id: 1 + model.undo.len() as u64,
            by,
            did: Verb::Delete,
            node: id.into(),
            title,
            detail: None,
        };
        Loaded {
            at: offer.id,
            undo: iter::once(offer).chain(model.undo.clone()).collect(),
            ..loaded(project)
        }
    }

    fn made(model: &Model, verb: Verb, node: &str, loaded: Loaded) -> Message {
        Message::Applied(Ok(Done {
            loaded,
            verb,
            node: node.into(),
            effects: vec![],
            before: model.project.clone(),
            warning: None,
        }))
    }

    fn delete(model: &mut Model, id: &str) -> Vec<Effect> {
        let loaded = without(model, id, Actor::User);
        let deleted = made(model, Verb::Delete, id, loaded);
        update(model, deleted)
    }

    #[test]
    fn deleting_goes_to_what_led_there_on_the_map() {
        let mut model = sample();
        update(&mut model, Message::Open("card".into()));
        let message = Message::Do {
            verb: Verb::Delete,
            node: "card".into(),
        };
        assert!(message.ends_typing());
        let asked = update(&mut model, message);
        let [Effect::Apply(Command::Delete { node, seen: None })] = &asked[..] else {
            panic!("{asked:?}");
        };
        assert_eq!(node, "card");
        delete(&mut model, "card");
        assert_eq!(model.selected.as_deref(), Some("pay"));
        assert!(!model.focus);

        update(&mut model, Message::Select("root".into()));
        delete(&mut model, "root");
        assert_eq!(model.selected, None, "nothing led to it");
    }

    /// The nodes that the toast is about.
    fn told(model: &Model) -> Vec<&str> {
        let Some(losses) = &model.notice else {
            return vec![];
        };
        let nodes = losses.iter().map(|loss| match loss {
            Loss::Change(change) => &change.node[..],
            Loss::Text(text) => &text.node[..],
        });
        nodes.collect()
    }

    /// The nodes whose change is to be undone.
    fn asked(effects: &[Effect]) -> Vec<&str> {
        let nodes = effects.iter().filter_map(|effect| match effect {
            Effect::Undo(change) => Some(&change.node[..]),
            _ => None,
        });
        nodes.collect()
    }

    #[test]
    fn a_change_that_can_be_undone_is_told_once() {
        let mut model = sample();
        let news = without(&model, "card", Actor::Agent("pay".into()));
        assert!(update(&mut model, Message::Undo).is_empty());
        let mut started = Model::new(news.clone());
        assert_eq!(started.notice, None, "it's no news when the window opens");
        let shown = update(&mut started, Message::Undo);
        assert!(matches!(shown[..], [Effect::HideNoticeSoon]));
        assert_eq!(
            told(&started),
            ["card"],
            "it can be old, so it's shown first"
        );
        assert_eq!(asked(&update(&mut started, Message::Undo)), ["card"]);

        let effects = update(&mut model, Message::Loaded(Ok(news.clone())));
        assert!(matches!(effects[..], [Effect::HideNoticeSoon]));
        assert_eq!(told(&model), ["card"]);
        update(&mut model, Message::HideNotice);
        assert!(update(&mut model, Message::Loaded(Ok(news.clone()))).is_empty());
        assert_eq!(model.notice, None);

        // It has become impossible, and then possible again.
        update(
            &mut model,
            Message::Loaded(Ok(Loaded {
                at: news.at,
                ..loaded(news.project.clone())
            })),
        );
        assert!(update(&mut model, Message::Undo).is_empty());
        update(&mut model, Message::Loaded(Ok(news)));
        assert_eq!(model.notice, None);
    }

    /// Nothing is offered until the log can be read again.
    #[test]
    fn an_old_change_that_is_offered_late_is_no_news() {
        let mut model = sample();
        let news = without(&model, "card", Actor::User);
        let at = news.at;
        let project = news.project.clone();
        model = Model::new(Loaded {
            at,
            ..loaded(project)
        });
        let later = Loaded { at: at + 9, ..news };
        assert!(update(&mut model, Message::Loaded(Ok(later))).is_empty());
        assert_eq!((model.notice, model.undo.len()), (None, 1));
    }

    #[test]
    fn several_changes_are_undone_one_by_one_from_the_latest() {
        let mut model = sample();
        // The window reads the files once for the first two.
        let first = without(&model, "card", Actor::User);
        let mut two = sample();
        update(&mut two, Message::Loaded(Ok(first)));
        let both = without(&two, "dev", Actor::Agent("pay".into()));
        update(&mut model, Message::Loaded(Ok(both.clone())));
        assert_eq!(told(&model), ["dev", "card"]);
        let last = without(&model, "mail", Actor::User);
        update(&mut model, Message::Loaded(Ok(last)));
        assert_eq!(told(&model), ["mail", "dev", "card"]);

        assert_eq!(asked(&update(&mut model, Message::Undo)), ["mail"]);
        let mail = model.undo[0].clone();
        let Message::Applied(done) = made(&model, Verb::Undo, "mail", both) else {
            unreachable!()
        };
        let effects = update(&mut model, Message::Undone(mail, done));
        assert!(matches!(effects.last(), Some(Effect::HideNoticeSoon)));
        assert_eq!(told(&model), ["dev", "card"], "it goes on to the next");
    }

    /// The toast stays, and so does what its button does.
    #[test]
    fn a_later_change_leaves_the_offer() {
        let mut model = sample();
        delete(&mut model, "card");
        let mut news = loaded(model.project.clone());
        let edge = Undoable {
            id: 9,
            did: Verb::AddEdge,
            node: "pay".into(),
            ..model.undo[0].clone()
        };
        news.undo = iter::once(edge).chain(model.undo.clone()).collect();
        news.at = 9;
        let effects = update(&mut model, Message::Loaded(Ok(news)));
        assert!(effects.is_empty(), "nothing is lost with a new edge");
        assert_eq!(told(&model), ["card"]);
        assert_eq!(asked(&update(&mut model, Message::Undo)), ["card"]);

        update(&mut model, Message::HideNotice);
        update(&mut model, Message::Undo);
        assert_eq!(told(&model), ["pay"], "a new edge is told only then");
    }

    #[test]
    fn a_text_that_was_given_up_comes_back_with_its_question() {
        let mut model = sample();
        write(&mut model, "paynote", "Mine");
        let project = with_text(&model, "paynote", "Theirs");
        update(&mut model, Message::Loaded(Ok(loaded(project))));
        let has_question = |model: &Model| model.typing.conflict(None).is_some();
        assert!(has_question(&model));
        update(&mut model, Message::UseTheirs("paynote".into()));
        assert!(!has_question(&model));
        assert_eq!(told(&model), ["paynote"]);
        update(&mut model, Message::Undo);
        assert!(has_question(&model) && model.notice.is_none());
        assert_eq!(model.typing.drafts["paynote"].text, "Mine");

        // What's typed since isn't replaced, and a later deletion comes first.
        update(&mut model, Message::UseTheirs("paynote".into()));
        write(&mut model, "paynote", "Newer");
        update(&mut model, Message::Undo);
        assert_eq!(model.typing.drafts["paynote"].text, "Newer");
        assert!(model.problems.all(&[])[0].contains("has changed since"));
        delete(&mut model, "card");
        assert_eq!(told(&model), ["card", "paynote"]);
        assert_eq!(asked(&update(&mut model, Message::Undo)), ["card"]);

        // It goes with its toast, so it never comes up between changes.
        update(&mut model, Message::HideNotice);
        update(&mut model, Message::Undo);
        assert_eq!(told(&model), ["card"]);
    }

    /// The question is in place of the toast, so nobody sees what would be undone.
    #[test]
    fn nothing_is_undone_behind_a_question() {
        let mut model = sample();
        write(&mut model, "paynote", "Mine");
        delete(&mut model, "card");
        let mut news = loaded(with_text(&model, "paynote", "Theirs"));
        news.undo = model.undo.clone();
        update(&mut model, Message::Loaded(Ok(news)));
        assert!(update(&mut model, Message::Undo).is_empty());
        update(&mut model, Message::KeepMine("paynote".into()));
        assert_eq!(asked(&update(&mut model, Message::Undo)), ["card"]);
    }

    fn with_text(model: &Model, id: &str, text: &str) -> Project {
        let mut project = model.project.clone();
        let mut nodes = project.nodes.iter_mut();
        nodes.find(|node| node.id == id).unwrap().body = text.into();
        project
    }

    #[test]
    fn a_node_that_comes_back_is_selected_and_what_was_typed_is_saved_after_that() {
        let mut model = sample();
        let before = model.project.clone();
        delete(&mut model, "card");
        let change = model.undo[0].clone();
        write(&mut model, "paynote", "Mine");
        assert!(!Message::Undo.ends_typing());
        let Message::Applied(done) = made(&model, Verb::Undo, "card", loaded(before)) else {
            unreachable!()
        };
        let effects = update(&mut model, Message::Undone(change.clone(), done));
        assert_eq!(saves(&effects), [("paynote", None, Some("Mine"))]);
        assert_eq!(model.selected.as_deref(), Some("card"));
        assert!(!model.focus && model.typing.editing.is_none());
        assert_eq!(model.notice, None, "it worked");
    }

    #[test]
    fn a_name_that_could_not_be_saved_goes_with_its_node() {
        let mut model = sample();
        name(&mut model, "card", "Mine");
        delete(&mut model, "card");
        assert!(model.typing.naming.is_none());
        assert!(model.problems.all(&[]).is_empty());
    }

    #[test]
    fn terminals_that_others_left_are_closed_unless_their_node_is_back() {
        let mut model = sample();
        let [gone, back] = ["gone", "dev"].map(terminal_of);
        let running = Running {
            terminal: Some(back.clone()),
            ..Default::default()
        };
        let local = Local {
            closing: vec![gone.clone(), back],
            nodes: [("dev".into(), running)].into(),
            ..Default::default()
        };
        let project = model.project.clone();
        let effects = update(
            &mut model,
            Message::Loaded(Ok(Loaded {
                local,
                ..loaded(project)
            })),
        );
        assert!(matches!(&effects[..], [Effect::Close(t)] if *t == gone));
    }

    #[test]
    fn mending_a_file_leaves_what_it_has_nothing_to_do_with() {
        let mut model = sample();
        update(&mut model, Message::Loaded(Err("pay.md".into())));
        update(&mut model, Message::News(News::StillOpen("no".into())));
        let project = model.project.clone();
        update(&mut model, Message::Loaded(Ok(loaded(project))));
        let [problem] = model.problems.all(&[])[..] else {
            panic!("the terminal is still open");
        };
        assert!(problem.starts_with("A terminal is"));
    }

    /// The project with this node's title or text changed, as if by somebody else.
    fn changed(model: &Model, id: &str, change: impl Fn(&mut Node)) -> Project {
        let mut project = model.project.clone();
        change(project.nodes.iter_mut().find(|node| node.id == id).unwrap());
        project
    }

    fn write(model: &mut Model, id: &str, text: &str) {
        update(model, Message::Open(id.into()));
        update(model, Message::EditText(None));
        update(model, Message::TextTyped(text.into()));
    }

    fn name(model: &mut Model, id: &str, name: &str) {
        let (node, row) = (id.into(), None);
        update(model, Message::Rename { node, row });
        update(model, Message::NameTyped(name.into()));
    }

    /// What's saved of each node: its ID, title and text.
    fn saves(effects: &[Effect]) -> Vec<(&str, Option<&str>, Option<&str>)> {
        let edits = effects.iter().filter_map(|effect| match effect {
            Effect::Save(Save::Edit(edit)) => Some(edit),
            _ => None,
        });
        edits
            .map(|edit| (&edit.node[..], edit.title.as_deref(), edit.text.as_deref()))
            .collect()
    }

    #[test]
    fn claude_can_rename_a_note_while_the_user_types_in_it() {
        let mut model = sample();
        write(&mut model, "paynote", "Mine");
        let project = changed(&model, "paynote", |node| node.title = "Paying".into());
        let version = project.get("paynote").unwrap().version();
        update(&mut model, Message::Loaded(Ok(loaded(project))));
        let effects = update(&mut model, Message::Save);
        assert_eq!(saves(&effects), [("paynote", None, Some("Mine"))]);
        let [Effect::Save(Save::Edit(edit))] = &effects[..] else {
            panic!("{effects:?}");
        };
        assert!(edit.seen.same_content(version));
        assert!(model.typing.conflict(None).is_none());
    }

    #[test]
    fn a_changed_text_waits_for_the_users_choice() {
        let mut model = sample();
        write(&mut model, "paynote", "Mine");
        let project = changed(&model, "paynote", |node| node.body = "Theirs".into());
        update(&mut model, Message::Loaded(Ok(loaded(project))));
        assert!(update(&mut model, Message::Save).is_empty());
        assert_eq!(model.typing.conflict(None).unwrap().1.text, "Mine");
        let effects = update(&mut model, Message::KeepMine("paynote".into()));
        assert_eq!(saves(&effects), [("paynote", None, Some("Mine"))]);
    }

    #[test]
    fn an_empty_or_unchanged_name_saves_nothing() {
        let mut model = sample();
        let title = model.project.get("card").unwrap().title.clone();
        for text in ["", "  ", &title] {
            name(&mut model, "card", text);
            assert!(update(&mut model, Message::NameDone).is_empty());
            assert!(model.typing.naming.is_none(), "{text:?}");
        }
    }

    #[test]
    fn a_name_that_somebody_else_changed_needs_a_second_enter() {
        let mut model = sample();
        name(&mut model, "card", "Mine");
        let project = changed(&model, "card", |node| node.title = "Theirs".into());
        update(&mut model, Message::Loaded(Ok(loaded(project))));
        assert!(update(&mut model, Message::NameDone).is_empty());
        assert!(update(&mut model, Message::StopTyping).is_empty());
        let effects = update(&mut model, Message::NameDone);
        assert_eq!(saves(&effects), [("card", Some("Mine"), None)]);
    }

    #[test]
    fn the_name_and_the_text_of_a_node_are_one_edit() {
        let mut model = sample();
        write(&mut model, "paynote", "Mine");
        name(&mut model, "paynote", "Paying");
        let effects = update(&mut model, Message::StopTyping);
        assert_eq!(saves(&effects), [("paynote", Some("Paying"), Some("Mine"))]);
    }

    #[test]
    fn the_window_closes_at_once_unless_something_is_unsaved() {
        let mut model = sample();
        update(&mut model, Message::Closing);
        assert!(model.closing == Closing::Yes);

        let mut model = sample();
        write(&mut model, "paynote", "Mine");
        update(&mut model, Message::Closing);
        assert!(model.closing == Closing::Warned);
        update(&mut model, Message::Closing);
        assert!(model.closing == Closing::Yes);
    }

    #[test]
    fn the_rules_hear_of_no_program_while_rex_is_away() {
        let mut model = sample();
        let doing = [
            ("dev", Doing::Working(String::new())),
            ("card", Doing::NeedsYou("?".into())),
        ];
        update(&mut model, says(doing));
        let known = model.known_programs();
        assert_eq!(
            (&known[&terminal_of("dev")], &known[&terminal_of("card")]),
            (&Program::Working(String::new()), &Program::Resting)
        );
        let away = News::Offline("Rex isn't running".into());
        update(&mut model, Message::News(away));
        assert!(model.known_programs().is_empty());
    }

    #[test]
    fn nobody_needs_the_user_while_rex_is_away() {
        let mut model = sample();
        ask(&mut model, &["dev"]);
        let away = News::Offline("Rex isn't running".into());
        update(&mut model, Message::News(away));
        assert!(update(&mut model, Message::NextNeeding).is_empty());
        assert_eq!(model.problems.all(&[]), ["Rex isn't running"]);
        update(&mut model, Message::News(News::Online));
        assert!(!update(&mut model, Message::NextNeeding).is_empty());
    }
}
