//! The window's state. `update` changes it and `view` shows it. Nothing here touches Slint, files or Rex, so
//! new behaviour is tested here first.

use crate::{
    edges::Table, editing::Typing, programs::ObservedActivity, programs::ProgramActivity,
    search::Search, undo_toast::Notice,
};
use cipo_core::hand_placed_cards::TopLeftCorner;
use cipo_core::{
    Action, Actor, ChangeableFile, Collapsed, ConversationState, ConversationStates, DEFAULT_EDGE,
    FileProblem, Graph, Kind, Link, LoadedProject, LocalRunningState, Node, NodeRunState,
    ProgramStatuses, Project, RexTerminalAddress, RuleContext, Settings, UndoableChange, Verb,
    available, conversation_state,
};
use std::collections::{BTreeMap, BTreeSet};

/// Everything the window depends on.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct RenamedKind {
    pub from: String,
    pub to: String,
}

pub(crate) struct Model {
    pub project: Project,
    /// Which terminals belong to the nodes. It can be a little old, and only decides what's greyed out.
    pub local: LocalRunningState,
    /// The changes that can be taken back, the latest first.
    pub undo: Vec<UndoableChange>,
    /// When the window last looked. Changes with a higher ID are news.
    pub at: u64,
    pub notice: Option<Notice>,
    /// How the sync of this project with the user's PDS stands, if it syncs.
    pub note_sync: crate::note_sync::NoteSyncStatus,
    /// The card that's being dragged on the map, if one is: where it's drawn under the pointer, and where it would
    /// come to rest if it were let go now.
    pub card_being_dragged: Option<CardBeingDragged>,
    pub problems: Problems,
    /// The nodes that have a program, as Rex last told.
    pub programs: BTreeMap<String, ObservedActivity>,
    /// For automatic sleep.
    pub auto_sleep: crate::auto_sleep::IdleAgents,
    /// The conversations that can go on, by Claude Code's ID.
    pub transcripts: BTreeSet<String>,
    /// The kind of edge that the tree and the map follow.
    pub followed: String,
    pub collapsed: Collapsed,
    /// The tree shows the archive. The map never does.
    pub archive: bool,
    /// Only while something is typed there.
    pub search: Option<Search>,
    pub selected: Option<String>,
    /// The key of the row that the user selected it with. A node can have several. Without one, or once it's
    /// gone, the first row counts.
    pub selected_row: Option<String>,
    /// Whether the selected node is open at full size, instead of the map.
    pub focus: bool,
    /// The node that the user has just opened, so its program may start. Only until it's seen: an agent that
    /// goes to sleep while it's open doesn't start again by itself.
    pub opening: Option<String>,
    pub typing: Typing,
    pub table: Table,
    /// The user has renamed this kind by going on to something else, which can still use the old name. Only
    /// until the next message.
    pub renamed: Option<RenamedKind>,
    /// An edge that the user has just added, for the tree to show.
    pub born: Option<Link>,
    pub closing: Closing,
    /// A section of the sidebar for each project on this computer.
    pub projects_in_sidebar: crate::projects_in_sidebar::ProjectsInSidebar,
    /// Rows dragged up to the top level, whose edges went and whose nodes were pinned. Undoing that edge's removal
    /// takes the pin off again, so the row goes back where it was. Newest last.
    pub pins_from_moving_rows_to_the_top_level: Vec<PinFromMovingRowToTheTopLevel>,
}

/// A node pinned because its row was dragged to the top level, and the node whose edge into it went then.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct PinFromMovingRowToTheTopLevel {
    pub pinned_node: String,
    pub source_that_lost_its_edge: String,
}

/// A card held on the map: it follows the pointer, lined up as it goes, and comes to rest off the other cards.
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct CardBeingDragged {
    pub node: String,
    pub drawn_at: TopLeftCorner,
    pub comes_to_rest_at: TopLeftCorner,
}

/// Whether the window may close.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Closing {
    No,
    /// It stayed open once, because something isn't saved.
    Warned,
    Yes,
}

pub(crate) enum LostName {
    /// The step that the user left the name with is still to come.
    Leaving(String),
    /// Gone with the next thing they do.
    Left(String),
}

impl LostName {
    fn after_step(self) -> Option<Self> {
        match self {
            Self::Leaving(reason) => Some(Self::Left(reason)),
            Self::Left(_) => None,
        }
    }

    fn reason(&self) -> &String {
        let (Self::Leaving(reason) | Self::Left(reason)) = self;
        reason
    }
}

