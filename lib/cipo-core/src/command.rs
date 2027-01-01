//! What the user and Claude can do to the project, and when. The rules for both are here, so that a menu,
//! a tool's answer and the change itself always agree. Nothing here reads files or a clock, or knows Rex.

use crate::{
    ConversationState, ConversationStates, Edge, EdgeColor, EdgeLinePattern, Kind,
    LocalRunningState, Node, NodeRunState, Project, RexTerminalAddress, Version, edges,
    edges::kinds::Restyle, undo::entry::Move, undo::entry::NodeFolder,
};
use serde::{Deserialize, Serialize};
use std::{collections::BTreeMap, fmt};

/// Who asks.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Actor {
    User,
    /// The node of the agent that asks.
    Agent(String),
}

#[derive(Clone, Debug)]
pub enum Command {
    Create(NewNode),
    Edit(Edit),
    Delete {
        node: String,
        /// The version it was decided on. `None` takes the node as it is.
        seen: Option<Version>,
    },
    AddEdge(NewEdge),
    /// An edge out of `new_edge.node`, put at this place among that node's edges of its kind, counted from 0,
    /// rather than last. Where a row dropped on the line between rows goes.
    AddEdgeAtPlace {
        new_edge: NewEdge,
        place_among_its_kind: usize,
    },
    RemoveEdge(Link),
    /// Moves an edge to another source, or to another place among its source's edges.
    MoveEdge(crate::edges::moves::EdgeMove),
    /// Changes a kind of edge everywhere it's used.
    EditKind {
        kind: String,
        name: Option<String>,
        line: Option<EdgeLinePattern>,
        color: Option<EdgeColor>,
    },
    /// Ends a node's program.
    Sleep {
        node: String,
    },
    /// Takes the node and everything inside it, by this kind of edge.
    Archive {
        node: String,
        kind: String,
    },
    /// The same the other way. Nothing starts.
    Restore {
        node: String,
        kind: String,
    },
    /// What a sync brings from another copy of the project, such as the records on the user's PDS: nodes saved
    /// whole, new or replaced, moved in or out of the archive, or deleted. All of it or nothing, as one change.
    TakeChangesFromAnotherCopy(crate::sync_with_another_copy::IncomingNodeChanges),
}

/// Which way an edge goes, as seen from one of its nodes.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum EdgeDirection {
    Out,
    In,
}

/// An edge between a node and another one.
#[derive(Clone, Debug)]
pub struct NewEdge {
    pub node: String,
    pub way: EdgeDirection,
    pub other: OtherEnd,
    /// Any name will do. One that's in use, in any case, means that kind.
    pub kind: String,
    /// How its lines are drawn. Only for a kind that isn't in use yet.
    pub line: Option<EdgeLinePattern>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum OtherEnd {
    Node(String),
    /// With this title. It's made together with the edge.
    NewNote(String),
}

/// An edge, by the IDs of its nodes.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Link {
    pub from: String,
    pub to: String,
    pub kind: String,
}

#[derive(Clone, Debug)]
pub struct NewNode {
    pub kind: Kind,
    pub title: String,
    /// For a note. An agent and a terminal start empty.
    pub text: String,
    /// A new edge that leads to it.
    pub from: Option<Source>,
}

/// What a node gets instead of what it has. The rest stays.
#[derive(Clone, Debug)]
pub struct Edit {
    pub node: String,
    /// The version it was decided on.
    pub seen: Version,
    pub title: Option<String>,
    /// All of a note's text, or of an agent's recap.
    pub text: Option<String>,
    pub dir: Option<String>,
}

/// Where an edge comes from, and its kind.
#[derive(Clone, Debug)]
pub struct Source {
    pub node: String,
    pub kind: String,
}

/// A command without its details, for menus and the log.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Verb {
    /// On a node: adds one that it leads to.
    Create,
    Edit,
    Delete,
    AddEdge,
    RemoveEdge,
    /// What dragging a row does.
    MoveEdge,
    /// Of an edge, whatever nodes have it.
    EditKind,
    /// Of an earlier change, whatever node it was about.
    Undo,
    /// Starts an agent with its old conversation. It changes no file, so it's no [`Command`].
    Resume,
    /// Asks an agent to write a recap into its node. No [`Command`] either.
    Recap,
    /// Starts a new agent with a copy of this one's conversation. It's a [`Command::Create`] of the copy.
    Fork,
    /// Gives an agent or a terminal a git worktree of its own. It's a [`Command::Edit`] of its folder.
    Worktree,
    Sleep,
    Archive,
    Restore,
    /// Took in what another copy of the project had, such as the user's PDS.
    Sync,
}

