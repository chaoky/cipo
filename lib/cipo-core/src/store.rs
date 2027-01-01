//! The only place that changes the project's nodes. The window and every `cipo mcp` do it at the same
//! time, and each of them can be stopped at any moment.
//!
//! A change is written down whole before it's made, in `.local/pending.json`. Whoever uses the project
//! next finishes one that was interrupted, so Cipó never sees half of it.

use crate::{
    Actor, Command, Edge, Effect, LocalRunningState, Node, ProgramStatuses, Project, Refusal,
    RexTerminalAddress, RuleContext, Settings, Verb, clock, command::Change,
    command::NO_CONVERSATION_STATES, command::Write, command::apply, edges::kinds::settled, files,
    files::cipo_folder, files::local_folder, files::map_has_started, files::read_bytes,
    files::sync_folder, fs, fs::File, label, project::Texts, undo, undo::UndoableChange,
    undo::entry::ChangeableFile, undo::entry::Entry, undo::entry::FileChange, undo::entry::Move,
    undo::entry::NodeFolder, undo::entry::State, undo::log, undo::undoables,
};
use anyhow::{Context, Result, bail, ensure};
use std::path::{Path, PathBuf};

pub use crate::undo::own_latest;

const PENDING: &str = "pending.json";

/// The project, and what only means something on this computer.
#[derive(Clone, Debug)]
pub struct LoadedProject {
    pub project: Project,
    pub local: LocalRunningState,
    /// The changes that can be taken back one after the other, the latest first.
    pub undo: Vec<UndoableChange>,
    /// Compares with the ID of a change: a higher one came later.
    pub at: u64,
}

impl LoadedProject {
    /// While holding the lock, so that no change is made meanwhile.
    fn new(folder: &Path, project: Project, local: LocalRunningState) -> Self {
        Self {
            undo: undoables(folder, &project),
            project,
            local,
            at: clock::nanoseconds(),
        }
    }
}

/// A change that was made.
#[derive(Clone, Debug)]
pub struct AppliedChange {
    /// How everything is now.
    pub loaded: LoadedProject,
    /// How the project was, with what's deleted now.
    pub before: Project,
    pub verb: Verb,
    /// The node it was about.
    pub node: String,
    /// For the caller to do. Closing is noted too, so the window finishes what the caller doesn't.
    pub effects: Vec<Effect>,
    /// What didn't work besides, for the user to know.
    pub warning: Option<String>,
}

/// Reads everything. A mistake in `running.toml` doesn't hide the nodes: it's reported when a program is
/// needed, and every change reads the file again.
pub fn load(folder: &Path) -> Result<LoadedProject> {
    let _lock = lock_for_reading(folder)?;
    let project = Project::read(folder)?;
    let local = LocalRunningState::load(folder).unwrap_or_default();
    Ok(LoadedProject::new(folder, project, local))
}

/// Does what a command says. A refusal changes nothing. An error means that files can't be used.
///
/// The effects are left to the caller, because nobody should wait for Rex while holding the lock.
pub fn change(
    folder: &Path,
    command: Command,
    actor: &Actor,
    programs: &ProgramStatuses,
) -> Result<Result<AppliedChange, Refusal>> {
    let _lock = lock(folder)?;
    match plan(folder, command, actor, programs)? {
        Ok(plan) if plan.entry.is_empty() => Ok(Ok(plan.done(folder, None))),
        Ok(plan) => plan.carry_out(folder),
        Err(refusal) => Ok(Err(refusal)),
    }
}

/// What the settings screen chose, written into `cipo.toml`. It's not in the change log, because it's
/// the user's own choice, made in plain sight.
pub fn save_settings(folder: &Path, chosen: crate::settings::SettingsScreenValues) -> Result<()> {
    let _lock = lock(folder)?;
    let path = cipo_folder(folder).join(crate::settings::SETTINGS);
    let old = match std::fs::read_to_string(&path) {
        Ok(text) => Some(text),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => None,
        Err(e) => return Err(e).with_context(|| format!("{} can't be read", path.display())),
    };
    let text = crate::settings::with_chosen(old.as_deref(), chosen)?;
    files::write(&path, &text)
}

