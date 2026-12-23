use crate::{
    Kind, Node,
    files::{lock, write},
};
use anyhow::{Context, Result, bail, ensure};
use std::{
    fs, iter,
    path::{Path, PathBuf},
};

/// A folder of nodes.
#[derive(Clone, Debug)]
pub struct Project {
    pub folder: PathBuf,
    /// The root first, then by `order` and title, so siblings are in the order shown.
    pub nodes: Vec<Node>,
}

#[derive(Clone, Debug)]
pub struct NewNode {
    pub kind: Kind,
    pub title: String,
    /// The root when empty.
    pub parent: Option<String>,
    pub body: String,
}

impl Project {
    pub fn load(folder: &Path) -> Result<Self> {
        let folder = folder
            .canonicalize()
            .with_context(|| format!("{} can't be opened", folder.display()))?;
        let nodes = node_files(&folder)?
            .iter()
            .map(|path| read(path))
            .collect::<Result<_>>()?;
        let project = Self {
            folder,
            nodes: in_order(nodes),
        };
        project.check()?;
        Ok(project)
    }

    /// Adds a node and returns its ID. Safe while the app and other tools use the same project.
    pub fn create(folder: &Path, new: NewNode) -> Result<String> {
        let _lock = lock(folder)?;
        let project = Self::load(folder)?;
        let node = project.plan(new)?;
        let path = Self::nodes_folder(&project.folder).join(format!("{}.md", node.id));
        write(&path, &node.to_text()?)?;
        Ok(node.id)
    }

    pub fn nodes_folder(folder: &Path) -> PathBuf {
        folder.join("nodes")
    }

    pub fn root(&self) -> &Node {
        &self.nodes[0]
    }

    pub fn get(&self, id: &str) -> Option<&Node> {
        self.nodes.iter().find(|n| n.id == id)
    }

    pub fn children<'a>(&'a self, id: &'a str) -> impl Iterator<Item = &'a Node> {
        self.nodes
            .iter()
            .filter(move |n| n.parent.as_deref() == Some(id))
    }

    /// Everything inside a node, at any depth.
    pub fn inside<'a>(&'a self, id: &'a str) -> Vec<&'a Node> {
        self.children(id)
            .flat_map(|n| iter::once(n).chain(self.inside(&n.id)))
            .collect()
    }

    /// The nodes a node is in, from its parent up to the root.
    pub fn ancestors<'a>(&'a self, node: &'a Node) -> impl Iterator<Item = &'a Node> {
        iter::successors(self.parent(node), |n| self.parent(n))
    }

