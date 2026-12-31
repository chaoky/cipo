//! A section of the sidebar for each project on this computer: the one open in this window, with its tree as
//! before, and every other one that was opened here or is in the folder that the settings scan. Another project's
//! section opens to show its tree, and a click on one of its rows opens that project in this window, with that
//! node selected. So the user can get to any node of any project from one window.
//!
//! What's known is read and written at the edges, in `App`. Here are the state, the rules and what's shown.

use crate::{model::Model, ui, update::Effect, view::tree_rows_of_project_in_other_section};
use cipo_core::{HowProjectIsKnown, LoadedProject, ProjectInSidebar, ProjectsOnThisComputer};
use slint::{ModelRc, VecModel};
use std::{
    collections::BTreeMap,
    path::{Path, PathBuf},
};

#[derive(Default)]
pub(crate) struct ProjectsInSidebar {
    /// Whether this window keeps a list of projects at all. Tests and windows without a config folder don't.
    pub remembers_projects: bool,
    /// What `projects-on-this-computer.toml` said when it was last read.
    pub known: ProjectsOnThisComputer,
    pub maps_in_scanned_folder: Vec<PathBuf>,
    /// Why the scanned folder couldn't be looked through, for the settings to tell.
    pub scanned_folder_problem: Option<String>,
    /// The other projects whose sections are open, with what was read of them.
    pub open_sections: BTreeMap<PathBuf, OtherProjectTree>,
    /// The user has closed the section of the project open here, to get to the others below a long tree. A search
    /// opens it again, because it looks through that tree.
    pub section_open_here_is_closed: bool,
}

pub(crate) enum OtherProjectTree {
    Read(Box<Model>),
    Unreadable(String),
}

impl ProjectsInSidebar {
    /// What stays when the window opens another project: the list, and the other sections that were open. The
    /// project that the user leaves starts closed, like any other, so that a long tree of it doesn't push the one
    /// they went to out of view. Its header is where it was, so going back takes a click on one of its rows.
    pub(crate) fn carried_to_next_project(mut self, next: &Path) -> Self {
        self.open_sections.remove(next);
        self.section_open_here_is_closed = false;
        self
    }

    /// The tree of the project open here is left out while its section is closed.
    pub(crate) fn hides_tree_open_here(&self, is_searching: bool) -> bool {
        self.section_open_here_is_closed && !is_searching
    }

    /// The other projects whose sections are open, to be read again.
    pub(crate) fn folders_of_open_sections(&self) -> Vec<PathBuf> {
        self.open_sections.keys().cloned().collect()
    }

    fn sections(&self, open_in_this_window: &Path) -> Vec<ProjectInSidebar> {
        self.known.sidebar_sections(
            open_in_this_window,
            &self.maps_in_scanned_folder,
            cipo_core::folder_has_map,
        )
    }
}

/// This computer's list of projects was read, and the scanned folder looked through.
pub(crate) fn projects_on_this_computer_read(
    model: &mut Model,
    known: ProjectsOnThisComputer,
    maps_in_scanned_folder: Result<Vec<PathBuf>, String>,
) {
    let sidebar = &mut model.projects_in_sidebar;
    sidebar.remembers_projects = true;
    sidebar.known = known;
    let (maps, problem) = match maps_in_scanned_folder {
        Ok(maps) => (maps, None),
        Err(problem) => (vec![], Some(problem)),
    };
    sidebar.maps_in_scanned_folder = maps;
    sidebar.scanned_folder_problem = problem;
    let open_here = model.project.folder.clone();
    let listed = model.projects_in_sidebar.sections(&open_here);
    let is_listed = |folder: &PathBuf| listed.iter().any(|section| section.folder == *folder);
    model
        .projects_in_sidebar
        .open_sections
        .retain(|folder, _| is_listed(folder));
}

/// Opens another project's section to show its tree, or closes it. The one open here only hides its tree.
pub(crate) fn toggle_project_section(model: &mut Model, folder: PathBuf) -> Vec<Effect> {
    if folder == model.project.folder {
        let closed = &mut model.projects_in_sidebar.section_open_here_is_closed;
        *closed = !*closed;
        return vec![];
    }
    let open_sections = &mut model.projects_in_sidebar.open_sections;
    if open_sections.remove(&folder).is_some() {
        return vec![];
    }
    vec![Effect::ReadOtherProject(folder)]
}

/// Its files were read for its section, which shows the tree as that project's own window would.
pub(crate) fn other_project_read(
    model: &mut Model,
    folder: PathBuf,
    read: Result<LoadedProject, String>,
) {
    let tree = match read {
        Ok(loaded) => OtherProjectTree::Read(Box::new(Model::new(loaded))),
        Err(reason) => OtherProjectTree::Unreadable(reason),
    };
    model.projects_in_sidebar.open_sections.insert(folder, tree);
}

