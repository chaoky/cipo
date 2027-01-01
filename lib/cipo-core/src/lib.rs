//! Nodes, the files they live in, and where they go in the tree and on the map. Knows nothing of Rex,
//! Claude or the UI.

pub mod clock;
mod color_theme;
mod command;
mod edges;
mod files;
mod fs;
mod map;
mod node_links;
mod pins;
mod programs;
mod project;
mod projects_on_this_computer;
mod search;
mod settings;
pub mod store;
mod toml_errors;
mod undo;

pub use color_theme::ColorThemeChoice;
pub use command::{
    Action, Actor, Command, Detail, EdgeDirection, Edit, Effect, Link, NewEdge, NewNode, OtherEnd,
    ProgramStatus, ProgramStatuses, Refusal, RuleContext, Source, Verb, available, fork,
};
pub use edges::kinds::{EdgeColor, EdgeLinePattern, EdgeStyle, is_same_kind, label, renamed};
pub use edges::moves::{EdgeMove, Moved};
pub use edges::offers::offers;
pub use files::{map_above, map_has_started};
pub use map::graph::{Collapsed, Graph};
pub use map::hand_placed_cards;
pub use map::layout;
pub use node_links::{NodeLinkingHere, nodes_linking_to};
pub use pins::Pin;
pub use programs::conversation_state::{ConversationState, ConversationStates, conversation_state};
pub use programs::local::{LocalRunningState, NodeRunState, RexTerminalAddress, write_local};
pub use programs::locks;
pub use programs::names::{NameSync, session_name, sync_names, title_in};
pub use project::node::{Edge, Kind, Node, Version, plain};
pub use project::{DEFAULT_EDGE, FileProblem, Project};
pub use projects_on_this_computer::{
    DEEPEST_FOLDER_SCANNED_FOR_MAPS, HowProjectIsKnown, PROJECTS_ON_THIS_COMPUTER_FILE_NAME,
    ProjectInSidebar, ProjectsOnThisComputer, find_maps_inside, folder_has_map,
    read_projects_on_this_computer, update_projects_on_this_computer,
};
pub use search::{Query, SearchText};
pub use settings::{Settings, SettingsScreenValues};
pub use store::{AppliedChange, LoadedProject};
pub use undo::UndoableChange;
pub use undo::entry::ChangeableFile;

/// The files in memory that stand in for a disk where there is none, such as in a browser.
#[cfg(not(unix))]
pub use fs::memory;
