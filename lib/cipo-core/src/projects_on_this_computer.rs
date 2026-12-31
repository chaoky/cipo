//! The projects that this computer knows: each one that has been opened here, and each map inside the folder
//! that the settings name. The sidebar has a section for every one of them.
//!
//! The list is this computer's own, like the colours of the window, so it's never kept in a project, which a
//! team may share through git. The caller says where the file is: the window keeps it in the user's config
//! folder, and tests and the browser mock keep it elsewhere.
use crate::{
    files::{self, cipo_folder},
    fs,
    toml_errors::{in_file, read_toml, unreadable},
};
use anyhow::{Context, Result};
use serde::{Deserialize, Serialize};
use std::{
    collections::BTreeMap,
    io::ErrorKind,
    path::{Path, PathBuf},
};

/// The name of the file, in Cipó's own folder of the user's config folder.
pub const PROJECTS_ON_THIS_COMPUTER_FILE_NAME: &str = "projects-on-this-computer.toml";

/// How many folders deep a map is looked for inside the scanned folder. A repository is rarely deeper, and a
/// limit keeps the scan quick in a home folder.
pub const DEEPEST_FOLDER_SCANNED_FOR_MAPS: usize = 4;

/// Folders that hold what tools make, never a map of their own, and can hold many thousands of folders.
const FOLDERS_NEVER_SCANNED_FOR_MAPS: [&str; 3] = ["node_modules", "target", "vendor"];

/// What `projects-on-this-computer.toml` says.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct ProjectsOnThisComputer {
    /// Looked through for maps each time the window opens, and as soon as it's chosen in the settings.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub folder_scanned_for_maps: Option<PathBuf>,
    /// Every project with a map that was opened on this computer, the latest first.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub opened_projects: Vec<PathBuf>,
    /// Projects that the user took out of the sidebar, though the scanned folder holds them. Opening one again
    /// brings it back.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub removed_from_sidebar: Vec<PathBuf>,
}

impl ProjectsOnThisComputer {
    /// The project goes first, and comes back to the sidebar if it was taken out.
    pub fn with_opened_project(mut self, folder: &Path) -> Self {
        self.opened_projects.retain(|opened| opened != folder);
        self.opened_projects.insert(0, folder.to_owned());
        self.removed_from_sidebar
            .retain(|removed| removed != folder);
        self
    }

    /// Forgets that it was opened, and keeps the scanned folder from bringing it back. Its own files stay as they are.
    pub fn without_project_in_sidebar(mut self, folder: &Path) -> Self {
        self.opened_projects.retain(|opened| opened != folder);
        if !self
            .removed_from_sidebar
            .iter()
            .any(|removed| removed == folder)
        {
            self.removed_from_sidebar.push(folder.to_owned());
        }
        self
    }

    /// `None` scans no folder.
    pub fn with_folder_scanned_for_maps(mut self, folder: Option<PathBuf>) -> Self {
        self.folder_scanned_for_maps = folder;
        self
    }

    /// A section for each project, sorted by name so that each one stays where the user last saw it, whichever
    /// is open. The one open in this window is always there, even before its map has a node. A project whose
    /// folder is gone is left out, but kept in the file, because a drive that isn't there now can come back.
    pub fn sidebar_sections(
        &self,
        open_in_this_window: &Path,
        maps_in_scanned_folder: &[PathBuf],
        folder_has_map: impl Fn(&Path) -> bool,
    ) -> Vec<ProjectInSidebar> {
        let mut folders: BTreeMap<PathBuf, HowProjectIsKnown> = BTreeMap::new();
        let opened = self
            .opened_projects
            .iter()
            .filter(|folder| folder_has_map(folder));
        for folder in opened {
            folders.insert(folder.clone(), HowProjectIsKnown::OpenedOnThisComputer);
        }
        let found = maps_in_scanned_folder
            .iter()
            .filter(|folder| !self.removed_from_sidebar.contains(folder));
        for folder in found {
            folders
                .entry(folder.clone())
                .or_insert(HowProjectIsKnown::FoundInScannedFolder);
        }
        folders.insert(
            open_in_this_window.to_owned(),
            HowProjectIsKnown::OpenInThisWindow,
        );
        let names = names_that_tell_projects_apart(folders.keys());
        let mut sections: Vec<_> = folders
            .into_iter()
            .zip(names)
            .map(|((folder, known_as), name)| ProjectInSidebar {
                folder,
                name,
                known_as,
            })
            .collect();
        sections.sort_by(|a, b| {
            let key =
                |section: &ProjectInSidebar| (section.name.to_lowercase(), section.folder.clone());
            key(a).cmp(&key(b))
        });
        sections
    }
}