/// Takes back a change. What came later stays as it is, or this is refused.
pub fn undo(
    folder: &Path,
    offer: &UndoableChange,
    actor: &Actor,
) -> Result<Result<AppliedChange, Refusal>> {
    let _lock = lock(folder)?;
    let plan = match plan_undo(folder, offer, actor)? {
        Ok(plan) => plan,
        Err(refusal) => return Ok(Err(refusal)),
    };
    let done = plan.carry_out(folder)?;
    Ok(done.map_err(|refusal| match refusal {
        Refusal::Changed { title } => Refusal::Moved { title },
        other => other,
    }))
}

fn plan_undo(
    folder: &Path,
    offer: &UndoableChange,
    actor: &Actor,
) -> Result<Result<Plan, Refusal>> {
    let undone = match undo::allowed(folder, offer, actor) {
        Ok(undone) => undone,
        Err(refusal) => return Ok(Err(refusal)),
    };
    let (before, texts) = Project::read_with_texts(folder)?;
    let earlier = match undo::Draft::new(&before).without(&undone) {
        Ok(earlier) => earlier,
        Err(refusal) => return Ok(Err(refusal)),
    };
    let files = undo::files(folder, &undone, earlier, &before, &texts)?;
    let moves: Vec<_> = undone.moves.iter().rev().map(Move::back).collect();
    let after = with_changes(&before, &files, &moves, &undone.loose)?;
    let entry = Entry {
        id: clock::nanoseconds(),
        at: clock::seconds(),
        by: actor.clone(),
        did: Verb::Undo,
        loose: vec![],
        undoes: Some(undone.id),
        files,
        moves,
        close: vec![],
        ..undone
    };
    Ok(Ok(Plan {
        entry,
        before,
        after,
        effects: vec![],
    }))
}

/// Everything as it is. The terminals of nodes that are back are no longer to be closed.
pub fn settle(folder: &Path) -> Result<LoadedProject> {
    // A map without its first node has nothing to close, and taking the lock would start it.
    if !map_has_started(folder) {
        return load(folder);
    }
    let _lock = lock(folder)?;
    let project = Project::read(folder)?;
    let local = settle_locked(folder, &project)?;
    Ok(LoadedProject::new(folder, project, local))
}

fn settle_locked(folder: &Path, project: &Project) -> Result<LocalRunningState> {
    let local = LocalRunningState::load(folder)?;
    let closing = local.to_close(project);
    if closing == local.closing {
        return Ok(local);
    }
    LocalRunningState::update_locked(folder, |local| local.closing = closing)
}

/// A program that was just started for a node.
#[derive(Clone, Debug)]
pub struct Started {
    pub terminal: RexTerminalAddress,
    /// The conversation it goes on with, if it's an agent.
    pub claude_session: Option<String>,
    /// That conversation starts now.
    pub is_new: bool,
}

/// Notes a program that was just started for a node. `false` if the node was deleted or archived meanwhile: then
/// its terminal is to be closed, as if that had come after this.
pub fn note_started(
    folder: &Path,
    id: &str,
    started: Started,
    prepare: impl FnOnce(&mut LocalRunningState),
) -> Result<bool> {
    let _lock = lock(folder)?;
    // While the nodes can't be read, nobody knows, and nobody closes anything.
    let is_there = Project::read(folder).map_or(true, |project| project.has(id));
    LocalRunningState::update_locked(folder, |local| {
        prepare(local);
        if !is_there {
            local.closing.push(started.terminal.clone());
        }
        let running = local.nodes.entry(id.into()).or_default();
        running.terminal = Some(started.terminal);
        if let Some(session) = started.claude_session {
            running.follow(session, started.is_new);
        }
    })?;
    Ok(is_there)
}

/// The terminal of a node that's gone or archived, taken from the node to be closed.
#[derive(Debug)]
pub struct Closing {
    pub terminal: RexTerminalAddress,
    node: Option<String>,
}

