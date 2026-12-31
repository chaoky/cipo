//! The other projects of the made-up computer that the mock runs on, so that the sidebar has a section for each:
//! one that was opened here before, and one that only the folder scanned for maps holds. Every path is inside the
//! folder that holds the example: the root of the files in memory in a browser, and a temporary folder for `shot`.

use anyhow::Result;
use std::path::Path;

use std::path::PathBuf;

/// Where the made-up computer keeps its list of projects, as `$XDG_CONFIG_HOME/cipo` would.
pub fn projects_on_this_computer_file(root: &Path) -> PathBuf {
    root.join("home/mock/.config/cipo/projects-on-this-computer.toml")
}

/// The folder that the settings scan for maps. It holds both projects below.
fn folder_scanned_for_maps(root: &Path) -> PathBuf {
    root.join("code")
}

/// Opened before on this computer, as the example was.
fn recipe_site(root: &Path) -> PathBuf {
    root.join("code/recipe-site")
}

/// Only in the scanned folder, never opened.
fn home_move(root: &Path) -> PathBuf {
    root.join("code/home-move")
}

/// Each project's nodes, by ID: kind, title, edges and text.
type Nodes = &'static [(
    &'static str,
    &'static str,
    &'static str,
    &'static str,
    &'static str,
)];

const RECIPE_SITE_NODES: Nodes = &[
    (
        "launch",
        "note",
        "Launch plan",
        r#"edges = [{ to = "search", kind = "branches" }, { to = "photos", kind = "branches" }]"#,
        "- [x] Pick a domain\n- [ ] Search by ingredient\n- [ ] Photo uploads",
    ),
    ("search", "agent", "Search by ingredient", "", ""),
    ("photos", "agent", "Photo uploads", "", ""),
    ("server", "terminal", "Dev server", "", ""),
];

const HOME_MOVE_NODES: Nodes = &[
    (
        "boxes",
        "note",
        "Packing list",
        r#"edges = [{ to = "movers", kind = "branches" }]"#,
        "- [ ] Kitchen\n- [ ] Books",
    ),
    (
        "movers",
        "note",
        "Quotes from movers",
        "",
        "Three quotes by Friday.",
    ),
    (
        "internet",
        "note",
        "Move the internet",
        "",
        "Call on the 3rd.",
    ),
];

/// Writes both projects, and the list that knows the example and the recipe site and scans `code`.
pub fn write_projects_on_this_computer(root: &Path, example: &Path) -> Result<()> {
    write_project(&recipe_site(root), RECIPE_SITE_NODES)?;
    write_project(&home_move(root), HOME_MOVE_NODES)?;
    let list = cipo_core::ProjectsOnThisComputer::default()
        .with_opened_project(&recipe_site(root))
        .with_opened_project(example)
        .with_folder_scanned_for_maps(Some(folder_scanned_for_maps(root)));
    let file = projects_on_this_computer_file(root);
    cipo_core::update_projects_on_this_computer(&file, |_| list)?;
    Ok(())
}

fn write_project(folder: &Path, nodes: Nodes) -> Result<()> {
    for (id, kind, title, edges, text) in nodes {
        let header = format!("+++\nkind = \"{kind}\"\ntitle = \"{title}\"\n{edges}\n+++\n{text}\n");
        let path = folder.join(".cipo/nodes").join(format!("{id}.md"));
        write(&path, header.as_bytes())?;
    }
    Ok(())
}

fn write(path: &Path, bytes: &[u8]) -> Result<()> {
    let parent = path.parent().unwrap_or(path);
    #[cfg(unix)]
    {
        std::fs::create_dir_all(parent)?;
        std::fs::write(path, bytes)?;
    }
    #[cfg(not(unix))]
    {
        cipo_core::memory::create_dir_all(parent)?;
        cipo_core::memory::write(path, bytes)?;
    }
    Ok(())
}
