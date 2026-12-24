//! What the user and Claude can do to the project, and when. The rules for both are here, so that a menu,
//! a tool's answer and the change itself always agree. Nothing here reads files or a clock, or knows Rex.

use crate::{
    Edge, Kind, Local, Node, Pattern, Project, Running, Talk, Talks, Terminal, Version, edges,
    kinds::Restyle,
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
    RemoveEdge(Link),
    /// Changes a kind of edge everywhere it's used.
    EditKind {
        kind: String,
        name: Option<String>,
        line: Option<Pattern>,
    },
    /// Ends a node's program. Whoever gives the command has the summary written, if one is owed.
    Sleep {
        node: String,
    },
    /// Saves the summary that an agent's conversation got.
    Summarise(NewSummary),
    /// Marks an agent's summary as older than its conversation, if it is.
    MarkOutdated {
        node: String,
    },
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct NewSummary {
    pub node: String,
    /// The conversation it's about.
    pub session: String,
    pub covers: Covered,
    /// The text it takes the place of.
    pub over: String,
    pub text: String,
}

/// What a summary was made from.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Covered {
    /// The last turn, as in [`Running::prompted`].
    pub turn: u64,
    /// The try that made it, as in [`Running::tried`].
    pub tried: u64,
}

/// Which way an edge goes, as seen from one of its nodes.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Way {
    Out,
    In,
}

/// An edge between a node and another one.
#[derive(Clone, Debug)]
pub struct NewEdge {
    pub node: String,
    pub way: Way,
    pub other: Other,
    /// Any name will do. One that's in use, in any case, means that kind.
    pub kind: String,
    /// How its lines are drawn. Only for a kind that isn't in use yet.
    pub line: Option<Pattern>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Other {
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
    /// All of a note's text.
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
    /// Of an edge, whatever nodes have it.
    EditKind,
    /// Of an earlier change, whatever node it was about.
    Undo,
    /// Starts an agent with its old conversation. It changes no file, so it's no [`Command`].
    Resume,
    Sleep,
    Summarise,
    MarkOutdated,
}

/// What else there is to tell about a change.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Detail {
    /// The edge it's about, with the titles of its nodes.
    Edge { from: String, to: String },
    /// A note was made for the edge.
    NewNote { title: String },
    /// A kind has got another name, or a node another title.
    Renamed { from: String, to: String },
}

impl Verb {
    /// What can be done to a node, but for its edges. In the order of its menu.
    const ALL: [Self; 5] = [
        Self::Create,
        Self::Edit,
        Self::Resume,
        Self::Sleep,
        Self::Delete,
    ];

    /// Whether it takes something away or replaces it, so the user is told and can take it back. Adding
    /// something isn't, nor is the user's own typing.
    pub fn is_destructive(self, by: &Actor) -> bool {
        match self {
            Self::Delete | Self::RemoveEdge | Self::EditKind => true,
            Self::Edit => matches!(by, Actor::Agent(_)),
            Self::Create | Self::AddEdge | Self::Undo => false,
            Self::Resume | Self::Sleep | Self::Summarise | Self::MarkOutdated => false,
        }
    }

    /// A new node can have got a text or a conversation since, so that's undone by deleting it.
    pub fn can_be_undone(self, by: &Actor) -> bool {
        self.is_destructive(by) || self == Self::AddEdge
    }

    /// Whether it only follows what a program does. That's nobody's change to the project, so the one before
    /// it can still be undone.
    pub fn is_status(self) -> bool {
        matches!(self, Self::Sleep | Self::Summarise | Self::MarkOutdated)
    }
}

/// What Rex last said about a node's program.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Program {
    /// At this, or empty if it doesn't say.
    Working(String),
    /// Idle, waiting for the user, starting, ended or gone.
    Resting,
    /// It's resting, but what the user has typed there would be lost with it.
    Unsent,
}

/// By terminal, because a node can have got another one since Rex was asked. For one that's missing here,
/// nobody knows.
pub type Programs = BTreeMap<Terminal, Program>;

