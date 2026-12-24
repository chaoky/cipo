//! Claude's tools: the MCP server behind `cipo mcp`. Claude Code starts one for each agent and talks
//! to it over standard input and output.
//!
//! It reads and writes the project's files. The app watches them and shows the change. Starting
//! and stopping programs is left to functions it's given, so it knows nothing of Rex.

use anyhow::Result;
use cipo_core::{
    Actor, Command, DEFAULT_EDGE, Done, Edge, Edit, Effect, Kind, Link, NewEdge, NewNode, Node,
    Other, Pattern, Programs, Project, Query, Refusal, SearchText, Source, Terminal, Version, Way,
    store,
};
use rmcp::{
    ServerHandler, ServiceExt,
    handler::server::wrapper::Parameters,
    model::{Implementation, ServerCapabilities, ServerConfig},
    schemars, tool, tool_handler, tool_router,
    transport::stdio,
};
use serde::Deserialize;
use serde_json::{Value, json};
use std::{path::PathBuf, pin::Pin};

pub struct Tools {
    pub project: PathBuf,
    /// The node of the agent that's asking.
    pub node: String,
    /// Starts Claude Code for a node, with its old conversation if it has one. Finds it if it's on already.
    pub start_agent: With<String, Started>,
    /// Starts the program of a terminal, unless it's on already.
    pub start_terminal: With<String, ()>,
    /// Ends a node's program. The error can be a [`Refusal`].
    pub stop: With<String, ()>,
    /// Asks what the programs of these nodes are doing.
    pub ask: With<Vec<String>, Programs>,
    /// Ends the program in a terminal, whatever it's doing.
    pub close: With<Terminal, ()>,
}

/// Does something with a terminal, or for the node with this ID.
pub type With<A, T> = Box<dyn Fn(A) -> Pending<T> + Send + Sync>;
pub type Pending<T> = Pin<Box<dyn Future<Output = Result<T>> + Send>>;

/// An agent that was just started.
pub struct Started {
    /// Claude Code's name for the session, which is also its address for messages.
    pub name: String,
    /// Claude Code's ID for it.
    pub session: String,
    pub readiness: Readiness,
}

pub enum Readiness {
    Ready,
    /// It asks this first, such as whether to trust the folder.
    NeedsUser(String),
    Starting,
}

#[derive(Deserialize, schemars::JsonSchema)]
struct Program {
    /// The node's ID.
    id: String,
}

#[derive(Deserialize, schemars::JsonSchema)]
struct Search {
    /// Words to find in titles and text, in any case. Empty lists every node.
    #[serde(default)]
    query: String,
    /// Look in the archive instead.
    #[serde(default)]
    archived: bool,
}

#[derive(Deserialize, schemars::JsonSchema)]
struct Read {
    /// The node's ID. Leave it out for your own node.
    id: Option<String>,
}

#[derive(Clone, Copy, Deserialize, schemars::JsonSchema)]
#[serde(rename_all = "lowercase")]
enum NewKind {
    Agent,
    Note,
    Terminal,
}

impl From<NewKind> for Kind {
    fn from(kind: NewKind) -> Self {
        match kind {
            NewKind::Agent => Self::Agent,
            NewKind::Note => Self::Note,
            NewKind::Terminal => Self::Terminal,
        }
    }
}

#[derive(Deserialize, schemars::JsonSchema)]
struct Create {
    /// An agent is a Claude Code conversation, a note is markdown, and a terminal is a shell.
    kind: NewKind,
    /// A few words, on one line.
    title: String,
    /// A note's markdown. Leave it out for an agent or a terminal, which start empty.
    #[serde(default)]
    text: String,
    /// The ID of the node whose edge leads to it. Leave it out for your own.
    from: Option<String>,
    /// The kind of that edge, such as `branches`, `groups` or `depends on`. A new name makes a new
    /// kind. `branches` if you leave it out.
    edge: Option<String>,
}

#[derive(Deserialize, schemars::JsonSchema)]
struct Change {
    /// The node's ID.
    id: String,
    /// The version you read. If the node has changed since, nothing is changed.
    version: String,
    /// A new title: a few words, on one line.
    title: Option<String>,
    /// New markdown for a note, or an agent's recap. It replaces the whole text.
    text: Option<String>,
    /// The folder its program runs in, which must exist. Relative to the project's folder. What runs
    /// already stays where it is.
    dir: Option<String>,
}

#[derive(Deserialize, schemars::JsonSchema)]
struct Delete {
    /// The node's ID.
    id: String,
    /// The version you read. If the node has changed since, it isn't deleted. Leave it out to delete it
    /// as it is.
    version: Option<String>,
}

#[derive(Deserialize, schemars::JsonSchema)]
struct WithInside {
    /// The node's ID.
    id: String,
    /// The kind of edge that says what's inside it. `branches` if you leave it out.
    edge: Option<String>,
}

#[derive(Deserialize, schemars::JsonSchema)]
struct EdgeEnds {
    /// The ID of the node that the edge leads from. Leave it out for your own.
    from: Option<String>,
    /// The ID of the node that it leads to.
    to: String,
    /// Its kind, such as `branches`, `groups` or `depends on`. With add_edge, a new name makes a new kind.
    kind: String,
}

#[derive(Clone, Copy, Deserialize, schemars::JsonSchema)]
#[serde(rename_all = "kebab-case")]
enum LinePattern {
    Solid,
    Dashes,
    DashDot,
    ShortDashes,
    LongDashes,
    DenseDots,
    DashTwoDots,
    Dots,
}

impl From<LinePattern> for Pattern {
    fn from(line: LinePattern) -> Self {
        match line {
            LinePattern::Solid => Self::Solid,
            LinePattern::Dashes => Self::Dashes,
            LinePattern::DashDot => Self::DashDot,
            LinePattern::ShortDashes => Self::ShortDashes,
            LinePattern::LongDashes => Self::LongDashes,
            LinePattern::DenseDots => Self::DenseDots,
            LinePattern::DashTwoDots => Self::DashTwoDots,
            LinePattern::Dots => Self::Dots,
        }
    }
}