#[derive(Default)]
pub(crate) struct Problems {
    /// What the user just asked for wasn't done, or not all of it. Gone with the next thing they do.
    pub refused: Option<String>,
    /// A new name that wasn't saved, and why. Apart from `refused`, because it comes from the very step that
    /// would clear that, and whatever the step does can work.
    pub lost_name: Option<LostName>,
    /// It failed because of the project's files. Also gone once those can be read.
    pub broken: Option<String>,
    /// The files can't be used, so the last good ones are still shown.
    pub files: Option<String>,
    /// There is no connection to Rex.
    pub offline: Option<String>,
    /// The last sync with the user's PDS didn't go through, or found nodes changed on both sides.
    pub note_sync: Option<String>,
    /// `config.lua` has a mistake, so the keys are the defaults.
    pub keybinds_config: Option<String>,
    /// The nodes whose terminal didn't open, the latest first.
    pub unopened: Vec<OpenFailure>,
    /// What's wrong in the project's files, one for each. Everything else works.
    pub mistakes: Vec<FileProblem>,
    /// Terminals that couldn't be closed, and that the bar has said so about. Closing is tried again with every
    /// change to the files, and failing again is no news.
    pub still_open: BTreeSet<RexTerminalAddress>,
}

pub(crate) struct OpenFailure {
    pub node: String,
    pub why: OpenFailureReason,
    pub problem: String,
}

/// Why a node isn't open in Focus.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum OpenFailureReason {
    /// Its program didn't start, so there's none.
    DidNotStart,
    /// What it shows can't be read.
    Unreadable,
}

impl Model {
    /// What was changed before the window opened can be undone, but it's no news.
    pub(crate) fn new(loaded: LoadedProject) -> Self {
        let LoadedProject {
            project,
            local,
            undo,
            at,
        } = loaded;
        let followed = project.edge_kinds().first().copied();
        let followed = followed.unwrap_or(DEFAULT_EDGE).to_owned();
        Self {
            table: Table::new(&followed),
            born: None,
            pins_from_moving_rows_to_the_top_level: vec![],
            renamed: None,
            followed,
            problems: Problems {
                mistakes: mistakes(&project),
                ..Default::default()
            },
            project,
            local,
            undo,
            at,
            notice: None,
            note_sync: Default::default(),
            card_being_dragged: None,
            programs: BTreeMap::new(),
            auto_sleep: Default::default(),
            transcripts: BTreeSet::new(),
            collapsed: Collapsed::new(),
            archive: false,
            search: None,
            selected: None,
            selected_row: None,
            focus: false,
            opening: None,
            typing: Typing::default(),
            closing: Closing::No,
            projects_in_sidebar: Default::default(),
        }
    }