/// Everything the rules look at.
#[derive(Clone, Copy)]
pub struct Now<'a> {
    pub project: &'a Project,
    pub local: &'a Local,
    pub programs: &'a Programs,
    /// Only Resume needs these two.
    pub talks: &'a Talks,
    pub has_rex: bool,
}

/// For whoever doesn't ask about Resume.
pub static NO_TALKS: Talks = Talks::new();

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
    /// Its conversation is on another computer.
    Elsewhere {
        title: String,
    },
    /// A note has no program.
    NothingToStart,
    NoRex,
    /// The conversation isn't the one that the summary is about.
    MovedOn {
        title: String,
    },
    /// It has a program, but Rex doesn't say what that's doing.
    Unknown {
        title: String,
    },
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
            Self::Own(Verb::Sleep) => write!(
                f,
                "This is your own node, and you're working. The user can put it to sleep."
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
                write!(
                    f,
                    "\"{title}\" {is_busy}{doing}. Wait for it, or interrupt it."
                )
            }
            Self::Unsent { title } => {
                write!(f, "\"{title}\" has unsent text. Send it or clear it first.")
            }
            Self::Expired { .. } => f.write_str("transcript expired"),
            Self::Elsewhere { .. } => f.write_str("transcript not on this computer"),
            Self::NothingToStart => f.write_str("A note has nothing to start."),
            Self::NoRex => f.write_str("Rex isn't running"),
            Self::MovedOn { title } => {
                write!(f, "\"{title}\" has started another conversation since.")
            }
            Self::Unknown { title } => write!(
                f,
                "Rex isn't answering, so nobody knows if \"{title}\" is working."
            ),
            Self::Changed { title } => write!(
                f,
                "\"{title}\" has changed since you opened it. Nothing was saved over it."
            ),
            Self::Late => f.write_str("This can't be undone any more."),
            Self::NotYours => f.write_str("The last change wasn't yours, so you can't undo it."),
            Self::Moved { title } => {
                write!(f, "\"{title}\" has changed since, so this can't be undone.")
            }
            Self::LeadsNowhere { title } => write!(
                f,
                "\"{title}\" leads to a node that's gone, so this can't be undone."
            ),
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
pub struct Change {
    pub verb: Verb,
    /// The node it's about. Empty for a kind of edge.
    pub node: String,
    /// The kind of edge it's about.
    pub kind: Option<String>,
    pub writes: Vec<Write>,
    /// What it wants of a kind's look. The settings follow from this and the edges.
    pub restyle: Option<Restyle>,
    pub detail: Option<Detail>,
    pub summarised: Option<Covered>,
    pub effects: Vec<Effect>,
}

impl Change {
    pub fn new(verb: Verb) -> Self {
        Self {
            verb,
            node: String::new(),
            kind: None,
            writes: vec![],
            restyle: None,
            detail: None,
            summarised: None,
            effects: vec![],
        }
    }
}

/// A change to the project's files. In an order that never leaves an edge to a missing node.
#[derive(Clone, Debug)]
pub enum Write {
    Save(Node),
    Remove(String),
}

/// What's left to do outside the files. Whoever gave the command does it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Effect {
    Close(Terminal),
}

/// Everything there is to do with a node. What's impossible is there too, with the reason.
pub fn available(now: &Now, node: &Node, actor: &Actor) -> Vec<Action> {
    let action = |verb| Action {
        verb,
        refused: refusal(now, verb, node, actor),
    };
    let verbs = Verb::ALL.into_iter();
    let verbs = verbs.filter(|verb| fits(now, *verb, node));
    verbs.map(action).collect()
}

/// Whether there's any sense in it, now or later. An agent either sleeps or can be put to sleep.
fn fits(now: &Now, verb: Verb, node: &Node) -> bool {
    let is_agent = node.kind == Kind::Agent;
    let is_on = terminal(now, node).is_some();
    match verb {
        Verb::Sleep => is_agent && is_on,
        // One that was never started only has to be opened.
        Verb::Resume => {
            let has_session = running(now, node).is_some_and(|r| r.claude_session.is_some());
            is_agent && !is_on && (has_session || !node.body.is_empty())
        }
        _ => true,
    }
}