#[derive(Deserialize, schemars::JsonSchema)]
struct ChangeKind {
    /// The kind of edge, by its name now.
    kind: String,
    /// A new name. One that another kind has is refused.
    name: Option<String>,
    /// How its lines are drawn on the map.
    line: Option<LinePattern>,
}

#[tool_router]
impl Tools {
    /// Find nodes on the user's map. Every word has to match. `in_archive` counts the matches there.
    #[tool(annotations(read_only_hint = true))]
    fn search_nodes(&self, Parameters(search): Parameters<Search>) -> Result<String, String> {
        let project = self.load()?;
        let query = Query::new(&search.query);
        let find = |nodes: &[Node]| -> Vec<Value> {
            let found = nodes
                .iter()
                .filter(|node| query.matches(&SearchText::of(node)));
            found.map(brief).collect()
        };
        let archived = find(&project.archived);
        let mut answer = if search.archived {
            json!({ "archived_nodes": archived })
        } else {
            let mut answer = json!({ "nodes": find(&project.nodes) });
            if !archived.is_empty() {
                answer["in_archive"] = archived.len().into();
            }
            answer
        };
        let mistakes = project.mistakes();
        if !mistakes.is_empty() {
            let reasons = mistakes.into_iter().map(|flaw| flaw.reason);
            answer["mistakes_in_files"] = reasons.collect();
        }
        Ok(answer.to_string())
    }

    /// Read a node, archived or not: its text, which is the recap of an agent, and the edges that lead from it
    /// and to it.
    #[tool(annotations(read_only_hint = true))]
    fn read_node(&self, Parameters(read): Parameters<Read>) -> Result<String, String> {
        let project = self.load()?;
        let id = read.id.as_deref().unwrap_or(&self.node);
        let node = project.find(id).map_err(explain_refusal)?;
        let mut answer = whole(&project, node);
        if project.archived(id).is_some() {
            answer["archived"] = true.into();
        }
        answer["yours"] = (node.id == self.node).into();
        Ok(answer.to_string())
    }

    /// Add a node to the user's map. It shows at once.
    ///
    /// An agent also starts, as a Claude Code session with an empty conversation. The answer has its
    /// session ID and its name. To give it work, use your SendMessage tool with that name. If other
    /// sessions have the same name, ListAgents tells them apart. A terminal starts when the user
    /// opens it.
    #[tool(annotations(destructive_hint = false))]
    async fn create_node(&self, Parameters(create): Parameters<Create>) -> Result<String, String> {
        let is_agent = matches!(create.kind, NewKind::Agent);
        let node = NewNode {
            kind: create.kind.into(),
            title: create.title,
            text: create.text,
            from: Some(Source {
                node: create.from.unwrap_or_else(|| self.node.clone()),
                kind: create.edge.unwrap_or_else(|| DEFAULT_EDGE.into()),
            }),
        };
        let done = self.change(Command::Create(node), &Programs::new())?;
        let id = done.node;
        let mut answer = json!({ "created": id });
        if let Some(warning) = done.warning {
            answer["warning"] = warning.into();
        }
        if is_agent {
            // The node is there either way, so a failed start is a part of the answer.
            answer["agent"] = session((self.start_agent)(id).await);
        }
        Ok(answer.to_string())
    }

    /// Change a node's title, its text, or the folder its program runs in. What you leave out stays. The user
    /// sees it at once.
    ///
    /// Read the node first, for its version. The answer has the new one, for your next edit.
    #[tool(annotations(destructive_hint = false))]
    fn edit_node(&self, Parameters(change): Parameters<Change>) -> Result<String, String> {
        let seen = read_version(&change.version)?;
        if let Some(dir) = &change.dir {
            self.check_folder(&change.id, dir)?;
        }
        let edit = Edit {
            node: change.id,
            seen,
            title: change.title,
            text: change.text,
            dir: change.dir,
        };
        let done = self.change(Command::Edit(edit), &Programs::new())?;
        let node = done.loaded.project.get(&done.node);
        let mut answer = json!({ "version": node.map(|node| node.version().to_string()) });
        if let Some(warning) = done.warning {
            answer["warning"] = warning.into();
        }
        Ok(answer.to_string())
    }

    /// Delete a node and the edges that lead to it. Nodes it leads to stay. For work that's finished, use
    /// archive_node instead.
    ///
    /// The answer is what the node was, and where its file is kept. An idle agent or terminal is
    /// closed. One that's working, or has text that the user hasn't sent, is refused. You can't delete your own
    /// node. undo brings it back.
    #[tool(annotations(destructive_hint = true))]
    async fn delete_node(
        &self,
        Parameters(Delete { id, version }): Parameters<Delete>,
    ) -> Result<String, String> {
        let seen = version.as_deref().map(read_version).transpose()?;
        // Without an answer, the rules refuse what has a program.
        let programs = (self.ask)(vec![id.clone()]).await.unwrap_or_default();
        let node = id.clone();
        let done = self.change(Command::Delete { node, seen }, &programs)?;
        let mut answer = json!({
            "deleted": done.before.node(&id).map(|node| whole(&done.before, node)),
            "kept_at": store::trash_file(&self.project, &id),
        });
        self.close_programs(&mut answer, done.effects).await;
        Ok(with_warning(answer, done.warning))
    }

    /// Take a node and everything inside it off the map, when its work is finished. The user can still find and
    /// read it.
    ///
    /// Idle agents and terminals among them are closed. If one is working, is your own, or has text that the user
    /// hasn't sent, nothing is archived. restore_node or undo brings them back.
    #[tool(annotations(destructive_hint = false))]
    async fn archive_node(
        &self,
        Parameters(WithInside { id, edge }): Parameters<WithInside>,
    ) -> Result<String, String> {
        let kind = edge.unwrap_or_else(|| DEFAULT_EDGE.into());
        let project = self.load()?;
        let node = project.find(&id).map_err(explain_refusal)?;
        let known = project.find_kind(&kind).unwrap_or(&kind);
        let nodes = project.with_inside(node, known).into_iter();
        // Without an answer, the rules refuse those that have a program.
        let programs = (self.ask)(nodes.map(|node| node.id.clone()).collect()).await;
        let command = Command::Archive { node: id, kind };
        let done = self.change(command, &programs.unwrap_or_default())?;
        let mut answer = json!({ "archived": moved(&done) });
        self.close_programs(&mut answer, done.effects).await;
        Ok(with_warning(answer, done.warning))
    }