/// What else there is to tell about a change.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Detail {
    /// The edge it's about, with the titles of its nodes.
    Edge { from: String, to: String },
    /// A note was made for the edge.
    NewNote { title: String },
    /// A kind has got another name, or a node another title and nothing else.
    Renamed { from: String, to: String },
    /// This many nodes inside went along.
    Inside(usize),
    /// What a sync brought in: this many nodes, from the copy with this name, such as "your PDS".
    FromAnotherCopy {
        nodes: usize,
        other_copy_name: String,
    },
}

impl Verb {
    /// What can be done to a node, but for its edges. In the order of its menu.
    const ALL: [Self; 10] = [
        Self::Create,
        Self::Edit,
        Self::Resume,
        Self::Fork,
        Self::Worktree,
        Self::Sleep,
        Self::Recap,
        Self::Archive,
        Self::Restore,
        Self::Delete,
    ];

    /// Whether it takes something away or replaces it, so the user is told and can take it back. Adding
    /// something isn't, nor is the user's own typing.
    pub fn is_destructive(self, by: &Actor) -> bool {
        match self {
            // What comes from another copy replaces what's here, and nobody here chose it.
            Self::Delete
            | Self::Archive
            | Self::RemoveEdge
            | Self::MoveEdge
            | Self::EditKind
            | Self::Sync => true,
            Self::Edit => matches!(by, Actor::Agent(_)),
            Self::Create | Self::AddEdge | Self::Undo => false,
            Self::Resume | Self::Fork | Self::Recap | Self::Sleep | Self::Restore => false,
            // Its folder can be changed back by hand, and the worktree stays.
            Self::Worktree => false,
        }
    }

    /// A new node can have got a text or a conversation since, so that's undone by deleting it.
    pub(crate) fn can_be_undone(self, by: &Actor) -> bool {
        self.is_destructive(by) || self == Self::AddEdge
    }
}

/// What Rex last said about a node's program.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum ProgramStatus {
    /// At this, or empty if it doesn't say.
    Working(String),
    /// Idle, waiting for the user or starting.
    Resting,
    /// It's resting, but what the user has typed there would be lost with it.
    Unsent,
    /// It has ended by itself, or it's gone.
    Ended,
}

/// By terminal, because a node can have got another one since Rex was asked. For one that's missing here,
/// nobody knows.
pub type ProgramStatuses = BTreeMap<RexTerminalAddress, ProgramStatus>;

/// Everything the rules look at.
#[derive(Clone, Copy)]
pub struct RuleContext<'a> {
    pub project: &'a Project,
    pub local: &'a LocalRunningState,
    pub programs: &'a ProgramStatuses,
    /// Only Resume, Fork and Recap need these two.
    pub conversation_states: &'a ConversationStates,
    pub has_rex: bool,
}

/// For whoever doesn't ask about Resume.
pub(crate) static NO_CONVERSATION_STATES: ConversationStates = ConversationStates::new();

/// Something to do with a node, and why it can't be done now.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Action {
    pub verb: Verb,
    pub refused: Option<Refusal>,
}

/// Shown to the user as it is. Claude's tools add what helps an agent.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Refusal {
    /// With the ID that nobody has.
    NoNode(String),
    /// Its file can't be used, for this reason. It names the file.
    Broken(String),
    /// An agent asks this for its own node.
    Own(Verb),
    Working {
        title: String,
        kind: Kind,
        /// Empty if it doesn't say.
        doing: String,
    },
    /// The user has typed something in its terminal and not sent it.
    Unsent {
        title: String,
    },
    /// Claude Code has deleted its conversation.
    Expired {
        title: String,
    },
    /// It's in the archive, where nodes only can be read, restored or deleted.
    Archived {
        title: String,
    },
    NotArchived {
        title: String,
    },
    /// Its conversation is on another computer.
    Elsewhere {
        title: String,
    },
    /// A note has no program.
    NothingToStart,
    NoRex,
    /// It has a program, but Rex doesn't say what that's doing.
    Unknown,
    /// It's no longer the version that the command was decided on.
    Changed {
        title: String,
    },
    /// The change has been undone already, or the log doesn't have it.
    Late,
    /// An agent asks to undo somebody else's change.
    NotYours,
    /// Somebody has edited it since the change they want to undo.
    Moved {
        title: String,
    },
    /// It would come back with an edge to a node that isn't there.
    LeadsNowhere {
        title: String,
    },
    /// It's there already. With titles and a label, for the user to read.
    SameEdge(Link),
    NoEdge(Link),
    OwnEdge,
    /// A node can't be moved into something inside it. With its title.
    IntoItself {
        title: String,
    },
    /// With the name that no kind of edge has.
    NoKind(String),
    /// Two kinds can't share a name. With the label of the one that has it.
    KindExists(String),
    /// The settings can't be used, for this reason, so nothing can be saved there.
    Settings(String),
    /// The request makes no sense, for this reason.
    Wrong(String),
}