/// The window leaves this project for the other one. Never while something typed here isn't saved, because
/// the user would have nowhere to find it.
pub(crate) fn open_other_project(
    model: &mut Model,
    folder: PathBuf,
    node: Option<String>,
) -> Vec<Effect> {
    if folder == model.project.folder {
        return node.map_or_else(Vec::new, |node| crate::update::select(model, &node));
    }
    let unsaved = model.typing.unsaved().map(|(_, draft)| draft.title.clone());
    let unsaved = unsaved.or_else(|| model.typing.naming.as_ref().map(|name| name.was.clone()));
    if let Some(title) = unsaved {
        model.problems.refused = Some(format!(
            "\"{title}\" isn't saved yet, so this window stays with this project."
        ));
        return vec![];
    }
    vec![Effect::SwitchToProject { folder, node }]
}

/// Takes it out of the list. Its own files stay as they are.
pub(crate) fn remove_project_from_sidebar(model: &mut Model, folder: PathBuf) -> Vec<Effect> {
    if folder == model.project.folder {
        return vec![];
    }
    model.projects_in_sidebar.open_sections.remove(&folder);
    vec![Effect::RemoveProjectFromSidebar(folder)]
}

/// What's typed in the settings, or nothing for no folder.
pub(crate) fn choose_folder_scanned_for_maps(text: &str) -> Vec<Effect> {
    vec![Effect::SaveFolderScannedForMaps(text.trim().to_owned())]
}

/// The sections above the one open here, that one, and those below it, in the order of their names.
#[derive(Clone, Debug, Default, PartialEq)]
pub(crate) struct ProjectSectionsShown {
    pub above: Vec<ProjectSectionShown>,
    pub open_here: ProjectSectionShown,
    pub below: Vec<ProjectSectionShown>,
    /// The folder that the settings scan, as it was chosen, and what came of it.
    pub folder_scanned_for_maps: String,
    pub scanned_folder_note: String,
    pub remembers_projects: bool,
}

/// One section, before it becomes Slint's.
#[derive(Clone, Debug, Default, PartialEq)]
pub(crate) struct ProjectSectionShown {
    pub folder: String,
    pub name: String,
    pub tip: String,
    pub is_open_here: bool,
    pub expanded: bool,
    pub rows: Vec<ui::TreeRow>,
    pub note: String,
}

impl ProjectSectionShown {
    pub(crate) fn for_window(&self) -> ui::ProjectSection {
        ui::ProjectSection {
            folder: self.folder.as_str().into(),
            name: self.name.as_str().into(),
            tip: self.tip.as_str().into(),
            is_open_here: self.is_open_here,
            expanded: self.expanded,
            rows: ModelRc::new(VecModel::from(self.rows.clone())),
            note: self.note.as_str().into(),
        }
    }
}

pub(crate) fn project_sections(model: &Model) -> ProjectSectionsShown {
    let sidebar = &model.projects_in_sidebar;
    let open_here = &model.project.folder;
    let sections = sidebar.sections(open_here);
    let at = sections
        .iter()
        .position(|section| section.folder == *open_here);
    let at = at.unwrap_or_default();
    let shown: Vec<_> = sections
        .iter()
        .map(|section| shown_section(model, section))
        .collect();
    let mut shown = shown.into_iter();
    let above = shown.by_ref().take(at).collect();
    let open_here = shown.next().unwrap_or_default();
    ProjectSectionsShown {
        above,
        open_here,
        below: shown.collect(),
        folder_scanned_for_maps: sidebar
            .known
            .folder_scanned_for_maps
            .as_ref()
            .map(|folder| folder.display().to_string())
            .unwrap_or_default(),
        scanned_folder_note: scanned_folder_note(sidebar),
        remembers_projects: sidebar.remembers_projects,
    }
}

fn shown_section(model: &Model, section: &ProjectInSidebar) -> ProjectSectionShown {
    let is_open_here = section.known_as == HowProjectIsKnown::OpenInThisWindow;
    let shows_tree_open_here = !model
        .projects_in_sidebar
        .hides_tree_open_here(model.search.is_some());
    let tree = model.projects_in_sidebar.open_sections.get(&section.folder);
    let (rows, note) = match tree {
        Some(OtherProjectTree::Read(other)) => {
            let rows = tree_rows_of_project_in_other_section(other);
            let note = if rows.is_empty() { "No nodes yet." } else { "" };
            (rows, note.to_owned())
        }
        Some(OtherProjectTree::Unreadable(reason)) => (vec![], reason.clone()),
        None => (vec![], String::new()),
    };
    let how = match section.known_as {
        HowProjectIsKnown::OpenInThisWindow => "Open in this window",
        HowProjectIsKnown::OpenedOnThisComputer => "Opened on this computer",
        HowProjectIsKnown::FoundInScannedFolder => "Found in the scanned folder",
    };
    ProjectSectionShown {
        folder: section.folder.display().to_string(),
        name: section.name.clone(),
        tip: format!("{}\n{how}", section.folder.display()),
        is_open_here,
        expanded: if is_open_here {
            shows_tree_open_here
        } else {
            tree.is_some()
        },
        rows,
        note,
    }
}