    /// Bring a node and everything inside it back from the archive, with their edges. Nothing starts.
    #[tool(annotations(destructive_hint = false))]
    fn restore_node(
        &self,
        Parameters(WithInside { id, edge }): Parameters<WithInside>,
    ) -> Result<String, String> {
        let kind = edge.unwrap_or_else(|| DEFAULT_EDGE.into());
        let done = self.change(Command::Restore { node: id, kind }, &Programs::new())?;
        let answer = json!({ "restored": moved(&done) });
        Ok(with_warning(answer, done.warning))
    }

    /// Add an edge between two nodes that are there already.
    ///
    /// The user sees it at once. If the answer says it's a new kind and you meant one of the others, undo it.
    #[tool(annotations(destructive_hint = false))]
    fn add_edge(&self, Parameters(edge): Parameters<EdgeEnds>) -> Result<String, String> {
        let link = self.link(edge);
        let done = self.change_edge(
            &link,
            Command::AddEdge(NewEdge {
                node: link.from.clone(),
                way: Way::Out,
                other: Other::Node(link.to.clone()),
                kind: link.kind.clone(),
                line: None,
            }),
        )?;
        let after = &done.loaded.project;
        // A name in use can be written with other capitals.
        let kind = after.find_kind(&link.kind).unwrap_or(&link.kind).to_owned();
        let mut answer = json!({ "added": edge_value(&Link { kind: kind.clone(), ..link }) });
        if done.before.find_kind(&kind).is_none() {
            answer["new_kind"] = true.into();
            answer["other_kinds"] = json!(done.before.edge_kinds());
        }
        Ok(with_warning(answer, done.warning))
    }

    /// Remove an edge. Both nodes stay. The last edge of a kind takes the kind with it.
    #[tool(annotations(destructive_hint = false))]
    fn remove_edge(&self, Parameters(edge): Parameters<EdgeEnds>) -> Result<String, String> {
        let link = self.link(edge);
        let done = self.change_edge(&link, Command::RemoveEdge(link.clone()))?;
        let mut answer = json!({ "removed": edge_value(&link) });
        if done.loaded.project.find_kind(&link.kind).is_none() {
            answer["kind_gone"] = true.into();
        }
        Ok(with_warning(answer, done.warning))
    }

    /// Rename a kind of edge, or change how its lines are drawn. This changes every edge of that kind.
    #[tool(annotations(destructive_hint = false))]
    fn edit_edge_kind(&self, Parameters(change): Parameters<ChangeKind>) -> Result<String, String> {
        let (old, new) = (change.kind.clone(), change.name.clone());
        let command = Command::EditKind {
            kind: change.kind,
            name: change.name,
            line: change.line.map(Into::into),
        };
        let done = self.change(command, &Programs::new())?;
        let after = &done.loaded.project;
        let kind = after
            .find_kind(new.as_deref().unwrap_or(&old))
            .unwrap_or(&old);
        let edges_before = |node: &Node| done.before.node(&node.id).map(|node| node.edges.clone());
        let changed = after
            .all()
            .filter(|node| edges_before(node).as_ref() != Some(&node.edges));
        let answer = json!({
            "kind": kind,
            "line": after.looks([]).of(kind).line,
            "nodes_changed": changed.count(),
        });
        Ok(with_warning(answer, done.warning))
    }

    /// Start an agent that's asleep, or a terminal that's off. An agent goes on with its conversation.
    ///
    /// The answer for an agent has its name, for SendMessage. One that's on already stays as it is, and the answer
    /// is the same.
    #[tool(annotations(destructive_hint = false))]
    async fn start_node(
        &self,
        Parameters(Program { id }): Parameters<Program>,
    ) -> Result<String, String> {
        let node = self.node_on_the_map(&id)?;
        let started = match node.kind {
            Kind::Note => Err(Refusal::NothingToStart.into()),
            Kind::Terminal => (self.start_terminal)(id.clone())
                .await
                .map(|()| json!({ "started": id })),
            Kind::Agent => {
                let started = (self.start_agent)(id).await;
                started.map(|started| json!({ "agent": session(Ok(started)) }))
            }
        };
        let answer = started.map_err(|error| why_not_started(&node, error))?;
        Ok(answer.to_string())
    }

    /// Put an agent to sleep, or close a terminal. Its node stays, and start_node starts it again.
    ///
    /// An agent keeps its conversation. If it's working, or the user has typed something there, this is refused.
    /// You can't stop your own node.
    #[tool(annotations(destructive_hint = false))]
    async fn stop_node(
        &self,
        Parameters(Program { id }): Parameters<Program>,
    ) -> Result<String, String> {
        if self.node_on_the_map(&id)?.kind == Kind::Note {
            return Err("A note has nothing to stop.".into());
        }
        (self.stop)(id.clone()).await.map_err(explain)?;
        Ok(json!({ "stopped": id }).to_string())
    }

    /// Take back your last change to the map. Deleting, archiving and editing a node, and every change to edges and
    /// their kinds, can be undone. What others changed since stays, and if that was about the same, this is refused.
    ///
    /// A deleted node comes back with its edges. Its program isn't started again, but an agent keeps its
    /// conversation. You can't undo what the user or another agent did.
    #[tool(annotations(destructive_hint = false))]
    fn undo(&self) -> Result<String, String> {
        // Finishes what was interrupted, which may be this agent's change.
        store::load(&self.project).map_err(explain)?;
        let actor = Actor::Agent(self.node.clone());
        let latest = store::own_latest(&self.project, &self.node);
        let latest = latest.ok_or_else(|| format!("There's nothing to undo. {UNDOABLE}"))?;
        let done = store::undo(&self.project, &latest, &actor)
            .map_err(explain)?
            .map_err(explain_refusal)?;
        let mut answer = json!({
            "undone": latest.did,
            "node": latest.node,
            "title": latest.title,
        });
        if let Some(warning) = done.warning {
            answer["warning"] = warning.into();
        }
        Ok(answer.to_string())
    }