impl fmt::Display for Refusal {
    fn fmt(&self, f: &mut fmt::Formatter) -> fmt::Result {
        match self {
            Self::NoNode(id) => write!(f, "There is no node \"{id}\"."),
            Self::Broken(reason) => f.write_str(reason),
            Self::Own(Verb::Sleep) => write!(
                f,
                "This is your own node, and you're working. The user can put it to sleep."
            ),
            Self::Own(Verb::Archive) => write!(
                f,
                "This is your own node or has it inside, and you're working. The user can archive it."
            ),
            Self::Own(_) => write!(
                f,
                "This is your own node, and you're working. The user can delete it."
            ),
            Self::Working { title, kind, doing } => {
                let is_busy = match kind {
                    Kind::Terminal => "is running a command",
                    Kind::Agent | Kind::Note => "is working",
                };
                let doing = if doing.is_empty() {
                    String::new()
                } else {
                    format!(": {}", doing.trim_end_matches('.'))
                };
                write!(f, "\"{title}\" {is_busy}{doing}.")
            }
            Self::Unsent { title } => {
                write!(f, "\"{title}\" has unsent text.")
            }
            Self::Archived { title } => write!(f, "\"{title}\" is archived."),
            Self::NotArchived { title } => write!(f, "\"{title}\" isn't archived."),
            Self::Expired { .. } => f.write_str("transcript expired"),
            Self::Elsewhere { .. } => f.write_str("transcript not on this computer"),
            Self::NothingToStart => f.write_str("A note has nothing to start."),
            Self::NoRex => f.write_str("Rex isn't running"),
            Self::Unknown => f.write_str("Rex isn't answering."),
            Self::Changed { title } => write!(f, "\"{title}\" has changed since you opened it."),
            Self::Late => f.write_str("This can't be undone any more."),
            Self::NotYours => f.write_str("The last change wasn't yours, so you can't undo it."),
            Self::Moved { title } => {
                write!(f, "Can't undo: \"{title}\" has changed since.")
            }
            Self::LeadsNowhere { title } => {
                write!(f, "Can't undo: \"{title}\" leads to a deleted node.")
            }
            Self::SameEdge(Link { from, to, kind }) => {
                write!(f, "\"{kind}\" already leads from \"{from}\" to \"{to}\".")
            }
            Self::NoEdge(Link { from, to, kind }) => {
                write!(
                    f,
                    "There is no \"{kind}\" edge from \"{from}\" to \"{to}\"."
                )
            }
            Self::OwnEdge => f.write_str("An edge can't lead to its own node."),
            Self::IntoItself { title } => write!(
                f,
                "\"{title}\" can't go inside something that's inside it. Hold Ctrl to add an edge instead."
            ),
            Self::NoKind(kind) => write!(f, "There is no kind of edge called \"{kind}\"."),
            Self::KindExists(kind) => write!(f, "\"{kind}\" already exists."),
            Self::Settings(problem) => write!(f, "Kinds can't be changed: {problem}"),
            Self::Wrong(reason) => f.write_str(reason),
        }
    }
}

/// Also passed along as an ordinary error, by what can fail for other reasons too.
impl std::error::Error for Refusal {}

/// What a command comes down to.
#[derive(Clone, Debug)]
pub(crate) struct Change {
    pub verb: Verb,
    /// The node it's about. Empty for a kind of edge.
    pub node: String,
    /// The kind of edge it's about.
    pub kind: Option<String>,
    pub writes: Vec<Write>,
    /// The nodes that go into the archive or out of it.
    pub moves: Vec<Move>,
    /// What it wants of a kind's look. The settings follow from this and the edges.
    pub restyle: Option<Restyle>,
    pub detail: Option<Detail>,
    pub effects: Vec<Effect>,
}

