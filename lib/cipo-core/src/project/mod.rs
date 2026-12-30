//! A project as read from its files: its nodes, and their headers with the user's comments.

pub(crate) mod comments;
pub(crate) mod header;
pub(crate) mod node;

use crate::{
    Edge, Node, Refusal, Settings, files::cipo_folder, files::map_has_started, fs,
    store::lock_for_reading, toml_errors::in_file, toml_errors::unreadable, undo::entry::ARCHIVE,
    undo::entry::ChangeableFile, undo::entry::NODES, undo::entry::NodeFolder,
};
use anyhow::{Context, Result};
use std::{
    cmp::Reverse,
    collections::{BTreeMap, HashMap},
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
    /// The nodes in the archive, by title. No ID is in both.
    pub archived: Vec<Node>,
    /// The nodes whose file can't be used. Nobody knows what's in it, so Cipó never changes it.
    pub broken: Vec<FileProblem>,
}

/// Something wrong in a file.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct FileProblem {
    pub place: ChangeableFile,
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
pub(crate) struct Texts {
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
        let folder = fs::canonicalize(folder)
            .with_context(|| format!("{} can't be opened", folder.display()))?;
        let files = node_files(&folder)?;
        let files: Vec<_> = files
            .iter()
            .filter_map(|(place, path)| twin(place, &files).map(Err).or_else(|| read(place, path)))
            .collect();
        let broken = files.iter().filter_map(|file| file.as_ref().err());
        let broken = broken.cloned().collect();
        let files = files.into_iter().flatten();
        let (nodes, texts): (Vec<_>, _) = files
            .map(|(shelf, node, text)| ((shelf, node.clone()), (node.id, text)))
            .unzip();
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
            archived: vec![],
            broken,
        };
        Ok((project.with_nodes(nodes), texts))
    }

    /// The same project with these nodes.
    pub(crate) fn with_nodes(&self, mut nodes: Vec<(NodeFolder, Node)>) -> Self {
        nodes.sort_by_cached_key(|(_, node)| (node.title.clone(), node.id.clone()));
        let (nodes, archived): (Vec<_>, Vec<_>) = nodes
            .into_iter()
            .partition(|(shelf, _)| *shelf == NodeFolder::Nodes);
        let without_shelf = |nodes: Vec<_>| nodes.into_iter().map(|(_, node)| node).collect();
        Self {
            nodes: without_shelf(nodes),
            archived: without_shelf(archived),
            folder: self.folder.clone(),
            settings: self.settings.clone(),
            settings_problem: self.settings_problem.clone(),
            broken: self.broken.clone(),
        }
    }

    /// Every node with where it is, the archived ones last.
    pub(crate) fn shelved(&self) -> impl Iterator<Item = (NodeFolder, &Node)> {
        let nodes = self.nodes.iter().map(|node| (NodeFolder::Nodes, node));
        nodes.chain(self.archived.iter().map(|node| (NodeFolder::Archive, node)))
    }

    /// Every node, the archived ones last.
    pub fn all(&self) -> impl Iterator<Item = &Node> {
        self.shelved().map(|(_, node)| node)
    }

    /// For the window: nodes whose file has just broken stay as they were. The rules never see them.
    pub fn keep_last_good(self, before: &Self) -> Self {
        let is_lost = |(shelf, node): &(NodeFolder, &Node)| {
            self.flaw_at(&shelf.place(&node.id)).is_some() && self.node(&node.id).is_none()
        };
        let mut kept = before.shelved().filter(is_lost).peekable();
        if kept.peek().is_none() {
            return self;
        }
        let nodes = self.shelved().chain(kept);
        self.with_nodes(nodes.map(|(shelf, node)| (shelf, node.clone())).collect())
    }

    pub(crate) fn nodes_folder(folder: &Path) -> PathBuf {
        cipo_folder(folder).join("nodes")
    }

    /// A node that isn't archived.
    pub fn get(&self, id: &str) -> Option<&Node> {
        self.nodes.iter().find(|n| n.id == id)
    }

    pub fn archived(&self, id: &str) -> Option<&Node> {
        self.archived.iter().find(|n| n.id == id)
    }

    /// Archived or not.
    pub fn node(&self, id: &str) -> Option<&Node> {
        self.get(id).or_else(|| self.archived(id))
    }

    /// Where the node is, if its file could be used.
    pub(crate) fn shelf_of(&self, id: &str) -> Option<NodeFolder> {
        let mut nodes = self.shelved();
        nodes
            .find(|(_, node)| node.id == id)
            .map(|(shelf, _)| shelf)
    }

    /// Why a node's file can't be used. One in the archive doesn't matter to a node that isn't.
    pub fn flaw(&self, id: &str) -> Option<&FileProblem> {
        let own = self.flaw_at(&NodeFolder::Nodes.place(id));
        let archived = || self.flaw_at(&NodeFolder::Archive.place(id));
        own.or_else(|| archived().filter(|_| self.get(id).is_none()))
    }

    pub(crate) fn flaw_at(&self, place: &ChangeableFile) -> Option<&FileProblem> {
        self.broken.iter().find(|flaw| flaw.place == *place)
    }

    /// Whether the node is there and not archived, even if its file can't be used.
    pub fn has(&self, id: &str) -> bool {
        self.get(id).is_some() || self.flaw_at(&NodeFolder::Nodes.place(id)).is_some()
    }

    /// The node, archived or not, if its file can be used now.
    pub fn find(&self, id: &str) -> Result<&Node, Refusal> {
        match self.flaw(id) {
            Some(flaw) => Err(Refusal::Broken(flaw.reason.clone())),
            None => self.node(id).ok_or_else(|| Refusal::NoNode(id.into())),
        }
    }

    /// A node and everything inside it, by one kind of edge. Archived nodes and the others are never inside each
    /// other, and one whose file can't be used is left out.
    pub fn with_inside<'a>(&'a self, node: &'a Node, kind: &str) -> Vec<&'a Node> {
        let shelf = self.shelf_of(&node.id);
        let own = self.shelved().filter(|(other, _)| Some(*other) == shelf);
        let usable = own.filter(|(_, node)| self.flaw(&node.id).is_none());
        // Each is taken out once it's reached.
        let mut left: HashMap<_, _> = usable.map(|(_, node)| (&node.id[..], node)).collect();
        left.remove(&node.id[..]);
        let mut reached = vec![node];
        let mut at = 0;
        while let Some(node) = reached.get(at) {
            let edges = node.edges.iter().filter(|edge| edge.kind == kind);
            let new: Vec<_> = edges.filter_map(|edge| left.remove(&edge.to[..])).collect();
            reached.extend(new);
            at += 1;
        }
        reached
    }

    /// The name of its folder.
    pub fn name(&self) -> String {
        let name = self.folder.file_name().unwrap_or_default();
        name.to_string_lossy().into_owned()
    }

    /// Every kind of edge in use, the most used first. Those that only archived nodes have come last.
    pub fn edge_kinds(&self) -> Vec<&str> {
        let mut counts = BTreeMap::<_, (usize, usize)>::new();
        for (shelf, node) in self.shelved() {
            for edge in &node.edges {
                let (used, archived) = counts.entry(&edge.kind[..]).or_default();
                *(if shelf == NodeFolder::Nodes {
                    used
                } else {
                    archived
                }) += 1;
            }
        }
        let mut kinds: Vec<_> = counts.into_iter().collect();
        kinds.sort_by_key(|(_, count)| Reverse(*count));
        kinds.into_iter().map(|(kind, _)| kind).collect()
    }

    /// The edges that lead to a node, with the nodes they come from. Those can be archived.
    pub fn incoming<'a>(&'a self, id: &'a str) -> impl Iterator<Item = (&'a Node, &'a Edge)> {
        self.all()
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

    /// Everything that's wrong in the nodes' files. An edge in the archive is in nobody's way.
    pub fn mistakes(&self) -> Vec<FileProblem> {
        let loose = self
            .with_loose()
            .filter(|(node, ..)| self.get(&node.id).is_some() && self.flaw(&node.id).is_none())
            .filter_map(|(node, edge, why)| {
                let (id, Edge { to, kind }) = (&node.id, edge);
                let reason = match why {
                    // The file it leads to is told about already.
                    Loose::Broken => return None,
                    Loose::Missing => format!("{id}.md: there is no node \"{to}\""),
                    Loose::Itself => format!("{id}.md: an edge can't lead to its own node"),
                    Loose::Twice => format!("{id}.md: \"{kind}\" leads to \"{to}\" twice"),
                };
                let place = ChangeableFile::Node(id.clone());
                Some(FileProblem { place, reason })
            });
        self.broken.iter().cloned().chain(loose).collect()
    }

    fn with_loose(&self) -> impl Iterator<Item = (&Node, &Edge, Loose)> {
        self.all().flat_map(move |node| {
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
            () if self.node(&edge.to).is_some() => None,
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

/// Those in the archive come last. A project without that folder has archived nothing. A folder without
/// `.cipo` is a map that hasn't started: it has no nodes yet. One with `.cipo` but no `nodes` folder is
/// refused instead, because git may be halfway through a checkout, and an empty map would close every
/// terminal.
fn node_files(project: &Path) -> Result<Vec<(ChangeableFile, PathBuf)>> {
    if !map_has_started(project) {
        return Ok(vec![]);
    }
    let is_project = || format!("{} isn't a Cipó project", project.display());
    let nodes = files_in(project, NodeFolder::Nodes)
        .and_then(|files| files.context("no nodes"))
        .with_context(is_project)?;
    let archived = files_in(project, NodeFolder::Archive)?.unwrap_or_default();
    Ok([nodes, archived].concat())
}

/// `None` without the folder.
fn files_in(project: &Path, shelf: NodeFolder) -> Result<Option<Vec<(ChangeableFile, PathBuf)>>> {
    let folder = cipo_folder(project).join(shelf.folder());
    let entries = match fs::read_dir(&folder) {
        Err(error) if error.kind() == ErrorKind::NotFound => return Ok(None),
        entries => entries.with_context(|| folder.display().to_string())?,
    };
    let paths = entries
        .map(|entry| Ok(entry?.path()))
        .collect::<Result<Vec<_>>>()?;
    let mut files: Vec<_> = paths.into_iter().filter(|p| is_node_file(p)).collect();
    files.sort();
    let place = |file: PathBuf| {
        let id = file.file_stem().unwrap_or_default().to_string_lossy();
        (shelf.place(&id), file)
    };
    Ok(Some(files.into_iter().map(place).collect()))
}

fn is_node_file(path: &Path) -> bool {
    // Hidden files are half-written ones, from here or an editor.
    let hidden = path
        .file_name()
        .is_some_and(|n| n.to_string_lossy().starts_with('.'));
    !hidden && path.extension().is_some_and(|e| e == "md")
}

/// Git can bring a file back that's in the archive too. Then the archived one can't be used.
fn twin(place: &ChangeableFile, files: &[(ChangeableFile, PathBuf)]) -> Option<FileProblem> {
    let (NodeFolder::Archive, id) = place.node()? else {
        return None;
    };
    let twin = NodeFolder::Nodes.place(id);
    let has_twin = files.iter().any(|(place, _)| *place == twin);
    has_twin.then(|| FileProblem {
        reason: format!("{place}: this node is also in {NODES}"),
        place: place.clone(),
    })
}

/// `None` if somebody has taken it away since the folder was listed.
fn read(
    place: &ChangeableFile,
    path: &Path,
) -> Option<Result<(NodeFolder, Node, String), FileProblem>> {
    let text = match fs::read_to_string(path) {
        Err(error) if error.kind() == ErrorKind::NotFound && !fs::is_symlink(path) => return None,
        text => text.map_err(unreadable),
    };
    let read = text.and_then(|text| {
        path.to_str().context("not a usable name")?;
        let (shelf, id) = place.node().context("not a node")?;
        Ok((shelf, Node::parse(id, &text)?, text))
    });
    Some(read.map_err(|error| FileProblem {
        reason: match place {
            ChangeableFile::Archive(_) => format!("{ARCHIVE}{}", in_file(path, &error)),
            _ => in_file(path, &error).to_string(),
        },
        place: place.clone(),
    }))
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;

    /// Notes, each with the edges it has: "a needs, b needs".
    pub(crate) fn sample(files: &[(&str, &str)]) -> tempfile::TempDir {
        let folder = tempfile::tempdir().unwrap();
        fs::create_dir_all(folder.path().join(".cipo/nodes")).unwrap();
        for (id, edges) in files {
            let edges: String = edges
                .split(", ")
                .filter_map(|edge| edge.split_once(' '))
                .map(|(to, kind)| format!("{{ to = \"{to}\", kind = \"{kind}\" }}, "))
                .collect();
            let text = format!("+++\nkind = \"note\"\ntitle = \"{id}\"\nedges = [{edges}]\n+++\n");
            fs::write(folder.path().join(format!(".cipo/nodes/{id}.md")), text).unwrap();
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
            let place = ChangeableFile::Node("a".into());
            let reason = reason.to_owned();
            assert_eq!(project.mistakes(), [FileProblem { place, reason }]);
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
