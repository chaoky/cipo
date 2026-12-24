//! Claude's tools: the MCP server behind `cipo mcp`. Claude Code starts one for each agent and talks
//! to it over standard input and output.
//!
//! It reads and writes the project's files. The app watches them and shows the change. Starting
//! and stopping programs is left to functions it's given, so it knows nothing of Rex.

use anyhow::Result;
use cipo_core::{DEFAULT_EDGE, Edge, Kind, NewNode, Node, Project, Source};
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
    /// Starts Claude Code for a node.
    pub start_agent: Effect<Started>,
    /// Ends a node's program, if it has one that isn't busy.
    pub stop: Effect<()>,
}

/// Does something for the node with this ID.
pub type Effect<T> = Box<dyn Fn(String) -> Pending<T> + Send + Sync>;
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
struct Search {
    /// Words to find in titles and text, in any case. Empty lists every node.
    #[serde(default)]
    query: String,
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
struct Delete {
    /// The node's ID.
    id: String,
}

#[tool_router]
impl Tools {
    /// Find nodes on the user's map. Every word has to match.
    #[tool(annotations(read_only_hint = true))]
    fn search_nodes(&self, Parameters(search): Parameters<Search>) -> Result<String, String> {
        let project = self.load()?;
        let query = search.query.to_lowercase();
        let found: Vec<_> = project
            .nodes
            .iter()
            .filter(|node| has_words(node, &query))
            .map(brief)
            .collect();
        Ok(json!({ "nodes": found }).to_string())
    }

    /// Read a node: its text, which is the summary of an agent, and the edges that lead from it and to it.
    #[tool(annotations(read_only_hint = true))]
    fn read_node(&self, Parameters(read): Parameters<Read>) -> Result<String, String> {
        let project = self.load()?;
        let id = read.id.as_deref().unwrap_or(&self.node);
        let node = project.get(id).ok_or_else(|| missing(id))?;
        let mut answer = whole(&project, node);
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
        let id = Project::create(&self.project, node).map_err(explain)?;
        let mut answer = json!({ "created": id });
        if is_agent {
            // The node is there either way, so a failed start is a part of the answer.
            answer["agent"] = session((self.start_agent)(id).await);
        }
        Ok(answer.to_string())
    }

    /// Delete a node and the edges that lead to it. Nodes it leads to stay.
    ///
    /// The answer is what the node was, and where its file is kept. An idle agent or terminal is
    /// closed, and a working one is refused. You can't delete your own node.
    #[tool(annotations(destructive_hint = true))]
    async fn delete_node(
        &self,
        Parameters(Delete { id }): Parameters<Delete>,
    ) -> Result<String, String> {
        if id == self.node {
            return Err(
                "This is your own node, and you're working. The user can delete it.".into(),
            );
        }
        let project = self.load()?;
        let node = project.get(&id).ok_or_else(|| missing(&id))?;
        (self.stop)(id.clone()).await.map_err(explain)?;
        let kept = Project::delete(&self.project, &id).map_err(explain)?;
        Ok(json!({ "deleted": whole(&project, node), "kept_at": kept }).to_string())
    }

    fn load(&self) -> Result<Project, String> {
        Project::load(&self.project).map_err(explain)
    }
}

fn missing(id: &str) -> String {
    format!("There is no node \"{id}\". search_nodes lists them.")
}

fn explain(error: anyhow::Error) -> String {
    format!("{error:#}")
}

fn has_words(node: &Node, query: &str) -> bool {
    let text = format!("{}\n{}", node.title, node.body).to_lowercase();
    query.split_whitespace().all(|word| text.contains(word))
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
        "gist": node.gist(),
    })
}

/// Everything about a node.
fn whole(project: &Project, node: &Node) -> Value {
    let mut answer = brief(node);
    answer["text"] = json!(node.body);
    answer["edges"] = node
        .edges
        .iter()
        .filter_map(|edge| Some(end(edge, project.get(&edge.to)?)))
        .collect();
    answer["incoming"] = project
        .incoming(&node.id)
        .map(|(source, edge)| end(edge, source))
        .collect();
    answer
}

/// The other end of an edge.
fn end(edge: &Edge, node: &Node) -> Value {
    json!({ "kind": edge.kind, "node": node.id, "title": node.title })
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
                 check it. You can change any node, so there's no need to ask its agent. \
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
            stop: Box::new(|id| {
                Box::pin(async move {
                    anyhow::ensure!(id != "root", "it's working");
                    Ok(())
                })
            }),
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
            let query = query.into();
            let found = json(tools.search_nodes(Parameters(Search { query })));
            found["nodes"].as_array().unwrap().len()
        };
        assert_eq!(search(""), 2);
        assert_eq!(search("CARD checkout"), 1);
        assert_eq!(search("card shop"), 0);
    }

    #[tokio::test]
    async fn deletes_what_is_not_in_use() {
        let (_folder, mut tools) = tools();
        let delete = async |tools: &Tools, id: &str| {
            let id = id.into();
            tools.delete_node(Parameters(Delete { id })).await
        };
        assert!(delete(&tools, "pay").await.is_err(), "its own node");
        assert!(delete(&tools, "root").await.is_err(), "a working one");
        assert_eq!(tools.load().unwrap().nodes.len(), 2);
        tools.node = "root".into();
        let gone = json(delete(&tools, "pay").await);
        assert_eq!(gone["deleted"]["incoming"][0]["node"], "root");
        assert_eq!(tools.load().unwrap().nodes.len(), 1);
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
}