/// Decides in one step that a terminal goes, so that undo either comes first and keeps it, or brings the
/// node back without it. `None` if its node is there. While the nodes can't be read, nobody knows.
pub fn start_closing(folder: &Path, terminal: &RexTerminalAddress) -> Result<Option<Closing>> {
    let _lock = lock(folder)?;
    let Ok(project) = Project::read(folder) else {
        return Ok(None);
    };
    if !settle_locked(folder, &project)?.closing.contains(terminal) {
        return Ok(None);
    }
    let mut node = None;
    LocalRunningState::update_locked(folder, |local| node = local.release(terminal))?;
    let terminal = terminal.clone();
    Ok(Some(Closing { terminal, node }))
}

impl Closing {
    /// Notes how it went. A terminal that's still open belongs to its node again, if that comes back.
    pub fn end(self, folder: &Path, is_closed: bool) -> Result<()> {
        let change = |local: &mut LocalRunningState| match self.node {
            _ if is_closed => local.closed(&self.terminal),
            Some(node) => local.give_back(&node, &self.terminal),
            None => {}
        };
        LocalRunningState::update(folder, change).map(drop)
    }
}

/// What the user calls a file. `gone` is for a node that isn't there, which only undo can be about.
fn title_of(place: &ChangeableFile, project: &Project, gone: String) -> String {
    match place.id() {
        Some(id) => project.node(id).map_or(gone, |node| node.title.clone()),
        None => place.to_string(),
    }
}

/// A change that's allowed, but not made yet.
struct Plan {
    entry: Entry,
    before: Project,
    after: Project,
    effects: Vec<Effect>,
}

fn plan(
    folder: &Path,
    command: Command,
    actor: &Actor,
    programs: &ProgramStatuses,
) -> Result<Result<Plan, Refusal>> {
    let (before, texts) = Project::read_with_texts(folder)?;
    let local = LocalRunningState::load(folder)?;
    let now = RuleContext {
        project: &before,
        local: &local,
        programs,
        conversation_states: &NO_CONVERSATION_STATES,
        has_rex: true,
    };
    let change = match apply(&now, command, actor) {
        Ok(change) => change,
        Err(refusal) => return Ok(Err(refusal)),
    };
    let mut files = file_changes(folder, &change.writes, &before, &texts)?;
    let after = with_changes(&before, &files, &change.moves, &[])?;
    files.extend(settings_change(
        folder,
        &change,
        &before,
        &after,
        texts.settings,
    )?);
    let after = with_changes(&before, &files, &change.moves, &[])?;
    Ok(Ok(Plan {
        entry: entry(actor, &change, &before, &after, files),
        before,
        after,
        effects: change.effects,
    }))
}

impl Plan {
    fn carry_out(self, folder: &Path) -> Result<Result<AppliedChange, Refusal>> {
        let entry = &self.entry;
        ensure!(
            !fs::exists(pending_file(folder)),
            "a terminal to close can't be noted in running.toml"
        );
        write_down(folder, entry)?;
        let ending = finish(folder, entry, OnEdit::TakeBack).context(
            "The change isn't finished. Cipó tries again the next time it reads the project",
        )?;
        let warning = match ending {
            Ending::Made { warning } => warning,
            Ending::TakenBack { edited } => {
                let title = title_of(&edited, &self.before, self.entry.title);
                return Ok(Err(Refusal::Changed { title }));
            }
        };
        Ok(Ok(self.done(folder, warning)))
    }

    fn done(self, folder: &Path, warning: Option<String>) -> AppliedChange {
        let local = LocalRunningState::load(folder).unwrap_or_default();
        AppliedChange {
            loaded: LoadedProject::new(folder, self.after, local),
            before: self.before,
            verb: self.entry.did,
            node: self.entry.node,
            effects: self.effects,
            warning,
        }
    }
}

/// Where the file of a deleted node is kept.
pub fn trash_file(folder: &Path, id: &str) -> PathBuf {
    cipo_folder(folder).join(ChangeableFile::Trash(id.into()).to_string())
}

