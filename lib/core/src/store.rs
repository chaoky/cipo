//! The only place that changes the project's nodes. The window and every `cipo mcp` do it at the same
//! time, and each of them can be stopped at any moment.
//!
//! A change is written down whole before it's made, in `.local/pending.json`. Whoever uses the project
//! next finishes one that was interrupted, so Cipó never sees half of it.

use crate::{
    Actor, Command, Edge, Effect, Local, Node, Now, Programs, Project, Refusal, Settings, Terminal,
    Verb, clock, command::Change, command::NO_TALKS, command::Write, command::apply,
    edges::kinds::settled, files, files::cipo_folder, files::local_folder, files::read_bytes,
    files::sync_folder, label, project::Texts, undo, undo::Undoable, undo::entry::Entry,
    undo::entry::FileChange, undo::entry::Move, undo::entry::Place, undo::entry::Shelf,
    undo::entry::State, undo::log, undo::undoables,
};
use anyhow::{Context, Result, bail, ensure};
use std::{
    fs::File,
    path::{Path, PathBuf},
};

pub use crate::undo::own_latest;

const PENDING: &str = "pending.json";

/// The project, and what only means something on this computer.
#[derive(Clone, Debug)]
pub struct Loaded {
    pub project: Project,
    pub local: Local,
    /// The changes that can be taken back one after the other, the latest first.
    pub undo: Vec<Undoable>,
    /// Compares with the ID of a change: a higher one came later.
    pub at: u64,
}

