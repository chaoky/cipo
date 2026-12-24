use crate::{
    Edge, Node, Refusal, Settings,
    entry::Place,
    files::teia_folder,
    mistake::{in_file, unreadable},
    store::lock_for_reading,
};
use anyhow::{Context, Result};
use std::{
    cmp::Reverse,
    collections::{BTreeMap, HashMap},
    fs,
    io::ErrorKind,
    path::{Path, PathBuf},
};

/// The kind of edge for when nobody has chosen one. Only a name: it has no rules of its own.
pub const DEFAULT_EDGE: &str = "branches";

/// A folder of nodes.
#[derive(Clone, Debug)]
pub struct Project {
    pub folder: PathBuf,
    pub settings: Settings,
    /// Why the settings are the defaults, when their file can't be used.
    pub settings_problem: Option<String>,
    /// By title.
    pub nodes: Vec<Node>,
    /// The nodes whose file can't be used. Nobody knows what's in it, so teia never changes it.
    pub broken: Vec<Flaw>,
}

/// Something wrong in a file.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Flaw {
    pub place: Place,
    /// For the user, and with the file's name.
    pub reason: String,
}

/// Why an edge can't be followed.
enum Loose {
    Missing,
    /// The file of the node it leads to can't be used.
    Broken,
    Itself,
    Twice,
}

/// Files as they were read.
pub struct Texts {
    /// By the ID of their node.
    pub nodes: HashMap<String, String>,
    pub settings: Option<String>,
}

impl Project {
    pub fn load(folder: &Path) -> Result<Self> {
        let _lock = lock_for_reading(folder)?;
        Self::read(folder)
    }

    /// Only while holding the lock.
    pub(crate) fn read(folder: &Path) -> Result<Self> {
        Self::read_with_texts(folder).map(|(project, _)| project)
    }

    /// Also gives the exact text of each file.
    pub(crate) fn read_with_texts(folder: &Path) -> Result<(Self, Texts)> {
        let folder = folder
            .canonicalize()
            .with_context(|| format!("{} can't be opened", folder.display()))?;
        let files = node_files(&folder)?;
        let files: Vec<_> = files.iter().filter_map(|path| read(path)).collect();
        let broken = files.iter().filter_map(|file| file.as_ref().err());
        let broken = broken.cloned().collect();
        let files: Vec<_> = files.into_iter().flatten().collect();
        let texts = files
            .iter()
            .map(|(node, text)| (node.id.clone(), text.clone()));
        let texts = texts.collect();
        let nodes = files.into_iter().map(|(node, _)| node).collect();
        let (settings, text, settings_problem) = match Settings::load(&folder) {
            Ok((settings, text)) => (settings, text, None),
            Err(error) => (Settings::default(), None, Some(format!("{error:#}"))),
        };
        let texts = Texts {
            nodes: texts,
            settings: text,
        };
        let project = Self {
            folder,
            settings,
            settings_problem,
            nodes: vec![],
            broken,
        };
        Ok((project.with_nodes(nodes), texts))
    }

    /// The same project with these nodes.
    pub(crate) fn with_nodes(&self, mut nodes: Vec<Node>) -> Self {
        nodes.sort_by_cached_key(|node| (node.title.clone(), node.id.clone()));
        Self {
            nodes,
            ..self.clone()
        }
    }

    /// For the window: nodes whose file has just broken stay as they were. The rules never see them.
    pub fn keep_last_good(self, before: &Self) -> Self {
        let is_lost = |node: &&Node| self.flaw(&node.id).is_some() && self.get(&node.id).is_none();
        let kept: Vec<_> = before.nodes.iter().filter(is_lost).cloned().collect();
        if kept.is_empty() {
            return self;
        }
        self.with_nodes(self.nodes.iter().cloned().chain(kept).collect())
    }

    /// The folders whose files make up a project.
    pub fn folders(folder: &Path) -> [PathBuf; 2] {
        [teia_folder(folder), Self::nodes_folder(folder)]
    }

    pub fn nodes_folder(folder: &Path) -> PathBuf {
        teia_folder(folder).join("nodes")
    }

    pub fn get(&self, id: &str) -> Option<&Node> {
        self.nodes.iter().find(|n| n.id == id)
    }

    /// Why a node's file can't be used.
    pub fn flaw(&self, id: &str) -> Option<&Flaw> {
        let mut broken = self.broken.iter();
        broken.find(|flaw| flaw.place.id() == Some(id))
    }

