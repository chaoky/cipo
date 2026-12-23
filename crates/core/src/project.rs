use crate::{Kind, Node};
use anyhow::{Context, Result, bail, ensure};
use std::{
    collections::HashSet,
    fs::{self, File},
    io::Write,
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
    pub fn nodes_folder(folder: &Path) -> PathBuf {
        folder.join("nodes")
    }

    pub fn load(folder: &Path) -> Result<Self> {
        let folder = folder
            .canonicalize()
            .with_context(|| format!("{} can't be opened", folder.display()))?;
        let files = Self::nodes_folder(&folder);
        let mut nodes = vec![];
        for entry in fs::read_dir(&files)
            .with_context(|| format!("{} isn't a teia project", folder.display()))?
        {
            let path = entry?.path();
            // Hidden files are half-written ones, from here or an editor.
            let hidden = path
                .file_name()
                .is_some_and(|n| n.to_string_lossy().starts_with('.'));
            if hidden || path.extension().is_none_or(|e| e != "md") {
                continue;
            }
            let node = fs::read_to_string(&path)
                .map_err(Into::into)
                .and_then(|text| Node::parse(&text))
                .with_context(|| path.display().to_string())?;
            ensure!(
                path.file_stem().is_some_and(|name| *name == *node.id),
                "{}: the file must be named after its id, \"{}\"",
                path.display(),
                node.id
            );
            nodes.push(node);
        }
        nodes.sort_by(|a, b| {
            let key = |n: &Node| (n.parent.is_some(), n.order, n.title.clone());
            key(a).cmp(&key(b))
        });
        let project = Self { folder, nodes };
        project.check()?;
        Ok(project)
    }

    /// One root, every parent exists, and no loops.
    fn check(&self) -> Result<()> {
        let roots = self.nodes.iter().filter(|n| n.parent.is_none()).count();
        ensure!(
            roots == 1,
            "a project needs exactly one node without a parent, and this one has {roots}"
        );
        for node in &self.nodes {
            let mut seen = HashSet::from([node.id.as_str()]);
            let mut at = node;
            while let Some(parent) = &at.parent {
                at = self
                    .get(parent)
                    .with_context(|| format!("{}.md: there is no node \"{parent}\"", at.id))?;
                if !seen.insert(&at.id) {
                    bail!("{}.md: \"{}\" is inside itself", node.id, node.title);
                }
            }
        }
        Ok(())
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
            .flat_map(|n| std::iter::once(n).chain(self.inside(&n.id)))
            .collect()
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

    /// Adds a node and returns its ID. Safe while the app and other tools use the same project.
    pub fn create(folder: &Path, new: NewNode) -> Result<String> {
        let title = new.title.trim();
        ensure!(!title.is_empty(), "a node needs a title");
        ensure!(!title.contains('\n'), "a title is one line");
        let _lock = lock(folder)?;
        let project = Self::load(folder)?;
        let parent = match new.parent {
            Some(id) => project
                .get(&id)
                .with_context(|| format!("there is no node \"{id}\""))?,
            None => project.root(),
        };
        let id = (0u32..)
            .map(|n| fresh_id(title, n))
            .find(|id| project.get(id).is_none())
            .context("no free ID")?;
        let node = Node {
            id: id.clone(),
            kind: new.kind,
            title: title.into(),
            parent: Some(parent.id.clone()),
            dir: parent.dir.clone(),
            order: project
                .children(&parent.id)
                .map(|n| n.order)
                .max()
                .unwrap_or(0)
                + 1,
            summary: None,
            version: 1,
            edges: vec![],
            body: new.body,
        };
        write(
            &Self::nodes_folder(&project.folder).join(format!("{id}.md")),
            &node.to_text()?,
        )?;
        Ok(id)
    }
}

/// Four hex digits that no other computer is likely to pick for the same project.
fn fresh_id(title: &str, attempt: u32) -> String {
    use std::hash::{BuildHasher, Hasher, RandomState};
    let mut hash = RandomState::new().build_hasher();
    hash.write(title.as_bytes());
    hash.write_u32(attempt);
    format!("{:04x}", hash.finish() as u16)
}

pub(crate) fn local_folder(folder: &Path) -> Result<PathBuf> {
    let local = folder.join(".local");
    fs::create_dir_all(&local)?;
    // The folder keeps itself out of git, whatever the project's own rules say.
    let ignore = local.join(".gitignore");
    if !ignore.exists() {
        fs::write(ignore, "*\n")?;
    }
    Ok(local)
}

/// Held while changing the project's files. Released when dropped.
pub(crate) fn lock(folder: &Path) -> Result<File> {
    let file = File::create(local_folder(folder)?.join("lock"))?;
    file.lock()?;
    Ok(file)
}

/// Replaces a file in one step, so nobody reads half of it.
pub(crate) fn write(path: &Path, text: &str) -> Result<()> {
    let folder = path.parent().context("no folder")?;
    let mut file = tempfile::Builder::new()
        .prefix(".new-")
        .tempfile_in(folder)?;
    file.write_all(text.as_bytes())?;
    file.as_file().sync_all()?;
    #[cfg(unix)]
    {
        // Temporary files are private. These are ordinary ones.
        use std::os::unix::fs::PermissionsExt;
        file.as_file()
            .set_permissions(fs::Permissions::from_mode(0o644))?;
    }
    file.persist(path)?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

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
