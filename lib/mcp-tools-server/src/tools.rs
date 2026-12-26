//! The tools themselves.

use crate::{
    McpToolServer,
    answers::{
        UNDOABLE, brief, edge_value, edges_between, explain, explain_refusal, has_edge, moved,
        read_version, session, whole, why_not_started, with_warning,
    },
    params::{
        Change, ChangeKind, Create, Delete, EdgeEnds, NewKind, Program, Read, Search, WithInside,
    },
};
use anyhow::Result;
use cipo_core::{
    Actor, AppliedChange, Command, DEFAULT_EDGE, EdgeDirection, Edit, Effect, Kind, Link,
    LocalRunningState, NewEdge, NewNode, Node, OtherEnd, ProgramStatuses, Project, Query, Refusal,
    SearchText, Source, store,
};
use rmcp::{handler::server::wrapper::Parameters, tool, tool_router};
use serde_json::{Value, json};

#[tool_router(vis = "pub(crate)")]
impl McpToolServer {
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
        let done = self.change(Command::Create(node), &ProgramStatuses::new())?;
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
        let done = self.change(Command::Edit(edit), &ProgramStatuses::new())?;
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

    /// Pin a node, so it leads the user's tree for every kind of edge. Only the order of rows changes, and only
    /// for the user of this computer.
    #[tool(annotations(destructive_hint = false, idempotent_hint = true))]
    fn pin_node(&self, Parameters(Program { id }): Parameters<Program>) -> Result<String, String> {
        self.node_on_the_map(&id)?;
        let now = cipo_core::clock::seconds();
        LocalRunningState::update(&self.project, |local| local.pin(&id, now, false))
            .map_err(explain)?;
        Ok(json!({}).to_string())
    }

    /// Take a node's pin away. Its row goes back to its place in the tree.
    #[tool(annotations(destructive_hint = false, idempotent_hint = true))]
    fn unpin_node(
        &self,
        Parameters(Program { id }): Parameters<Program>,
    ) -> Result<String, String> {
        LocalRunningState::update(&self.project, |local| local.unpin(&id)).map_err(explain)?;
        Ok(json!({}).to_string())
    }

    /// Bring a node and everything inside it back from the archive, with their edges. Nothing starts.
    #[tool(annotations(destructive_hint = false))]
    fn restore_node(
        &self,
        Parameters(WithInside { id, edge }): Parameters<WithInside>,
    ) -> Result<String, String> {
        let kind = edge.unwrap_or_else(|| DEFAULT_EDGE.into());
        let done = self.change(Command::Restore { node: id, kind }, &ProgramStatuses::new())?;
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
                way: EdgeDirection::Out,
                other: OtherEnd::Node(link.to.clone()),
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

    /// Rename a kind of edge, or change the pattern or colour of its lines. This changes every edge of that
    /// kind.
    #[tool(annotations(destructive_hint = false))]
    fn edit_edge_kind(&self, Parameters(change): Parameters<ChangeKind>) -> Result<String, String> {
        let (old, new) = (change.kind.clone(), change.name.clone());
        let command = Command::EditKind {
            kind: change.kind,
            name: change.name,
            line: change.line.map(Into::into),
            color: change.color.map(Into::into),
        };
        let done = self.change(command, &ProgramStatuses::new())?;
        let after = &done.loaded.project;
        let kind = after
            .find_kind(new.as_deref().unwrap_or(&old))
            .unwrap_or(&old);
        let edges_before = |node: &Node| done.before.node(&node.id).map(|node| node.edges.clone());
        let changed = after
            .all()
            .filter(|node| edges_before(node).as_ref() != Some(&node.edges));
        let look_after = after.looks([]).of(kind);
        let answer = json!({
            "kind": kind,
            "line": look_after.line,
            "color": look_after.color,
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

    fn change(
        &self,
        command: Command,
        programs: &ProgramStatuses,
    ) -> Result<AppliedChange, String> {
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
    fn change_edge(&self, link: &Link, command: Command) -> Result<AppliedChange, String> {
        let is_removal = matches!(command, Command::RemoveEdge(_));
        self.change(command, &ProgramStatuses::new())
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

#[cfg(test)]
mod tests;
