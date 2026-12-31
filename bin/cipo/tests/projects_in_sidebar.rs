//! The sidebar's sections for the projects on this computer, in the real window on Slint's testing backend.

use cipo::{App, Config, Message, ui::AppWindow, ui::Cipo};
use i_slint_backend_testing::{ElementHandle, init_no_event_loop, mock_elapsed_time};
use slint::{ComponentHandle, Model};
use std::{
    fs,
    path::{Path, PathBuf},
    rc::Rc,
    time::Duration,
};

const FRAME: Duration = Duration::from_millis(16);

/// A home folder with two projects in `code`, each with a note, and the list of projects kept beside them.
struct Computer {
    home: tempfile::TempDir,
    list: PathBuf,
}

impl Computer {
    fn new() -> Self {
        let home = tempfile::tempdir().unwrap();
        let list = home
            .path()
            .join(".config/cipo/projects-on-this-computer.toml");
        let computer = Self { home, list };
        computer.project("shop", "pay", "Pay");
        computer.project("garden", "seeds", "Seeds");
        computer
    }

    fn folder(&self, name: &str) -> PathBuf {
        fs::canonicalize(self.home.path().join("code").join(name)).unwrap()
    }

    fn project(&self, name: &str, id: &str, title: &str) {
        let nodes = self.home.path().join("code").join(name).join(".cipo/nodes");
        fs::create_dir_all(&nodes).unwrap();
        let text = format!("+++\nkind = \"note\"\ntitle = \"{title}\"\n+++\nAbout {title}\n");
        fs::write(nodes.join(format!("{id}.md")), text).unwrap();
    }

    /// As a window on it would have noted it.
    fn opened_before(&self, name: &str) {
        let folder = self.folder(name);
        cipo_core::update_projects_on_this_computer(&self.list, |known| {
            known.with_opened_project(&folder)
        })
        .unwrap();
    }

    /// The window on this project, keeping the list in the home folder. Once in each test.
    fn open(&self, name: &str) -> Rc<App> {
        init_no_event_loop();
        let mut config = Config::new(self.folder(name)).unwrap();
        config.socket = self.home.path().join("no-rex.sock");
        let app = App::new(config).unwrap();
        app.remember_projects_in(self.list.clone());
        app.window().show().unwrap();
        mock_elapsed_time(FRAME);
        app
    }
}

fn press(window: &AppWindow, label: &str) {
    let element = ElementHandle::find_by_accessible_label(window, label)
        .next()
        .unwrap_or_else(|| panic!("nothing is called \"{label}\""));
    element.invoke_accessible_default_action();
    mock_elapsed_time(FRAME);
}

fn is_there(window: &AppWindow, label: &str) -> bool {
    ElementHandle::find_by_accessible_label(window, label)
        .next()
        .is_some()
}

fn open_here(app: &App) -> String {
    app.window()
        .global::<Cipo>()
        .get_open_project_section()
        .name
        .into()
}

#[test]
fn a_project_opened_before_has_a_section_and_a_row_there_opens_it_in_this_window() {
    let computer = Computer::new();
    computer.opened_before("garden");
    let app = computer.open("shop");
    let window = app.window();
    assert_eq!(open_here(&app), "shop");
    assert!(!is_there(window, "Seeds"), "its section starts closed");
    press(window, "Show the tree of garden");
    press(window, "Seeds");
    assert_eq!(open_here(&app), "garden");
    assert_eq!(window.get_name(), "garden - Cipó");
    let cipo = window.global::<Cipo>();
    assert!(cipo.get_has_selection());
    assert_eq!(cipo.get_selected().id, "seeds");
    // The project that was left starts closed, like any other, and opens to go back.
    press(window, "Show the tree of shop");
    press(window, "Pay");
    assert_eq!(open_here(&app), "shop");
    // A long tree of the project open here closes, to get to the others below it.
    press(window, "Hide the tree of shop, open in this window");
    // Its card is still on the map.
    assert_eq!(window.global::<Cipo>().get_rows().row_count(), 0);
    assert!(is_there(
        window,
        "Show the tree of shop, open in this window"
    ));
}

#[test]
fn the_folder_in_the_settings_brings_in_the_maps_inside_it() {
    let computer = Computer::new();
    let app = computer.open("shop");
    let window = app.window();
    assert!(!is_there(window, "Show the tree of garden"), "never opened");
    let code = computer.home.path().join("code");
    app.send(Message::ChooseFolderScannedForMaps(
        code.display().to_string(),
    ));
    mock_elapsed_time(FRAME);
    assert!(is_there(window, "Show the tree of garden"));
    let cipo = window.global::<Cipo>();
    assert_eq!(cipo.get_scanned_folder_note(), "2 maps found.");
    let list = fs::read_to_string(&computer.list).unwrap();
    assert!(list.contains(&*code.to_string_lossy()), "{list}");
    // Its button shows on hover, as a row's buttons do.
    app.send(Message::RemoveProjectFromSidebar(computer.folder("garden")));
    mock_elapsed_time(FRAME);
    assert!(!is_there(window, "Show the tree of garden"));
    assert!(
        Path::new(&computer.folder("garden"))
            .join(".cipo/nodes/seeds.md")
            .exists()
    );
}

#[test]
fn a_window_that_keeps_no_list_has_only_its_own_section() {
    let computer = Computer::new();
    computer.opened_before("garden");
    init_no_event_loop();
    let mut config = Config::new(computer.folder("shop")).unwrap();
    config.socket = computer.home.path().join("no-rex.sock");
    let app = App::new(config).unwrap();
    mock_elapsed_time(FRAME);
    assert_eq!(open_here(&app), "shop");
    assert!(!is_there(app.window(), "Show the tree of garden"));
}