impl Change {
    pub(crate) fn new(verb: Verb) -> Self {
        Self {
            verb,
            node: String::new(),
            kind: None,
            writes: vec![],
            moves: vec![],
            restyle: None,
            detail: None,
            effects: vec![],
        }
    }
}

/// A change to the project's files. In an order that never leaves an edge to a missing node.
#[derive(Clone, Debug)]
pub(crate) enum Write {
    Save(Node),
    Remove(String),
}

/// What's left to do outside the files. Whoever gave the command does it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Effect {
    Close(RexTerminalAddress),
}

/// Everything there is to do with a node. What's impossible is there too, with the reason. Archive and Restore
/// take along what's inside it, by this kind of edge.
pub fn available(now: &RuleContext, node: &Node, kind: &str, actor: &Actor) -> Vec<Action> {
    let action = |verb| Action {
        verb,
        refused: match verb {
            Verb::Archive | Verb::Restore => all_along(now, verb, node, kind, actor).err(),
            _ => refusal(now, verb, node, actor),
        },
    };
    let verbs = Verb::ALL.into_iter();
    let verbs = verbs.filter(|verb| fits(now, *verb, node));
    verbs.map(action).collect()
}

/// Whether there's any sense in it, now or later. An agent either sleeps or can be put to sleep.
fn fits(now: &RuleContext, verb: Verb, node: &Node) -> bool {
    let is_agent = node.kind == Kind::Agent;
    let is_on = terminal(now, node).is_some();
    if is_archived(now, node) {
        return matches!(verb, Verb::Restore | Verb::Delete);
    }
    match verb {
        Verb::Restore => false,
        Verb::Sleep => is_agent && is_on,
        Verb::Recap => {
            let program = terminal(now, node).and_then(|terminal| now.programs.get(terminal));
            let is_listening = running(now, node).is_some_and(|running| running.socket.is_some());
            is_agent && is_on && is_listening && program != Some(&ProgramStatus::Ended)
        }
        // One that was never started only has to be opened.
        Verb::Resume => {
            let has_session = running(now, node).is_some_and(|r| r.claude_session.is_some());
            is_agent && !is_on && (has_session || !node.body.is_empty())
        }
        // Only a conversation that's on this computer can be copied.
        Verb::Fork => is_agent && conversation_state(now, node) == ConversationState::Here,
        Verb::Worktree => node.kind != Kind::Note,
        _ => true,
    }
}

fn is_archived(now: &RuleContext, node: &Node) -> bool {
    now.project.archived(&node.id).is_some()
}

fn conversation_state(now: &RuleContext, node: &Node) -> ConversationState {
    now.conversation_states
        .get(&node.id)
        .copied()
        .unwrap_or(ConversationState::New)
}

/// Works out what a command changes, or why it can't be done.
pub(crate) fn apply(now: &RuleContext, command: Command, actor: &Actor) -> Result<Change, Refusal> {
    match command {
        Command::Create(new) => create(now, new, actor),
        Command::Edit(new) => edit(now, new, actor),
        Command::Delete { node, seen } => delete(now, &node, seen, actor),
        Command::AddEdge(new) => edges::add(now, new, actor),
        Command::AddEdgeAtPlace {
            new_edge,
            place_among_its_kind,
        } => edges::add_at_place(now, new_edge, place_among_its_kind, actor),
        Command::RemoveEdge(link) => edges::remove(now, &link, actor),
        Command::MoveEdge(moving) => edges::moves::move_edge(now, &moving, actor),
        Command::EditKind {
            kind,
            name,
            line,
            color,
        } => edges::edit_kind(now, &kind, name.as_deref(), line, color),
        Command::Sleep { node } => sleep(now, &node, actor),
        Command::Archive { node, kind } => put_away(now, Verb::Archive, &node, &kind, actor),
        Command::Restore { node, kind } => put_away(now, Verb::Restore, &node, &kind, actor),
        Command::TakeChangesFromAnotherCopy(incoming) => {
            take_changes_from_another_copy(now, incoming)
        }
    }
}