    /// Whether the node is there, even if its file can't be used.
    pub fn has(&self, id: &str) -> bool {
        self.get(id).is_some() || self.flaw(id).is_some()
    }

    /// The node, if its file can be used now.
    pub fn find(&self, id: &str) -> Result<&Node, Refusal> {
        match self.flaw(id) {
            Some(flaw) => Err(Refusal::Broken(flaw.reason.clone())),
            None => self.get(id).ok_or_else(|| Refusal::NoNode(id.into())),
        }
    }

    /// The name of its folder.
    pub fn name(&self) -> String {
        let name = self.folder.file_name().unwrap_or_default();
        name.to_string_lossy().into_owned()
    }

    /// Every kind of edge in use, the most used first.
    pub fn edge_kinds(&self) -> Vec<&str> {
        let mut counts = BTreeMap::<_, usize>::new();
        for edge in self.nodes.iter().flat_map(|node| &node.edges) {
            *counts.entry(&edge.kind[..]).or_default() += 1;
        }
        let mut kinds: Vec<_> = counts.into_iter().collect();
        kinds.sort_by_key(|(_, count)| Reverse(*count));
        kinds.into_iter().map(|(kind, _)| kind).collect()
    }

    /// The edges that lead to a node, with the nodes they come from.
    pub fn incoming<'a>(&'a self, id: &'a str) -> impl Iterator<Item = (&'a Node, &'a Edge)> {
        self.nodes
            .iter()
            .filter(move |node| node.id != id)
            .flat_map(move |node| {
                let edges = node.edges.iter().enumerate();
                edges
                    .filter(move |(at, edge)| edge.to == id && !node.edges[..*at].contains(edge))
                    .map(move |(_, edge)| (node, edge))
            })
    }

    /// A node's edges, without the loose ones.
    pub fn edges_of<'a>(&'a self, node: &'a Node) -> impl Iterator<Item = &'a Edge> {
        let edges = node.edges.iter().enumerate();
        edges
            .filter(|(at, _)| self.loose(node, *at).is_none())
            .map(|(_, edge)| edge)
    }

    /// Every edge that's only in its file, with the node it's from. A merge can leave one behind.
    pub(crate) fn loose_edges(&self) -> impl Iterator<Item = (&Node, &Edge)> {
        self.with_loose().map(|(node, edge, _)| (node, edge))
    }

    /// Everything that's wrong in the nodes' files.
    pub fn mistakes(&self) -> Vec<Flaw> {
        let loose = self
            .with_loose()
            .filter(|(node, ..)| self.flaw(&node.id).is_none())
            .filter_map(|(node, edge, why)| {
                let (id, Edge { to, kind }) = (&node.id, edge);
                let reason = match why {
                    // The file it leads to is told about already.
                    Loose::Broken => return None,
                    Loose::Missing => format!("{id}.md: there is no node \"{to}\""),
                    Loose::Itself => format!("{id}.md: an edge can't lead to its own node"),
                    Loose::Twice => format!("{id}.md: \"{kind}\" leads to \"{to}\" twice"),
                };
                let place = Place::Node(id.clone());
                Some(Flaw { place, reason })
            });
        self.broken.iter().cloned().chain(loose).collect()
    }

    fn with_loose(&self) -> impl Iterator<Item = (&Node, &Edge, Loose)> {
        self.nodes.iter().flat_map(move |node| {
            let edges = node.edges.iter().enumerate();
            edges.filter_map(move |(at, edge)| Some((node, edge, self.loose(node, at)?)))
        })
    }

    /// Why the edge in this place of a node's file can't be followed, if it can't.
    fn loose(&self, node: &Node, at: usize) -> Option<Loose> {
        let edge = &node.edges[at];
        match () {
            () if edge.to == node.id => Some(Loose::Itself),
            () if node.edges[..at].contains(edge) => Some(Loose::Twice),
            () if self.get(&edge.to).is_some() => None,
            () if self.flaw(&edge.to).is_some() => Some(Loose::Broken),
            () => Some(Loose::Missing),
        }
    }

    /// Where a node's program runs: its own `dir`, or the project's folder.
    pub fn dir_of(&self, node: &Node) -> PathBuf {
        let dir = node.dir.as_deref().unwrap_or(".");
        match dir.strip_prefix('~') {
            Some(rest) if rest.is_empty() || rest.starts_with('/') => {
                let home = std::env::home_dir().unwrap_or_default();
                home.join(rest.trim_start_matches('/'))
            }
            // Without the `.`, which a shell would show in its prompt.
            _ => self.folder.join(dir).components().collect(),
        }
    }
}

