//! What each message changes. Nothing here touches the window, the files or Rex.

use crate::auto_sleep;
use crate::dragging::{self, Drop, Step, from_card_dot::add_edge_after_card_dot_drop};
use crate::undo_toast::ForgottenCardPlace;
use crate::{
    desktop_notifications::{self, DesktopNotification},
    edges,
    edges::Field,
    edges::TableMessage,
    editing::Leave,
    editing::Save,
    editing::update::{
        edit_text, leave_name, rename, save, saved, start_naming, stop_typing, tick, use_done,
    },
    model::CardBeingDragged,
    model::Closing,
    model::LostName,
    model::Model,
    model::OpenFailure,
    model::OpenFailureReason,
    model::mistakes,
    programs::ConnectionNews,
    projects_in_sidebar, search, undo_toast,
};
use cipo_core::hand_placed_cards::{
    HowADroppedCardIsPlaced, TopLeftCorner, place_of_card_while_it_is_dragged,
    resting_place_of_dropped_card,
};
use cipo_core::{
    AppliedChange, Collapsed, Command, Effect as Outside, FileProblem, Graph, Kind, LoadedProject,
    LocalRunningState, NewNode, Node, ProgramStatuses, Project, Refusal, RexTerminalAddress,
    Source, UndoableChange, Verb, clock, fork, layout, renamed,
};
use std::{collections::BTreeSet, fmt, mem, path::PathBuf};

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
    /// Pins the node, or takes its pin away.
    Pin(String),
    /// Alt with an arrow key, on the row with this key.
    MoveRow(String, Step),
    /// A row with this key was dragged and let go.
    DropRow(String, Drop),
    /// The dot under one card was dragged onto another, and this kind was chosen in the menu that opened.
    AddEdgeAfterCardDotDrop {
        from_node: String,
        to_node: String,
        kind: String,
    },
    /// Once a minute, with the time in seconds since 1970.
    Minute(u64),
    /// The block of the selected note that starts on this line was dragged in front of the block that starts
    /// on `before_line`, or to the end, keeping its level or a level under the section above. A heading takes
    /// its section along.
    MoveSection {
        from_line: usize,
        before_line: Option<usize>,
        nest_under_section_above: bool,
    },
    /// A card was dragged this far on the map, in the map's own pixels.
    PlaceCard {
        node: String,
        dx: f32,
        dy: f32,
        how: HowADroppedCardIsPlaced,
    },
    /// The same while the card is still held, to show where it would land.
    CardDragged {
        node: String,
        dx: f32,
        dy: f32,
        how: HowADroppedCardIsPlaced,
    },
    /// It was let go where it started, or the drag was cancelled.
    CardDragCancelled,
    /// The card that the user put somewhere themselves goes back where the layout puts it.
    PutCardBackInLayout(String),
    /// What the settings screen chose.
    SaveSettings(cipo_core::SettingsScreenValues),
    /// Light, dark or the system's colours, picked in settings. It takes effect at once, on this computer.
    ChooseColorTheme(cipo_core::ColorThemeChoice),
    /// This computer's list of projects was read, with the maps found in the folder that the settings scan, or
    /// why it couldn't be looked through.
    ProjectsOnThisComputerRead {
        known: cipo_core::ProjectsOnThisComputer,
        maps_in_scanned_folder: Result<Vec<PathBuf>, String>,
    },
    /// Shows the tree of another project in its section of the sidebar, or hides it again.
    ToggleProjectSection(PathBuf),
    /// Another project's files were read for its section.
    OtherProjectRead {
        folder: PathBuf,
        read: Result<LoadedProject, String>,
    },
    /// Opens another project in this window, with this node of it selected.
    OpenOtherProject {
        folder: PathBuf,
        node: Option<String>,
    },
    /// Takes a project out of the sidebar. Its files stay as they are.
    RemoveProjectFromSidebar(PathBuf),
    /// The folder that the settings scan for maps, as typed. Empty for none.
    ChooseFolderScannedForMaps(String),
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
    EditText(Option<TextClick>),
    TextTyped(String),
    /// The cursor in the source of a note is on another line now.
    NoteSourceCursorMovedToLine(usize),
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
    Loaded(Result<LoadedProject, String>),
    /// What only this computer knows was read again.
    Local(LocalRunningState),
    /// The conversations that Claude Code still has.
    Transcripts(BTreeSet<String>),
    /// What became of a command.
    Applied(Result<AppliedChange, Failed>),
    /// What became of taking back this change.
    Undone(UndoableChange, Result<AppliedChange, Failed>),
    /// What became of something that was typed.
    Saved(Save, Result<AppliedChange, Failed>),
    News(ConnectionNews),
    /// The window got the keyboard, or lost it to another window.
    WindowFocusChanged(bool),
    /// The user clicked the desktop notification about the node with this ID.
    DesktopNotificationClicked(String),
    /// The desktop took it away, or the user closed it.
    DesktopNotificationClosed(String),
    /// The desktop has no way to show them, for this reason.
    DesktopNotificationsCantBeShown(String),
    /// What Rex sends for a node's terminal can't be shown.
    Unreadable {
        node: String,
        reason: String,
    },
}