/// Holds off everyone else, and finishes what the last one left.
fn lock(folder: &Path) -> Result<File> {
    let lock = files::lock(folder)?;
    if let Some(entry) = pending(folder)? {
        let on_edit = on_edit(folder, &entry)?;
        finish(folder, &entry, on_edit).with_context(|| {
            let path = pending_file(folder);
            format!(
                "an interrupted change can't be finished ({})",
                path.display()
            )
        })?;
    }
    Ok(lock)
}

/// What to do about an interrupted change if somebody has edited one of its files since.
///
/// Without its edge, a new node is of use still. But half a deletion could leave an edge to a missing
/// node, or close the program of one that's there. So unless the node is gone already, and nothing can miss
/// it, all of it is taken back. The same goes for a kind of edge with a new name, which would otherwise fall
/// in two, unless the edit was made on top of that. And nodes are archived together or not at all.
fn on_edit(folder: &Path, entry: &Entry) -> Result<OnEdit> {
    if !entry.moves.is_empty() {
        return Ok(OnEdit::TakeBack);
    }
    if entry.is_in_place() {
        return Ok(if all_have_their_edges(folder, entry)? {
            OnEdit::LeaveAlone
        } else {
            OnEdit::TakeBack
        });
    }
    let Some(removed) = entry.files.iter().find(|file| file.removes_node()) else {
        return Ok(OnEdit::LeaveAlone);
    };
    let is_gone = removed.state(folder)? == State::After;
    Ok(if is_gone && !is_missed(folder, removed, entry)? {
        OnEdit::LeaveAlone
    } else {
        OnEdit::TakeBack
    })
}

/// Whether an edge leads to a deleted node, or can: nobody knows what a broken file says.
fn is_missed(folder: &Path, removed: &FileChange, entry: &Entry) -> Result<bool> {
    let project = Project::read(folder)?;
    let is_broken = |id: &str| project.flaw(id).is_some();
    let mut edges = project.all().flat_map(|node| &node.edges);
    Ok(entry.nodes().any(is_broken) || edges.any(|edge| Some(&edge.to[..]) == removed.path.id()))
}

/// Whether every node that was edited since has the edges that the change gave it.
fn all_have_their_edges(folder: &Path, entry: &Entry) -> Result<bool> {
    for file in &entry.files {
        let (Some((_, id)), State::Edited) = (file.path.node(), file.state(folder)?) else {
            continue;
        };
        let now = read_bytes(&file.path.find(folder)?).ok().flatten();
        let now = String::from_utf8(now.unwrap_or_default());
        let now = Node::parse(id, &now.unwrap_or_default());
        let after = Node::parse(id, file.after.as_deref().unwrap_or_default())?;
        if now.map_or(true, |now| now.edges != after.edges) {
            return Ok(false);
        }
    }
    Ok(true)
}

/// Waits for a change that's being made. If it was interrupted, finishes it.
pub(crate) fn lock_for_reading(folder: &Path) -> Result<Option<File>> {
    let lock = files::lock_for_reading(folder)?;
    if !fs::exists(pending_file(folder)) {
        return Ok(lock);
    }
    drop(lock);
    self::lock(folder).map(Some)
}

fn pending_file(folder: &Path) -> PathBuf {
    cipo_folder(folder).join(".local").join(PENDING)
}

fn pending(folder: &Path) -> Result<Option<Entry>> {
    let path = pending_file(folder);
    let Some(text) = read_bytes(&path)? else {
        return Ok(None);
    };
    let entry = serde_json::from_slice(&text).with_context(|| {
        format!(
            "{} isn't a change that Cipó wrote. Nothing was changed. Delete the file to go on",
            path.display()
        )
    })?;
    Ok(Some(entry))
}

