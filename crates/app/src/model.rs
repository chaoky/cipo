use crate::{
    notice::{Dropped, Notice},
    programs::{Doing, Seen},
    search::Search,
    table::Table,
    typing::Typing,
};
use std::collections::{BTreeMap, BTreeSet};
use teia_core::{
    Action, Actor, Collapsed, DEFAULT_EDGE, Graph, Kind, Link, Loaded, Local, Node, Now, Programs,
    Project, Running, Settings, Summary, Talk, Talks, Undoable, Verb, available, talk,
};

/// Everything the window depends on.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct RenamedKind {
    pub from: String,
    pub to: String,
}

pub struct Model {
    pub project: Project,
    /// Which terminals belong to the nodes. It can be a little old, and only decides what's greyed out.
    pub local: Local,
    /// The changes that can be taken back, the latest first.
    pub undo: Vec<Undoable>,
    /// The IDs of all that ever could, so that each is news only once.
    pub known: BTreeSet<u64>,
    /// The texts that the user gave up, the latest last.
    pub dropped: Vec<Dropped>,
    pub notice: Option<Notice>,
    pub problems: Problems,
    /// The nodes that have a program, as Rex last told.
    pub programs: BTreeMap<String, Seen>,
    /// The conversations that can go on, by Claude Code's ID.
    pub transcripts: BTreeSet<String>,
    /// The kind of edge that the tree and the map follow.
    pub followed: String,
    pub collapsed: Collapsed,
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
    /// The node whose terminal is on the screen, or was until it was closed. Only while the node is open.
    pub shown: Option<String>,
    pub typing: Typing,
    pub table: Table,
    /// The user has renamed this kind by going on to something else, which can still use the old name. Only
    /// until the next message.
    pub renamed: Option<RenamedKind>,
    /// An edge that the user has just added, for the tree to show.
    pub born: Option<Link>,
    pub closing: Closing,
}

/// Whether the window may close.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Closing {
    No,
    /// It stayed open once, because something isn't saved.
    Warned,
    Yes,
}

pub enum LostName {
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
pub struct Problems {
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
    /// The nodes whose terminal didn't open, the latest first.
    pub unopened: Vec<Unopened>,
    /// What the terminals of these nodes have printed can't be saved, and why.
    pub unsaved: BTreeMap<String, String>,
    /// The settings can't be used, so the last good ones still count, or the defaults.
    pub settings: Option<String>,
}

pub struct Unopened {
    pub node: String,
    /// Its program didn't start, so there's none.
    pub is_off: bool,
    pub problem: String,
}

impl Model {
    /// What was changed before the window opened can be undone, but it's no news.
    pub fn new(loaded: Loaded) -> Self {
        let Loaded {
            project,
            local,
            undo,
        } = loaded;
        let followed = project.edge_kinds().first().copied();
        let followed = followed.unwrap_or(DEFAULT_EDGE).to_owned();
        Self {
            table: Table::new(&followed),
            born: None,
            renamed: None,
            followed,
            problems: Problems {
                settings: unusable_settings(&project),
                ..Default::default()
            },
            project,
            local,
            known: undo.iter().map(|change| change.id).collect(),
            undo,
            dropped: vec![],
            notice: None,
            programs: BTreeMap::new(),
            transcripts: BTreeSet::new(),
            collapsed: Collapsed::new(),
            search: None,
            selected: None,
            selected_row: None,
            focus: false,
            opening: None,
            shown: None,
            typing: Typing::default(),
            closing: Closing::No,
        }
    }

    /// The nodes as the followed kind connects them.
    pub fn graph(&self) -> Graph<'_> {
        Graph::new(&self.project, &self.followed)
    }

    /// Every kind to choose from. The followed one is there too when its last edge is gone.
    pub fn kinds(&self) -> Vec<&str> {
        let used = self.project.edge_kinds();
        let gone = Some(&self.followed[..]).filter(|kind| !used.contains(kind));
        used.into_iter().chain(gone).collect()
    }

    pub fn selected(&self) -> Option<&Node> {
        self.project.get(self.selected.as_deref()?)
    }

    pub fn is_selected(&self, node: &Node) -> bool {
        self.selected.as_ref() == Some(&node.id)
    }

    /// What a node's program is doing. Without Rex, nobody knows.
    pub fn doing(&self, node: &Node) -> Option<&Doing> {
        self.seen(node).map(|seen| &seen.doing)
    }

    fn seen(&self, node: &Node) -> Option<&Seen> {
        self.programs
            .get(&node.id)
            .filter(|_| self.problems.offline.is_none())
    }

    /// What the rules need to know about programs.
    pub fn known_programs(&self) -> Programs {
        let nodes = self.project.nodes.iter();
        nodes
            .filter_map(|node| self.seen(node))
            .map(|seen| (seen.terminal.clone(), (&seen.doing).into()))
            .collect()
    }

    /// Everything the user can do with a node, and why not.
    pub fn actions(&self, node: &Node) -> Vec<Action> {
        let now = Now {
            project: &self.project,
            local: &self.local,
            programs: &self.known_programs(),
            talks: &self.talks(),
            has_rex: self.problems.offline.is_none(),
        };
        available(&now, node, &Actor::User)
    }