    fn node_on_the_map(&self, id: &str) -> Result<Node, String> {
        let project = self.load()?;
        let node = project.find(id).map_err(explain_refusal)?;
        let title = node.title.clone();
        match project.archived(id) {
            Some(_) => Err(explain_refusal(Refusal::Archived { title })),
            None => Ok(node.clone()),
        }
    }

    fn load(&self) -> Result<Project, String> {
        Project::load(&self.project).map_err(explain)
    }

    /// The rules read no files, so this is checked here. They refuse an empty name and a missing node.
    fn check_folder(&self, id: &str, dir: &str) -> Result<(), String> {
        let project = self.load()?;
        let Some(node) = project.get(id) else {
            return Ok(());
        };
        let dir = dir.trim();
        let moved = Node {
            dir: Some(dir.into()),
            ..node.clone()
        };
        if project.dir_of(&moved).is_dir() {
            Ok(())
        } else {
            Err(format!("There is no folder \"{dir}\"."))
        }
    }

    fn change(&self, command: Command, programs: &Programs) -> Result<Done, String> {
        let actor = Actor::Agent(self.node.clone());
        store::change(&self.project, command, &actor, programs)
            .map_err(explain)?
            .map_err(|refusal| match (&refusal, self.load()) {
                (Refusal::NoKind(_), Ok(project)) => {
                    format!("{refusal} In use: {}.", project.edge_kinds().join(", "))
                }
                _ => explain_refusal(refusal),
            })
    }

    fn link(&self, EdgeEnds { from, to, kind }: EdgeEnds) -> Link {
        let from = from.unwrap_or_else(|| self.node.clone());
        Link { from, to, kind }
    }

    /// An edge that isn't there is mostly a slip, so the reason says what is.
    fn change_edge(&self, link: &Link, command: Command) -> Result<Done, String> {
        let is_removal = matches!(command, Command::RemoveEdge(_));
        self.change(command, &Programs::new())
            .map_err(|reason| match self.load() {
                Ok(project) if is_removal && !has_edge(&project, link) => {
                    format!("{reason}{}", edges_between(&project, link))
                }
                _ => reason,
            })
    }

    /// The change is made either way, so what goes wrong is a part of the answer.
    async fn close_programs(&self, answer: &mut Value, effects: Vec<Effect>) {
        for Effect::Close(terminal) in effects {
            if let Err(error) = (self.close)(terminal).await {
                let reason = format!("{error:#}. Cipó closes it the next time it connects");
                answer["still_open"] = reason.into();
            }
        }
    }
}

const UNDOABLE: &str = "Only deleting, archiving, editing and changes to edges can be undone, and only your last change.";

/// The nodes that a change has put into the archive, or taken out.
fn moved(done: &Done) -> Vec<Value> {
    let (before, after) = (&done.before, &done.loaded.project);
    let is_moved = |node: &&Node| before.get(&node.id).is_some() != after.get(&node.id).is_some();
    let nodes = after.all().filter(is_moved);
    nodes
        .map(|node| json!({ "id": node.id, "title": node.title }))
        .collect()
}

fn has_edge(project: &Project, link: &Link) -> bool {
    let edges = project
        .node(&link.from)
        .into_iter()
        .flat_map(|node| &node.edges);
    edges
        .into_iter()
        .any(|edge| edge.to == link.to && edge.kind == link.kind)
}

/// Both ways, for a reason. Empty if one of the nodes isn't there, because the reason says so already.
fn edges_between(project: &Project, link: &Link) -> String {
    if project.node(&link.from).is_none() || project.node(&link.to).is_none() {
        return String::new();
    }
    let ways = [(&link.from, &link.to), (&link.to, &link.from)];
    let edges = ways.into_iter().flat_map(|(from, to)| {
        let edges = project.node(from).into_iter().flat_map(|node| &node.edges);
        let edges = edges.filter(move |edge| edge.to == *to);
        edges.map(move |edge| format!("\"{}\" from {from} to {to}", edge.kind))
    });
    let edges: Vec<_> = edges.collect();
    if edges.is_empty() {
        " There are no edges between them.".into()
    } else {
        format!(" Between them: {}.", edges.join(", "))
    }
}

fn edge_value(Link { from, to, kind }: &Link) -> Value {
    json!({ "from": from, "to": to, "kind": kind })
}

fn with_warning(mut answer: Value, warning: Option<String>) -> String {
    if let Some(warning) = warning {
        answer["warning"] = warning.into();
    }
    answer.to_string()
}

fn read_version(text: &str) -> Result<Version, String> {
    let version = text.parse();
    version.map_err(|error: anyhow::Error| format!("{error:#}. read_node gives the current one."))
}

/// With what an agent can do about it.
fn explain_refusal(refusal: Refusal) -> String {
    match &refusal {
        Refusal::NoNode(_) => format!("{refusal} search_nodes lists them."),
        Refusal::Broken(_) => {
            format!("Its file in .cipo has a mistake. Nothing was changed. {refusal}")
        }
        Refusal::Archived { .. } => format!("{refusal} restore_node brings it back."),
        Refusal::Working { .. } => {
            format!("{refusal} Wait for it, or ask the user to interrupt it.")
        }
        Refusal::Unsent { title } => {
            format!("The user has unsent text in \"{title}\". Leave it on.")
        }
        Refusal::Expired { title } | Refusal::Elsewhere { title } => {
            format!("\"{title}\" can't be resumed: {refusal}.")
        }
        Refusal::Changed { title } => format!(
            "\"{title}\" has changed since you read it. Nothing was changed. Read it again with \
             read_node, and use its new version."
        ),
        Refusal::Late => format!("{refusal} {UNDOABLE}"),
        Refusal::Own(_)
        | Refusal::NotArchived { .. }
        | Refusal::NothingToStart
        | Refusal::NoRex
        | Refusal::Unknown
        | Refusal::NotYours
        | Refusal::Moved { .. }
        | Refusal::LeadsNowhere { .. }
        | Refusal::SameEdge(_)
        | Refusal::NoEdge(_)
        | Refusal::OwnEdge
        | Refusal::NoKind(_)
        | Refusal::KindExists(_)
        | Refusal::Settings(_)
        | Refusal::Wrong(_) => refusal.to_string(),
    }
}