/// One section of the sidebar.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ProjectInSidebar {
    pub folder: PathBuf,
    /// Its folder's name, and the folder above it too when another project has the same name.
    pub name: String,
    pub known_as: HowProjectIsKnown,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum HowProjectIsKnown {
    OpenInThisWindow,
    OpenedOnThisComputer,
    /// Only the scanned folder has it. It hasn't been opened here yet.
    FoundInScannedFolder,
}

/// `cipo` for one, and `work/cipo` and `fork/cipo` for two of that name.
fn names_that_tell_projects_apart<'a>(
    folders: impl Iterator<Item = &'a PathBuf> + Clone,
) -> Vec<String> {
    let last = |folder: &Path, count: usize| -> String {
        let parts: Vec<_> = folder
            .components()
            .rev()
            .take(count)
            .map(|part| part.as_os_str().to_string_lossy().into_owned())
            .collect();
        parts.into_iter().rev().collect::<Vec<_>>().join("/")
    };
    let own_name = |folder: &Path| last(folder, 1);
    folders
        .clone()
        .map(|folder| {
            let name = own_name(folder);
            let shared = folders
                .clone()
                .filter(|other| own_name(other) == name)
                .count()
                > 1;
            if shared { last(folder, 2) } else { name }
        })
        .collect()
}

/// Reads the file. One that isn't there yet means that nothing is known.
pub fn read_projects_on_this_computer(file: &Path) -> Result<ProjectsOnThisComputer> {
    let read = || -> Result<_> {
        match fs::read_to_string(file) {
            Ok(text) => read_toml(&text),
            Err(e) if e.kind() == ErrorKind::NotFound => Ok(ProjectsOnThisComputer::default()),
            Err(e) => Err(unreadable(e)),
        }
    };
    read().map_err(|error| in_file(file, &error))
}

/// Reads the file, changes what it says and writes it back in one step. Two windows can do this at nearly the
/// same moment, and then the later one wins: the file only says what to list, and opening a project again puts
/// it back.
pub fn update_projects_on_this_computer(
    file: &Path,
    change: impl FnOnce(ProjectsOnThisComputer) -> ProjectsOnThisComputer,
) -> Result<ProjectsOnThisComputer> {
    let changed = change(read_projects_on_this_computer(file)?);
    let folder = file.parent().context("the file has no folder")?;
    fs::create_dir_all(folder)?;
    let text = toml::to_string(&changed)?;
    files::write(file, &text).map_err(|error| in_file(file, &error))?;
    Ok(changed)
}

/// A folder holds a map once its first node has made `.cipo/`.
pub fn folder_has_map(folder: &Path) -> bool {
    fs::exists(cipo_folder(folder).join("nodes"))
}

/// Every folder inside this one that holds a map, a few folders deep, by name. Hidden folders, links and the
/// folders of build tools are skipped. A map inside another one is found too, because a subfolder opens as a
/// map of its own.
pub fn find_maps_inside(folder: &Path) -> Result<Vec<PathBuf>> {
    let folder = fs::canonicalize(folder)
        .with_context(|| format!("{} can't be opened", folder.display()))?;
    let readable = fs::read_dir(&folder)
        .with_context(|| format!("{} can't be read", folder.display()))
        .map(drop);
    readable?;
    let mut found = Vec::new();
    look_for_maps(&folder, DEEPEST_FOLDER_SCANNED_FOR_MAPS, &mut found);
    found.sort();
    Ok(found)
}

fn look_for_maps(folder: &Path, depth_left: usize, found: &mut Vec<PathBuf>) {
    if folder_has_map(folder) {
        found.push(folder.to_owned());
    }
    if depth_left == 0 {
        return;
    }
    // A folder that can't be read is passed over, as `find` would.
    let Ok(inside) = fs::read_dir(folder) else {
        return;
    };
    let folders = inside
        .flatten()
        .map(|entry| entry.path())
        .filter(|path| is_scanned_for_maps(path));
    for inner in folders {
        look_for_maps(&inner, depth_left - 1, found);
    }
}