    /// The nodes on the map, as the followed kind connects them.
    pub(crate) fn graph(&self) -> Graph<'_> {
        Graph::new(&self.project, &self.followed)
    }

    /// The nodes in the tree.
    pub(crate) fn tree(&self) -> Graph<'_> {
        let graph = if self.archive {
            Graph::archive(&self.project, &self.followed)
        } else {
            self.graph()
        };
        graph.pinned(&self.local.pinned())
    }

    /// Every kind to choose from. The followed one is there too when its last edge is gone.
    pub(crate) fn kinds(&self) -> Vec<&str> {
        let used = self.project.edge_kinds();
        let gone = Some(&self.followed[..]).filter(|kind| !used.contains(kind));
        used.into_iter().chain(gone).collect()
    }

    /// It can be archived.
    pub(crate) fn selected(&self) -> Option<&Node> {
        self.project.node(self.selected.as_deref()?)
    }

    pub(crate) fn is_archived(&self, node: &Node) -> bool {
        self.project.archived(&node.id).is_some()
    }

    pub(crate) fn is_selected(&self, node: &Node) -> bool {
        self.selected.as_ref() == Some(&node.id)
    }

    /// What a node's program is doing. Without Rex, nobody knows. An archived one's is about to close.
    pub(crate) fn doing(&self, node: &Node) -> Option<&ProgramActivity> {
        let seen = self.seen(node).filter(|_| !self.is_archived(node));
        seen.map(|seen| &seen.doing)
    }

    fn seen(&self, node: &Node) -> Option<&ObservedActivity> {
        self.programs
            .get(&node.id)
            .filter(|_| self.problems.offline.is_none())
    }

    /// What the rules need to know about programs.
    pub(crate) fn known_programs(&self) -> ProgramStatuses {
        let nodes = self.project.all();
        nodes
            .filter_map(|node| self.seen(node))
            .map(|seen| (seen.terminal.clone(), (&seen.doing).into()))
            .collect()
    }

    /// Everything the user can do with a node, and why not.
    pub(crate) fn actions(&self, node: &Node) -> Vec<Action> {
        let now = RuleContext {
            project: &self.project,
            local: &self.local,
            programs: &self.known_programs(),
            conversation_states: &self.conversation_states(),
            has_rex: self.problems.offline.is_none(),
        };
        available(&now, node, &self.followed, &Actor::User)
    }

    pub(crate) fn action(&self, verb: Verb, node: &str) -> Option<Action> {
        let node = self.project.node(node)?;
        let mut actions = self.actions(node).into_iter();
        actions.find(|action| action.verb == verb)
    }

    fn conversation_states(&self) -> ConversationStates {
        let agents = self.project.nodes.iter().filter(|n| n.kind == Kind::Agent);
        agents
            .map(|node| (node.id.clone(), self.conversation_state(node)))
            .collect()
    }

    /// Whether an agent's conversation can go on.
    pub(crate) fn conversation_state(&self, node: &Node) -> ConversationState {
        let running = self.running(node);
        let session = running.and_then(|running| running.claude_session.as_ref());
        let has_transcript = session.is_some_and(|session| self.transcripts.contains(session));
        conversation_state(node, running, has_transcript)
    }

    pub(crate) fn running(&self, node: &Node) -> Option<&NodeRunState> {
        self.local.nodes.get(&node.id)
    }

    /// Whether its program hasn't ended, as last told.
    pub(crate) fn is_on(&self, node: &str) -> bool {
        let seen = self.programs.get(node);
        seen.is_some_and(|seen| seen.doing != ProgramActivity::Ended)
    }

    /// How many agents are at work. Idle ones, and those that wait for the user, aren't.
    pub(crate) fn working(&self) -> usize {
        let agents = self.project.nodes.iter().filter(|n| n.kind == Kind::Agent);
        agents
            .filter(|node| matches!(self.doing(node), Some(ProgramActivity::Working(_))))
            .count()
    }

    pub(crate) fn needs_you(&self, node: &Node) -> bool {
        matches!(self.doing(node), Some(ProgramActivity::NeedsYou(_)))
    }

    /// A sleeping agent with a recap shows that instead.
    pub(crate) fn has_terminal(&self, node: &Node) -> bool {
        match node.kind {
            _ if self.is_archived(node) => false,
            Kind::Note => false,
            Kind::Terminal => true,
            Kind::Agent => self.programs.contains_key(&node.id) || self.starts_when_open(node),
        }
    }
}

impl Model {
    /// An agent with a recap needs Resume, because it can be read without the agent.
    fn starts_when_open(&self, node: &Node) -> bool {
        self.opening.as_ref() == Some(&node.id)
            && node.body.is_empty()
            && matches!(
                self.conversation_state(node),
                ConversationState::New | ConversationState::Here
            )
    }
}

/// Everything that's wrong in the files of a project that can be used all the same.
pub(crate) fn mistakes(project: &Project) -> Vec<FileProblem> {
    let settings = unusable_settings(project).map(|reason| FileProblem {
        place: ChangeableFile::Settings,
        reason,
    });
    project.mistakes().into_iter().chain(settings).collect()
}

/// Why the settings can't be used, and which ones are instead.
fn unusable_settings(project: &Project) -> Option<String> {
    let problem = project.settings_problem.as_ref()?;
    let used = if project.settings == Settings::default() {
        "Using the default settings."
    } else {
        "Using the last good settings."
    };
    Some(format!("{problem}\n{used}"))
}

impl Problems {
    /// The user has done something else.
    pub(crate) fn go_on(&mut self) {
        self.refused = None;
        self.broken = None;
        self.lost_name = self.lost_name.take().and_then(LostName::after_step);
    }

    /// First what the user waits for, and then the worst. `unsaved` is about what they typed.
    pub(crate) fn all<'a>(&'a self, unsaved: &'a [String]) -> Vec<&'a str> {
        let unopened = self.unopened.iter().map(|unopened| &unopened.problem);
        self.refused
            .iter()
            .chain(self.lost_name.as_ref().map(LostName::reason))
            .chain(unsaved)
            .chain(&self.broken)
            .chain(&self.files)
            .chain(&self.offline)
            .chain(&self.note_sync)
            .chain(&self.keybinds_config)
            .chain(unopened)
            .chain(self.mistakes.iter().map(|flaw| &flaw.reason))
            .map(String::as_str)
            .collect()
    }
}