fn explain(error: anyhow::Error) -> String {
    match error.downcast::<Refusal>() {
        Ok(refusal) => explain_refusal(refusal),
        Err(error) => format!("{error:#}"),
    }
}

fn why_not_started(node: &Node, error: anyhow::Error) -> String {
    let title = &node.title;
    let is_lost = matches!(
        error.downcast_ref(),
        Some(Refusal::Expired { .. } | Refusal::Elsewhere { .. })
    );
    match (error.is::<Refusal>(), is_lost && !node.body.is_empty()) {
        (_, true) => format!(
            "{} Its recap is in read_node; create a new agent to go on from it.",
            explain(error)
        ),
        (true, false) => explain(error),
        (false, _) => format!("\"{title}\" didn't start: {error:#}"),
    }
}

/// What the creator of an agent needs to talk to it.
fn session(started: Result<Started>) -> Value {
    match started {
        Ok(Started {
            name,
            session,
            readiness,
        }) => json!({
            "name": name,
            "session_id": session,
            "state": match readiness {
                Readiness::Ready => "ready for a message".into(),
                Readiness::NeedsUser(question) => {
                    format!("can't take messages until the user opens it and answers: {question}")
                }
                Readiness::Starting => "still starting. ListAgents shows it once it's ready".into(),
            },
        }),
        Err(error) => json!({
            "state": format!("not started: {error:#}. It starts when the user opens it"),
        }),
    }
}

/// What a list says about a node.
fn brief(node: &Node) -> Value {
    json!({
        "id": node.id,
        "kind": node.kind,
        "title": node.title,
        "version": node.version().to_string(),
        "gist": node.gist(),
    })
}

/// Everything about a node.
fn whole(project: &Project, node: &Node) -> Value {
    let mut answer = brief(node);
    answer["text"] = json!(node.body);
    answer["dir"] = json!(node.dir);
    answer["edges"] = project
        .edges_of(node)
        .filter_map(|edge| Some(end(project, edge, project.node(&edge.to)?)))
        .collect();
    answer["incoming"] = project
        .incoming(&node.id)
        .map(|(source, edge)| end(project, edge, source))
        .collect();
    answer
}

/// The other end of an edge.
fn end(project: &Project, edge: &Edge, node: &Node) -> Value {
    let mut end = json!({ "kind": edge.kind, "node": node.id, "title": node.title });
    if project.archived(&node.id).is_some() {
        end["archived"] = true.into();
    }
    end
}

#[tool_handler]
impl ServerHandler for Tools {
    fn get_info(&self) -> ServerConfig {
        ServerConfig::new(ServerCapabilities::builder().enable_tools().build())
            .with_server_info(Implementation::new("cipo", env!("CARGO_PKG_VERSION")))
            .with_instructions(
                "You are a node on the user's map in Cipó, beside other agents, notes and \
                 terminals. read_node without an ID shows your own. Change the map with these tools, \
                 not by editing its files. A tool that answers without an error has worked, so don't \
                 check it. You can change any node, so there's no need to ask its agent. edit_node needs \
                 the version you read, and is refused if the user has changed the node since: read \
                 it again, and keep what they wrote. undo takes back your last change, if you deleted, \
                 archived or edited a node, or changed edges. \
                 SendMessage only reaches an agent that's on, so call start_node first if it's asleep. \
                 When you give another agent work with SendMessage, assume it gets done: tell the \
                 user you've passed it on, and don't wait or check. When another agent gives you \
                 work, send it a message only if you can't do it, with the reason. Say nothing back \
                 when it worked, unless it asked for an answer.",
            )
    }
}

/// Answers Claude Code until it closes the connection.
pub fn serve(tools: Tools) -> Result<()> {
    tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()?
        .block_on(async {
            tools.serve(stdio()).await?.waiting().await?;
            Ok(())
        })
}

#[cfg(test)]
mod tests {
    use super::*;
    use cipo_core::Local;

    fn tools() -> (tempfile::TempDir, Tools) {
        let folder = tempfile::tempdir().unwrap();
        let nodes = folder.path().join(".cipo/nodes");
        std::fs::create_dir_all(&nodes).unwrap();
        for (id, rest, body) in [
            (
                "root",
                "title = \"Shop\"\nedges = [{ to = \"pay\", kind = \"branches\" }]\n",
                "",
            ),
            ("pay", "title = \"Checkout\"\n", "Card payments"),
        ] {
            let text = format!("+++\nkind = \"agent\"\n{rest}+++\n{body}\n");
            std::fs::write(nodes.join(format!("{id}.md")), text).unwrap();
        }
        let tools = Tools {
            project: folder.path().into(),
            node: "pay".into(),
            start_agent: Box::new(|id| {
                Box::pin(async move {
                    Ok(Started {
                        name: "Tests".into(),
                        session: format!("session of {id}"),
                        readiness: Readiness::Ready,
                    })
                })
            }),
            start_terminal: Box::new(|_| Box::pin(async { Ok(()) })),
            stop: Box::new(|_| Box::pin(async { Ok(()) })),
            ask: Box::new(|_| Box::pin(async { anyhow::bail!("Rex isn't running") })),
            close: Box::new(|_| Box::pin(async { anyhow::bail!("Rex isn't running") })),
        };
        (folder, tools)
    }

    fn json(answer: Result<String, String>) -> Value {
        serde_json::from_str(&answer.unwrap()).unwrap()
    }

    #[test]
    fn searches_titles_and_text() {
        let (_folder, tools) = tools();
        let search = |query: &str| {
            let (query, archived) = (query.into(), false);
            let found = json(tools.search_nodes(Parameters(Search { query, archived })));
            found["nodes"].as_array().unwrap().len()
        };
        assert_eq!(search(""), 2);
        assert_eq!(search("CARD checkout"), 1);
        assert_eq!(search("card shop"), 0);
    }

    async fn delete(tools: &Tools, id: &str, version: Option<&str>) -> Result<String, String> {
        let (id, version) = (id.into(), version.map(Into::into));
        tools.delete_node(Parameters(Delete { id, version })).await
    }

    fn give_terminal(folder: &tempfile::TempDir, id: &str) {
        Local::update(folder.path(), |local| {
            let terminal = ("s".to_owned(), "b".to_owned()).into();
            local.nodes.entry(id.into()).or_default().terminal = Some(terminal);
        })
        .unwrap();
    }