/// The one place that says what may be done to a node.
fn refusal(now: &RuleContext, verb: Verb, node: &Node, actor: &Actor) -> Option<Refusal> {
    if let Some(flaw) = now.project.flaw(&node.id) {
        return Some(Refusal::Broken(flaw.reason.clone()));
    }
    let title = || node.title.clone();
    match (verb, is_archived(now, node)) {
        (Verb::Restore, false) => return Some(Refusal::NotArchived { title: title() }),
        (Verb::Restore | Verb::Delete, _) | (_, false) => {}
        (_, true) => return Some(Refusal::Archived { title: title() }),
    }
    match verb {
        // Also while its program works, and an agent may edit its own node.
        Verb::Create
        | Verb::Edit
        | Verb::AddEdge
        | Verb::RemoveEdge
        | Verb::MoveEdge
        | Verb::EditKind
        | Verb::Undo
        | Verb::Sync => None,
        Verb::Restore => file_in_the_way(now, verb, node),
        Verb::Archive => own(verb, node, actor)
            .or_else(|| file_in_the_way(now, verb, node))
            .or_else(|| busy(now, node))
            .or_else(|| unsent(now, node)),
        // Undo brings the node back, but not what was typed in its prompt.
        Verb::Delete => own(verb, node, actor)
            .or_else(|| busy(now, node))
            .or_else(|| unsent(now, node)),
        Verb::Sleep => own(verb, node, actor)
            .or_else(|| busy(now, node))
            .or_else(|| unsent(now, node)),
        Verb::Resume => cannot_resume(now, node),
        Verb::Fork => (!now.has_rex).then_some(Refusal::NoRex),
        // Its program would go on in the old folder.
        Verb::Worktree => terminal(now, node).map(|_| {
            Refusal::Wrong("Put it to sleep first, so it starts in its new folder.".into())
        }),
        // Claude Code takes a message at any time, and the user has asked for it, whatever the limit.
        Verb::Recap => (!now.has_rex).then_some(Refusal::NoRex),
    }
}

/// One that can't be used, or Cipó would know the node by it.
fn file_in_the_way(now: &RuleContext, verb: Verb, node: &Node) -> Option<Refusal> {
    let flaw = now.project.flaw_at(&shelf_after(verb).place(&node.id))?;
    Some(Refusal::Broken(flaw.reason.clone()))
}

fn shelf_after(verb: Verb) -> NodeFolder {
    match verb {
        Verb::Archive => NodeFolder::Archive,
        _ => NodeFolder::Nodes,
    }
}

fn own(verb: Verb, node: &Node, actor: &Actor) -> Option<Refusal> {
    matches!(actor, Actor::Agent(id) if *id == node.id).then_some(Refusal::Own(verb))
}

fn cannot_resume(now: &RuleContext, node: &Node) -> Option<Refusal> {
    let title = node.title.clone();
    match (node.kind, conversation_state(now, node)) {
        (Kind::Note, _) => Some(Refusal::NothingToStart),
        (_, ConversationState::Expired) => Some(Refusal::Expired { title }),
        (_, ConversationState::Elsewhere) => Some(Refusal::Elsewhere { title }),
        (_, ConversationState::New | ConversationState::Here) => {
            (!now.has_rex).then_some(Refusal::NoRex)
        }
    }
}

/// Without a saved terminal, nothing runs, so Rex needn't be there.
fn busy(now: &RuleContext, node: &Node) -> Option<Refusal> {
    let terminal = terminal(now, node)?;
    let title = node.title.clone();
    match now.programs.get(terminal) {
        Some(ProgramStatus::Resting | ProgramStatus::Unsent | ProgramStatus::Ended) => None,
        Some(ProgramStatus::Working(doing)) => {
            let (kind, doing) = (node.kind, doing.clone());
            Some(Refusal::Working { title, kind, doing })
        }
        None => Some(Refusal::Unknown),
    }
}

fn unsent(now: &RuleContext, node: &Node) -> Option<Refusal> {
    let program = now.programs.get(terminal(now, node)?)?;
    let title = node.title.clone();
    (*program == ProgramStatus::Unsent).then_some(Refusal::Unsent { title })
}

fn running<'a>(now: &RuleContext<'a>, node: &Node) -> Option<&'a NodeRunState> {
    now.local.nodes.get(&node.id)
}

