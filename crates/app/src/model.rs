use crate::programs::Doing;
use std::collections::BTreeMap;
use teia_core::{Collapsed, DEFAULT_EDGE, Graph, Kind, Node, Project};

/// Everything the window depends on.
pub struct Model {
    pub project: Project,
    pub problems: Problems,
    /// The nodes that have a program, as Rex last told.
    pub programs: BTreeMap<String, Doing>,
    /// The kind of edge that the tree and the map follow.
    pub followed: String,
    pub collapsed: Collapsed,
    pub selected: Option<String>,
    /// Whether the selected node is open at full size, instead of the map.
    pub focus: bool,
}

#[derive(Default)]
pub struct Problems {
    /// The files can't be used, so the last good ones are still shown.
    pub files: Option<String>,
    /// There is no connection to Rex.
    pub offline: Option<String>,
    /// The nodes whose terminal didn't open, the latest first.
    pub unopened: Vec<Unopened>,
    /// The last new node couldn't be made.
    pub not_created: Option<String>,
    /// The settings can't be used, so the last good ones still count, or the defaults.
    pub settings: Option<String>,
}

pub struct Unopened {
    pub node: String,
    pub problem: String,
}

impl Model {
    pub fn new(project: Project) -> Self {
        let followed = project.edge_kinds().first().copied();
        Self {
            followed: followed.unwrap_or(DEFAULT_EDGE).into(),
            problems: Problems {
                settings: project.settings_problem.clone(),
                ..Default::default()
            },
            project,
            programs: BTreeMap::new(),
            collapsed: Collapsed::new(),
            selected: None,
            focus: false,
        }
    }

    /// The nodes as the followed kind connects them.
    pub fn graph(&self) -> Graph<'_> {
        Graph::new(&self.project, &self.followed)
    }

    pub fn selected(&self) -> Option<&Node> {
        self.project.get(self.selected.as_deref()?)
    }

    pub fn is_selected(&self, node: &Node) -> bool {
        self.selected.as_ref() == Some(&node.id)
    }

    /// What a node's program is doing. Without Rex, nobody knows.
    pub fn doing(&self, node: &Node) -> Option<&Doing> {
        self.programs
            .get(&node.id)
            .filter(|_| self.problems.offline.is_none())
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
    /// Worst first.
    pub fn all(&self) -> Vec<&str> {
        let unopened = self.unopened.iter().map(|unopened| &unopened.problem);
        [&self.files, &self.offline]
            .into_iter()
            .flatten()
            .chain(unopened)
            .chain(&self.not_created)
            .chain(&self.settings)
            .map(String::as_str)
            .collect()
    }
}
