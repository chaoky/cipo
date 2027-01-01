//! Drives the real window on Slint's testing backend, which needs no display.

use cipo::{
    App, Config, Message,
    ui::{AppWindow, Cipo, ColorThemeChoice, Kind, Theme},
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
    let nodes = folder.path().join(".cipo/nodes");
    fs::create_dir_all(&nodes).unwrap();
    let sample = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../examples/bike-shop/.cipo/nodes");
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
    let rows = app.window().global::<Cipo>().get_rows();
    rows.iter().map(|r| r.node.title.into()).collect()
}

fn selected(app: &App) -> String {
    app.window().global::<Cipo>().get_selected().title.into()
}

#[test]
fn the_pill_fills_up_to_the_limit_and_goes_past_it() {
    let (folder, app) = open();
    let cipo = app.window().global::<Cipo>();
    let pill = || {
        let mut found = ElementHandle::find_by_accessible_label(app.window(), "Working agents");
        found.next().unwrap().accessible_value().unwrap()
    };
    assert_eq!(pill(), "0/9");
    let settings = folder.path().join(".cipo/cipo.toml");
    fs::write(&settings, "max_working_agents = 3").unwrap();
    app.reload();
    cipo.set_working(5);
    assert_eq!(pill(), "5/3");
    fs::write(&settings, "max_working = 3").unwrap();
    app.reload();
    mock_elapsed_time(Duration::from_secs(1));
    assert!(cipo.get_problem().starts_with("cipo.toml, line 1: "));
    assert!(cipo.get_problems().ends_with("the last good settings."));
    assert_eq!(pill(), "0/3", "the last good limit stays");
}

#[test]
fn a_mistake_in_the_settings_does_not_keep_the_window_closed() {
    let (folder, app) = open();
    let settings = folder.path().join(".cipo/cipo.toml");
    fs::write(&settings, "max_working = 3").unwrap();
    let mut config = Config::new(folder.path().into()).unwrap();
    config.socket = folder.path().join("no-rex.sock");
    drop(app);
    let app = App::new(config).unwrap();
    let cipo = app.window().global::<Cipo>();
    assert_eq!((titles(&app).len(), cipo.get_max_working()), (22, 9));
    assert_eq!(
        cipo.get_problem(),
        "cipo.toml, line 1: there is no field \"max_working\""
    );
    assert!(!cipo.get_problem().contains('\n'));
    let problems = cipo.get_problems();
    assert!(problems.ends_with("Using the default settings."));
    fs::write(&settings, "max_working_agents = 3").unwrap();
    app.reload();
    assert_eq!((cipo.get_problem(), cipo.get_max_working()), ("".into(), 3));
}

#[test]
fn a_problem_can_be_read_in_full_with_the_keyboard() {
    let (folder, app) = open();
    let (window, cipo) = (app.window(), app.window().global::<Cipo>());
    let shown = || {
        mock_elapsed_time(Duration::from_millis(16));
        let mut found = ElementHandle::find_by_accessible_label(window, "Problems");
        found.next().and_then(|text| text.accessible_value())
    };
    let settings = folder.path().join(".cipo/cipo.toml");
    fs::write(&settings, "max_working = 3").unwrap();
    app.reload();
    mock_elapsed_time(Duration::from_secs(1));
    assert_eq!(shown(), None);
    press(window, "Problem");
    assert_eq!(shown(), Some(cipo.get_problems()));
    keys(window, &[Key::Escape.into()]);
    assert_eq!(shown(), None);

    // Without the tree, it's the first thing that Tab reaches.
    cipo.set_sidebar(false);
    keys(window, &[Key::Tab.into()]);
    keys(window, &[Key::Return.into()]);
    assert_eq!(shown(), Some(cipo.get_problems()));
    fs::remove_file(&settings).unwrap();
    app.reload();
    assert_eq!(shown(), None, "there's nothing left to read");
}