fn is_scanned_for_maps(path: &Path) -> bool {
    let name = path
        .file_name()
        .map(|name| name.to_string_lossy())
        .unwrap_or_default();
    let is_folder = fs::symlink_metadata(path).is_ok_and(|metadata| !metadata.is_file());
    is_folder
        && !fs::is_symlink(path)
        && !name.starts_with('.')
        && !FOLDERS_NEVER_SCANNED_FOR_MAPS.contains(&&*name)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn folders(names: &[&str]) -> Vec<PathBuf> {
        names.iter().map(PathBuf::from).collect()
    }

    #[test]
    fn an_opened_project_goes_first_once_and_comes_back_to_the_sidebar() {
        let known = ProjectsOnThisComputer {
            opened_projects: folders(&["/a", "/b"]),
            removed_from_sidebar: folders(&["/b"]),
            ..Default::default()
        };
        let known = known.with_opened_project(Path::new("/b"));
        assert_eq!(known.opened_projects, folders(&["/b", "/a"]));
        assert!(known.removed_from_sidebar.is_empty());
        let known = known.without_project_in_sidebar(Path::new("/a"));
        assert_eq!(known.opened_projects, folders(&["/b"]));
        assert_eq!(known.removed_from_sidebar, folders(&["/a"]));
    }

    #[test]
    fn sections_are_by_name_with_the_open_one_and_without_gone_or_removed_ones() {
        let known = ProjectsOnThisComputer {
            opened_projects: folders(&["/code/zoo", "/gone/away"]),
            removed_from_sidebar: folders(&["/code/hidden"]),
            ..Default::default()
        };
        let scanned = folders(&["/code/apple", "/code/hidden", "/code/zoo"]);
        let has_map = |folder: &Path| folder != Path::new("/gone/away");
        let sections = known.sidebar_sections(Path::new("/new/middle"), &scanned, has_map);
        let shown: Vec<_> = sections
            .iter()
            .map(|section| (section.name.as_str(), section.known_as))
            .collect();
        assert_eq!(
            shown,
            [
                ("apple", HowProjectIsKnown::FoundInScannedFolder),
                ("middle", HowProjectIsKnown::OpenInThisWindow),
                ("zoo", HowProjectIsKnown::OpenedOnThisComputer),
            ]
        );
    }

    #[test]
    fn two_projects_of_one_name_are_told_apart_by_the_folder_above() {
        let known = ProjectsOnThisComputer {
            opened_projects: folders(&["/work/cipo", "/fork/cipo"]),
            ..Default::default()
        };
        let sections = known.sidebar_sections(Path::new("/x/shop"), &[], |_| true);
        let names: Vec<_> = sections
            .iter()
            .map(|section| section.name.as_str())
            .collect();
        assert_eq!(names, ["fork/cipo", "shop", "work/cipo"]);
    }

    #[test]
    fn the_file_is_written_and_read_back_and_a_mistake_names_it() {
        let config = tempfile::tempdir().unwrap();
        let file = config
            .path()
            .join("cipo")
            .join(PROJECTS_ON_THIS_COMPUTER_FILE_NAME);
        assert_eq!(
            read_projects_on_this_computer(&file).unwrap(),
            Default::default()
        );
        let saved = update_projects_on_this_computer(&file, |known| {
            known
                .with_opened_project(Path::new("/code/shop"))
                .with_folder_scanned_for_maps(Some("/code".into()))
        })
        .unwrap();
        assert_eq!(read_projects_on_this_computer(&file).unwrap(), saved);
        fs::write(&file, "opened = 3").unwrap();
        let error = read_projects_on_this_computer(&file).unwrap_err();
        assert!(
            format!("{error:#}").contains(PROJECTS_ON_THIS_COMPUTER_FILE_NAME),
            "{error:#}"
        );
    }

    #[test]
    fn maps_are_found_a_few_folders_deep_but_not_in_hidden_or_build_folders() {
        let home = tempfile::tempdir().unwrap();
        let home = fs::canonicalize(home.path()).unwrap();
        let map_in = |folder: &str| {
            fs::create_dir_all(home.join(folder).join(".cipo/nodes")).unwrap();
            home.join(folder)
        };
        let shop = map_in("code/shop");
        let inner = map_in("code/shop/docs");
        map_in(".hidden/map");
        map_in("code/web/node_modules/thing");
        map_in("a/b/c/d/too-deep");
        // A folder without `nodes` is halfway through a git checkout, and isn't a map yet.
        fs::create_dir_all(home.join("code/half/.cipo")).unwrap();
        assert_eq!(find_maps_inside(&home).unwrap(), [shop, inner]);
        assert!(find_maps_inside(&home.join("missing")).is_err());
    }
}
