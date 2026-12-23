use crate::programs::Doing;
use std::collections::BTreeMap;
use teia_core::{Kind, Node, Project, layout::Collapsed};

/// Everything the window depends on.
pub struct Model {
    pub project: Project,
    pub problems: Problems,
    /// The nodes that have a program, as Rex last told.
    pub programs: BTreeMap<String, Doing>,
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
    /// The last thing the user asked for didn't work.
    pub failed: Option<String>,
}

impl Model {
    pub fn new(project: Project) -> Self {
        Self {
            project,
            problems: Problems::default(),
            programs: BTreeMap::new(),
            collapsed: Collapsed::new(),
            selected: None,
            focus: false,
        }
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

    pub fn needs_you(&self, node: &Node) -> bool {
        matches!(self.doing(node), Some(Doing::NeedsYou(_)))
    }

    /// An agent with a summary shows that instead, until it runs again.
    pub fn has_terminal(&self, node: &Node) -> bool {
        match node.kind {
            Kind::Note => false,
            Kind::Terminal => true,
            Kind::Agent => node.summary.is_none() || self.programs.contains_key(&node.id),
        }
    }
}

impl Problems {
    /// The one to show, worst first.
    pub fn worst(&self) -> Option<&str> {
        [&self.files, &self.offline, &self.failed]
            .into_iter()
            .find_map(Option::as_deref)
    }
}