fn talk(now: &Now, node: &Node) -> Talk {
    now.talks.get(&node.id).copied().unwrap_or(Talk::New)
}

/// Works out what a command changes, or why it can't be done.
pub fn apply(now: &Now, command: Command, actor: &Actor) -> Result<Change, Refusal> {
    match command {
        Command::Create(new) => create(now, new, actor),
        Command::Edit(new) => edit(now, new, actor),
        Command::Delete { node, seen } => delete(now, &node, seen, actor),
        Command::AddEdge(new) => edges::add(now, new, actor),
        Command::RemoveEdge(link) => edges::remove(now, &link, actor),
        Command::EditKind { kind, name, line } => {
            edges::edit_kind(now, &kind, name.as_deref(), line)
        }
        Command::Sleep { node } => sleep(now, &node, actor),
        Command::Summarise(new) => summarise(now, new, actor),
        Command::MarkOutdated { node } => {
            let node = allowed(now, Verb::MarkOutdated, &node, actor)?;
            Ok(Change {
                node: node.id.clone(),
                writes: outdated(now, node).into_iter().collect(),
                ..Change::new(Verb::MarkOutdated)
            })
        }
    }
}

/// The one place that says what may be done to a node.
fn refusal(now: &Now, verb: Verb, node: &Node, actor: &Actor) -> Option<Refusal> {
    match verb {
        // Also while its program works, and an agent may edit its own node.
        Verb::Create
        | Verb::Edit
        | Verb::AddEdge
        | Verb::RemoveEdge
        | Verb::EditKind
        | Verb::Undo
        | Verb::Summarise
        | Verb::MarkOutdated => None,
        Verb::Delete => own(verb, node, actor).or_else(|| busy(now, node)),
        Verb::Sleep => own(verb, node, actor)
            .or_else(|| busy(now, node))
            .or_else(|| unsent(now, node)),
        Verb::Resume => cannot_resume(now, node),
    }
}

fn own(verb: Verb, node: &Node, actor: &Actor) -> Option<Refusal> {
    matches!(actor, Actor::Agent(id) if *id == node.id).then_some(Refusal::Own(verb))
}

fn cannot_resume(now: &Now, node: &Node) -> Option<Refusal> {
    let title = node.title.clone();
    match (node.kind, talk(now, node)) {
        (Kind::Note, _) => Some(Refusal::NothingToStart),
        (_, Talk::Expired) => Some(Refusal::Expired { title }),
        (_, Talk::Elsewhere) => Some(Refusal::Elsewhere { title }),
        (_, Talk::New | Talk::Here) => (!now.has_rex).then_some(Refusal::NoRex),
    }
}

/// Without a saved terminal, nothing runs, so Rex needn't be there.
fn busy(now: &Now, node: &Node) -> Option<Refusal> {
    let terminal = terminal(now, node)?;
    let title = node.title.clone();
    match now.programs.get(terminal) {
        Some(Program::Resting | Program::Unsent) => None,
        Some(Program::Working(doing)) => {
            let (kind, doing) = (node.kind, doing.clone());
            Some(Refusal::Working { title, kind, doing })
        }
        None => Some(Refusal::Unknown { title }),
    }
}

fn unsent(now: &Now, node: &Node) -> Option<Refusal> {
    let program = now.programs.get(terminal(now, node)?)?;
    let title = node.title.clone();
    (*program == Program::Unsent).then_some(Refusal::Unsent { title })
}

fn running<'a>(now: &Now<'a>, node: &Node) -> Option<&'a Running> {
    now.local.nodes.get(&node.id)
}

fn terminal<'a>(now: &Now<'a>, node: &Node) -> Option<&'a Terminal> {
    running(now, node)?.terminal.as_ref()
}