    fn says(program: cipo_core::Program) -> With<Vec<String>, Programs> {
        Box::new(move |_| {
            let terminal = ("s".to_owned(), "b".to_owned()).into();
            let programs = [(terminal, program.clone())].into();
            Box::pin(async move { Ok(programs) })
        })
    }

    #[tokio::test]
    async fn deletes_what_is_not_in_use() {
        let (folder, mut tools) = tools();
        let own = delete(&tools, "pay", None).await.unwrap_err();
        assert!(own.starts_with("This is your own node"), "{own}");
        let nobody = delete(&tools, "x", None).await.unwrap_err();
        assert!(nobody.ends_with("search_nodes lists them."), "{nobody}");

        give_terminal(&folder, "root");
        let unknown = delete(&tools, "root", None).await.unwrap_err();
        assert!(unknown.contains("Rex isn't answering"), "{unknown}");
        tools.ask = says(cipo_core::Program::Working("a test".into()));
        let working = delete(&tools, "root", None).await.unwrap_err();
        assert!(
            working.contains("ask the user to interrupt it"),
            "{working}"
        );
        assert_eq!(tools.load().unwrap().nodes.len(), 2);

        // It's idle, but Rex goes away before it can be closed.
        tools.ask = says(cipo_core::Program::Resting);
        let gone = json(delete(&tools, "root", None).await);
        let still_open = gone["still_open"].as_str().unwrap();
        assert!(still_open.starts_with("Rex isn't running. Cipó closes it"));
        assert_eq!(tools.load().unwrap().nodes.len(), 1);
        assert_eq!(Local::load(folder.path()).unwrap().closing.len(), 1);
    }

    #[tokio::test]
    async fn archives_with_everything_inside_and_restores() {
        let (folder, mut tools) = tools();
        let inside = |id: &str| {
            let (id, edge) = (id.into(), Some("Branches".into()));
            Parameters(WithInside { id, edge })
        };
        let own = tools.archive_node(inside("root")).await.unwrap_err();
        assert!(own.contains("has it inside"), "{own}");
        tools.node = "x".into();
        give_terminal(&folder, "pay");
        let unknown = tools.archive_node(inside("root")).await.unwrap_err();
        assert_eq!(unknown, "Rex isn't answering.");
        tools.ask = says(cipo_core::Program::Unsent);
        let unsent = tools.archive_node(inside("root")).await.unwrap_err();
        assert!(unsent.contains("unsent text in \"Checkout\""), "{unsent}");
        assert_eq!(tools.load().unwrap().archived, []);

        let resting = says(cipo_core::Program::Resting);
        tools.ask = Box::new(move |ids| {
            assert_eq!(ids, ["root", "pay"]);
            resting(ids)
        });
        let done = json(tools.archive_node(inside("root")).await);
        let both = json!([
            { "id": "pay", "title": "Checkout" },
            { "id": "root", "title": "Shop" },
        ]);
        assert_eq!(done["archived"], both);
        assert!(done["still_open"].is_string());

        let search = |archived| {
            let query = "shop".into();
            json(tools.search_nodes(Parameters(Search { query, archived })))
        };
        assert_eq!(search(false), json!({ "nodes": [], "in_archive": 1 }));
        assert_eq!(search(true)["archived_nodes"][0]["id"], "root");
        let read = |id: &str| {
            json(tools.read_node(Parameters(Read {
                id: Some(id.into()),
            })))
        };
        assert_eq!(read("root")["archived"], true);
        assert_eq!(read("root")["edges"][0]["archived"], true);
        let id = "pay".into();
        let refused = tools.start_node(Parameters(Program { id })).await;
        let refused = refused.unwrap_err();
        assert_eq!(
            refused,
            "\"Checkout\" is archived. restore_node brings it back."
        );

        assert_eq!(json(tools.restore_node(inside("root")))["restored"], both);
        assert_eq!(read("root")["archived"], Value::Null);
        let again = tools.restore_node(inside("root")).unwrap_err();
        assert_eq!(again, "\"Shop\" isn't archived.");
    }

    #[tokio::test]
    async fn takes_back_its_own_deletion_and_nobody_elses() {
        let (folder, mut tools) = tools();
        tools.node = "root".into();
        let nothing = tools.undo().unwrap_err();
        assert!(nothing.starts_with("There's nothing to undo. Only deleting"));

        delete(&tools, "pay", None).await.unwrap();
        let undone = json(tools.undo());
        let expected = json!({ "undone": "delete", "node": "pay", "title": "Checkout" });
        assert_eq!(undone, expected);
        let project = tools.load().unwrap();
        assert_eq!(project.incoming("pay").count(), 1);
        assert!(tools.undo().unwrap_err().starts_with("There's nothing"));

        let (node, seen) = ("pay".into(), None);
        let command = Command::Delete { node, seen };
        let done = store::change(folder.path(), command, &Actor::User, &Programs::new());
        done.unwrap().unwrap();
        assert!(tools.undo().unwrap_err().starts_with("There's nothing"));
        assert_eq!(tools.load().unwrap().nodes.len(), 1);
    }

    #[tokio::test]
    async fn the_answer_says_what_was_deleted() {
        let (folder, mut tools) = tools();
        tools.node = "root".into();
        // Somebody edits it while Rex is being asked. What's deleted is what the answer describes.
        let file = folder.path().join(".cipo/nodes/pay.md");
        tools.ask = Box::new(move |_| {
            let text = std::fs::read_to_string(&file).unwrap();
            std::fs::write(&file, text + "And cash\n").unwrap();
            Box::pin(async { Ok(Programs::new()) })
        });
        let gone = json(delete(&tools, "pay", None).await);
        assert_eq!(gone["deleted"]["incoming"][0]["node"], "root");
        assert_eq!(gone["deleted"]["text"], "Card payments\nAnd cash");
        assert_eq!(gone["still_open"], Value::Null);
        assert_eq!(gone["warning"], Value::Null);
        let kept = std::fs::read_to_string(gone["kept_at"].as_str().unwrap());
        assert!(kept.unwrap().contains("Card payments"));
        assert_eq!(tools.load().unwrap().nodes.len(), 1);
    }

