//! Claude's tools: the MCP server behind `cipo mcp`. Claude Code starts one for each agent and talks
//! to it over standard input and output.
//!
//! It reads and writes the project's files. The app watches them and shows the change. Starting
//! and stopping programs is left to functions it's given, so it knows nothing of Rex.

use anyhow::Result;
use cipo_core::{ProgramStatuses, RexTerminalAddress};
use rmcp::{
    ServerHandler, ServiceExt,
    model::{Implementation, ServerCapabilities, ServerConfig},
    tool_handler,
    transport::stdio,
};
use std::{path::PathBuf, pin::Pin};

pub struct McpToolServer {
    pub project: PathBuf,
    /// The node of the agent that's asking.
    pub node: String,
    /// Starts Claude Code for a node, with its old conversation if it has one. Finds it if it's on already.
    pub start_agent: AsyncCall<String, Started>,
    /// Starts the program of a terminal, unless it's on already.
    pub start_terminal: AsyncCall<String, ()>,
    /// Ends a node's program. The error can be a [`Refusal`].
    pub stop: AsyncCall<String, ()>,
    /// Asks what the programs of these nodes are doing.
    pub ask: AsyncCall<Vec<String>, ProgramStatuses>,
    /// Ends the program in a terminal, whatever it's doing.
    pub close: AsyncCall<RexTerminalAddress, ()>,
}

/// Does something with a terminal, or for the node with this ID.
pub type AsyncCall<A, T> = Box<dyn Fn(A) -> BoxedFuture<T> + Send + Sync>;
pub type BoxedFuture<T> = Pin<Box<dyn Future<Output = Result<T>> + Send>>;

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

mod answers;
mod params;
mod tools;

#[tool_handler]
impl ServerHandler for McpToolServer {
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
pub fn serve(tools: McpToolServer) -> Result<()> {
    tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()?
        .block_on(async {
            tools.serve(stdio()).await?.waiting().await?;
            Ok(())
        })
}