    pub fn action(&self, verb: Verb, node: &str) -> Option<Action> {
        let node = self.project.get(node)?;
        let mut actions = self.actions(node).into_iter();
        actions.find(|action| action.verb == verb)
    }

    fn talks(&self) -> Talks {
        let agents = self.project.nodes.iter().filter(|n| n.kind == Kind::Agent);
        agents
            .map(|node| (node.id.clone(), self.talk(node)))
            .collect()
    }

    /// Whether an agent's conversation can go on.
    pub fn talk(&self, node: &Node) -> Talk {
        let running = self.running(node);
        let session = running.and_then(|running| running.claude_session.as_ref());
        let has_transcript = session.is_some_and(|session| self.transcripts.contains(session));
        talk(node, running, has_transcript)
    }

    pub fn running(&self, node: &Node) -> Option<&Running> {
        self.local.nodes.get(&node.id)
    }

    /// Whether its program hasn't ended, as last told.
    pub fn is_on(&self, node: &str) -> bool {
        let seen = self.programs.get(node);
        seen.is_some_and(|seen| seen.doing != Doing::Ended)
    }

    /// Whether Claude is writing the summary of a sleeping agent now.
    pub fn is_summarised(&self, node: &Node) -> bool {
        let running = self.running(node);
        let is_writing = running.is_some_and(|r| r.summary == Some(Summary::Writing));
        is_writing && !self.is_on(&node.id)
    }

    /// Whether somebody seems to be writing a summary. They can be stopped without a word.
    pub fn is_any_summarised(&self) -> bool {
        let mut nodes = self.local.nodes.values();
        nodes.any(|running| running.summary == Some(Summary::Writing))
    }

    /// The sleeping agents whose summary is to be tried now. It doesn't cover their whole conversation, and
    /// still can.
    pub fn owed(&self) -> Vec<(String, Running)> {
        let nodes = self.project.nodes.iter();
        let nodes = nodes.filter(|n| !self.is_on(&n.id) && self.talk(n) == Talk::Here);
        let owed = nodes.filter_map(|node| Some((node.id.clone(), self.running(node)?.clone())));
        owed.filter(|(_, running)| running.may_try_again())
            .collect()
    }

    /// How many agents are at work. Idle ones, and those that wait for the user, aren't.
    pub fn working(&self) -> usize {
        let agents = self.project.nodes.iter().filter(|n| n.kind == Kind::Agent);
        agents
            .filter(|node| {
                let is_working = matches!(self.doing(node), Some(Doing::Working(_)));
                is_working || self.is_summarised(node)
            })
            .count()
    }

    pub fn needs_you(&self, node: &Node) -> bool {
        matches!(self.doing(node), Some(Doing::NeedsYou(_)))
    }

    /// Rex can't be reached, and nothing of this terminal is on the screen.
    pub fn is_out_of_reach(&self, node: &Node) -> bool {
        let is_shown = self.shown.as_ref() == Some(&node.id);
        node.kind == Kind::Terminal && self.problems.offline.is_some() && !is_shown
    }

    /// An agent with a summary shows that instead, until it runs again.
    pub fn has_terminal(&self, node: &Node) -> bool {
        match node.kind {
            Kind::Note => false,
            Kind::Terminal => true,
            Kind::Agent => self.programs.contains_key(&node.id) || self.starts_when_open(node),
        }
    }
}

impl Model {
    /// An agent with a summary needs Resume, because it can be read without the agent.
    fn starts_when_open(&self, node: &Node) -> bool {
        self.opening.as_ref() == Some(&node.id)
            && node.body.is_empty()
            && matches!(self.talk(node), Talk::New | Talk::Here)
    }
}

/// Why the settings can't be used, and which ones are instead.
pub fn unusable_settings(project: &Project) -> Option<String> {
    let problem = project.settings_problem.as_ref()?;
    let used = if project.settings == Settings::default() {
        "Until it's corrected, teia uses the default settings."
    } else {
        "Until it's corrected, teia uses the last good settings."
    };
    Some(format!("{problem}\n{used}"))
}

impl Problems {
    /// The user has done something else.
    pub fn go_on(&mut self) {
        self.refused = None;
        self.broken = None;
        self.lost_name = self.lost_name.take().and_then(LostName::after_step);
    }

    /// First what the user waits for, and then the worst. `unsaved` is about what they typed.
    pub fn all<'a>(&'a self, unsaved: &'a [String]) -> Vec<&'a str> {
        let unopened = self.unopened.iter().map(|unopened| &unopened.problem);
        self.refused
            .iter()
            .chain(self.lost_name.as_ref().map(LostName::reason))
            .chain(unsaved)
            .chain(&self.broken)
            .chain(&self.files)
            .chain(&self.offline)
            .chain(unopened)
            .chain(self.unsaved.values())
            .chain(&self.settings)
            .map(String::as_str)
            .collect()
    }
}
