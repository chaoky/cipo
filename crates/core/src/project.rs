use crate::{Edge, Node, Settings, files::teia_folder, mistake::in_file, store::lock_for_reading};
use anyhow::{Context, Result, ensure};
use std::{
    cmp::Reverse,
    collections::{BTreeMap, HashMap},
    ffi::OsStr,
    fs,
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
        let files = files.iter().map(|path| read(path));
        let files = files.collect::<Result<Vec<_>>>()?;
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
        };
        Ok((project.with_nodes(nodes)?, texts))
    }

    /// The same project with these nodes, if they fit together.
    pub(crate) fn with_nodes(&self, mut nodes: Vec<Node>) -> Result<Self> {
        nodes.sort_by_cached_key(|node| (node.title.clone(), node.id.clone()));
        let project = Self {
            nodes,
            ..self.clone()
        };
        project.check()?;
        Ok(project)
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
            .flat_map(|node| node.edges.iter().map(move |edge| (node, edge)))
            .filter(move |(_, edge)| edge.to == id)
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

    /// Every edge leads to another node, and none is there twice.
    fn check(&self) -> Result<()> {
        self.nodes
            .iter()
            .flat_map(|node| node.edges.iter().map(move |edge| (node, edge)))
            .try_for_each(|(node, edge)| self.check_edge(node, edge))
    }

    fn check_edge(&self, node: &Node, edge: &Edge) -> Result<()> {
        let (id, Edge { to, kind }) = (&node.id, edge);
        ensure!(self.get(to).is_some(), "{id}.md: there is no node \"{to}\"");
        ensure!(to != id, "{id}.md: an edge can't lead to its own node");
        let same = node.edges.iter().filter(|other| *other == edge).count();
        ensure!(same == 1, "{id}.md: \"{kind}\" leads to \"{to}\" twice");
        Ok(())
    }
}

fn node_files(project: &Path) -> Result<Vec<PathBuf>> {
    let entries = fs::read_dir(Project::nodes_folder(project))
        .with_context(|| format!("{} isn't a teia project", project.display()))?;
    let paths = entries
        .map(|entry| Ok(entry?.path()))
        .collect::<Result<Vec<_>>>()?;
    Ok(paths.into_iter().filter(|p| is_node_file(p)).collect())
}

fn is_node_file(path: &Path) -> bool {
    // Hidden files are half-written ones, from here or an editor.
    let hidden = path
        .file_name()
        .is_some_and(|n| n.to_string_lossy().starts_with('.'));
    !hidden && path.extension().is_some_and(|e| e == "md")
}

fn read(path: &Path) -> Result<(Node, String)> {
    let read = || -> Result<_> {
        let id = path.file_stem().and_then(OsStr::to_str);
        let text = fs::read_to_string(path)?;
        let node = Node::parse(id.context("not a usable name")?, &text)?;
        Ok((node, text))
    };
    read().map_err(|error| in_file(path, &error))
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
    fn broken_projects_say_why() {
        for (edges, reason) in [
            ("x needs", "a.md: there is no node \"x\""),
            ("a needs", "a.md: an edge can't lead to its own node"),
            ("b needs, b needs", "a.md: \"needs\" leads to \"b\" twice"),
        ] {
            let folder = sample(&[("a", edges), ("b", "")]);
            let error = format!("{:#}", Project::load(folder.path()).unwrap_err());
            assert!(error.contains(reason), "{error}");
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