fn terminal<'a>(now: &RuleContext<'a>, node: &Node) -> Option<&'a RexTerminalAddress> {
    running(now, node)?.terminal.as_ref()
}

/// The node, if this may be done to it.
pub(crate) fn allowed<'a>(
    now: &RuleContext<'a>,
    verb: Verb,
    id: &str,
    actor: &Actor,
) -> Result<&'a Node, Refusal> {
    let node = now.project.find(id)?;
    refusal(now, verb, node, actor).map_or(Ok(node), Err)
}

/// The node and everything inside it, if this may be done to all of them.
fn all_along<'a>(
    now: &RuleContext<'a>,
    verb: Verb,
    node: &'a Node,
    kind: &str,
    actor: &Actor,
) -> Result<Vec<&'a Node>, Refusal> {
    // First the node itself: if it's in the wrong place, what's inside doesn't matter.
    let nodes = now.project.with_inside(node, kind);
    let mut refusals = nodes.iter().map(|node| refusal(now, verb, node, actor));
    refusals.find_map(|refusal| refusal).map_or(Ok(nodes), Err)
}

fn unchanged(node: &Node, seen: Option<Version>) -> Result<(), Refusal> {
    match seen {
        Some(seen) if !seen.same_content(node.version()) => Err(Refusal::Changed {
            title: node.title.clone(),
        }),
        _ => Ok(()),
    }
}

/// Takes out the edges that lead to the node too. Nodes that were only inside it stay.
fn delete(
    now: &RuleContext,
    id: &str,
    seen: Option<Version>,
    actor: &Actor,
) -> Result<Change, Refusal> {
    let node = allowed(now, Verb::Delete, id, actor)?;
    unchanged(node, seen)?;
    let sources = now.project.all().filter(|other| other.id != id);
    let sources = sources.filter(|other| other.edges.iter().any(|edge| edge.to == id));
    Ok(Change {
        node: id.into(),
        writes: sources
            .map(|source| Write::Save(without_edges_to(source, id)))
            .chain([Write::Remove(id.into())])
            .collect(),
        effects: terminal(now, node)
            .map(|terminal| Effect::Close(terminal.clone()))
            .into_iter()
            .collect(),
        ..Change::new(Verb::Delete)
    })
}

/// Each node is saved whole, or deleted, if it's still as the sync saw it. A node that the sync deletes here
/// mustn't have a program on this computer: that's the user's to end.
fn take_changes_from_another_copy(
    now: &RuleContext,
    incoming: crate::sync_with_another_copy::IncomingNodeChanges,
) -> Result<Change, Refusal> {
    let mut saves = vec![];
    let mut removals = vec![];
    let mut moves = vec![];
    for change in &incoming.changes {
        let here = still_as_the_sync_saw_it(now, change)?;
        match (&change.after, here) {
            (Some(after), here) => {
                let shelf_now = here.and_then(|_| now.project.shelf_of(&change.id));
                let node = after.as_node(&change.id, here.map(|node| node.version));
                if shelf_now.unwrap_or(NodeFolder::Nodes) != after.shelf() {
                    moves.push(Move {
                        node: change.id.clone(),
                        to: after.shelf(),
                    });
                }
                saves.push(Write::Save(node));
            }
            (None, Some(here)) => {
                if terminal(now, here).is_some() {
                    return Err(Refusal::Wrong(format!(
                        "\"{}\" was deleted on {}, but its program runs here. Put it to sleep, and the next sync deletes it.",
                        here.title, incoming.other_copy_name
                    )));
                }
                removals.push(Write::Remove(change.id.clone()));
            }
            (None, None) => {}
        }
    }
    let first = incoming.changes.first().map(|change| change.id.clone());
    Ok(Change {
        node: first.unwrap_or_default(),
        detail: Some(Detail::FromAnotherCopy {
            nodes: incoming.changes.len(),
            other_copy_name: incoming.other_copy_name,
        }),
        // Deletions last, so that no edge leads to a missing node in between.
        writes: saves.into_iter().chain(removals).collect(),
        moves,
        ..Change::new(Verb::Sync)
    })
}