fn node_files(project: &Path) -> Result<Vec<PathBuf>> {
    let entries = fs::read_dir(Project::nodes_folder(project))
        .with_context(|| format!("{} isn't a teia project", project.display()))?;
    let paths = entries
        .map(|entry| Ok(entry?.path()))
        .collect::<Result<Vec<_>>>()?;
    let mut files: Vec<_> = paths.into_iter().filter(|p| is_node_file(p)).collect();
    files.sort();
    Ok(files)
}

fn is_node_file(path: &Path) -> bool {
    // Hidden files are half-written ones, from here or an editor.
    let hidden = path
        .file_name()
        .is_some_and(|n| n.to_string_lossy().starts_with('.'));
    !hidden && path.extension().is_some_and(|e| e == "md")
}

/// `None` if somebody has taken it away since the folder was listed.
fn read(path: &Path) -> Option<Result<(Node, String), Flaw>> {
    let node = path.file_stem().unwrap_or_default().to_string_lossy();
    let text = match fs::read_to_string(path) {
        Err(error) if error.kind() == ErrorKind::NotFound && !path.is_symlink() => return None,
        text => text.map_err(unreadable),
    };
    let read = text.and_then(|text| {
        path.to_str().context("not a usable name")?;
        Ok((Node::parse(&node, &text)?, text))
    });
    Some(read.map_err(|error| Flaw {
        reason: in_file(path, &error).to_string(),
        place: Place::Node(node.into_owned()),
    }))
}

#[cfg(test)]
pub mod tests {
    use super::*;

    /// Notes, each with the edges it has: "a needs, b needs".
    pub fn sample(files: &[(&str, &str)]) -> tempfile::TempDir {
        let folder = tempfile::tempdir().unwrap();
        fs::create_dir_all(folder.path().join(".teia/nodes")).unwrap();
        for (id, edges) in files {
            let edges: String = edges
                .split(", ")
                .filter_map(|edge| edge.split_once(' '))
                .map(|(to, kind)| format!("{{ to = \"{to}\", kind = \"{kind}\" }}, "))
                .collect();
            let text = format!("+++\nkind = \"note\"\ntitle = \"{id}\"\nedges = [{edges}]\n+++\n");
            fs::write(folder.path().join(format!(".teia/nodes/{id}.md")), text).unwrap();
        }
        folder
    }

    #[test]
    fn the_most_used_kind_comes_first() {
        let folder = sample(&[("a", "b needs, b groups, c needs"), ("b", ""), ("c", "")]);
        let project = Project::load(folder.path()).unwrap();
        assert_eq!(project.edge_kinds(), ["needs", "groups"]);
    }

    #[test]
    fn edges_that_lead_nowhere_say_why() {
        for (edges, reason) in [
            ("x needs", "a.md: there is no node \"x\""),
            ("a needs", "a.md: an edge can't lead to its own node"),
            ("b needs, b needs", "a.md: \"needs\" leads to \"b\" twice"),
        ] {
            let folder = sample(&[("a", edges), ("b", "")]);
            let project = Project::load(folder.path()).unwrap();
            let place = Place::Node("a".into());
            let reason = reason.to_owned();
            assert_eq!(project.mistakes(), [Flaw { place, reason }]);
            let sound = project.edges_of(project.get("a").unwrap()).count();
            assert_eq!(sound, project.incoming("b").count());
            assert_eq!(sound, usize::from(edges.starts_with('b')));
        }
    }

    #[test]
    fn a_nodes_folder_is_written_as_a_shell_would_show_it() {
        let folder = sample(&[("a", "")]);
        let project = Project::load(folder.path()).unwrap();
        let mut node = project.get("a").unwrap().clone();
        let here = &project.folder;
        for (dir, at) in [
            (None, here.clone()),
            (Some("."), here.clone()),
            (Some("./web/"), here.join("web")),
            (Some("../other"), here.join("../other")),
            (Some("/srv"), "/srv".into()),
        ] {
            node.dir = dir.map(Into::into);
            assert_eq!(project.dir_of(&node).as_os_str(), at.as_os_str());
        }
    }

    #[test]
    fn nodes_can_go_round_in_a_loop_or_have_several_sources() {
        let folder = sample(&[
            ("a", "b needs"),
            ("b", "a needs, c needs"),
            ("c", "b needs"),
        ]);
        let project = Project::load(folder.path()).unwrap();
        assert_eq!(project.incoming("b").count(), 2);
    }
}