    fn parent(&self, node: &Node) -> Option<&Node> {
        self.get(node.parent.as_deref()?)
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

    /// One root, every parent exists, and no loops.
    fn check(&self) -> Result<()> {
        let roots = self.nodes.iter().filter(|n| n.parent.is_none()).count();
        ensure!(
            roots == 1,
            "a project needs exactly one node without a parent, and this one has {roots}"
        );
        self.nodes.iter().try_for_each(|n| self.check_parent(n))?;
        self.nodes.iter().try_for_each(|n| self.check_loop(n))
    }

    fn check_parent(&self, node: &Node) -> Result<()> {
        match &node.parent {
            Some(id) if self.get(id).is_none() => {
                bail!("{}.md: there is no node \"{id}\"", node.id)
            }
            _ => Ok(()),
        }
    }

    /// Above a node there are fewer nodes than there are in all, unless they go round in a loop.
    fn check_loop(&self, node: &Node) -> Result<()> {
        let count = self.nodes.len();
        ensure!(
            self.ancestors(node).take(count).count() < count,
            "{}.md: \"{}\" is inside itself",
            node.id,
            node.title
        );
        Ok(())
    }

    /// The node that a request asks for: last among its siblings, in the folder of its parent.
    fn plan(&self, new: NewNode) -> Result<Node> {
        let title = new.title.trim();
        ensure!(!title.is_empty(), "a node needs a title");
        ensure!(!title.contains('\n'), "a title is one line");
        let parent = match &new.parent {
            Some(id) => self
                .get(id)
                .with_context(|| format!("there is no node \"{id}\""))?,
            None => self.root(),
        };
        let last = self.children(&parent.id).map(|n| n.order).max();
        Ok(Node {
            id: self.free_id(title)?,
            kind: new.kind,
            title: title.into(),
            parent: Some(parent.id.clone()),
            dir: parent.dir.clone(),
            order: last.unwrap_or(0) + 1,
            summary: None,
            version: 1,
            edges: vec![],
            body: new.body,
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
    let node = fs::read_to_string(path)
        .map_err(Into::into)
        .and_then(|text| Node::parse(&text))
        .with_context(|| path.display().to_string())?;
    ensure!(
        path.file_stem().is_some_and(|name| *name == *node.id),
        "{}: the file must be named after its id, \"{}\"",
        path.display(),
        node.id
    );
    Ok(node)
}

fn in_order(mut nodes: Vec<Node>) -> Vec<Node> {
    nodes.sort_by_cached_key(|n| (n.parent.is_some(), n.order, n.title.clone()));
    nodes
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
    use std::collections::HashSet;

    fn sample(files: &[(&str, &str)]) -> tempfile::TempDir {
        let folder = tempfile::tempdir().unwrap();
        fs::create_dir(folder.path().join("nodes")).unwrap();
        for (id, rest) in files {
            let text =
                format!("+++\nid = \"{id}\"\nkind = \"note\"\ntitle = \"{id}\"\n{rest}+++\n");
            fs::write(folder.path().join(format!("nodes/{id}.md")), text).unwrap();
        }
        folder
    }

    fn new(title: &str, parent: Option<&str>) -> NewNode {
        NewNode {
            kind: Kind::Note,
            title: title.into(),
            parent: parent.map(Into::into),
            body: "Text".into(),
        }
    }

    #[test]
    fn siblings_come_in_order() {
        let folder = sample(&[
            ("root", ""),
            ("b", "parent = \"root\"\norder = 1\n"),
            ("a", "parent = \"root\"\norder = 2\n"),
        ]);
        let project = Project::load(folder.path()).unwrap();
        let ids: Vec<_> = project.children("root").map(|n| &n.id[..]).collect();
        assert_eq!(ids, ["b", "a"]);
    }

    #[test]
    fn a_created_node_is_saved_under_its_parent() {
        let folder = sample(&[("root", "dir = \"~/shop\"\n"), ("a", "parent = \"root\"\n")]);
        let id = Project::create(folder.path(), new("Payments", Some("a"))).unwrap();
        let project = Project::load(folder.path()).unwrap();
        let node = project.get(&id).unwrap();
        assert_eq!(node.parent.as_deref(), Some("a"));
        assert_eq!((&node.title[..], &node.body[..]), ("Payments", "Text"));
        assert!(Project::create(folder.path(), new("X", Some("nobody"))).is_err());
        assert!(Project::create(folder.path(), new("  ", None)).is_err());
    }

    #[test]
    fn many_writers_lose_nothing() {
        let folder = sample(&[("root", "")]);
        std::thread::scope(|s| {
            for n in 0..8 {
                let path = folder.path();
                s.spawn(move || {
                    for m in 0..5 {
                        Project::create(path, new(&format!("{n}-{m}"), None)).unwrap();
                    }
                });
            }
        });
        let project = Project::load(folder.path()).unwrap();
        assert_eq!(project.nodes.len(), 41);
        let orders: HashSet<_> = project.children("root").map(|n| n.order).collect();
        assert_eq!(orders.len(), 40);
    }

    #[test]
    fn broken_projects_say_why() {
        for (files, reason) in [
            (
                vec![("a", "parent = \"b\"\n"), ("root", "")],
                "no node \"b\"",
            ),
            (
                vec![
                    ("root", ""),
                    ("a", "parent = \"b\"\n"),
                    ("b", "parent = \"a\"\n"),
                ],
                "inside itself",
            ),
            (vec![("a", ""), ("b", "")], "this one has 2"),
        ] {
            let folder = sample(&files);
            let error = format!("{:#}", Project::load(folder.path()).unwrap_err());
            assert!(error.contains(reason), "{error}");
        }
    }
}