impl Loaded {
    /// While holding the lock, so that no change is made meanwhile.
    fn new(folder: &Path, project: Project, local: Local) -> Self {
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
pub struct Done {
    /// How everything is now.
    pub loaded: Loaded,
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
pub fn load(folder: &Path) -> Result<Loaded> {
    let _lock = lock_for_reading(folder)?;
    let project = Project::read(folder)?;
    let local = Local::load(folder).unwrap_or_default();
    Ok(Loaded::new(folder, project, local))
}

/// Does what a command says. A refusal changes nothing. An error means that files can't be used.
///
/// The effects are left to the caller, because nobody should wait for Rex while holding the lock.
pub fn change(
    folder: &Path,
    command: Command,
    actor: &Actor,
    programs: &Programs,
) -> Result<Result<Done, Refusal>> {
    let _lock = lock(folder)?;
    match plan(folder, command, actor, programs)? {
        Ok(plan) if plan.entry.is_empty() => Ok(Ok(plan.done(folder, None))),
        Ok(plan) => plan.carry_out(folder),
        Err(refusal) => Ok(Err(refusal)),
    }
}

/// Takes back a change. What came later stays as it is, or this is refused.
pub fn undo(folder: &Path, offer: &Undoable, actor: &Actor) -> Result<Result<Done, Refusal>> {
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

fn plan_undo(folder: &Path, offer: &Undoable, actor: &Actor) -> Result<Result<Plan, Refusal>> {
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
pub fn settle(folder: &Path) -> Result<Loaded> {
    let _lock = lock(folder)?;
    let project = Project::read(folder)?;
    let local = settle_locked(folder, &project)?;
    Ok(Loaded::new(folder, project, local))
}

fn settle_locked(folder: &Path, project: &Project) -> Result<Local> {
    let local = Local::load(folder)?;
    let closing = local.to_close(project);
    if closing == local.closing {
        return Ok(local);
    }
    Local::update_locked(folder, |local| local.closing = closing)
}

/// A program that was just started for a node.
#[derive(Clone, Debug)]
pub struct Started {
    pub terminal: Terminal,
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
    prepare: impl FnOnce(&mut Local),
) -> Result<bool> {
    let _lock = lock(folder)?;
    // While the nodes can't be read, nobody knows, and nobody closes anything.
    let is_there = Project::read(folder).map_or(true, |project| project.has(id));
    Local::update_locked(folder, |local| {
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
    pub terminal: Terminal,
    node: Option<String>,
}

/// Decides in one step that a terminal goes, so that undo either comes first and keeps it, or brings the
/// node back without it. `None` if its node is there. While the nodes can't be read, nobody knows.
pub fn start_closing(folder: &Path, terminal: &Terminal) -> Result<Option<Closing>> {
    let _lock = lock(folder)?;
    let Ok(project) = Project::read(folder) else {
        return Ok(None);
    };
    if !settle_locked(folder, &project)?.closing.contains(terminal) {
        return Ok(None);
    }
    let mut node = None;
    Local::update_locked(folder, |local| node = local.release(terminal))?;
    let terminal = terminal.clone();
    Ok(Some(Closing { terminal, node }))
}

impl Closing {
    /// Notes how it went. A terminal that's still open belongs to its node again, if that comes back.
    pub fn end(self, folder: &Path, is_closed: bool) -> Result<()> {
        let change = |local: &mut Local| match self.node {
            _ if is_closed => local.closed(&self.terminal),
            Some(node) => local.give_back(&node, &self.terminal),
            None => {}
        };
        Local::update(folder, change).map(drop)
    }
}

/// What the user calls a file. `gone` is for a node that isn't there, which only undo can be about.
fn title_of(place: &Place, project: &Project, gone: String) -> String {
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
    programs: &Programs,
) -> Result<Result<Plan, Refusal>> {
    let (before, texts) = Project::read_with_texts(folder)?;
    let local = Local::load(folder)?;
    let now = Now {
        project: &before,
        local: &local,
        programs,
        talks: &NO_TALKS,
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
    fn carry_out(self, folder: &Path) -> Result<Result<Done, Refusal>> {
        let entry = &self.entry;
        ensure!(
            !pending_file(folder).exists(),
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

    fn done(self, folder: &Path, warning: Option<String>) -> Done {
        let local = Local::load(folder).unwrap_or_default();
        Done {
            loaded: Loaded::new(folder, self.after, local),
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
    cipo_folder(folder).join(Place::Trash(id.into()).to_string())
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
    if !pending_file(folder).exists() {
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
        edited: Place,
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
    Close(&'a [Terminal]),
    /// The same for a node that stays, so it loses them now.
    PutToSleep(&'a [Terminal]),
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
fn first_edited(folder: &Path, entry: &Entry) -> Result<Option<Place>> {
    let files = entry.files.iter();
    let files = files.map(|file| anyhow::Ok((file.path.clone(), file.state(folder)?)));
    let moves = entry.moves.iter();
    let moves = moves.map(|one| Ok((one.place(), one.state(folder)?)));
    let states = files.chain(moves).collect::<Result<Vec<_>>>()?;
    let mut states = states.into_iter();
    let edited = states.find(|(_, state)| *state == State::Edited);
    Ok(edited.map(|(place, _)| place))
}

fn take_back(folder: &Path, entry: &Entry, edited: Place) -> Result<Ending> {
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
                Local::update_locked(folder, |local| local.put_to_sleep(terminals)).map(drop)?;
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
    let archive = cipo.join(Shelf::Archive.folder());
    let new = [archive, local.join("trash")].into_iter();
    let new = new.filter(|folder| folder.exists());
    let mut folders = [Project::nodes_folder(folder)].into_iter().chain(new);
    folders.try_for_each(|folder| sync_folder(&folder))?;
    sync_folder(&cipo)?;
    sync_folder(&local)
}

fn note_terminals(folder: &Path, terminals: &[Terminal]) -> Result<()> {
    Local::update_locked(folder, |local| {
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
        let path = project.shelf_of(id).unwrap_or(Shelf::Nodes).place(id);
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
                FileChange::to(folder, Place::Trash(id.clone()), removed.before.clone())?,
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
    if let Err(error) = Place::Settings.find(folder) {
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
        path: Place::Settings,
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
    let moved = |(shelf, node): (Shelf, Node)| {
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
    if let Some(file) = files.find(|file| file.path == Place::Settings) {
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
mod tests {
    use super::*;
    use crate::{Kind, NewNode, Program, Source, project::tests::sample};
    use std::{
        collections::BTreeMap,
        fs::{self, Permissions},
        os::unix::fs::{PermissionsExt, symlink},
    };

    fn new(title: &str, from: Option<&str>) -> Command {
        Command::Create(NewNode {
            kind: Kind::Note,
            title: title.into(),
            text: "Text".into(),
            from: from.map(|node| Source {
                node: node.into(),
                kind: "needs".into(),
            }),
        })
    }

    fn delete(id: &str) -> Command {
        Command::Delete {
            node: id.into(),
            seen: None,
        }
    }

    fn by_user(folder: &Path, command: Command) -> Result<Done, Refusal> {
        change(folder, command, &Actor::User, &Programs::new()).unwrap()
    }

    fn terminal(block: &str) -> Terminal {
        ("s".to_owned(), block.to_owned()).into()
    }

    fn give_terminal(folder: &Path, id: &str) {
        Local::update(folder, |local| {
            let running = local.nodes.entry(id.into()).or_default();
            running.terminal = Some(terminal(id));
            running.claude_session = Some("talk".into());
        })
        .unwrap();
    }

    fn log(folder: &Path) -> Vec<Entry> {
        let text = fs::read_to_string(folder.join(".cipo/.local/log.jsonl")).unwrap_or_default();
        text.lines()
            .map(|line| serde_json::from_str(line).unwrap())
            .collect()
    }

    /// Every file Cipó keeps, but the lock.
    fn everything(folder: &Path) -> BTreeMap<PathBuf, String> {
        let cipo = folder.join(".cipo");
        let folders = ["", "nodes", ".local", ".local/trash"].map(|name| cipo.join(name));
        folders
            .iter()
            .filter_map(|folder| fs::read_dir(folder).ok())
            .flatten()
            .map(|entry| entry.unwrap().path())
            .filter(|path| path.is_file() && !path.ends_with("lock"))
            .map(|path| (path.clone(), fs::read_to_string(path).unwrap()))
            .collect()
    }

    /// What Rex says of every node's terminal in these tests.
    fn resting(folder: &Path) -> Programs {
        let local = Local::load(folder).unwrap();
        let terminals = local.terminals().cloned();
        terminals.map(|t| (t, Program::Resting)).collect()
    }

    fn plan(folder: &Path, command: Command) -> Plan {
        super::plan(folder, command, &Actor::User, &resting(folder))
            .unwrap()
            .unwrap()
    }

    /// A change that's written down, but not made.
    fn planned(folder: &Path, command: Command) -> Entry {
        let entry = plan(folder, command).entry;
        write_down(folder, &entry).unwrap();
        entry
    }

    #[test]
    fn sleep_only_takes_the_terminal_also_when_it_was_interrupted() {
        for is_interrupted in [false, true] {
            let folder = sample(&[("a", "b needs"), ("b", "")]);
            let folder = folder.path();
            let note = folder.join(".cipo/nodes/a.md");
            let agent = fs::read_to_string(&note).unwrap();
            fs::write(&note, agent.replace("\"note\"", "\"agent\"") + "Recap\n").unwrap();
            let offers = by_user(folder, delete("b")).unwrap().loaded.undo;
            give_terminal(folder, "a");
            let (files, logged) = (fs::read_to_string(&note).unwrap(), log(folder).len());
            let sleep = Command::Sleep { node: "a".into() };
            if is_interrupted {
                planned(folder, sleep);
            } else {
                let done = change(folder, sleep, &Actor::User, &resting(folder));
                assert_eq!(
                    done.unwrap().unwrap().effects,
                    [Effect::Close(terminal("a"))]
                );
            }
            let after = load(folder).unwrap();
            assert_eq!(after.local.nodes["a"].terminal, None);
            assert_eq!(after.local.to_close(&after.project), [terminal("a")]);
            assert_eq!(fs::read_to_string(&note).unwrap(), files);
            assert_eq!((log(folder).len(), after.undo), (logged, offers));
        }
    }

    #[test]
    fn a_refusal_changes_nothing() {
        let folder = sample(&[("a", "b needs"), ("b", "")]);
        let folder = folder.path();
        give_terminal(folder, "b");
        let before = everything(folder);
        let working = Programs::from([(terminal("b"), Program::Working(String::new()))]);
        for (command, actor, programs) in [
            (delete("b"), Actor::User, &working),
            (delete("b"), Actor::User, &Programs::new()),
            (delete("a"), Actor::Agent("a".into()), &Programs::new()),
            (delete("x"), Actor::User, &Programs::new()),
            (new("X", Some("x")), Actor::User, &Programs::new()),
        ] {
            assert!(change(folder, command, &actor, programs).unwrap().is_err());
        }
        assert_eq!(everything(folder), before);
    }

    #[test]
    fn an_edit_is_saved_and_one_without_a_difference_leaves_no_trace() {
        let folder = sample(&[("a", "b needs"), ("b", "")]);
        let folder = folder.path();
        let file = folder.join(".cipo/nodes/a.md");
        let text = fs::read_to_string(&file).unwrap();
        fs::write(&file, text.replace("title", "# mine\ntitle")).unwrap();
        let edit = |text: &str| {
            let a = load(folder).unwrap().project.get("a").unwrap().clone();
            Command::Edit(crate::Edit {
                node: "a".into(),
                seen: a.version(),
                title: None,
                text: Some(text.into()),
                dir: None,
            })
        };
        by_user(folder, edit("New")).unwrap();
        let saved = fs::read_to_string(&file).unwrap();
        assert!(saved.contains("# mine\ntitle") && saved.ends_with("+++\nNew\n"));
        assert_eq!(log(folder)[0].did, Verb::Edit);

        let before = everything(folder);
        let done = by_user(folder, edit("New\n")).unwrap();
        assert_eq!(done.loaded.project.get("a").unwrap().version, 2);
        assert_eq!(everything(folder), before);
    }

    #[test]
    fn a_deleted_node_is_kept_and_its_program_is_noted() {
        let folder = sample(&[
            ("a", "b needs, c needs, b groups"),
            ("b", "c needs"),
            ("c", ""),
        ]);
        let folder = folder.path();
        let file = |name: &str| fs::read_to_string(folder.join(".cipo").join(name)).unwrap();
        let commented = file("nodes/b.md").replace("title", "# mine\ntitle");
        fs::write(folder.join(".cipo/nodes/b.md"), &commented).unwrap();
        let a = file("nodes/a.md");
        give_terminal(folder, "b");
        let actor = Actor::Agent("a".into());
        let done = change(folder, delete("b"), &actor, &resting(folder))
            .unwrap()
            .unwrap();

        assert_eq!(done.before.get("b").unwrap().edges.len(), 1);
        assert_eq!(done.effects, [Effect::Close(terminal("b"))]);
        assert_eq!(done.loaded.local.closing, [terminal("b")]);
        let running = &done.loaded.local.nodes["b"];
        assert_eq!(running.claude_session.as_deref(), Some("talk"));
        assert_eq!(
            fs::read_to_string(trash_file(folder, "b")).unwrap(),
            commented
        );
        let project = load(folder).unwrap().project;
        assert_eq!(project.nodes, done.loaded.project.nodes);
        assert!(project.get("b").is_none());
        assert_eq!(project.get("a").unwrap().edges.len(), 1);
        assert_eq!(project.get("c").unwrap().version, 1);

        let [entry] = &log(folder)[..] else {
            panic!("one line for one change");
        };
        assert_eq!(
            (&entry.by, entry.did, &entry.title[..]),
            (&actor, Verb::Delete, "b")
        );
        let change = |path: &str| {
            let mut files = entry.files.iter();
            files.find(|file| file.path.to_string() == path).unwrap()
        };
        assert_eq!(change("nodes/a.md").before.as_ref(), Some(&a));
        assert_eq!(change("nodes/a.md").after, Some(file("nodes/a.md")));
        assert_eq!(change("nodes/b.md").before.as_ref(), Some(&commented));
        assert_eq!(change("nodes/b.md").after, None);
        assert!(!pending_file(folder).exists());
    }

    /// Stops after each step, and lets the next reader or writer go on.
    #[test]
    fn an_interrupted_change_is_finished_by_whoever_comes_next() {
        type Next = fn(&Path);
        let readers: [Next; 3] = [
            |folder| drop(load(folder).unwrap()),
            |folder| drop(Project::load(folder).unwrap()),
            |folder| assert!(by_user(folder, delete("nobody")).is_err()),
        ];
        for (command, count) in [(delete("b"), 2), (new("d", Some("a")), 4)] {
            for next in readers {
                for stop in 0.. {
                    let folder = sample(&[("a", "b needs"), ("b", "c needs"), ("c", "")]);
                    let folder = folder.path();
                    give_terminal(folder, "b");
                    let entry = planned(folder, command.clone());
                    if stop > steps(&entry).count() {
                        break;
                    }
                    for step in steps(&entry).take(stop) {
                        step.take(folder).unwrap();
                    }
                    next(folder);
                    assert!(!pending_file(folder).exists());
                    let loaded = load(folder).unwrap();
                    assert_eq!(loaded.project.nodes.len(), count, "stopped after {stop}");
                    assert_eq!(loaded.local.closing, entry.close);
                    assert_eq!(log(folder), [entry], "stopped after {stop}");
                }
            }
        }
    }

    /// Also a terminal that isn't closed yet is the node's again, and what came after the deletion stays.
    #[test]
    fn an_interrupted_undo_is_finished_by_whoever_comes_next() {
        for is_latest in [true, false] {
            for stop in 0.. {
                let folder = sample(&[("a", "b needs"), ("b", "c needs"), ("c", ""), ("d", "")]);
                let folder = folder.path();
                give_terminal(folder, "b");
                let deleted = change(folder, delete("b"), &Actor::User, &resting(folder));
                let offer = deleted.unwrap().unwrap().loaded.undo[0].clone();
                if !is_latest {
                    by_user(folder, new("e", Some("a"))).unwrap();
                    by_user(folder, delete("d")).unwrap();
                }
                let plan = plan_undo(folder, &offer, &Actor::User).unwrap().unwrap();
                write_down(folder, &plan.entry).unwrap();
                if stop > steps(&plan.entry).count() {
                    break;
                }
                for step in steps(&plan.entry).take(stop) {
                    step.take(folder).unwrap();
                }
                let loaded = load(folder).unwrap();
                assert_eq!(
                    loaded.project.nodes, plan.after.nodes,
                    "stopped after {stop}"
                );
                assert_eq!(loaded.project.nodes.len(), 4);
                assert_eq!(loaded.undo.len(), usize::from(!is_latest));
                assert_eq!(loaded.local.closing, []);
                assert_eq!(log(folder).last(), Some(&plan.entry));
                assert!(!pending_file(folder).exists() && !trash_file(folder, "b").exists());
            }
        }
    }

    #[test]
    fn an_edit_made_since_the_interruption_survives() {
        let folder = sample(&[("a", ""), ("b", "")]);
        let folder = folder.path();
        planned(folder, new("d", Some("a")));
        let a = folder.join(".cipo/nodes/a.md");
        let edited = fs::read_to_string(&a).unwrap() + "By hand\n";
        fs::write(&a, &edited).unwrap();
        assert_eq!(load(folder).unwrap().project.nodes.len(), 3);
        assert_eq!(fs::read_to_string(&a).unwrap(), edited);
        assert_eq!(log(folder).len(), 1);
    }

    fn append(folder: &Path, id: &str) -> String {
        let path = folder.join(format!(".cipo/nodes/{id}.md"));
        let text = fs::read_to_string(&path).unwrap() + "By hand\n";
        fs::write(&path, &text).unwrap();
        text
    }

    /// Either all of a deletion happens or nothing, wherever it was interrupted.
    #[test]
    fn a_deletion_gives_way_to_an_edit_made_since() {
        for edited in ["a", "b"] {
            for stop in 0.. {
                let folder = sample(&[("a", "b needs"), ("b", "c needs"), ("c", "")]);
                let folder = folder.path();
                give_terminal(folder, "b");
                let entry = planned(folder, delete("b"));
                if stop > entry.files.len() {
                    break;
                }
                for step in steps(&entry).take(stop) {
                    step.take(folder).unwrap();
                }
                let deleted = Project::read(folder).unwrap().get("b").is_none();
                if edited == "b" && deleted {
                    break;
                }
                let text = append(folder, edited);
                let loaded = load(folder).unwrap();
                let file = folder.join(format!(".cipo/nodes/{edited}.md"));
                assert_eq!(fs::read_to_string(file).unwrap(), text);
                assert_eq!(
                    loaded.project.get("b").is_none(),
                    deleted,
                    "{edited}, {stop}"
                );
                assert_eq!(
                    loaded.local.closing.is_empty(),
                    !deleted,
                    "{edited}, {stop}"
                );
                assert_eq!(log(folder).is_empty(), !deleted, "{edited}, {stop}");
                assert!(!pending_file(folder).exists());
            }
        }
    }

    /// Without any crash, an editor can save just after the project was read.
    #[test]
    fn an_edit_made_while_deciding_is_not_overwritten() {
        for (command, edited) in [
            (delete("b"), "a"),
            (delete("b"), "b"),
            (new("d", Some("a")), "a"),
        ] {
            let folder = sample(&[("a", "b needs"), ("b", "")]);
            let folder = folder.path();
            let plan = plan(folder, command);
            append(folder, edited);
            let nodes = || {
                let mut files = everything(folder);
                files.retain(|path, _| path.starts_with(folder.join(".cipo/nodes")));
                files
            };
            let before = nodes();
            let refused = plan.carry_out(folder).unwrap().unwrap_err();
            let title = edited.into();
            assert_eq!(refused, Refusal::Changed { title });
            assert_eq!(nodes(), before);
            assert!(log(folder).is_empty() && !pending_file(folder).exists());
            assert_eq!(load(folder).unwrap().project.nodes.len(), 2);
        }
    }

    #[test]
    fn a_mistake_in_running_toml_keeps_the_terminals_for_later() {
        let folder = sample(&[("a", "b needs"), ("b", "")]);
        let folder = folder.path();
        give_terminal(folder, "b");
        planned(folder, delete("b"));
        let file = folder.join(".cipo/.local/running.toml");
        let good = fs::read_to_string(&file).unwrap();
        fs::write(&file, "?").unwrap();
        assert!(load(folder).unwrap().project.get("b").is_none());

        // The deletion itself is over, so a node that comes back stays.
        fs::copy(trash_file(folder, "b"), folder.join(".cipo/nodes/b.md")).unwrap();
        assert!(load(folder).unwrap().project.get("b").is_some());
        assert!(change(folder, new("c", None), &Actor::User, &Programs::new()).is_err());
        fs::write(&file, good).unwrap();
        assert_eq!(load(folder).unwrap().local.closing, [terminal("b")]);
        assert!(!pending_file(folder).exists());
        assert_eq!(log(folder).len(), 1);
    }

    #[test]
    fn a_log_that_cannot_be_written_stops_nothing() {
        let folder = sample(&[("a", "")]);
        let folder = folder.path();
        fs::create_dir_all(folder.join(".cipo/.local/log.jsonl")).unwrap();
        for title in ["b", "c"] {
            let warning = by_user(folder, new(title, None)).unwrap().warning.unwrap();
            assert!(warning.starts_with("Done, but it can't be undone"));
        }
        assert_eq!(load(folder).unwrap().project.nodes.len(), 3);
    }

    #[test]
    fn a_change_that_is_not_in_the_log_ends_the_offer_to_undo_the_one_before() {
        let folder = sample(&[("a", ""), ("b", ""), ("c", "")]);
        let folder = folder.path();
        let offer = by_user(folder, delete("a")).unwrap().loaded.undo[0].clone();
        let path = folder.join(".cipo/.local/log.jsonl");
        let allow = |mode| fs::set_permissions(&path, Permissions::from_mode(mode)).unwrap();
        allow(0o444);
        let done = by_user(folder, delete("b")).unwrap();
        assert!(done.warning.is_some());
        allow(0o644);
        assert_eq!(
            (done.loaded.undo, load(folder).unwrap().undo),
            (vec![], vec![])
        );
        let late = undo(folder, &offer, &Actor::User).unwrap().unwrap_err();
        assert_eq!(late, Refusal::Late);

        // The next change is in the log, so that one can be undone.
        let offer = by_user(folder, delete("c")).unwrap().loaded.undo[0].clone();
        undo(folder, &offer, &Actor::User).unwrap().unwrap();
        assert_eq!(load(folder).unwrap().project.nodes.len(), 1);
    }

    #[test]
    fn a_program_started_for_a_node_that_was_deleted_meanwhile_is_to_be_closed() {
        let folder = sample(&[("a", ""), ("b", "")]);
        let folder = folder.path();
        let start = |id: &str| {
            let started = Started {
                terminal: terminal(id),
                claude_session: Some("talk".into()),
                is_new: true,
            };
            note_started(folder, id, started, |local| local.rex = "one".into()).unwrap()
        };
        assert!(start("a"));
        assert_eq!(load(folder).unwrap().local.closing, []);

        let offer = by_user(folder, delete("b")).unwrap().loaded.undo[0].clone();
        assert!(!start("b"));
        let local = load(folder).unwrap().local;
        assert_eq!(
            (&local.rex[..], &local.closing),
            ("one", &vec![terminal("b")])
        );
        // Undo still gives it to the node, if it's quicker.
        undo(folder, &offer, &Actor::User).unwrap().unwrap();
        let local = load(folder).unwrap().local;
        assert!(local.closing.is_empty());
        assert_eq!(local.nodes["b"].terminal, Some(terminal("b")));

        fs::write(folder.join(".cipo/nodes/b.md"), "?").unwrap();
        assert!(start("b"), "nobody knows");
    }

    #[test]
    fn whatever_is_written_down_can_be_read_again() {
        let folder = sample(&[("a", ""), ("b", "")]);
        let nodes = folder.path().join(".cipo/nodes");
        fs::rename(nodes.join("b.md"), nodes.join("b\\c.md")).unwrap();
        planned(folder.path(), delete("b\\c"));
        assert_eq!(load(folder.path()).unwrap().project.nodes.len(), 1);
    }

    #[test]
    fn a_linked_local_folder_is_refused() {
        let folder = sample(&[("a", "")]);
        let outside = tempfile::tempdir().unwrap();
        symlink(outside.path(), folder.path().join(".cipo/.local")).unwrap();
        let made = change(
            folder.path(),
            new("b", None),
            &Actor::User,
            &Programs::new(),
        );
        assert_eq!(fs::read_dir(outside.path()).unwrap().count(), 0);
        let error = format!("{:#}", made.unwrap_err());
        assert!(error.contains(".local is a link"), "{error}");
    }

    /// A project from somebody else can bring any `pending.json`.
    #[test]
    fn a_hostile_pending_change_writes_nothing() {
        let folder = sample(&[("a", "")]);
        let outside = tempfile::tempdir().unwrap();
        let absolute = outside.path().join("a.md");
        let local = local_folder(folder.path()).unwrap();
        let hostile = |path: &str| {
            let file =
                |path: &str| serde_json::json!({ "path": path, "before": null, "after": "evil" });
            // The first one is fine, and isn't written either.
            let entry = serde_json::json!({
                "at": 1, "by": "user", "did": "create", "node": "z", "title": "Z",
                "files": [file("nodes/z.md"), file(path)], "close": [],
            });
            fs::write(local.join(PENDING), entry.to_string()).unwrap();
            let before = everything(folder.path());
            let error = format!("{:#}", load(folder.path()).unwrap_err());
            assert!(error.contains("pending.json"), "{error}");
            assert!(
                change(
                    folder.path(),
                    new("b", None),
                    &Actor::User,
                    &Programs::new()
                )
                .is_err()
            );
            assert_eq!(everything(folder.path()), before);
            assert_eq!(fs::read_dir(outside.path()).unwrap().count(), 0, "{path}");
        };
        hostile(absolute.to_str().unwrap());
        hostile("../a.md");
        hostile("nodes/../../../a.md");
        hostile(".local/running.toml");

        // A link to a file, and one to the folder it would be in.
        let link = folder.path().join(".cipo/nodes/link.md");
        symlink(&absolute, &link).unwrap();
        hostile("nodes/link.md");
        fs::remove_file(link).unwrap();
        let settings = folder.path().join(".cipo/cipo.toml");
        symlink(&absolute, &settings).unwrap();
        hostile("cipo.toml");
        fs::remove_file(settings).unwrap();
        symlink(outside.path(), local.join("trash")).unwrap();
        hostile(".local/trash/a.md");

        fs::write(local.join(PENDING), "not json").unwrap();
        assert!(load(folder.path()).is_err());
        fs::remove_file(local.join(PENDING)).unwrap();
        assert_eq!(load(folder.path()).unwrap().project.nodes.len(), 1);
    }

    #[test]
    fn a_linked_folder_of_nodes_is_left_alone() {
        let folder = sample(&[("a", "")]);
        let cipo = folder.path().join(".cipo");
        fs::rename(cipo.join("nodes"), folder.path().join("elsewhere")).unwrap();
        symlink(folder.path().join("elsewhere"), cipo.join("nodes")).unwrap();
        let error = change(folder.path(), delete("a"), &Actor::User, &Programs::new());
        let error = format!("{:#}", error.unwrap_err());
        assert!(error.contains("nodes is a link"), "{error}");
        assert_eq!(load(folder.path()).unwrap().project.nodes.len(), 1);
    }

    #[test]
    fn a_mistake_in_the_settings_leaves_the_nodes_usable() {
        let folder = sample(&[("a", "")]);
        fs::write(folder.path().join(".cipo/cipo.toml"), "max = 3").unwrap();
        by_user(folder.path(), new("b", None)).unwrap();
        let project = Project::load(folder.path()).unwrap();
        assert_eq!(project.nodes.len(), 2);
        assert_eq!(project.settings, Settings::default());
        let problem = project.settings_problem.unwrap();
        assert!(problem.starts_with("cipo.toml, line 1: "), "{problem}");
    }

    #[test]
    fn a_mistake_in_running_toml_stops_changes_but_not_reading() {
        let folder = sample(&[("a", "")]);
        fs::write(
            local_folder(folder.path()).unwrap().join("running.toml"),
            "?",
        )
        .unwrap();
        assert_eq!(load(folder.path()).unwrap().project.nodes.len(), 1);
        let error = change(folder.path(), delete("a"), &Actor::User, &Programs::new());
        assert!(format!("{:#}", error.unwrap_err()).starts_with("running.toml, line 1: "));
        assert_eq!(load(folder.path()).unwrap().project.nodes.len(), 1);
    }

    #[test]
    fn a_reader_never_sees_half_a_change() {
        let folder = sample(&[("a", "")]);
        let path = folder.path();
        std::thread::scope(|s| {
            let writer = s.spawn(|| {
                for n in 0..20 {
                    by_user(path, new(&n.to_string(), Some("a"))).unwrap();
                }
            });
            while !writer.is_finished() {
                let project = Project::load(path).unwrap();
                let edges = project.get("a").unwrap().edges.len();
                assert!(edges == 0 || edges == project.nodes.len() - 1);
            }
        });
    }

    #[test]
    fn many_writers_lose_nothing() {
        let folder = sample(&[("a", "")]);
        std::thread::scope(|s| {
            for n in 0..8 {
                let path = folder.path();
                s.spawn(move || {
                    for m in 0..5 {
                        by_user(path, new(&format!("{n}-{m}"), Some("a"))).unwrap();
                    }
                });
            }
        });
        let project = Project::load(folder.path()).unwrap();
        assert_eq!(project.nodes.len(), 41);
        assert_eq!(project.get("a").unwrap().edges.len(), 40);
        assert_eq!(log(folder.path()).len(), 40);
    }

    #[test]
    fn only_one_of_many_undoes_a_change() {
        let folder = sample(&[("a", "b needs, c needs"), ("b", ""), ("c", "")]);
        let path = folder.path();
        let offers = ["b", "c"].map(|id| by_user(path, delete(id)).unwrap().loaded.undo[0].clone());
        let undone = std::thread::scope(|s| {
            let undo = |offer| undo(path, offer, &Actor::User).unwrap().is_ok();
            let tries = [0, 1, 0, 1, 0, 1].map(|at| (&offers[at], undo));
            let tries = tries.map(|(offer, undo)| s.spawn(move || undo(offer)));
            let tries = tries.map(|t| t.join().unwrap());
            tries.iter().filter(|ok| **ok).count()
        });
        assert_eq!((undone, log(path).len()), (2, 4));
        assert_eq!(
            Project::load(path).unwrap().get("a").unwrap().edges.len(),
            2
        );
    }

    #[test]
    fn only_one_of_many_deletes_a_node() {
        let folder = sample(&[("a", "b needs"), ("b", "")]);
        let path = folder.path();
        let deleted = std::thread::scope(|s| {
            let tries = [(); 8].map(|()| s.spawn(|| by_user(path, delete("b")).is_ok()));
            tries
                .map(|t| t.join().unwrap())
                .iter()
                .filter(|ok| **ok)
                .count()
        });
        assert_eq!((deleted, log(path).len()), (1, 1));
        assert_eq!(Project::load(path).unwrap().get("a").unwrap().version, 2);
    }
}