/// The node, if this may be done to it.
pub fn allowed<'a>(
    now: &Now<'a>,
    verb: Verb,
    id: &str,
    actor: &Actor,
) -> Result<&'a Node, Refusal> {
    let node = now.project.get(id);
    let node = node.ok_or_else(|| Refusal::NoNode(id.into()))?;
    refusal(now, verb, node, actor).map_or(Ok(node), Err)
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
fn delete(now: &Now, id: &str, seen: Option<Version>, actor: &Actor) -> Result<Change, Refusal> {
    let node = allowed(now, Verb::Delete, id, actor)?;
    unchanged(node, seen)?;
    let nodes = now.project.nodes.iter();
    let sources = nodes.filter(|other| other.edges.iter().any(|edge| edge.to == id));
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

/// Without a program, there's only the mark to make.
fn sleep(now: &Now, id: &str, actor: &Actor) -> Result<Change, Refusal> {
    let node = allowed(now, Verb::Sleep, id, actor)?;
    let terminal = terminal(now, node).cloned();
    Ok(Change {
        node: id.into(),
        writes: outdated(now, node).into_iter().collect(),
        effects: terminal.map(Effect::Close).into_iter().collect(),
        ..Change::new(Verb::Sleep)
    })
}

/// Marks a summary that doesn't cover the whole conversation. Without one, there's nothing to mark.
fn outdated(now: &Now, node: &Node) -> Option<Write> {
    let is_owed = running(now, node).is_some_and(Running::owes_summary);
    let is_new = is_owed && node.kind == Kind::Agent && !node.body.is_empty() && !node.outdated;
    is_new.then(|| {
        Write::Save(Node {
            outdated: true,
            version: node.version + 1,
            ..node.clone()
        })
    })
}

/// It took a while to write. So it isn't saved over a text that's new since, nor for a conversation that has
/// made way for another one.
fn summarise(now: &Now, new: NewSummary, actor: &Actor) -> Result<Change, Refusal> {
    let node = allowed(now, Verb::Summarise, &new.node, actor)?;
    let title = node.title.clone();
    let running = running(now, node);
    let session = running.and_then(|running| running.claude_session.as_ref());
    if node.kind != Kind::Agent || session != Some(&new.session) {
        return Err(Refusal::MovedOn { title });
    }
    if node.body != new.over {
        return Err(Refusal::Changed { title });
    }
    let summary = Node {
        body: new.text.trim().into(),
        // The conversation can have gone on meanwhile.
        outdated: running.is_some_and(|running| running.prompted != Some(new.covers.turn)),
        version: node.version + 1,
        ..node.clone()
    };
    let is_new = summary.body != node.body || summary.outdated != node.outdated;
    Ok(Change {
        node: new.node,
        writes: is_new.then_some(Write::Save(summary)).into_iter().collect(),
        summarised: Some(new.covers),
        ..Change::new(Verb::Summarise)
    })
}

/// Without a difference, there's nothing to write.
fn edit(now: &Now, new: Edit, actor: &Actor) -> Result<Change, Refusal> {
    let node = allowed(now, Verb::Edit, &new.node, actor)?;
    let edited = with_edit(node, &new)?;
    unchanged(node, Some(new.seen))?;
    let detail = (edited.title != node.title).then(|| Detail::Renamed {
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

fn with_edit(node: &Node, new: &Edit) -> Result<Node, Refusal> {
    let wrong = |reason: &str| Err(Refusal::Wrong(reason.into()));
    if new.title.is_none() && new.text.is_none() && new.dir.is_none() {
        return wrong("Give a title, a text or a folder to change.");
    }
    if new.text.is_some() && node.kind != Kind::Note {
        return wrong("Only a note's text can be changed. An agent writes its own summary.");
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

fn create(now: &Now, new: NewNode, actor: &Actor) -> Result<Change, Refusal> {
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
pub fn plan(now: &Now, new: NewNode, source: Option<&Node>) -> Result<Node, Refusal> {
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
        outdated: false,
        edges: vec![],
        body: new.text,
    })
}

/// Names that differ only in case are one kind.
pub fn edge_kind(project: &Project, name: &str) -> Result<String, Refusal> {
    let name = one_line(name, "A kind of edge")?;
    let known = project.find_kind(&name).map(str::to_owned);
    Ok(known.unwrap_or(name))
}

pub fn one_line(text: &str, what: &str) -> Result<String, Refusal> {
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
/// conversation.
fn free_id(now: &Now, title: &str) -> String {
    let taken = |id: &str| now.project.get(id).is_some() || now.local.nodes.contains_key(id);
    first_free(taken, |attempt| random_id(title, attempt))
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

pub fn with_edge(node: &Node, edge: Edge) -> Node {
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
pub mod tests {
    use super::*;
    use crate::{Running, graph::tests::project};

    pub fn terminal_of(id: &str) -> Terminal {
        ("s".to_owned(), format!("of {id}")).into()
    }

    fn local(nodes: &[&str]) -> Local {
        let running = |id: &&str| {
            let terminal = Some(terminal_of(id));
            let claude_session = Some("talk".into());
            let running = Running {
                terminal,
                claude_session,
                ..Default::default()
            };
            (id.to_string(), running)
        };
        Local {
            nodes: nodes.iter().map(running).collect(),
            ..Default::default()
        }
    }

    fn agent(id: &str) -> Actor {
        Actor::Agent(id.into())
    }

    fn delete(id: &str) -> Command {
        Command::Delete {
            node: id.into(),
            seen: None,
        }
    }

    fn nothing_new(node: &Node) -> Edit {
        Edit {
            node: node.id.clone(),
            seen: node.version(),
            title: None,
            text: None,
            dir: None,
        }
    }

    fn new(title: &str, from: Option<(&str, &str)>) -> NewNode {
        NewNode {
            kind: Kind::Note,
            title: title.into(),
            text: "Text".into(),
            from: from.map(|(node, kind)| Source {
                node: node.into(),
                kind: kind.into(),
            }),
        }
    }

    fn saved<'a>(change: &'a Change) -> Vec<&'a Node> {
        let node = |write: &'a Write| match write {
            Write::Save(node) => Some(node),
            Write::Remove(_) => None,
        };
        change.writes.iter().filter_map(node).collect()
    }

    /// What deleting `a` is refused for, after checking that `available` says the same.
    fn refused(local: &Local, programs: &Programs, kind: Kind, actor: &Actor) -> Option<Refusal> {
        let mut project = project(&[("a", "b"), ("b", "")]);
        project.nodes[0].kind = kind;
        let now = Now {
            project: &project,
            local,
            programs,
            talks: &NO_TALKS,
            has_rex: true,
        };
        let node = &project.nodes[0];
        for Action { verb, refused } in available(&now, node, actor) {
            let command = match verb {
                Verb::Create => Command::Create(new("X", Some(("a", "leads to")))),
                Verb::Edit => Command::Edit(Edit {
                    title: Some("New".into()),
                    ..nothing_new(node)
                }),
                Verb::Delete => delete("a"),
                Verb::Sleep => Command::Sleep { node: "a".into() },
                _ => unreachable!("menus don't have it"),
            };
            assert_eq!(apply(&now, command, actor).err(), refused);
        }
        apply(&now, delete("a"), actor).err()
    }

    #[test]
    fn a_menu_and_the_change_itself_agree() {
        let (runs, nothing) = (local(&["a"]), Local::default());
        let says = |program| Programs::from([(terminal_of("a"), program)]);
        let title = || "a".to_owned();
        for kind in [Kind::Agent, Kind::Note, Kind::Terminal] {
            for actor in [Actor::User, agent("b")] {
                let refused = |local, programs| refused(local, &programs, kind, &actor);
                assert_eq!(
                    refused(&runs, says(Program::Working("a test".into()))),
                    Some(Refusal::Working {
                        title: title(),
                        kind,
                        doing: "a test".into()
                    })
                );
                assert_eq!(
                    refused(&runs, Programs::new()),
                    Some(Refusal::Unknown { title: title() })
                );
                let older = [(terminal_of("a before"), Program::Resting)];
                assert_eq!(
                    refused(&runs, older.into()),
                    Some(Refusal::Unknown { title: title() })
                );
                assert_eq!(refused(&runs, says(Program::Resting)), None);
                assert_eq!(refused(&nothing, Programs::new()), None);
            }
            // An agent is working when it asks, whatever Rex says.
            for programs in [says(Program::Resting), Programs::new()] {
                let own = refused(&runs, &programs, kind, &agent("a"));
                assert_eq!(own, Some(Refusal::Own(Verb::Delete)));
            }
        }
    }

    #[test]
    fn deleting_takes_the_edges_along_and_closes_the_program() {
        let project = project(&[("a", "b c b:groups"), ("b", "c"), ("c", "")]);
        let now = Now {
            project: &project,
            local: &local(&["b"]),
            programs: &[(terminal_of("b"), Program::Resting)].into(),
            talks: &NO_TALKS,
            has_rex: true,
        };
        let change = apply(&now, delete("b"), &Actor::User).unwrap();
        let [a] = saved(&change)[..] else {
            panic!("only one node leads to it");
        };
        assert_eq!((&a.id[..], a.version, a.edges.len()), ("a", 2, 1));
        assert!(matches!(change.writes.last(), Some(Write::Remove(id)) if id == "b"));
        let terminal = now.local.nodes["b"].terminal.clone().unwrap();
        assert_eq!(change.effects, [Effect::Close(terminal)]);
        let nobody = apply(&now, delete("x"), &Actor::User).unwrap_err();
        assert_eq!(nobody, Refusal::NoNode("x".into()));
    }

    #[test]
    fn a_node_that_changed_since_it_was_read_is_left_alone() {
        let before = project(&[("a", ""), ("b", "")]);
        let seen = Some(before.nodes[0].version());
        let try_after = |change: fn(&mut Node)| {
            let mut project = before.clone();
            change(&mut project.nodes[0]);
            let now = Now {
                project: &project,
                local: &Local::default(),
                programs: &Programs::new(),
                talks: &NO_TALKS,
                has_rex: true,
            };
            let node = "a".into();
            apply(&now, Command::Delete { node, seen }, &Actor::User).err()
        };
        let changed = |title: &str| {
            let title = title.into();
            Some(Refusal::Changed { title })
        };
        assert_eq!(try_after(|_| {}), None);
        // By hand, which leaves the number.
        assert_eq!(try_after(|a| a.body = "New".into()), changed("a"));
        assert_eq!(try_after(|a| a.title = "New".into()), changed("New"));
        assert_eq!(try_after(|a| a.dir = Some("x".into())), changed("a"));
        let edge = |a: &mut Node| {
            *a = with_edge(
                a,
                Edge {
                    to: "b".into(),
                    kind: "needs".into(),
                },
            )
        };
        assert_eq!(try_after(edge), None);
    }

    #[test]
    fn an_edit_changes_what_it_names_and_nothing_else() {
        let mut project = project(&[("a", "b"), ("b", "")]);
        project.nodes[0].body = "Old".into();
        project.nodes[1].kind = Kind::Agent;
        let now = Now {
            project: &project,
            // It works, and Rex doesn't answer.
            local: &local(&["a", "b"]),
            programs: &Programs::new(),
            talks: &NO_TALKS,
            has_rex: true,
        };
        let [note, by] = &project.nodes[..] else {
            panic!("two nodes");
        };
        let try_as = |actor: &Actor, edit: Edit| apply(&now, Command::Edit(edit), actor);
        let edit = |edit: Edit| try_as(&Actor::User, edit);
        let some = |text: &str| Some(text.to_owned());

        let renamed = Edit {
            title: some(" New "),
            ..nothing_new(note)
        };
        let change = edit(renamed.clone()).unwrap();
        let expected = Node {
            title: "New".into(),
            version: note.version + 1,
            ..note.clone()
        };
        assert_eq!(saved(&change), [&expected]);
        let own = Edit {
            dir: some("shop"),
            ..nothing_new(by)
        };
        let change = try_as(&agent("b"), own).unwrap();
        assert_eq!(saved(&change)[0].dir.as_deref(), Some("shop"));

        // Files are trimmed, so this is the same text.
        let same = Edit {
            text: some("Old\n"),
            title: some("a"),
            ..nothing_new(note)
        };
        assert!(edit(same).unwrap().writes.is_empty());

        let stale = Edit {
            seen: by.version(),
            ..renamed
        };
        let title = "a".into();
        assert_eq!(edit(stale).unwrap_err(), Refusal::Changed { title });
        let nobody = Edit {
            node: "x".into(),
            ..nothing_new(note)
        };
        assert_eq!(edit(nobody).unwrap_err(), Refusal::NoNode("x".into()));
        let (nothing, summary) = (nothing_new(note), nothing_new(by));
        let with = |title, text, dir| Edit {
            title,
            text,
            dir,
            ..nothing_new(note)
        };
        for (wrong, reason) in [
            (nothing, "Give a title, a text or a folder to change."),
            (with(some(" "), None, None), "A title can't be empty."),
            (with(some("a\nb"), None, None), "A title is one line."),
            (with(None, None, some("")), "A folder can't be empty."),
            (
                Edit {
                    text: some("x"),
                    ..summary
                },
                "Only a note's text can be changed. An agent writes its own summary.",
            ),
        ] {
            assert_eq!(edit(wrong).unwrap_err(), Refusal::Wrong(reason.into()));
        }
    }

    #[test]
    fn a_new_node_gets_its_edge_and_its_folder() {
        let mut project = project(&[("a", "b:needs"), ("b", "")]);
        project.nodes[0].dir = Some("shop".into());
        let now = Now {
            project: &project,
            local: &Local::default(),
            programs: &Programs::new(),
            talks: &NO_TALKS,
            has_rex: true,
        };
        let create = |new| apply(&now, Command::Create(new), &agent("a"));
        let change = create(new("Payments", Some(("a", "Needs")))).unwrap();
        let [node, a] = saved(&change)[..] else {
            panic!("the new node first, and then what leads to it");
        };
        assert_eq!((&node.title[..], &node.body[..]), ("Payments", "Text"));
        assert_eq!(
            (&node.id, node.dir.as_deref()),
            (&change.node, Some("shop"))
        );
        let last = a.edges.last().unwrap();
        assert_eq!(
            (&last.to, &last.kind[..], a.version),
            (&node.id, "needs", 2)
        );
        assert_eq!(saved(&create(new("Alone", None)).unwrap()).len(), 1);

        let nobody = create(new("X", Some(("nobody", "needs")))).unwrap_err();
        assert_eq!(nobody, Refusal::NoNode("nobody".into()));
        let agent_with_text = NewNode {
            kind: Kind::Agent,
            ..new("X", None)
        };
        for (wrong, reason) in [
            (new("X", Some(("a", " "))), "A kind of edge can't be empty."),
            (new("  ", None), "A title can't be empty."),
            (new("a\nb", None), "A title is one line."),
            (
                agent_with_text,
                "Only a note can be given a text. Agents and terminals start empty.",
            ),
        ] {
            assert_eq!(create(wrong).unwrap_err(), Refusal::Wrong(reason.into()));
        }
    }

    #[test]
    fn a_new_id_is_nobodys_and_never_was() {
        let ids = ["a", "gone", "gone", "free"];
        let project = project(&[("a", "")]);
        let local = local(&["gone"]);
        let taken = |id: &str| project.get(id).is_some() || local.nodes.contains_key(id);
        assert_eq!(first_free(taken, |n| ids[n as usize].into()), "free");

        // With all but a few IDs taken by deleted nodes, only those few are given out.
        let all = (0..=u16::MAX).map(|n| format!("{n:04x}"));
        let nodes = all.skip(64).map(|id| (id, Running::default())).collect();
        let now = Now {
            project: &project,
            local: &Local {
                nodes,
                ..Default::default()
            },
            programs: &Programs::new(),
            talks: &NO_TALKS,
            has_rex: true,
        };
        let id = free_id(&now, "New");
        assert!(id < "0040".into(), "{id}");
    }

    /// An agent, a note and a terminal, all with a text. Agents alone have one that ages.
    fn kinds(kind: Kind, body: &str) -> Project {
        let mut project = project(&[("a", "")]);
        project.nodes[0].kind = kind;
        project.nodes[0].body = body.into();
        project
    }

    /// What the menu says about these two, or nothing if it doesn't have them.
    fn offered(project: &Project, now: &Now) -> Vec<(Verb, Option<Refusal>)> {
        let actions = available(now, &project.nodes[0], &Actor::User).into_iter();
        let actions = actions.filter(|a| matches!(a.verb, Verb::Resume | Verb::Sleep));
        actions
            .map(|action| (action.verb, action.refused))
            .collect()
    }

    #[test]
    fn an_agent_can_sleep_or_resume_but_never_both() {
        let title = || "a".to_owned();
        let (on, off) = (local(&["a"]), Local::default());
        let offered = |kind, body, local: &Local, program: Option<Program>, talk, has_rex| {
            let project = kinds(kind, body);
            let programs = program.map(|program| (terminal_of("a"), program));
            let now = Now {
                project: &project,
                local,
                programs: &programs.into_iter().collect(),
                talks: &[("a".to_owned(), talk)].into(),
                has_rex,
            };
            let sleep = Command::Sleep { node: "a".into() };
            let offered = offered(&project, &now);
            if let [(Verb::Sleep, refused)] = &offered[..] {
                assert_eq!(apply(&now, sleep, &Actor::User).err(), *refused);
            }
            offered
        };
        let agent =
            |body, local, program, talk| offered(Kind::Agent, body, local, program, talk, true);
        assert_eq!(
            agent("Text", &off, None, Talk::Here),
            [(Verb::Resume, None)]
        );
        assert_eq!(agent("", &off, None, Talk::New), [], "opening it does");
        let mut slept = local(&["a"]);
        slept.nodes.get_mut("a").unwrap().terminal = None;
        for talk in [Talk::Here, Talk::New] {
            assert_eq!(agent("", &slept, None, talk), [(Verb::Resume, None)]);
        }
        let expired = Some(Refusal::Expired { title: title() });
        for body in ["", "Text"] {
            let resume = agent(body, &slept, None, Talk::Expired);
            assert_eq!(resume, [(Verb::Resume, expired.clone())]);
        }
        let elsewhere = Some(Refusal::Elsewhere { title: title() });
        assert_eq!(
            agent("Text", &off, None, Talk::Elsewhere),
            [(Verb::Resume, elsewhere)]
        );
        assert_eq!(
            offered(Kind::Agent, "Text", &off, None, Talk::Here, false),
            [(Verb::Resume, Some(Refusal::NoRex))]
        );

        let doing = || "1 shell still running".to_owned();
        let working = Refusal::Working {
            title: title(),
            kind: Kind::Agent,
            doing: doing(),
        };
        assert_eq!(
            working.to_string(),
            "\"a\" is working: 1 shell still running. Wait for it, or interrupt it."
        );
        let command = Refusal::Working {
            title: title(),
            kind: Kind::Terminal,
            doing: String::new(),
        };
        assert_eq!(
            command.to_string(),
            "\"a\" is running a command. Wait for it, or interrupt it."
        );
        for (program, refused) in [
            (Some(Program::Resting), None),
            (Some(Program::Working(doing())), Some(working)),
            (
                Some(Program::Unsent),
                Some(Refusal::Unsent { title: title() }),
            ),
            (None, Some(Refusal::Unknown { title: title() })),
        ] {
            let sleep = agent("Text", &on, program, Talk::Here);
            assert_eq!(sleep, [(Verb::Sleep, refused)]);
        }
        for kind in [Kind::Note, Kind::Terminal] {
            let resting = Some(Program::Resting);
            assert_eq!(offered(kind, "", &on, resting, Talk::New, true), []);
        }
    }

    #[test]
    fn an_agent_cannot_put_itself_to_sleep_but_can_close_a_terminal() {
        let project = kinds(Kind::Terminal, "");
        let now = Now {
            project: &project,
            local: &local(&["a"]),
            programs: &[(terminal_of("a"), Program::Resting)].into(),
            talks: &NO_TALKS,
            has_rex: true,
        };
        let sleep = |by: &str| apply(&now, Command::Sleep { node: "a".into() }, &agent(by));
        assert_eq!(
            sleep("b").unwrap().effects,
            [Effect::Close(terminal_of("a"))]
        );
        let own = sleep("a").unwrap_err();
        assert!(own.to_string().ends_with("The user can put it to sleep."));
    }
}