    #[tokio::test]
    async fn a_broken_file_is_told_about_and_no_tool_changes_it() {
        let (folder, tools) = tools();
        let file = folder.path().join(".cipo/nodes/root.md");
        let good = std::fs::read_to_string(&file).unwrap();
        let version = tools.load().unwrap().get("root").unwrap().version();
        give_terminal(&folder, "root");
        let broken = good.replace("agent", "agnet");
        std::fs::write(&file, &broken).unwrap();
        let is_told = |answer: Result<String, String>| {
            let reason = answer.unwrap_err();
            let mistake = "root.md, line 2: \"agnet\" isn't a kind of node";
            assert!(reason.contains(mistake), "{reason}");
        };
        let id = || "root".to_owned();
        let ends = |from: &str, to: &str| {
            Parameters(EdgeEnds {
                from: Some(from.into()),
                to: to.into(),
                kind: "branches".into(),
            })
        };

        is_told(tools.read_node(Parameters(Read { id: Some(id()) })));
        is_told(delete(&tools, "root", None).await);
        is_told(tools.edit_node(Parameters(Change {
            id: id(),
            version: version.to_string(),
            title: Some("New".into()),
            text: None,
            dir: None,
        })));
        is_told(tools.add_edge(ends("pay", "root")));
        is_told(tools.remove_edge(ends("root", "pay")));
        is_told(tools.start_node(Parameters(Program { id: id() })).await);
        is_told(tools.stop_node(Parameters(Program { id: id() })).await);
        let create = Create {
            kind: NewKind::Note,
            title: "New".into(),
            text: String::new(),
            from: Some(id()),
            edge: None,
        };
        is_told(tools.create_node(Parameters(create)).await);

        let search = || {
            let (query, archived) = (String::new(), false);
            json(tools.search_nodes(Parameters(Search { query, archived })))
        };
        let found = search();
        assert_eq!(found["nodes"].as_array().unwrap().len(), 1);
        assert_eq!(found["mistakes_in_files"].as_array().unwrap().len(), 1);
        assert_eq!(std::fs::read_to_string(&file).unwrap(), broken);
        assert_eq!(Local::load(folder.path()).unwrap().closing, []);

        // An edge to a node that isn't there can be removed.
        std::fs::write(&file, good.replace("pay", "gone")).unwrap();
        assert_eq!(
            search()["mistakes_in_files"],
            json!(["root.md: there is no node \"gone\""])
        );
        json(tools.remove_edge(ends("root", "gone")));
        assert_eq!(search()["mistakes_in_files"], Value::Null);
    }

    #[tokio::test]
    async fn a_version_protects_what_changed_since() {
        let (folder, mut tools) = tools();
        tools.node = "root".into();
        let read = || {
            let id = Some("pay".into());
            let node = json(tools.read_node(Parameters(Read { id })));
            node["version"].as_str().unwrap().to_owned()
        };
        let old = read();
        // By hand, which leaves the number.
        let file = folder.path().join(".cipo/nodes/pay.md");
        let text = std::fs::read_to_string(&file).unwrap();
        std::fs::write(&file, text.replace("Card", "Cash")).unwrap();
        let error = delete(&tools, "pay", Some(&old)).await.unwrap_err();
        assert!(error.contains("Read it again with read_node"), "{error}");
        let error = delete(&tools, "pay", Some("latest")).await.unwrap_err();
        assert!(error.starts_with("\"latest\" isn't a version"), "{error}");
        delete(&tools, "pay", Some(&read())).await.unwrap();
        assert_eq!(tools.load().unwrap().nodes.len(), 1);
    }

    #[tokio::test]
    async fn an_edit_needs_the_version_that_was_read() {
        let (folder, tools) = tools();
        std::fs::create_dir(folder.path().join("shop")).unwrap();
        let version = |id: &str| {
            let id = Some(id.into());
            let node = json(tools.read_node(Parameters(Read { id })));
            node["version"].as_str().unwrap().to_owned()
        };
        let change = |id: &str, version: &str| Change {
            id: id.into(),
            version: version.into(),
            title: None,
            text: None,
            dir: None,
        };
        let edit = |change| tools.edit_node(Parameters(change));
        let some = |text: &str| Some(text.to_owned());

        let first = version("pay");
        let renamed = Change {
            title: some("Till"),
            dir: some("shop"),
            text: some("## About\nA till"),
            ..change("pay", &first)
        };
        let second = json(edit(renamed))["version"].as_str().unwrap().to_owned();
        assert_eq!(second, version("pay"));
        let own = json(tools.read_node(Parameters(Read { id: None })));
        assert_eq!(
            (&own["title"], &own["dir"], &own["text"]),
            (&json!("Till"), &json!("shop"), &json!("## About\nA till"))
        );

        for (wrong, reason) in [
            (
                Change {
                    title: some("X"),
                    ..change("pay", &first)
                },
                "\"Till\" has changed since you read it.",
            ),
            (
                Change {
                    dir: some("nowhere"),
                    ..change("pay", &second)
                },
                "There is no folder \"nowhere\".",
            ),
            (
                Change {
                    text: some("X"),
                    ..change("pay", &first)
                },
                "\"Till\" has changed since you read it.",
            ),
            (change("pay", &second), "Give a title, a text or a folder"),
            (
                Change {
                    dir: some("shop"),
                    ..change("x", &second)
                },
                "There is no node \"x\".",
            ),
            (change("pay", "2"), "\"2\" isn't a version"),
        ] {
            let error = edit(wrong).unwrap_err();
            assert!(error.starts_with(reason), "{error}");
        }
        assert_eq!(version("pay"), second);
    }

    #[tokio::test]
    async fn a_new_agent_can_be_messaged() {
        let (_folder, tools) = tools();
        let create = |kind| Create {
            kind,
            title: "Tests".into(),
            text: String::new(),
            from: None,
            edge: None,
        };
        let made = json(tools.create_node(Parameters(create(NewKind::Agent))).await);
        let id = made["created"].as_str().unwrap();
        assert_eq!(made["agent"]["name"], "Tests");
        assert_eq!(made["agent"]["session_id"], format!("session of {id}"));
        let made = json(
            tools
                .create_node(Parameters(create(NewKind::Terminal)))
                .await,
        );
        assert_eq!(made["agent"], Value::Null);
    }