/// The node as it is, or `None` where it's new; or the sync is refused, because it was decided on another state.
fn still_as_the_sync_saw_it<'a>(
    now: &RuleContext<'a>,
    change: &crate::sync_with_another_copy::ChangeToTakeIn,
) -> Result<Option<&'a Node>, Refusal> {
    if let Some(flaw) = now.project.flaw(&change.id) {
        return Err(Refusal::Broken(flaw.reason.clone()));
    }
    let here = now.project.node(&change.id);
    let is_as_seen = match (here, change.seen) {
        (Some(node), Some(seen)) => node.version().same_content(seen),
        (None, None) => true,
        _ => false,
    };
    if !is_as_seen {
        let title = here.map_or_else(|| change.id.clone(), |node| node.title.clone());
        return Err(Refusal::Changed { title });
    }
    Ok(here)
}

/// An ID for a new node that nobody uses here, nor any of `also_taken`, such as the IDs that another copy has.
pub fn free_node_id(
    project: &Project,
    local: &LocalRunningState,
    title: &str,
    also_taken: &std::collections::BTreeSet<String>,
) -> String {
    let now = RuleContext {
        project,
        local,
        programs: &ProgramStatuses::new(),
        conversation_states: &NO_CONVERSATION_STATES,
        has_rex: false,
    };
    first_free(
        |id| is_taken(&now, id) || also_taken.contains(id),
        |attempt| random_id(title, attempt),
    )
}

/// Edges stay as they are, also those between an archived node and one that isn't.
fn put_away(
    now: &RuleContext,
    verb: Verb,
    id: &str,
    kind: &str,
    actor: &Actor,
) -> Result<Change, Refusal> {
    let node = now.project.find(id)?;
    let kind = edge_kind(now.project, kind)?;
    let nodes = all_along(now, verb, node, &kind, actor)?;
    let to = shelf_after(verb);
    let moves = nodes.iter().map(|node| Move {
        node: node.id.clone(),
        to,
    });
    let programs = nodes.iter().filter(|_| verb == Verb::Archive);
    let programs = programs.filter_map(|node| terminal(now, node).cloned());
    Ok(Change {
        node: id.into(),
        moves: moves.collect(),
        detail: (nodes.len() > 1).then(|| Detail::Inside(nodes.len() - 1)),
        effects: programs.map(Effect::Close).collect(),
        ..Change::new(verb)
    })
}

fn sleep(now: &RuleContext, id: &str, actor: &Actor) -> Result<Change, Refusal> {
    let node = allowed(now, Verb::Sleep, id, actor)?;
    let terminal = terminal(now, node).cloned();
    Ok(Change {
        node: id.into(),
        effects: terminal.map(Effect::Close).into_iter().collect(),
        ..Change::new(Verb::Sleep)
    })
}

/// Without a difference, there's nothing to write.
fn edit(now: &RuleContext, new: Edit, actor: &Actor) -> Result<Change, Refusal> {
    let node = allowed(now, Verb::Edit, &new.node, actor)?;
    let edited = with_edit(now, node, &new)?;
    unchanged(node, Some(new.seen))?;
    let is_renamed =
        edited.title != node.title && edited.body == node.body && edited.dir == node.dir;
    let detail = is_renamed.then(|| Detail::Renamed {
        from: node.title.clone(),
        to: edited.title.clone(),
    });
    let write = (!edited.version().same_content(node.version())).then_some(Write::Save(edited));
    Ok(Change {
        node: new.node,
        writes: write.into_iter().collect(),
        detail,
        ..Change::new(Verb::Edit)
    })
}

fn with_edit(now: &RuleContext, node: &Node, new: &Edit) -> Result<Node, Refusal> {
    let wrong = |reason: &str| Err(Refusal::Wrong(reason.into()));
    if new.title.is_none() && new.text.is_none() && new.dir.is_none() {
        return wrong("Give a title, a text or a folder to change.");
    }
    if new.text.is_some() && node.kind == Kind::Terminal {
        return wrong("A terminal has no text.");
    }
    // A recap without a conversation would mean that the conversation is on another computer.
    let has_talked = running(now, node).is_some_and(|running| running.claude_session.is_some());
    if new.text.is_some() && node.kind == Kind::Agent && node.body.is_empty() && !has_talked {
        return wrong("An agent has no text before its first conversation.");
    }
    let line = |text: &Option<String>, what| {
        let line = text.as_ref().map(|text| one_line(text, what));
        line.transpose()
    };
    let new = new.clone();
    Ok(Node {
        title: line(&new.title, "A title")?.unwrap_or_else(|| node.title.clone()),
        dir: line(&new.dir, "A folder")?.or_else(|| node.dir.clone()),
        body: new.text.unwrap_or_else(|| node.body.clone()),
        version: node.version + 1,
        ..node.clone()
    })
}