/// Where the user clicked in a text.
pub struct TextClick {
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
    ApplyKnowing(Command, ProgramStatuses),
    /// Ask what the programs of these nodes are doing, and then do this.
    LookFirst {
        command: Command,
        nodes: Vec<String>,
    },
    /// Take back this change.
    Undo(UndoableChange),
    /// Hide the toast in a moment, counted from now.
    HideNoticeSoon,
    /// Save what was typed. The answer is `Message::Saved`.
    Save(Save),
    /// Save the texts in a moment, unless that's planned already.
    SaveSoon,
    /// Try again later, unless something is saved sooner.
    SaveLater,
    /// End the program of a node that was deleted or archived.
    Close(RexTerminalAddress),
    /// Change the pins, as the model has them now.
    SavePins,
    /// The same for the places of cards.
    SavePlaces,
    /// The same for the colour theme.
    SaveColorTheme,
    /// Write these into `cipo.toml`.
    SaveSettings(cipo_core::SettingsScreenValues),
    /// Read another project's files, for its section of the sidebar.
    ReadOtherProject(PathBuf),
    /// Open that project in this window instead, and select this node of it.
    SwitchToProject {
        folder: PathBuf,
        node: Option<String>,
    },
    /// Take it out of this computer's list of projects.
    RemoveProjectFromSidebar(PathBuf),
    /// Note this folder, as typed, as the one to scan for maps, and scan it. Empty for none.
    SaveFolderScannedForMaps(String),
    /// Make a git worktree for the node, and move its folder there.
    Worktree(String),
    /// Make the node for a fork. Its program copies this conversation when it first starts.
    Fork {
        command: Command,
        from: String,
    },
    /// Start the program of the node with this ID, without opening it.
    Start(String),
    /// End it.
    Sleep(String),
    /// End it, if nothing would be lost, and say nothing if it isn't.
    Doze(String),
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
    /// Show it on the desktop, in place of the node's last one.
    ShowDesktopNotification(DesktopNotification),
    /// Take the desktop notification of the node with this ID away.
    WithdrawDesktopNotification(String),
    /// Raise the window and give it the keyboard, after a click on a desktop notification.
    BringWindowToFront,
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
    let mut effects = take(model, message);
    end_opening(model);
    if let Some(reason) = edges::drop_renamed(model) {
        model.problems.lost_name = Some(LostName::Left(reason));
    }
    effects.extend(desktop_notifications::withdraw_those_no_longer_needed(
        model,
    ));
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
        Message::Undo => return undo_toast::undo(model),
        Message::HideNotice => model.notice = None,
        Message::Table(message) => return edges::update(model, message),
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
            edges::reset(model);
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
            let kind = model.typing.named_kind().map(edges::key_of);
            model.typing.naming = None;
            return kind.map(Effect::FocusKind).into_iter().collect();
        }
        Message::NameLeft => return leave_name(model, Leave::Elsewhere),
        Message::EditText(place) => edit_text(model, place),
        Message::TextTyped(text) => {
            let unsaved = model.typing.type_text(text);
            return unsaved.then_some(Effect::SaveSoon).into_iter().collect();
        }
        Message::NoteSourceCursorMovedToLine(line) => model.typing.move_cursor_to_line(line),
        Message::TextDone | Message::StopTyping => return stop_typing(model),
        Message::Save => return save(model, None),
        Message::KeepMine(node) => {
            let new = model.typing.keep_mine(&model.project, &node);
            return new.map_or_else(|| save(model, None), |new| vec![Effect::Save(new)]);
        }
        Message::UseTheirs(node) => {
            let told = undo_toast::dropped(model, &node);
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
        Message::Local(local) => use_local(model, local),
        Message::Pin(node) => return pin(model, &node),
        Message::MoveRow(key, way) => return dragging::step(model, &key, way),
        Message::DropRow(key, drop) => return dragging::dropped(model, &key, drop),
        Message::AddEdgeAfterCardDotDrop {
            from_node,
            to_node,
            kind,
        } => return add_edge_after_card_dot_drop(from_node, to_node, kind),
        Message::Minute(now) => return auto_sleep::tick(model, now),
        Message::PlaceCard { node, dx, dy, how } => {
            return place_card(model, node, dx, dy, how);
        }
        Message::CardDragged { node, dx, dy, how } => {
            model.card_being_dragged = card_being_dragged(model, node, dx, dy, how);
        }
        Message::CardDragCancelled => model.card_being_dragged = None,
        Message::PutCardBackInLayout(node) => return put_card_back_in_layout(model, &node),
        Message::MoveSection {
            from_line,
            before_line,
            nest_under_section_above,
        } => {
            use crate::editing::text::NestingOfMovedSection::*;
            let nesting = match nest_under_section_above {
                true => NestUnderSectionAbove,
                false => KeepLevel,
            };
            return crate::editing::update::move_section(model, from_line, before_line, nesting);
        }
        Message::SaveSettings(chosen) => return vec![Effect::SaveSettings(chosen)],
        Message::ProjectsOnThisComputerRead {
            known,
            maps_in_scanned_folder,
        } => projects_in_sidebar::projects_on_this_computer_read(
            model,
            known,
            maps_in_scanned_folder,
        ),
        Message::ToggleProjectSection(folder) => {
            return projects_in_sidebar::toggle_project_section(model, folder);
        }
        Message::OtherProjectRead { folder, read } => {
            projects_in_sidebar::other_project_read(model, folder, read);
        }
        Message::OpenOtherProject { folder, node } => {
            return projects_in_sidebar::open_other_project(model, folder, node);
        }
        Message::RemoveProjectFromSidebar(folder) => {
            return projects_in_sidebar::remove_project_from_sidebar(model, folder);
        }
        Message::ChooseFolderScannedForMaps(text) => {
            return projects_in_sidebar::choose_folder_scanned_for_maps(&text);
        }
        Message::ChooseColorTheme(choice) => {
            model.local.color_theme = choice;
            return vec![Effect::SaveColorTheme];
        }
        Message::Transcripts(transcripts) => model.transcripts = transcripts,
        Message::Applied(Ok(done)) => return applied(model, done),
        Message::Undone(change, Ok(done)) => return undone(model, change, done),
        Message::Applied(Err(failed)) | Message::Undone(_, Err(failed)) => match failed {
            Failed::Refused(refusal) => model.problems.refused = Some(refusal.to_string()),
            Failed::Broken(reason) => model.problems.broken = Some(reason),
        },
        Message::Saved(save, result) => return saved(model, save, result),
        Message::News(ConnectionNews::Looked { command, programs }) => {
            return vec![Effect::ApplyKnowing(command, programs)];
        }
        Message::News(ConnectionNews::ProgramAskedForAttention { node, request }) => {
            return desktop_notifications::program_asked_for_attention(model, &node, &request);
        }
        Message::WindowFocusChanged(focused) => {
            desktop_notifications::window_focus_changed(model, focused);
        }
        Message::DesktopNotificationClicked(node) => {
            let mut effects = vec![Effect::BringWindowToFront];
            if desktop_notifications::notification_is_gone(model, &node) {
                effects.extend(take(model, Message::Open(node)));
            }
            return effects;
        }
        Message::DesktopNotificationClosed(node) => {
            desktop_notifications::notification_is_gone(model, &node);
        }
        Message::DesktopNotificationsCantBeShown(reason) => {
            desktop_notifications::cant_be_shown(model, &reason);
        }
        Message::News(news) => take_in(model, news),
        Message::Unreadable { node, reason } => {
            unopened(model, node, OpenFailureReason::Unreadable, &reason)
        }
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
            | Self::Pin(_)
            | Self::MoveRow(..)
            | Self::DropRow(..)
            | Self::AddEdgeAfterCardDotDrop { .. }
            | Self::SwitchView
            | Self::ToggleArchive
            | Self::NextNeeding
            | Self::NextMatch { .. }
            | Self::Create { .. }
            | Self::Do { .. }
            | Self::PutCardBackInLayout(_)
            | Self::GoTo(_)
            | Self::GoToMain(_)
            | Self::Follow(_)
            | Self::Rename { .. }
            | Self::EditText(_)
            | Self::Tick(_)
            | Self::MoveSection { .. }
            | Self::OpenOtherProject { .. }
            | Self::DesktopNotificationClicked(_)
            | Self::Closing => true,
            Self::Table(message) => message.ends_typing(),
            Self::NameTyped(_)
            | Self::NameDone
            | Self::NameCancelled
            | Self::NameLeft
            | Self::TextTyped(_)
            | Self::NoteSourceCursorMovedToLine(_)
            | Self::TextDone
            | Self::StopTyping
            // The user can go on typing after it.
            | Self::Undo
            | Self::Minute(_)
            | Self::PlaceCard { .. }
            | Self::CardDragged { .. }
            | Self::CardDragCancelled
            | Self::SaveSettings(_)
            | Self::ChooseColorTheme(_)
            | Self::ProjectsOnThisComputerRead { .. }
            | Self::ToggleProjectSection(_)
            | Self::OtherProjectRead { .. }
            | Self::RemoveProjectFromSidebar(_)
            | Self::ChooseFolderScannedForMaps(_)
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
            | Self::WindowFocusChanged(_)
            | Self::DesktopNotificationClosed(_)
            | Self::DesktopNotificationsCantBeShown(_)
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
                | Self::DesktopNotificationClicked(_)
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

/// It stays where it was let go, on this computer, whatever the map's layout does around it: lined up with a
/// card nearby, unless Shift was held, and never over another card.
fn place_card(
    model: &mut Model,
    node: String,
    dx: f32,
    dy: f32,
    how: HowADroppedCardIsPlaced,
) -> Vec<Effect> {
    model.card_being_dragged = None;
    let Some(dragged) = card_being_dragged(model, node, dx, dy, how) else {
        return vec![];
    };
    let rest = dragged.comes_to_rest_at;
    let place = [rest.x.round() as i32, rest.y.round() as i32];
    let node = dragged.node;
    model.local.places.insert(node, place);
    vec![Effect::SavePlaces]
}

/// Where the card would come to rest if it were let go this far from where the map shows it now.
fn card_being_dragged(
    model: &Model,
    node: String,
    dx: f32,
    dy: f32,
    how: HowADroppedCardIsPlaced,
) -> Option<CardBeingDragged> {
    let map = layout::map(&model.graph(), &model.collapsed);
    let map = layout::placed(map, &model.local.places);
    let card = map.cards.iter().find(|card| card.id == node)?;
    let under_the_pointer = TopLeftCorner {
        x: card.x + dx,
        y: card.y + dy,
    };
    let other_cards: Vec<_> = map
        .cards
        .iter()
        .filter(|card| card.id != node)
        .cloned()
        .collect();
    Some(CardBeingDragged {
        drawn_at: place_of_card_while_it_is_dragged(under_the_pointer, &other_cards, how),
        comes_to_rest_at: resting_place_of_dropped_card(under_the_pointer, &other_cards, how),
        node,
    })
}

/// Only on this computer, like placing it. The toast offers to put it back where the user had it.
fn put_card_back_in_layout(model: &mut Model, node: &str) -> Vec<Effect> {
    let Some(place) = model.local.places.remove(node) else {
        return vec![];
    };
    let title = model.project.get(node).map(|node| node.title.clone());
    let forgotten = ForgottenCardPlace {
        node: node.into(),
        title: title.unwrap_or_default(),
        place,
    };
    vec![
        Effect::SavePlaces,
        undo_toast::forgot_card_place(model, forgotten),
    ]
}

/// Only the order of rows changes.
fn pin(model: &mut Model, node: &str) -> Vec<Effect> {
    if model.local.is_pinned(node) {
        model.local.unpin(node);
    } else {
        model.local.pin(node, clock::seconds(), false);
    }
    vec![Effect::SavePins]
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
        | Verb::MoveEdge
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
        Verb::Worktree => if_possible(model, verb, node, Effect::Worktree),
        Verb::Fork => {
            let running = model.local.nodes.get(&node);
            let from = running.and_then(|running| running.claude_session.clone());
            let new = model.project.get(&node).map(|it| fork(it, &model.followed));
            match (new, from) {
                (Some(new), Some(from)) => if_possible(model, verb, node, |_| Effect::Fork {
                    command: Command::Create(new),
                    from,
                }),
                _ => vec![],
            }
        }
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

fn applied(model: &mut Model, mut done: AppliedChange) -> Vec<Effect> {
    // Otherwise a node with a broken file would look new.
    done.before = done.before.keep_last_good(&model.project);
    let AppliedChange { verb, node, .. } = &done;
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
        effects.extend(edges::removed(model, &done));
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
            // Made with `New node`, so it would be lost among the loose ones.
            if model.project.incoming(&node).next().is_none() {
                model.local.pin(&node, clock::seconds(), true);
                effects.push(Effect::SavePins);
            }
        }
        Verb::Delete | Verb::Archive => effects.extend(show_on_map(model, source.as_deref())),
        Verb::Restore => effects.extend(show_back(model, &node)),
        Verb::AddEdge => {
            search::added(model, &before);
            effects.extend(edges::added(model, &before));
        }
        Verb::RemoveEdge | Verb::MoveEdge | Verb::EditKind => {}
        // The others aren't the window's commands, or have an answer of their own.
        Verb::Undo
        | Verb::Edit
        | Verb::Resume
        | Verb::Fork
        | Verb::Worktree
        | Verb::Recap
        | Verb::Sleep => {}
    }
    effects
}