    #[tokio::test]
    async fn starts_and_stops_what_has_a_program() {
        let (folder, mut tools) = tools();
        let nodes = folder.path().join(".cipo/nodes");
        for kind in ["note", "terminal"] {
            let text = format!("+++\nkind = \"{kind}\"\ntitle = \"{kind}\"\n+++\n");
            std::fs::write(nodes.join(format!("{kind}.md")), text).unwrap();
        }
        let id = |id: &str| Parameters(Program { id: id.into() });
        let agent = json(tools.start_node(id("root")).await);
        assert_eq!(agent["agent"]["session_id"], "session of root");
        assert_eq!(
            json(tools.start_node(id("terminal")).await),
            json!({ "started": "terminal" })
        );
        assert_eq!(
            json(tools.stop_node(id("root")).await),
            json!({ "stopped": "root" })
        );
        assert_eq!(
            tools.start_node(id("note")).await.unwrap_err(),
            "A note has nothing to start."
        );
        assert!(tools.stop_node(id("note")).await.is_err());
        assert!(
            tools
                .start_node(id("x"))
                .await
                .unwrap_err()
                .contains("search_nodes")
        );

        let title = || "Checkout".to_owned();
        tools.start_agent = Box::new(move |_| {
            Box::pin(async move { Err(Refusal::Expired { title: title() }.into()) })
        });
        assert_eq!(
            tools.start_node(id("pay")).await.unwrap_err(),
            "\"Checkout\" can't be resumed: transcript expired. Its recap is in read_node; create a new \
             agent to go on from it."
        );
        let none = tools.start_node(id("root")).await.unwrap_err();
        assert!(!none.contains("recap"), "it has none: {none}");
        tools.start_agent = Box::new(|_| Box::pin(async { anyhow::bail!("there is no folder x") }));
        assert_eq!(
            tools.start_node(id("root")).await.unwrap_err(),
            "\"Shop\" didn't start: there is no folder x"
        );
        tools.stop = Box::new(move |_| {
            Box::pin(async move { Err(Refusal::Unsent { title: title() }.into()) })
        });
        assert_eq!(
            tools.stop_node(id("root")).await.unwrap_err(),
            "The user has unsent text in \"Checkout\". Leave it on."
        );
    }

    #[tokio::test]
    async fn creates_under_the_asking_agent_and_reads_it_back() {
        let (_folder, tools) = tools();
        let create = Create {
            kind: NewKind::Note,
            title: "Refunds".into(),
            text: "Same card".into(),
            from: None,
            edge: Some("depends on".into()),
        };
        let made = json(tools.create_node(Parameters(create)).await);
        let id = made["created"].as_str().map(str::to_owned);
        let note = json(tools.read_node(Parameters(Read { id })));
        assert_eq!(note["text"], "Same card");
        assert_eq!(
            note["incoming"],
            json!([{ "kind": "depends on", "node": "pay", "title": "Checkout" }])
        );
        let own = json(tools.read_node(Parameters(Read { id: None })));
        assert_eq!(own["title"], "Checkout");
        assert_eq!(own["edges"][0]["title"], "Refunds");
        let missing = Read {
            id: Some("x".into()),
        };
        assert!(tools.read_node(Parameters(missing)).is_err());
    }

    fn ends(from: Option<&str>, to: &str, kind: &str) -> Parameters<EdgeEnds> {
        Parameters(EdgeEnds {
            from: from.map(Into::into),
            to: to.into(),
            kind: kind.into(),
        })
    }

    #[test]
    fn adds_and_removes_edges() {
        let (_folder, tools) = tools();
        let added = json(tools.add_edge(ends(None, "root", "blocks")));
        assert_eq!(
            added,
            json!({
                "added": { "from": "pay", "to": "root", "kind": "blocks" },
                "new_kind": true,
                "other_kinds": ["branches"],
            })
        );
        let same = tools.add_edge(ends(None, "root", "Blocks")).unwrap_err();
        assert_eq!(
            same,
            "\"Blocks\" already leads from \"Checkout\" to \"Shop\"."
        );
        let own = tools.add_edge(ends(None, "pay", "blocks")).unwrap_err();
        assert_eq!(own, "An edge can't lead to its own node.");
        let nobody = tools.add_edge(ends(None, "x", "blocks")).unwrap_err();
        assert!(nobody.ends_with("search_nodes lists them."), "{nobody}");

        let wrong = tools
            .remove_edge(ends(None, "root", "branches"))
            .unwrap_err();
        assert!(
            wrong.ends_with(
                "Between them: \"blocks\" from pay to root, \"branches\" from root to pay."
            ),
            "{wrong}"
        );
        let removed = json(tools.remove_edge(ends(None, "root", "blocks")));
        assert_eq!(removed["kind_gone"], true);
        assert_eq!(json(tools.undo())["undone"], "remove_edge");
        assert!(tools.load().unwrap().find_kind("blocks").is_some());
    }

    #[test]
    fn a_known_kind_is_not_called_new() {
        let (_folder, tools) = tools();
        let added = json(tools.add_edge(ends(None, "root", "Branches")));
        assert_eq!(added["added"]["kind"], "branches");
        assert_eq!(added["new_kind"], Value::Null);
    }

    #[test]
    fn renames_and_restyles_a_kind() {
        let (_folder, tools) = tools();
        let change = |kind: &str, name: Option<&str>, line| {
            let (kind, name) = (kind.into(), name.map(Into::into));
            tools.edit_edge_kind(Parameters(ChangeKind { kind, name, line }))
        };
        let changed = json(change(
            "branches",
            Some("leads to"),
            Some(LinePattern::DashDot),
        ));
        let expected = json!({ "kind": "leads to", "line": "dash-dot", "nodes_changed": 1 });
        assert_eq!(changed, expected);
        let gone = change("branches", None, Some(LinePattern::Dots)).unwrap_err();
        assert_eq!(
            gone,
            "There is no kind of edge called \"branches\". In use: leads to."
        );
        assert_eq!(json(tools.undo())["undone"], "edit_kind");
        assert!(tools.load().unwrap().find_kind("branches").is_some());
    }
}
