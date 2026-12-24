//! What the user and Claude can do to the project, and when. The rules for both are here, so that a menu,
//! a tool's answer and the change itself always agree. Nothing here reads files or a clock, or knows Rex.

use crate::{Edge, Kind, Local, Node, Pattern, Project, Terminal, Version, edges, kinds::Restyle};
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
    /// Of the latest change, whatever node it was about.
    Undo,
}

/// What else there is to tell about a change.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Detail {
    /// A note was made for the edge.
    NewNote { title: String },
    /// A kind has got another name.
    Renamed { from: String, to: String },
}

impl Verb {
    /// What can be done to a node, but for its edges.
    const ALL: [Self; 3] = [Self::Create, Self::Edit, Self::Delete];

    /// Undo goes back one step only. Making or editing something is undone by deleting it or editing it
    /// again.
    pub fn can_be_undone(self) -> bool {
        match self {
            Self::Delete | Self::AddEdge | Self::RemoveEdge | Self::EditKind => true,
            Self::Create | Self::Edit | Self::Undo => false,
        }
    }
}

/// What Rex last said about a node's program.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Program {
    Working,
    /// Idle, waiting for the user, ended or gone.
    Resting,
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
}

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
    Own,
    Working {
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
    /// Another change has been made since the one they want to undo.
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
            Self::Own => write!(
                f,
                "This is your own node, and you're working. The user can delete it."
            ),
            Self::Working { title } => {
                write!(f, "\"{title}\" is working. Wait for it, or interrupt it.")
            }
            Self::Unknown { title } => write!(
                f,
                "Rex isn't answering, so nobody knows if \"{title}\" is working."
            ),
            Self::Changed { title } => write!(
                f,
                "\"{title}\" has changed since you opened it. Nothing was saved over it."
            ),
            Self::Late => f.write_str("Something else has changed since, so this can't be undone."),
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
            Self::Settings(problem) => {
                let reason = problem
                    .split_once("teia.toml: ")
                    .map_or(&problem[..], |(_, r)| r);
                write!(
                    f,
                    "teia.toml can't be used, so kinds can't be changed: {reason}"
                )
            }
            Self::Wrong(reason) => f.write_str(reason),
        }
    }
}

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
    Verb::ALL.map(action).into()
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
        | Verb::Undo => None,
        Verb::Delete => own(node, actor).or_else(|| busy(now, node)),
    }
}

fn own(node: &Node, actor: &Actor) -> Option<Refusal> {
    matches!(actor, Actor::Agent(id) if *id == node.id).then_some(Refusal::Own)
}

/// Without a saved terminal, nothing runs, so Rex needn't be there.
fn busy(now: &Now, node: &Node) -> Option<Refusal> {
    let terminal = terminal(now, node)?;
    let title = node.title.clone();
    match now.programs.get(terminal) {
        Some(Program::Resting) => None,
        Some(Program::Working) => Some(Refusal::Working { title }),
        None => Some(Refusal::Unknown { title }),
    }
}

fn terminal<'a>(now: &Now<'a>, node: &Node) -> Option<&'a Terminal> {
    now.local.nodes.get(&node.id)?.terminal.as_ref()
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

/// Without a difference, there's nothing to write.
fn edit(now: &Now, new: Edit, actor: &Actor) -> Result<Change, Refusal> {
    let node = allowed(now, Verb::Edit, &new.node, actor)?;
    let edited = with_edit(node, &new)?;
    unchanged(node, Some(new.seen))?;
    let write = (!edited.version().same_content(node.version())).then_some(Write::Save(edited));
    Ok(Change {
        node: new.node,
        writes: write.into_iter().collect(),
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
                messaged: None,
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
                    refused(&runs, says(Program::Working)),
                    Some(Refusal::Working { title: title() })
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
                assert_eq!(own, Some(Refusal::Own));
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
        };
        let id = free_id(&now, "New");
        assert!(id < "0040".into(), "{id}");
    }
}