fn undone(model: &mut Model, change: UndoableChange, done: AppliedChange) -> Vec<Effect> {
    let node = done.node.clone();
    let mut effects = use_done(model, done);
    effects.extend(
        crate::dragging::unpin_row_moved_to_the_top_level_once_its_edge_is_back(model, &change),
    );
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
        edges::reset(model);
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

pub(crate) fn use_loaded(model: &mut Model, loaded: LoadedProject) -> Vec<Effect> {
    let again = use_project(model, loaded.project);
    use_local(model, loaded.local);
    let told = undo_toast::follow(model, loaded.undo, loaded.at);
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
    edges::follow(model, &before);
    leave_restored(model, &before);
    close_missing(model);
    search::reload(model);
    if let Some(kind) = edges::keep_name(model) {
        let reason = format!("\"{kind}\" isn't renamed: its edge is gone.");
        model.problems.refused = Some(reason);
    }
    again
}

/// A file can be read while it's only half saved. So something new is only told once the files stay as they are,
/// but what was told already follows them.
fn follow_mistakes(model: &mut Model, project: &Project) -> Option<Effect> {
    let told = mem::take(&mut model.problems.mistakes);
    let is_told = |flaw: &FileProblem| told.iter().any(|told| told.place == flaw.place);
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
pub(crate) fn close_missing(model: &mut Model) {
    let is_shown = |node: &Node| model.archive || !model.is_archived(node);
    if !model.selected().is_some_and(is_shown) && !model.typing.is_orphan() {
        deselect(model);
    }
}

fn take_in(model: &mut Model, news: ConnectionNews) {
    match news {
        ConnectionNews::Online => model.problems.offline = None,
        ConnectionNews::Offline(reason) => model.problems.offline = Some(reason),
        ConnectionNews::Doing(programs) => model.programs = programs,
        // They have effects, so `take` does them.
        ConnectionNews::Looked { .. } | ConnectionNews::ProgramAskedForAttention { .. } => {}
        ConnectionNews::Refused(reason) => model.problems.refused = Some(reason),
        ConnectionNews::Unreached(node) => {
            let title = title_of(model, &node);
            let why = format!("\"{title}\" can't take messages. Sleep and resume it.");
            model.problems.refused = Some(why);
        }
        ConnectionNews::Opened(node) => opened(model, &node),
        ConnectionNews::Failed { node, reason } => {
            unopened(model, node, OpenFailureReason::DidNotStart, &reason)
        }
        ConnectionNews::StillOpen { terminal, reason } => {
            if model.problems.still_open.insert(terminal) {
                model.problems.refused = Some(format!("A terminal is still open: {reason}"));
            }
        }
    }
}

/// A terminal that's closed since can be told about again, if it's ever back.
fn use_local(model: &mut Model, local: LocalRunningState) {
    let closing = |terminal: &RexTerminalAddress| local.closing.contains(terminal);
    model.problems.still_open.retain(closing);
    model.local = local;
}

/// Stays until the node opens after all, or is gone.
fn unopened(model: &mut Model, node: String, why: OpenFailureReason, reason: &str) {
    opened(model, &node);
    let title = title_of(model, &node);
    let what = match why {
        OpenFailureReason::DidNotStart => "didn't start",
        OpenFailureReason::Unreadable => "can't be shown",
    };
    let problem = format!("{title} {what}: {reason}");
    let unopened = OpenFailure { node, why, problem };
    model.problems.unopened.insert(0, unopened);
}

fn title_of<'a>(model: &'a Model, node: &'a str) -> &'a str {
    model.project.node(node).map_or(node, |node| &node.title)
}

fn opened(model: &mut Model, node: &str) {
    model.problems.unopened.retain(|u| u.node != node);
}

#[cfg(test)]
pub(crate) mod tests;
