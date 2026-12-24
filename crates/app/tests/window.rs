//! Drives the real window on Slint's testing backend, which needs no display.

use app::{
    App, Config, Message,
    ui::{AppWindow, Kind, Teia},
};
use i_slint_backend_testing::{
    AccessibleRole, ElementHandle, init_no_event_loop, mock_elapsed_time,
};
use slint::{
    ComponentHandle, Model, SharedString,
    platform::{Key, WindowEvent},
};
use std::{fs, path::Path, rc::Rc, time::Duration};

/// A copy of the sample project, with no Rex to talk to.
fn open() -> (tempfile::TempDir, Rc<App>) {
    init_no_event_loop();
    let folder = tempfile::tempdir().unwrap();
    let nodes = folder.path().join(".teia/nodes");
    fs::create_dir_all(&nodes).unwrap();
    let sample = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../examples/bike-shop/.teia/nodes");
    for file in fs::read_dir(sample).unwrap() {
        let file = file.unwrap();
        fs::copy(file.path(), nodes.join(file.file_name())).unwrap();
    }
    let mut config = Config::new(folder.path().into()).unwrap();
    config.socket = folder.path().join("no-rex.sock");
    let app = App::new(config).unwrap();
    app.window().show().unwrap();
    mock_elapsed_time(Duration::from_millis(16));
    (folder, app)
}

fn press(window: &AppWindow, label: &str) {
    let element = ElementHandle::find_by_accessible_label(window, label)
        .next()
        .unwrap_or_else(|| panic!("nothing is called \"{label}\""));
    element.invoke_accessible_default_action();
}

/// Holds the first keys down while the last one is typed.
fn keys(window: &AppWindow, keys: &[char]) {
    let send = |event| window.window().dispatch_event(event);
    let text = |key: &char| SharedString::from(key.to_string());
    for key in keys {
        send(WindowEvent::KeyPressed { text: text(key) });
    }
    for key in keys.iter().rev() {
        send(WindowEvent::KeyReleased { text: text(key) });
    }
    mock_elapsed_time(Duration::from_millis(16));
}

/// The places in the bar, from left to right.
fn in_the_bar(window: &AppWindow) -> Vec<(f32, f32)> {
    let labels = [
        "Working agents",
        "Problem",
        "12 need you",
        "Hide tree",
        "Show tree",
        "Show edges",
        "Focus on this node",
        "Actions",
    ];
    let mut places: Vec<_> = labels
        .iter()
        .filter_map(|label| ElementHandle::find_by_accessible_label(window, label).next())
        .map(|e| {
            (
                e.absolute_position().x,
                e.absolute_position().x + e.size().width,
            )
        })
        .collect();
    places.sort_by(|a, b| a.0.total_cmp(&b.0));
    places
}

fn titles(app: &App) -> Vec<String> {
    let rows = app.window().global::<Teia>().get_rows();
    rows.iter().map(|r| r.node.title.into()).collect()
}

fn selected(app: &App) -> String {
    app.window().global::<Teia>().get_selected().title.into()
}

#[test]
fn the_pill_fills_up_to_the_limit_and_goes_past_it() {
    let (folder, app) = open();
    let teia = app.window().global::<Teia>();
    let pill = || {
        let mut found = ElementHandle::find_by_accessible_label(app.window(), "Working agents");
        found.next().unwrap().accessible_value().unwrap()
    };
    assert_eq!(pill(), "0/9");
    let settings = folder.path().join(".teia/teia.toml");
    fs::write(&settings, "max_working_agents = 3").unwrap();
    app.reload();
    teia.set_working(5);
    assert_eq!(pill(), "5/3");
    fs::write(&settings, "max_working = 3").unwrap();
    app.reload();
    mock_elapsed_time(Duration::from_secs(1));
    assert!(teia.get_problem().starts_with("teia.toml, line 1: "));
    assert!(teia.get_problems().ends_with("the last good settings."));
    assert_eq!(pill(), "0/3", "the last good limit stays");
}

#[test]
fn a_mistake_in_the_settings_does_not_keep_the_window_closed() {
    let (folder, app) = open();
    let settings = folder.path().join(".teia/teia.toml");
    fs::write(&settings, "max_working = 3").unwrap();
    let mut config = Config::new(folder.path().into()).unwrap();
    config.socket = folder.path().join("no-rex.sock");
    drop(app);
    let app = App::new(config).unwrap();
    let teia = app.window().global::<Teia>();
    assert_eq!((titles(&app).len(), teia.get_max_working()), (22, 9));
    assert_eq!(
        teia.get_problem(),
        "teia.toml, line 1: there is no field \"max_working\""
    );
    assert!(!teia.get_problem().contains('\n'));
    let problems = teia.get_problems();
    assert!(problems.ends_with("Using the default settings."));
    fs::write(&settings, "max_working_agents = 3").unwrap();
    app.reload();
    assert_eq!((teia.get_problem(), teia.get_max_working()), ("".into(), 3));
}

