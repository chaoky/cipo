use crate::{
    Edge, Kind, Node, Settings,
    files::{lock, lock_for_reading, teia_folder, trash, write},
};
use anyhow::{Context, Result, ensure};
use std::{
    cmp::Reverse,
    collections::BTreeMap,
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

#[derive(Clone, Debug)]
pub struct NewNode {
    pub kind: Kind,
    pub title: String,
    /// For a note. An agent and a terminal start empty.
    pub text: String,
    /// A new edge that leads to it.
    pub from: Option<Source>,
}

/// Where an edge comes from, and its kind.
#[derive(Clone, Debug)]
pub struct Source {
    pub node: String,
    pub kind: String,
}

impl Project {
    pub fn load(folder: &Path) -> Result<Self> {
        let _lock = lock_for_reading(folder)?;
        Self::read(folder)
    }

    fn read(folder: &Path) -> Result<Self> {
        let folder = folder
            .canonicalize()
            .with_context(|| format!("{} can't be opened", folder.display()))?;
        let mut nodes = node_files(&folder)?
            .iter()
            .map(|path| read(path))
            .collect::<Result<Vec<_>>>()?;
        nodes.sort_by_cached_key(|node| (node.title.clone(), node.id.clone()));
        let (settings, settings_problem) = match Settings::load(&folder) {
            Ok(settings) => (settings, None),
            Err(error) => (Settings::default(), Some(format!("{error:#}"))),
        };
        let project = Self {
            folder,
            settings,
            settings_problem,
            nodes,
        };
        project.check()?;
        Ok(project)
    }

    /// Adds a node and returns its ID. Safe while the app and other tools use the same project.
    pub fn create(folder: &Path, new: NewNode) -> Result<String> {
        let _lock = lock(folder)?;
        let project = Self::read(folder)?;
        let from = match &new.from {
            Some(from) => Some((project.find(&from.node)?, project.edge_kind(&from.kind)?)),
            None => None,
        };
        let node = project.plan(new, from.as_ref().map(|(source, _)| *source))?;
        project.save(&node)?;
        if let Some((source, kind)) = from {
            let to = node.id.clone();
            project.save(&with_edge(source, Edge { to, kind }))?;
        }
        Ok(node.id)
    }

    /// Takes out a node and the edges that lead to it. Returns where its file is kept.
    pub fn delete(folder: &Path, id: &str) -> Result<PathBuf> {
        let _lock = lock(folder)?;
        let project = Self::read(folder)?;
        project.find(id)?;
        // The edges go first, so that none ever leads to a missing node.
        project
            .nodes
            .iter()
            .filter(|node| node.edges.iter().any(|edge| edge.to == id))
            .try_for_each(|node| project.save(&without_edges_to(node, id)))?;
        trash(folder, &project.file(id))
    }

    fn save(&self, node: &Node) -> Result<()> {
        write(&self.file(&node.id), &node.to_text()?)
    }

    fn file(&self, id: &str) -> PathBuf {
        Self::nodes_folder(&self.folder).join(format!("{id}.md"))
    }

    /// The folders whose files make up a project.
    pub fn folders(folder: &Path) -> [PathBuf; 2] {
        [teia_folder(folder), Self::nodes_folder(folder)]
    }

    pub fn nodes_folder(folder: &Path) -> PathBuf {
        teia_folder(folder).join("nodes")
    }

    /// Like `get`, with a reason when there is none.
    fn find(&self, id: &str) -> Result<&Node> {
        self.get(id)
            .with_context(|| format!("there is no node \"{id}\""))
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
            _ => self.folder.join(dir),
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

    /// Names that differ only in case are one kind.
    fn edge_kind(&self, name: &str) -> Result<String> {
        let name = one_line(name, "a kind of edge")?;
        let kinds = self.edge_kinds();
        let known = kinds
            .iter()
            .find(|kind| kind.to_lowercase() == name.to_lowercase());
        Ok(known.map_or(name, |kind| kind.to_string()))
    }

    /// The node that a request asks for, in the folder of the one it comes from.
    fn plan(&self, new: NewNode, source: Option<&Node>) -> Result<Node> {
        let title = one_line(&new.title, "a title")?;
        ensure!(
            new.kind == Kind::Note || new.text.trim().is_empty(),
            "only a note can be given a text. Agents and terminals start empty"
        );
        Ok(Node {
            id: self.free_id(&title)?,
            title,
            dir: source.and_then(|source| source.dir.clone()),
            kind: new.kind,
            version: 1,
            edges: vec![],
            body: new.text,
        })
    }

    fn free_id(&self, title: &str) -> Result<String> {
        (0..)
            .map(|attempt| random_id(title, attempt))
            .find(|id| self.get(id).is_none())
            .context("no free ID")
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

fn read(path: &Path) -> Result<Node> {
    let read = || {
        let id = path.file_stem().and_then(OsStr::to_str);
        Node::parse(id.context("not a usable name")?, &fs::read_to_string(path)?)
    };
    read().with_context(|| path.display().to_string())
}

fn with_edge(node: &Node, edge: Edge) -> Node {
    let mut node = node.clone();
    node.edges.push(edge);
    node.version += 1;
    node
}

fn without_edges_to(node: &Node, id: &str) -> Node {
    let mut node = node.clone();
    node.edges.retain(|edge| edge.to != id);
    node.version += 1;
    node
}

fn one_line(text: &str, what: &str) -> Result<String> {
    let text = text.trim();
    ensure!(!text.is_empty(), "{what} can't be empty");
    ensure!(!text.contains('\n'), "{what} is one line");
    Ok(text.into())
}

/// Four hex digits that no other computer is likely to pick for the same project.
fn random_id(title: &str, attempt: u32) -> String {
    use std::hash::{BuildHasher, RandomState};
    format!(
        "{:04x}",
        RandomState::new().hash_one((title, attempt)) as u16
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Notes, each with the edges it has: "a needs, b needs".
    fn sample(files: &[(&str, &str)]) -> tempfile::TempDir {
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
    fn a_mistake_in_the_settings_leaves_the_nodes_usable() {
        let folder = sample(&[("a", "")]);
        fs::write(folder.path().join(".teia/teia.toml"), "max = 3").unwrap();
        Project::create(folder.path(), new("b", None)).unwrap();
        let project = Project::load(folder.path()).unwrap();
        assert_eq!(project.nodes.len(), 2);
        assert_eq!(project.settings, Settings::default());
        let problem = project.settings_problem.unwrap();
        assert!(problem.contains("teia.toml: "), "{problem}");
    }

    fn new(title: &str, from: Option<(&str, &str)>) -> NewNode {
        NewNode {
            kind: Kind::Note,
            title: title.into(),
            text: "Text".into(),
            from: from.map(|(node, kind)| Source {
                node: node.into(),
                kind: kind.into(),
            }),
        }
    }

    #[test]
    fn a_created_node_gets_its_edge() {
        let folder = sample(&[("a", "b needs"), ("b", "")]);
        let create = |new| Project::create(folder.path(), new);
        let id = create(new("Payments", Some(("a", "Needs")))).unwrap();
        create(new("Alone", None)).unwrap();
        let project = Project::load(folder.path()).unwrap();
        let node = project.get(&id).unwrap();
        assert_eq!((&node.title[..], &node.body[..]), ("Payments", "Text"));
        let a = project.get("a").unwrap();
        let last = a.edges.last().unwrap();
        assert_eq!((&last.to, &last.kind[..], a.version), (&id, "needs", 2));
        for wrong in [
            new("X", Some(("nobody", "needs"))),
            new("X", Some(("a", " "))),
            new("  ", None),
            NewNode {
                kind: Kind::Agent,
                ..new("An agent has no text yet", None)
            },
        ] {
            assert!(create(wrong).is_err());
        }
        assert_eq!(Project::load(folder.path()).unwrap().nodes.len(), 4);
    }

    #[test]
    fn a_deleted_node_takes_its_edges_along() {
        let folder = sample(&[
            ("a", "b needs, c needs, b groups"),
            ("b", "c needs"),
            ("c", ""),
        ]);
        let kept = Project::delete(folder.path(), "b").unwrap();
        assert!(fs::read_to_string(kept).unwrap().contains("needs"));
        let project = Project::load(folder.path()).unwrap();
        assert!(project.get("b").is_none());
        let a = project.get("a").unwrap();
        assert_eq!((a.edges.len(), &a.edges[0].to[..], a.version), (1, "c", 2));
        assert_eq!(project.get("c").unwrap().version, 1);
        assert!(Project::delete(folder.path(), "b").is_err());
    }

    #[test]
    fn the_most_used_kind_comes_first() {
        let folder = sample(&[("a", "b needs, b groups, c needs"), ("b", ""), ("c", "")]);
        let project = Project::load(folder.path()).unwrap();
        assert_eq!(project.edge_kinds(), ["needs", "groups"]);
    }

    #[test]
    fn a_reader_never_sees_half_a_change() {
        let folder = sample(&[("a", "")]);
        let path = folder.path();
        std::thread::scope(|s| {
            let writer = s.spawn(|| {
                for n in 0..20 {
                    Project::create(path, new(&n.to_string(), Some(("a", "needs")))).unwrap();
                }
            });
            while !writer.is_finished() {
                let project = Project::load(path).unwrap();
                let edges = project.get("a").unwrap().edges.len();
                assert!(edges == 0 || edges == project.nodes.len() - 1);
            }
        });
    }

    #[test]
    fn many_writers_lose_nothing() {
        let folder = sample(&[("a", "")]);
        std::thread::scope(|s| {
            for n in 0..8 {
                let path = folder.path();
                s.spawn(move || {
                    for m in 0..5 {
                        let title = format!("{n}-{m}");
                        Project::create(path, new(&title, Some(("a", "needs")))).unwrap();
                    }
                });
            }
        });
        let project = Project::load(folder.path()).unwrap();
        assert_eq!(project.nodes.len(), 41);
        assert_eq!(project.get("a").unwrap().edges.len(), 40);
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