fn create(now: &RuleContext, new: NewNode, actor: &Actor) -> Result<Change, Refusal> {
    let from = match &new.from {
        Some(from) => Some((
            allowed(now, Verb::Create, &from.node, actor)?,
            edge_kind(now.project, &from.kind)?,
        )),
        None => None,
    };
    let node = plan(now, new, from.as_ref().map(|(source, _)| *source))?;
    let id = node.id.clone();
    let source = from.map(|(source, kind)| {
        let to = id.clone();
        Write::Save(with_edge(source, Edge { to, kind }))
    });
    Ok(Change {
        node: id,
        writes: [Write::Save(node)].into_iter().chain(source).collect(),
        ..Change::new(Verb::Create)
    })
}

/// The node that a request asks for, in the folder of the one it comes from.
pub(crate) fn plan(
    now: &RuleContext,
    new: NewNode,
    source: Option<&Node>,
) -> Result<Node, Refusal> {
    let title = one_line(&new.title, "A title")?;
    if new.kind != Kind::Note && !new.text.trim().is_empty() {
        let reason = "Only a note can be given a text. Agents and terminals start empty.";
        return Err(Refusal::Wrong(reason.into()));
    }
    Ok(Node {
        id: free_id(now, &title),
        title,
        dir: source.and_then(|source| source.dir.clone()),
        kind: new.kind,
        version: 1,
        edges: vec![],
        body: new.text,
    })
}

/// Names that differ only in case are one kind.
pub(crate) fn edge_kind(project: &Project, name: &str) -> Result<String, Refusal> {
    let name = one_line(name, "A kind of edge")?;
    let known = project.find_kind(&name).map(str::to_owned);
    Ok(known.unwrap_or(name))
}

pub(crate) fn one_line(text: &str, what: &str) -> Result<String, Refusal> {
    let text = text.trim();
    if text.is_empty() {
        return Err(Refusal::Wrong(format!("{what} can't be empty.")));
    }
    if text.contains('\n') {
        return Err(Refusal::Wrong(format!("{what} is one line.")));
    }
    Ok(text.into())
}

/// Not the ID of a deleted node that this computer still knows, or the new one would get its
/// conversation or take its place in the trash. Nor one that an edge still leads to, or that edge would
/// lead to the new one.
fn free_id(now: &RuleContext, title: &str) -> String {
    first_free(|id| is_taken(now, id), |attempt| random_id(title, attempt))
}

fn is_taken(now: &RuleContext, id: &str) -> bool {
    let mut edges = now.project.all().flat_map(|node| &node.edges);
    let is_there = now.project.node(id).is_some() || now.project.flaw(id).is_some();
    let is_known = now.local.nodes.contains_key(id) || now.local.trashed.contains(id);
    is_there || is_known || edges.any(|edge| edge.to == id)
}

fn first_free(taken: impl Fn(&str) -> bool, id: impl Fn(u32) -> String) -> String {
    let mut attempt = 0;
    loop {
        let id = id(attempt);
        if !taken(&id) {
            return id;
        }
        attempt = attempt.wrapping_add(1);
    }
}

/// Four hex digits that no other computer is likely to pick for the same project.
fn random_id(title: &str, attempt: u32) -> String {
    use std::hash::{BuildHasher, RandomState};
    format!(
        "{:04x}",
        RandomState::new().hash_one((title, attempt)) as u16
    )
}

pub(crate) fn with_edge(node: &Node, edge: Edge) -> Node {
    let mut node = node.clone();
    node.edges.push(edge);
    node.version += 1;
    node
}

fn without_edges_to(node: &Node, id: &str) -> Node {
    let mut node = node.clone();
    node.edges.retain(|edge| edge.to != id);
    node.version += 1;
    node
}

#[cfg(test)]
pub(crate) mod tests;

/// The node for a copy of an agent's conversation, under it by this kind of edge. Its program copies the
/// conversation when it first starts.
pub fn fork(node: &Node, kind: &str) -> NewNode {
    NewNode {
        kind: Kind::Agent,
        title: format!("{} fork", node.title),
        text: String::new(),
        from: Some(Source {
            node: node.id.clone(),
            kind: kind.into(),
        }),
    }
}