/// From here on the change happens, even if Cipó is stopped.
fn write_down(folder: &Path, entry: &Entry) -> Result<()> {
    let local = local_folder(folder)?;
    files::write(&local.join(PENDING), &serde_json::to_string(entry)?)?;
    sync_folder(&local)
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum OnEdit {
    /// That file stays as it is. The others are changed.
    LeaveAlone,
    /// None of the others are changed either.
    TakeBack,
}

enum Ending {
    Made {
        warning: Option<String>,
    },
    /// Somebody has edited this file.
    TakenBack {
        edited: ChangeableFile,
    },
}

/// One part of making a change. Each can be done twice, so any of them may be interrupted.
enum Step<'a> {
    File(&'a FileChange),
    Move(&'a Move),
    /// Makes sure that the files survive a power cut.
    Sync,
    Log(&'a Entry),
    /// Notes the terminals to close, so that none is forgotten.
    Close(&'a [RexTerminalAddress]),
    /// The same for a node that stays, so it loses them now.
    PutToSleep(&'a [RexTerminalAddress]),
    /// Keeps the terminals of nodes that are back, if they aren't closed yet.
    Settle,
    /// Takes away the note that the change is still to be made.
    Forget,
}

fn steps(entry: &Entry) -> impl Iterator<Item = Step<'_>> {
    // Without files, only the terminals were left to note.
    let log = (!entry.changes_nothing_in_files()).then_some(Step::Log(entry));
    let local = match entry.did {
        Verb::Undo | Verb::Restore => Step::Settle,
        Verb::Sleep => Step::PutToSleep(&entry.close),
        _ => Step::Close(&entry.close),
    };
    let files = entry.files.iter().map(Step::File);
    files
        .chain(entry.moves.iter().map(Step::Move))
        .chain([Step::Sync])
        .chain(log)
        .chain([local, Step::Forget])
}

fn finish(folder: &Path, entry: &Entry, on_edit: OnEdit) -> Result<Ending> {
    // All of them are looked at before the first is changed.
    let edited = first_edited(folder, entry)?;
    if let Some(edited) = edited.filter(|_| on_edit == OnEdit::TakeBack) {
        return take_back(folder, entry, edited);
    }

    let mut warning = None;
    for step in steps(entry) {
        match (&step, step.take(folder)) {
            // Somebody was quicker than the look above.
            (Step::File(file), Ok(State::Edited)) if on_edit == OnEdit::TakeBack => {
                return take_back(folder, entry, file.path.clone());
            }
            (Step::Move(one), Ok(State::Edited)) => {
                return take_back(folder, entry, one.place());
            }
            (_, Ok(_)) => {}
            // The change itself is made, and these mustn't keep the project from being used.
            (Step::Log(_), Err(error)) => {
                let text = format!("Done, but it can't be undone: {error:#}");
                warning = Some(text);
                // Where even this can't be written, the older change is only offered while its files are
                // as it left them.
                let _ = log::fall_behind(folder);
            }
            (Step::Close(_), Err(error)) => {
                let text = format!("Done, but a terminal can stay open: {error:#}");
                keep_terminals(folder, entry)?;
                return Ok(Ending::Made {
                    warning: Some(text),
                });
            }
            // Whoever closes or opens a terminal does it too.
            (Step::Settle, Err(_)) => {}
            (_, Err(error)) => return Err(error),
        }
    }
    Ok(Ending::Made { warning })
}

/// The first of a change's files that somebody has edited, moved or taken away.
fn first_edited(folder: &Path, entry: &Entry) -> Result<Option<ChangeableFile>> {
    let files = entry.files.iter();
    let files = files.map(|file| anyhow::Ok((file.path.clone(), file.state(folder)?)));
    let moves = entry.moves.iter();
    let moves = moves.map(|one| Ok((one.place(), one.state(folder)?)));
    let states = files.chain(moves).collect::<Result<Vec<_>>>()?;
    let mut states = states.into_iter();
    let edited = states.find(|(_, state)| *state == State::Edited);
    Ok(edited.map(|(place, _)| place))
}

fn take_back(folder: &Path, entry: &Entry, edited: ChangeableFile) -> Result<Ending> {
    let mut moves = entry.moves.iter().rev();
    moves.try_for_each(|one| one.take_back(folder))?;
    // The node comes back before the edges to it.
    let mut files = entry.files.iter().rev();
    files.try_for_each(|file| file.take_back(folder))?;
    Step::Sync.take(folder)?;
    Step::Forget.take(folder)?;
    Ok(Ending::TakenBack { edited })
}

/// Leaves only the terminals to be noted later. The files are done, and may be changed again.
fn keep_terminals(folder: &Path, entry: &Entry) -> Result<()> {
    let rest = Entry {
        files: vec![],
        moves: vec![],
        ..entry.clone()
    };
    write_down(folder, &rest).or_else(|_| files::remove(&pending_file(folder)))
}

impl Step<'_> {
    /// For a file or a move, says how it was.
    fn take(&self, folder: &Path) -> Result<State> {
        match self {
            Self::File(file) => return file.make(folder),
            Self::Move(one) => return one.make(folder),
            Self::Sync => sync(folder)?,
            Self::Log(entry) => {
                log::append(folder, &serde_json::to_string(entry)?, log::FULL)?;
                log::catch_up(folder)?;
            }
            Self::Close([]) => {}
            Self::Close(terminals) => note_terminals(folder, terminals)?,
            Self::PutToSleep(terminals) => {
                LocalRunningState::update_locked(folder, |local| local.put_to_sleep(terminals))
                    .map(drop)?;
            }
            Self::Settle => settle_locked(folder, &Project::read(folder)?).map(drop)?,
            Self::Forget => files::remove(&pending_file(folder))?,
        }
        Ok(State::Before)
    }
}

fn sync(folder: &Path) -> Result<()> {
    let local = local_folder(folder)?;
    let cipo = cipo_folder(folder);
    // These two come with the first node in them.
    let archive = cipo.join(NodeFolder::Archive.folder());
    let new = [archive, local.join("trash")].into_iter();
    let new = new.filter(|folder| fs::exists(folder));
    let mut folders = [Project::nodes_folder(folder)].into_iter().chain(new);
    folders.try_for_each(|folder| sync_folder(&folder))?;
    sync_folder(&cipo)?;
    sync_folder(&local)
}

fn note_terminals(folder: &Path, terminals: &[RexTerminalAddress]) -> Result<()> {
    LocalRunningState::update_locked(folder, |local| {
        let new = terminals.iter().filter(|t| !local.closing.contains(t));
        let new: Vec<_> = new.cloned().collect();
        local.closing.extend(new);
    })
    .map(drop)
}

fn entry(
    actor: &Actor,
    change: &Change,
    before: &Project,
    after: &Project,
    files: Vec<FileChange>,
) -> Entry {
    let node = after.node(&change.node).or(before.node(&change.node));
    Entry {
        id: clock::nanoseconds(),
        at: clock::seconds(),
        by: actor.clone(),
        did: change.verb,
        node: change.node.clone(),
        title: match &change.kind {
            Some(kind) => label(kind),
            None => node.map(|node| node.title.clone()).unwrap_or_default(),
        },
        detail: change.detail.clone(),
        undoes: None,
        loose: loose_in(before, &files),
        files,
        moves: change.moves.clone(),
        close: change
            .effects
            .iter()
            .map(|Effect::Close(terminal)| terminal.clone())
            .collect(),
    }
}

fn loose_in(project: &Project, files: &[FileChange]) -> Vec<String> {
    let is_changed = |node: &Node| {
        let mut nodes = files.iter().filter_map(|file| file.path.node());
        nodes.any(|(_, id)| *id == node.id)
    };
    let edges = project.loose_edges().filter(|(node, _)| is_changed(node));
    edges.map(|(_, edge)| edge.to.clone()).collect()
}

/// `texts` is what the change was decided on. A file that's different by now counts as edited.
fn file_changes(
    folder: &Path,
    writes: &[Write],
    project: &Project,
    texts: &Texts,
) -> Result<Vec<FileChange>> {
    let node_file = |id: &str, after| {
        let path = project.shelf_of(id).unwrap_or(NodeFolder::Nodes).place(id);
        path.find(folder)?;
        let before = texts.nodes.get(id).cloned();
        anyhow::Ok(FileChange {
            path,
            before,
            after,
        })
    };
    let changes = writes.iter().map(|write| match write {
        Write::Save(node) => {
            let text = match texts.nodes.get(&node.id) {
                Some(old) => node.to_text_over(old)?,
                None => node.to_text()?,
            };
            Ok(vec![node_file(&node.id, Some(text))?])
        }
        // It's in the trash before it's gone from the nodes.
        Write::Remove(id) => {
            let removed = node_file(id, None)?;
            Ok(vec![
                FileChange::to(
                    folder,
                    ChangeableFile::Trash(id.clone()),
                    removed.before.clone(),
                )?,
                removed,
            ])
        }
    });
    Ok(changes.collect::<Result<Vec<_>>>()?.concat())
}

/// Kinds of edge come and go with their edges, and so do their looks. Only what's about a kind itself needs
/// the settings: a file with a mistake in it, or a link, doesn't keep edges from changing.
fn settings_change(
    folder: &Path,
    change: &Change,
    before: &Project,
    after: &Project,
    text: Option<String>,
) -> Result<Option<FileChange>> {
    let settings = settled(before, after, change.restyle.as_ref());
    if settings == before.settings || before.settings_problem.is_some() {
        return Ok(None);
    }
    if let Err(error) = ChangeableFile::Settings.find(folder) {
        return if change.verb == Verb::EditKind {
            Err(error)
        } else {
            Ok(None)
        };
    }
    let old = text.as_deref().unwrap_or_default();
    let renamed = change.restyle.as_ref();
    let renamed = renamed.and_then(|restyle| Some((restyle.was.as_deref()?, &restyle.kind[..])));
    Ok(Some(FileChange {
        path: ChangeableFile::Settings,
        after: Some(settings.to_text_over(old, renamed)?),
        before: text,
    }))
}

/// The project as those files make it. Reads their texts, so that a mistake is found before it's saved. `loose` is
/// where edges may lead that can't be followed.
fn with_changes(
    project: &Project,
    files: &[FileChange],
    moves: &[Move],
    loose: &[String],
) -> Result<Project> {
    let before = project;
    let changed: Vec<_> = files
        .iter()
        .filter_map(|file| Some((file.path.node()?, &file.after)))
        .collect();
    let new = changed
        .iter()
        .filter_map(|((shelf, id), text)| Some((*shelf, Node::parse(id, text.as_ref()?))))
        .map(|(shelf, node)| Ok((shelf, node?)));
    let new = new.collect::<Result<Vec<_>>>()?;
    let kept = project.shelved();
    let kept = kept.filter(|(_, node)| !changed.iter().any(|((_, id), _)| *id == node.id));
    let kept = kept.map(|(shelf, node)| (shelf, node.clone()));
    let moved = |(shelf, node): (NodeFolder, Node)| {
        let own = moves.iter().find(|one| one.node == node.id);
        (own.map_or(shelf, |own| own.to), node)
    };
    let mut project = project.with_nodes(kept.chain(new).map(moved).collect());
    if let Some(((_, id), _)) = changed
        .iter()
        .find(|((_, id), _)| project.flaw(id).is_some())
    {
        bail!("{id}.md has a mistake, so it can't be changed");
    }
    check_edges(before, &project, loose)?;
    let mut files = files.iter();
    if let Some(file) = files.find(|file| file.path == ChangeableFile::Settings) {
        let text = file.after.as_deref().unwrap_or_default();
        project.settings = Settings::parse(text)?;
    }
    Ok(project)
}

/// No change leaves an edge behind that can't be followed, but for those that were like that before it.
fn check_edges(before: &Project, after: &Project, loose: &[String]) -> Result<()> {
    let ends = |(node, edge): (&Node, &Edge)| (node.id.clone(), edge.to.clone());
    let mut known: Vec<_> = before.loose_edges().map(ends).collect();
    for (from, to) in after.loose_edges().map(ends) {
        match known
            .iter()
            .position(|ends| *ends == (from.clone(), to.clone()))
        {
            Some(at) => drop(known.swap_remove(at)),
            None => ensure!(
                loose.contains(&to),
                "{from}.md would lead nowhere: \"{to}\""
            ),
        }
    }
    Ok(())
}

#[cfg(test)]
mod archive_tests;
#[cfg(test)]
mod broken_tests;
#[cfg(test)]
mod edge_tests;
#[cfg(test)]
mod sync_tests;

#[cfg(test)]
mod tests;
