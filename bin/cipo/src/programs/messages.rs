//! What the window and Rex's side tell each other.

use super::ObservedActivity;
use crate::desktop_notifications::AttentionRequestFromProgram;
#[cfg(feature = "native")]
use cipo_core::Node;
use cipo_core::{Command, RexTerminalAddress};
use rex_client::{Input, Size};
use std::collections::BTreeMap;
#[cfg(feature = "native")]
use std::{path::PathBuf, sync::Arc};
#[cfg(feature = "native")]
use terminal_renderer::TerminalThread;

pub enum ConnectionNews {
    Online,
    Offline(String),
    /// Every node that has a program.
    Doing(BTreeMap<String, ObservedActivity>),
    /// A node's terminal is on the screen.
    Opened(String),
    /// It isn't, although there is a connection.
    Failed {
        node: String,
        reason: String,
    },
    /// What the programs are doing that this command is about.
    Looked {
        command: Command,
        programs: cipo_core::ProgramStatuses,
    },
    /// The terminal of a deleted or archived node couldn't be closed, for this reason.
    StillOpen {
        terminal: RexTerminalAddress,
        reason: String,
    },
    /// What the user asked for wasn't done, for this reason.
    Refused(String),
    /// The agent of this node couldn't be given a message.
    Unreached(String),
    /// The program in this node's terminal rang its bell, or asked for a desktop notification.
    ProgramAskedForAttention {
        node: String,
        request: AttentionRequestFromProgram,
    },
}

pub enum ConnectionRequest {
    /// Only `terminal` makes one, and only with the native feature.
    #[cfg(feature = "native")]
    #[allow(private_interfaces)]
    View(Box<ShownTerminal>),
    /// Stop showing. The program goes on.
    Leave,
    Resize(Size),
    /// For the terminal that's showing.
    Input(Input),
    /// Ends the program of a node that was deleted or archived, unless the node is back.
    Close(RexTerminalAddress),
    /// Starts the program of the node with this ID, without showing it.
    Start(String),
    /// Ends it.
    Sleep(String),
    /// Ends it, unless something would be lost. A refusal isn't told.
    Doze(String),
    /// Finds out what the programs of these nodes are doing. The answer is `ConnectionNews::Looked`, with the command that
    /// needs it.
    LookFirst {
        command: Command,
        nodes: Vec<String>,
    },
    /// Asks its agent to write a recap.
    Recap(String),
    /// `running.toml` has changed.
    LookAtNew,
}

/// A node's terminal, to be shown on a screen.
#[cfg(feature = "native")]
pub(crate) struct ShownTerminal {
    pub number: u64,
    pub node: Node,
    pub dir: PathBuf,
    /// The user has just opened it, so its program may start. Only once: after Rex restarts, it's shown again,
    /// and an agent stays asleep.
    pub start: bool,
    pub size: Size,
    pub screen: Arc<TerminalThread>,
}