#[test]
fn a_problem_can_be_read_in_full_with_the_keyboard() {
    let (folder, app) = open();
    let (window, teia) = (app.window(), app.window().global::<Teia>());
    let shown = || {
        mock_elapsed_time(Duration::from_millis(16));
        let mut found = ElementHandle::find_by_accessible_label(window, "Problems");
        found.next().and_then(|text| text.accessible_value())
    };
    let settings = folder.path().join(".teia/teia.toml");
    fs::write(&settings, "max_working = 3").unwrap();
    app.reload();
    mock_elapsed_time(Duration::from_secs(1));
    assert_eq!(shown(), None);
    press(window, "Problem");
    assert_eq!(shown(), Some(teia.get_problems()));
    keys(window, &[Key::Escape.into()]);
    assert_eq!(shown(), None);

    // Without the tree, it's the first thing that Tab reaches.
    teia.set_sidebar(false);
    keys(window, &[Key::Tab.into()]);
    keys(window, &[Key::Return.into()]);
    assert_eq!(shown(), Some(teia.get_problems()));
    fs::remove_file(&settings).unwrap();
    app.reload();
    assert_eq!(shown(), None, "there's nothing left to read");
}

#[test]
fn everything_in_the_bar_fits_the_smallest_window() {
    let (folder, app) = open();
    let (window, teia) = (app.window(), app.window().global::<Teia>());
    fs::write(folder.path().join(".teia/teia.toml"), "max_working = 3").unwrap();
    app.reload();
    mock_elapsed_time(Duration::from_secs(1));
    app.send(Message::Select("card".into()));
    teia.set_needing(12);
    for (width, sidebar) in [(560., true), (560., false), (800., true), (1280., true)] {
        teia.set_sidebar(sidebar);
        window
            .window()
            .set_size(slint::LogicalSize::new(width, 320.));
        mock_elapsed_time(Duration::from_millis(16));
        let places = in_the_bar(window);
        assert_eq!(places.len(), 7, "{places:?}");
        let left = if sidebar { 264. } else { 0. };
        assert!(places[0].0 >= left, "{width}: {places:?}");
        assert!(places.iter().all(|p| p.1 <= width), "{width}: {places:?}");
        assert!(
            places.iter().all(|p| p.1 - p.0 > 30.),
            "{width}: {places:?}"
        );
    }
}

#[test]
fn shows_the_project_in_the_tree_and_on_the_map() {
    let (_folder, app) = open();
    let window = app.window();
    assert_eq!(titles(&app).len(), 22);
    assert_eq!(
        titles(&app)[..3],
        ["Bike shop site", "Checkout", "Cart totals bug"]
    );
    // Once as a row and once as a card.
    let found = ElementHandle::find_by_accessible_label(window, "Launch checklist")
        .filter(|e| e.accessible_role() == Some(AccessibleRole::Button));
    assert_eq!(found.count(), 2);

    press(window, "Collapse Checkout");
    assert!(!titles(&app).contains(&"Cart totals bug".into()));
    press(window, "Expand Checkout");
    assert_eq!(titles(&app).len(), 22);
}

#[test]
fn a_second_click_opens_a_note() {
    let (_folder, app) = open();
    let teia = app.window().global::<Teia>();
    press(app.window(), "Payment decisions");
    assert_eq!(selected(&app), "Payment decisions");
    assert!(!teia.get_focus());
    press(app.window(), "Payment decisions");
    assert!(teia.get_focus());
    assert!(!teia.get_terminal());
    assert_eq!(teia.get_text().row_count(), 6);
    press(app.window(), "Back to the map");
    assert!(!teia.get_focus());
    assert_eq!(selected(&app), "Payment decisions");
}

#[test]
fn a_sleeping_agent_shows_its_recap_and_links_lead_on() {
    let (_folder, app) = open();
    let teia = app.window().global::<Teia>();
    app.send(Message::Open("mail".into()));
    assert!(teia.get_focus() && !teia.get_terminal());
    teia.invoke_go_to("node:paynote".into());
    assert_eq!(selected(&app), "Payment decisions");
    app.send(Message::Open("pay".into()));
    assert!(
        teia.get_terminal(),
        "an agent without a recap has a terminal"
    );
}