#[test]
fn everything_in_the_bar_fits_the_smallest_window() {
    let (folder, app) = open();
    let (window, cipo) = (app.window(), app.window().global::<Cipo>());
    fs::write(folder.path().join(".cipo/cipo.toml"), "max_working = 3").unwrap();
    app.reload();
    mock_elapsed_time(Duration::from_secs(1));
    app.send(Message::Select("card".into()));
    cipo.set_needing(12);
    let sizes_with_tree_shown_or_hidden = [
        (300., true),
        (300., false),
        (480., true),
        (560., true),
        (560., false),
        (800., true),
        (1280., true),
    ];
    for (width, sidebar) in sizes_with_tree_shown_or_hidden {
        cipo.set_sidebar(sidebar);
        window
            .window()
            .set_size(slint::LogicalSize::new(width, 320.));
        mock_elapsed_time(Duration::from_millis(16));
        let places = in_the_bar(window);
        assert_eq!(places.len(), 7, "{places:?}");
        // Below 560 px the tree takes turns with the rest, below the bar.
        let left = if sidebar && width >= 560. { 264. } else { 0. };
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
    let cipo = app.window().global::<Cipo>();
    press(app.window(), "Payment decisions");
    assert_eq!(selected(&app), "Payment decisions");
    assert!(!cipo.get_focus());
    press(app.window(), "Payment decisions");
    assert!(cipo.get_focus());
    assert!(!cipo.get_terminal());
    assert_eq!(cipo.get_text().row_count(), 6);
    press(app.window(), "Back to the map");
    assert!(!cipo.get_focus());
    assert_eq!(selected(&app), "Payment decisions");
}

#[test]
fn a_sleeping_agent_shows_its_recap_and_links_lead_on() {
    let (_folder, app) = open();
    let cipo = app.window().global::<Cipo>();
    app.send(Message::Open("mail".into()));
    assert!(cipo.get_focus() && !cipo.get_terminal());
    cipo.invoke_go_to("node:paynote".into());
    assert_eq!(selected(&app), "Payment decisions");
    app.send(Message::Open("pay".into()));
    assert!(
        cipo.get_terminal(),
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
    let cipo = app.window().global::<Cipo>();
    press(app.window(), "Edges: Branches");
    mock_elapsed_time(Duration::from_millis(16));
    press(app.window(), "Groups");
    assert_eq!(cipo.get_followed().label, "Groups");
    assert_eq!(
        titles(&app)[..3],
        ["Holiday sale", "Stock sync", "Email receipts"]
    );
    assert_eq!(cipo.get_cards().row_count(), 22);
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
    let cipo = app.window().global::<Cipo>();
    cipo.invoke_create(Kind::Terminal, "sale".into());
    let project = cipo_core::Project::load(folder.path()).unwrap();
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
    let file = folder.path().join(".cipo/nodes/alone.md");
    fs::write(&file, "+++\nkind = \"note\"\ntitle = \"Alone\"\n+++\n").unwrap();
    app.reload();
    // Somebody deletes it, and the user clicks before the window has noticed.
    fs::remove_file(&file).unwrap();
    window
        .global::<Cipo>()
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
    assert_eq!(window.global::<Cipo>().get_problem(), "");
}

#[test]
fn a_mistake_in_a_file_is_reported_and_changes_nothing() {
    let (folder, app) = open();
    let file = folder.path().join(".cipo/nodes/pay.md");
    let good = fs::read_to_string(&file).unwrap();
    fs::write(&file, good.replace("agent", "agnet")).unwrap();
    app.reload();
    mock_elapsed_time(Duration::from_secs(1));
    let cipo = app.window().global::<Cipo>();
    assert_eq!(
        cipo.get_problem(),
        "pay.md, line 2: \"agnet\" isn't a kind of node"
    );
    assert_eq!(titles(&app).len(), 22);
    fs::write(&file, good.replace("Checkout", "Till")).unwrap();
    app.reload();
    assert_eq!(cipo.get_problem(), "");
    assert!(titles(&app).contains(&"Till".into()));
}

#[test]
fn shortcuts_work_after_a_terminal_and_with_a_menu_open() {
    let (_folder, app) = open();
    let window = app.window();
    let cipo = window.global::<Cipo>();
    let switch = [Key::Control.into(), Key::Shift.into(), ' '];
    app.send(Message::Open("dev".into()));
    mock_elapsed_time(Duration::from_millis(16));
    assert!(cipo.get_terminal());
    for focus in [false, true, false] {
        keys(window, &switch);
        assert_eq!(cipo.get_focus(), focus);
    }

    let menu = || ElementHandle::find_by_accessible_label(window, "Terminal").count();
    assert_eq!(menu(), 0);
    press(window, "New node");
    mock_elapsed_time(Duration::from_millis(16));
    assert!(menu() > 0);
    keys(window, &[Key::Escape.into()]);
    assert_eq!(menu(), 0);
}

#[test]
fn the_settings_screen_saves_into_cipo_toml() {
    let (folder, app) = open();
    let window = app.window();
    let file = folder.path().join(".cipo/cipo.toml");
    fs::write(&file, "# Ours\nmax_working_agents = 3\n").unwrap();
    app.reload();
    mock_elapsed_time(Duration::from_millis(16));
    let has = |label: &str| {
        ElementHandle::find_by_accessible_label(window, label)
            .next()
            .is_some()
    };
    assert!(!has("Working agents, at most"));
    keys(window, &[Key::Control.into(), ',']);
    assert!(has("Working agents, at most"), "Ctrl+comma opens it");
    window.global::<Cipo>().invoke_save_settings(4, 45);
    mock_elapsed_time(Duration::from_millis(16));
    let text = fs::read_to_string(&file).unwrap();
    assert!(
        text.contains("# Ours") && text.contains("max_working_agents = 4"),
        "{text}"
    );
    assert!(text.contains("sleep_after_minutes = 45"), "{text}");
    assert_eq!(window.global::<Cipo>().get_sleep_after(), 45);
}

#[test]
fn a_colour_theme_picked_in_settings_is_used_at_once_and_kept_on_this_computer() {
    let (folder, app) = open();
    let window = app.window();
    let theme = window.global::<Theme>();
    assert_eq!(
        window.global::<Cipo>().get_color_theme(),
        ColorThemeChoice::FollowSystem
    );
    // The testing backend says nothing about light or dark, like many Linux desktops: Cipó stays dark.
    mock_elapsed_time(Duration::from_secs(3));
    assert!(!theme.get_is_light());
    keys(window, &[Key::Control.into(), ',']);
    press(window, "Light");
    mock_elapsed_time(Duration::from_millis(16));
    assert!(theme.get_is_light(), "without pressing Save");
    let local = fs::read_to_string(folder.path().join(".cipo/.local/running.toml")).unwrap();
    assert!(local.contains("color_theme = \"light\""), "{local}");
    assert!(!folder.path().join(".cipo/cipo.toml").exists());
    press(window, "System");
    mock_elapsed_time(Duration::from_millis(16));
    assert!(!theme.get_is_light(), "the system still says nothing");
}

#[test]
fn black_and_white_is_a_light_theme_with_only_black_and_white() {
    let (folder, app) = open();
    let window = app.window();
    let theme = window.global::<Theme>();
    keys(window, &[Key::Control.into(), ',']);
    press(window, "Black and white");
    mock_elapsed_time(Duration::from_millis(16));
    assert!(theme.get_is_black_and_white());
    assert!(theme.get_is_light(), "black ink on white paper");
    let local = fs::read_to_string(folder.path().join(".cipo/.local/running.toml")).unwrap();
    assert!(
        local.contains("color_theme = \"black-and-white\""),
        "{local}"
    );
    let black_or_white = |color: slint::Color| {
        let (r, g, b) = (color.red(), color.green(), color.blue());
        (r, g, b) == (0, 0, 0) || (r, g, b) == (255, 255, 255)
    };
    let colors = [
        ("side", theme.get_side()),
        ("stage", theme.get_stage()),
        ("text", theme.get_text()),
        ("selected", theme.get_pink()),
        ("ink on selected", theme.get_ink()),
        ("card", theme.get_card()),
        ("note card", theme.get_card_note()),
        ("terminal card", theme.get_card_terminal()),
        ("lavender edge", theme.get_lavender()),
        ("working", theme.get_working()),
        ("needs you", theme.get_yellow()),
        ("terminal", theme.get_terminal()),
    ];
    for (name, color) in colors {
        assert!(black_or_white(color), "{name}: {color:?}");
    }
    // What's selected is inverted, with its ink on it.
    assert_ne!(theme.get_pink(), theme.get_ink());
    assert_ne!(theme.get_pink(), theme.get_stage());
    press(window, "Dark");
    mock_elapsed_time(Duration::from_millis(16));
    assert!(!theme.get_is_black_and_white());
    assert!(!theme.get_is_light());
}

#[test]
fn the_settings_save_their_numbers_after_a_pause_or_when_they_close() {
    let (folder, app) = open();
    let window = app.window();
    let file = folder.path().join(".cipo/cipo.toml");
    let saved = || fs::read_to_string(&file).unwrap_or_default();
    keys(window, &[Key::Control.into(), ',']);
    // The label beside it has the same words.
    let working_agents_at_most = || {
        ElementHandle::find_by_accessible_label(window, "Working agents, at most")
            .find(|element| element.accessible_role() == Some(AccessibleRole::Spinbox))
            .unwrap()
    };
    working_agents_at_most().invoke_accessible_increment_action();
    mock_elapsed_time(Duration::from_millis(100));
    assert!(!saved().contains("max_working_agents"), "not while typing");
    mock_elapsed_time(Duration::from_millis(800));
    assert!(saved().contains("max_working_agents = 10"), "{}", saved());
    working_agents_at_most().invoke_accessible_increment_action();
    keys(window, &[Key::Escape.into()]);
    assert!(saved().contains("max_working_agents = 11"), "{}", saved());
}
