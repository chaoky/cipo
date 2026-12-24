use crate::{
    programs::{Doing, Seen},
    table::Table,
    typing::Typing,
};
use std::collections::BTreeMap;
use teia_core::{
    Action, Actor, Collapsed, DEFAULT_EDGE, Graph, Kind, Link, Loaded, Local, Node, Now, Programs,
    Project, Undoable, available,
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
    /// The latest change, while it can be taken back.
    pub undo: Option<Undoable>,
    pub notice: Option<Notice>,
    pub problems: Problems,
    /// The nodes that have a program, as Rex last told.
    pub programs: BTreeMap<String, Seen>,
    /// The kind of edge that the tree and the map follow.
    pub followed: String,
    pub collapsed: Collapsed,
    pub selected: Option<String>,
    /// Whether the selected node is open at full size, instead of the map.
    pub focus: bool,
    pub typing: Typing,
    pub table: Table,
    /// The user has renamed this kind by going on to something else, which can still use the old name. Only
    /// until the next message.
    pub renamed: Option<RenamedKind>,
    /// An edge that the user has just added, for the tree to show.
    pub born: Option<Link>,
    pub closing: Closing,
}

/// Something that has happened, shown for a moment.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Notice {
    /// It can still be undone.
    Offer(Undoable),
    /// This was taken back.
    Undone(Undoable),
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
    /// The settings can't be used, so the last good ones still count, or the defaults.
    pub settings: Option<String>,
}

pub struct Unopened {
    pub node: String,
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
                settings: project.settings_problem.clone(),
                ..Default::default()
            },
            project,
            local,
            undo,
            notice: None,
            programs: BTreeMap::new(),
            collapsed: Collapsed::new(),
            selected: None,
            focus: false,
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
        };
        available(&now, node, &Actor::User)
    }

    /// How many agents are at work. Idle ones, and those that wait for the user, aren't.
    pub fn working(&self) -> usize {
        let agents = self.project.nodes.iter().filter(|n| n.kind == Kind::Agent);
        agents
            .filter(|node| self.doing(node) == Some(&Doing::Working))
            .count()
    }

    pub fn needs_you(&self, node: &Node) -> bool {
        matches!(self.doing(node), Some(Doing::NeedsYou(_)))
    }

    /// An agent with a summary shows that instead, until it runs again.
    pub fn has_terminal(&self, node: &Node) -> bool {
        match node.kind {
            Kind::Note => false,
            Kind::Terminal => true,
            Kind::Agent => node.body.is_empty() || self.programs.contains_key(&node.id),
        }
    }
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
            .chain(&self.settings)
            .map(String::as_str)
            .collect()
    }
}