#[test]
fn a_selection_inside_something_collapsed_opens_it() {
    let (_folder, app) = open();
    press(app.window(), "Collapse Checkout");
    app.send(Message::Select("card".into()));
    assert!(titles(&app).contains(&"Card provider setup".into()));
}

#[test]
fn the_tree_and_the_map_follow_the_chosen_kind() {
    let (_folder, app) = open();
    let teia = app.window().global::<Teia>();
    press(app.window(), "Edges: Branches");
    mock_elapsed_time(Duration::from_millis(16));
    press(app.window(), "Groups");
    assert_eq!(teia.get_followed().label, "Groups");
    assert_eq!(
        titles(&app)[..3],
        ["Holiday sale", "Stock sync", "Email receipts"]
    );
    assert_eq!(teia.get_cards().row_count(), 22);
    let found = ElementHandle::find_by_accessible_label(app.window(), "No edges");
    assert_eq!(found.count(), 1);
}

#[test]
fn new_nodes_are_files() {
    let (folder, app) = open();
    press(app.window(), "New node");
    mock_elapsed_time(Duration::from_millis(16));
    press(app.window(), "Note");
    assert_eq!(selected(&app), "New note");
    let teia = app.window().global::<Teia>();
    teia.invoke_create(Kind::Terminal, "sale".into());
    let project = teia_core::Project::load(folder.path()).unwrap();
    assert_eq!(project.nodes.len(), 24);
    let title = |id: &str| project.get(id).unwrap().title.clone();
    let edge = project.get("sale").unwrap().edges.last().unwrap();
    assert_eq!(
        (&title(&edge.to)[..], &edge.kind[..]),
        ("New terminal", "branches")
    );
    let alone = project
        .nodes
        .iter()
        .find(|n| n.title == "New note")
        .unwrap();
    assert_eq!(project.incoming(&alone.id).count(), 0);
}

#[test]
fn a_refusal_can_be_read_until_the_next_click() {
    let (folder, app) = open();
    let window = app.window();
    let file = folder.path().join(".teia/nodes/alone.md");
    fs::write(&file, "+++\nkind = \"note\"\ntitle = \"Alone\"\n+++\n").unwrap();
    app.reload();
    // Somebody deletes it, and the user clicks before the window has noticed.
    fs::remove_file(&file).unwrap();
    window
        .global::<Teia>()
        .invoke_create(Kind::Note, "alone".into());
    press(window, "Problem");
    mock_elapsed_time(Duration::from_millis(16));
    let shown = || {
        let mut found = ElementHandle::find_by_accessible_label(window, "Problems");
        found.next().and_then(|text| text.accessible_value())
    };
    assert_eq!(shown().unwrap(), "There is no node \"alone\".");
    let alone = ElementHandle::find_by_accessible_label(window, "Alone");
    assert_eq!(alone.count(), 0, "the window has caught up");
    press(window, "Payment decisions");
    assert_eq!(window.global::<Teia>().get_problem(), "");
}

#[test]
fn a_mistake_in_a_file_is_reported_and_changes_nothing() {
    let (folder, app) = open();
    let file = folder.path().join(".teia/nodes/pay.md");
    let good = fs::read_to_string(&file).unwrap();
    fs::write(&file, good.replace("agent", "agnet")).unwrap();
    app.reload();
    mock_elapsed_time(Duration::from_secs(1));
    let teia = app.window().global::<Teia>();
    assert_eq!(
        teia.get_problem(),
        "pay.md, line 2: \"agnet\" isn't a kind of node"
    );
    assert_eq!(titles(&app).len(), 22);
    fs::write(&file, good.replace("Checkout", "Till")).unwrap();
    app.reload();
    assert_eq!(teia.get_problem(), "");
    assert!(titles(&app).contains(&"Till".into()));
}

#[test]
fn shortcuts_work_after_a_terminal_and_with_a_menu_open() {
    let (_folder, app) = open();
    let window = app.window();
    let teia = window.global::<Teia>();
    let switch = [Key::Control.into(), Key::Shift.into(), ' '];
    app.send(Message::Open("dev".into()));
    mock_elapsed_time(Duration::from_millis(16));
    assert!(teia.get_terminal());
    for focus in [false, true, false] {
        keys(window, &switch);
        assert_eq!(teia.get_focus(), focus);
    }

    let menu = || ElementHandle::find_by_accessible_label(window, "Terminal").count();
    assert_eq!(menu(), 0);
    press(window, "New node");
    mock_elapsed_time(Duration::from_millis(16));
    assert!(menu() > 0);
    keys(window, &[Key::Escape.into()]);
    assert_eq!(menu(), 0);
}