fn scanned_folder_note(sidebar: &ProjectsInSidebar) -> String {
    if let Some(problem) = &sidebar.scanned_folder_problem {
        return problem.clone();
    }
    if sidebar.known.folder_scanned_for_maps.is_none() {
        return "Maps in this folder get a section too, a few folders deep.".into();
    }
    match sidebar.maps_in_scanned_folder.len() {
        0 => "No maps in this folder yet.".into(),
        1 => "1 map found.".into(),
        count => format!("{count} maps found."),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::update::{Message, update};
    use cipo_core::store;
    use std::fs;

    /// Two projects with a map each, and the first one open.
    fn two_projects() -> (tempfile::TempDir, Model, PathBuf) {
        let home = tempfile::tempdir().unwrap();
        let folder = |name: &str| {
            let folder = home.path().join(name);
            fs::create_dir_all(folder.join(".cipo/nodes")).unwrap();
            fs::canonicalize(folder).unwrap()
        };
        let (shop, garden) = (folder("shop"), folder("garden"));
        let note = "+++\nkind = \"note\"\ntitle = \"Seeds\"\n+++\n";
        fs::write(garden.join(".cipo/nodes/seeds.md"), note).unwrap();
        let model = Model::new(store::load(&shop).unwrap());
        (home, model, garden)
    }

    fn read_the_list(model: &mut Model, opened: &[&Path]) {
        let known = opened
            .iter()
            .fold(ProjectsOnThisComputer::default(), |known, folder| {
                known.with_opened_project(folder)
            });
        update(
            model,
            Message::ProjectsOnThisComputerRead {
                known,
                maps_in_scanned_folder: Ok(vec![]),
            },
        );
    }

    #[test]
    fn each_project_has_a_section_in_the_order_of_their_names() {
        let (_home, mut model, garden) = two_projects();
        let shop = model.project.folder.clone();
        read_the_list(&mut model, &[&garden, &shop]);
        let shown = project_sections(&model);
        let names = |sections: &[ProjectSectionShown]| -> Vec<String> {
            sections
                .iter()
                .map(|section| section.name.clone())
                .collect()
        };
        assert_eq!(names(&shown.above), ["garden"]);
        assert_eq!(shown.open_here.name, "shop");
        assert!(shown.open_here.is_open_here && shown.open_here.expanded);
        assert!(shown.below.is_empty());
        assert!(!shown.above[0].expanded);
    }

    #[test]
    fn another_project_opens_to_show_its_tree_and_a_row_opens_that_project() {
        let (_home, mut model, garden) = two_projects();
        read_the_list(&mut model, &[&garden]);
        let effects = update(&mut model, Message::ToggleProjectSection(garden.clone()));
        assert!(matches!(&effects[..], [Effect::ReadOtherProject(folder)] if *folder == garden));
        let read = store::load(&garden).map_err(|error| error.to_string());
        update(
            &mut model,
            Message::OtherProjectRead {
                folder: garden.clone(),
                read,
            },
        );
        let section = &project_sections(&model).above[0];
        assert!(section.expanded);
        let titles: Vec<_> = section
            .rows
            .iter()
            .map(|row| row.node.title.to_string())
            .collect();
        assert_eq!(titles, ["Seeds"]);
        let effects = update(
            &mut model,
            Message::OpenOtherProject {
                folder: garden.clone(),
                node: Some("seeds".into()),
            },
        );
        assert!(matches!(
            &effects[..],
            [Effect::SwitchToProject { folder, node: Some(node) }] if *folder == garden && node == "seeds"
        ));
        update(&mut model, Message::ToggleProjectSection(garden));
        assert!(!project_sections(&model).above[0].expanded);
    }

    #[test]
    fn the_section_open_here_closes_to_hide_its_tree_until_a_search() {
        let (_home, mut model, _garden) = two_projects();
        let shop = model.project.folder.clone();
        update(&mut model, Message::ToggleProjectSection(shop));
        assert!(!project_sections(&model).open_here.expanded);
        assert!(crate::view::view(&model).rows.is_empty());
        update(&mut model, Message::Search("Pay".into()));
        assert!(project_sections(&model).open_here.expanded);
    }

    #[test]
    fn only_the_project_gone_to_leaves_the_open_sections() {
        let (_home, mut model, garden) = two_projects();
        let other = PathBuf::from("/elsewhere/other");
        for folder in [&garden, &other] {
            let tree = OtherProjectTree::Unreadable("x".into());
            model
                .projects_in_sidebar
                .open_sections
                .insert(folder.clone(), tree);
        }
        model.projects_in_sidebar.section_open_here_is_closed = true;
        let carried =
            std::mem::take(&mut model.projects_in_sidebar).carried_to_next_project(&garden);
        assert_eq!(carried.folders_of_open_sections(), [other]);
        assert!(!carried.section_open_here_is_closed);
    }
}
