//! The table of edges in the real window, and who has the keyboard afterwards.

mod shop;

use cipo::{
    Message, TableMessage,
    ui::{Hue, Keyboard, LinkList, Pattern},
};
use cipo_core::{
    Actor, Command, EdgeDirection, Kind, Link, NewEdge, OtherEnd, ProgramStatuses, store,
};
use i_slint_backend_testing::{AccessibleRole, ElementHandle, mock_elapsed_time};
use shop::*;
use slint::{ComponentHandle, LogicalSize, Model, platform::Key, platform::WindowEvent};
use std::fs;

impl Shop {
    fn select(&self, id: &str) {
        self.app.send(Message::Select(id.into()));
        mock_elapsed_time(FRAME);
    }

    /// Ctrl+Shift+E.
    fn edge_keys(&self) {
        let keys = [Key::Control, Key::Shift];
        for key in keys {
            self.send(WindowEvent::KeyPressed { text: key.into() });
        }
        self.write("e");
        for key in keys {
            self.send(WindowEvent::KeyReleased { text: key.into() });
        }
        mock_elapsed_time(FRAME);
    }

    /// The keyboard, and where in the table of edges it is.
    fn at(&self) -> (Keyboard, String) {
        (
            self.cipo().get_keyboard(),
            self.cipo().get_keyboard_key().into(),
        )
    }

    fn rows(&self) -> Vec<String> {
        let rows = self.cipo().get_edges();
        rows.iter()
            .map(|row| format!("{} {}", row.kind.label, row.other.title))
            .collect()
    }

    fn offers(&self) -> Vec<String> {
        self.cipo()
            .get_offers()
            .iter()
            .map(|offer| offer.label.into())
            .collect()
    }

    /// The edges in the file of a node: the kind and the ID.
    fn edges(&self, id: &str) -> Vec<(String, String)> {
        let node = self.project().get(id).unwrap().clone();
        node.edges
            .into_iter()
            .map(|edge| (edge.kind, edge.to))
            .collect()
    }

    fn settings(&self) -> String {
        fs::read_to_string(self.folder.path().join(".cipo/cipo.toml")).unwrap_or_default()
    }

    fn toast(&self) -> String {
        self.cipo().get_toast().text.into()
    }

    /// As `cipo mcp` does it, and the window hears of it.
    fn claude(&self, command: Command) {
        let (claude, nothing) = (Actor::Agent("x".into()), ProgramStatuses::new());
        let done = store::change(self.folder.path(), command, &claude, &nothing);
        done.unwrap().unwrap();
        self.reload();
    }

    fn id_of(&self, title: &str) -> String {
        let nodes = self.project().nodes;
        nodes
            .into_iter()
            .find(|node| node.title == title)
            .expect(title)
            .id
    }
}

/// Alpha branches to Beta and Tasks and groups Empty, and its table is open.
fn open_with_two_kinds() -> Shop {
    let shop = open();
    shop.replace(
        "a",
        "kind = \"branches\" }",
        "kind = \"branches\" }, { to = \"t\", kind = \"branches\" }, { to = \"e\", kind = \"groups\" }",
    );
    shop.reload();
    shop.select("a");
    shop.edge_keys();
    mock_elapsed_time(PAUSE);
    shop
}

fn start_rename(shop: &Shop, row: &str) {
    let rename = TableMessage::Rename(row.into());
    shop.app.send(Message::Table(rename));
    mock_elapsed_time(FRAME);
}

fn rename_kind(from: &str, to: &str) -> Command {
    Command::EditKind {
        kind: from.into(),
        name: Some(to.into()),
        line: None,
        color: None,
    }
}

fn link(from: &str, to: &str, kind: &str) -> Link {
    Link {
        from: from.into(),
        to: to.into(),
        kind: kind.into(),
    }
}

fn edge(kind: &str, to: &str) -> (String, String) {
    (kind.into(), to.into())
}

fn node_field() -> (Keyboard, String) {
    (Keyboard::Link, "node".into())
}

fn cell(link: &str, control: &str) -> (Keyboard, String) {
    (Keyboard::Edge, format!("{link}\n{control}"))
}

#[test]
fn a_new_node_gets_its_edges_with_the_keyboard_alone() {
    let shop = open();
    shop.click_on("New node");
    shop.click_on("Note");
    shop.write("Payments");
    shop.keys(&[Key::Return]);
    assert!(shop.cipo().get_table());
    assert_eq!(shop.at(), node_field());
    let id = shop.id_of("Payments");

    shop.write("tas");
    assert_eq!(shop.offers(), ["Tasks", "Create note \"tas\""]);
    shop.keys(&[Key::Return]);
    assert_eq!(shop.edges(&id), [edge("branches", "t")]);
    assert_eq!(shop.rows(), ["Branches Tasks"]);
    assert_eq!(
        (shop.at(), shop.cipo().get_link_node()),
        (node_field(), "".into())
    );

    // The cursor is ready for the next one.
    shop.write("empty");
    shop.keys(&[Key::Return]);
    assert_eq!(shop.edges(&id).len(), 2);
    assert_eq!(shop.cipo().get_selected().title, "Payments");
}

#[test]
fn escape_and_a_child_of_a_node_leave_the_table_closed() {
    let shop = open();
    shop.click_on("New node");
    shop.click_on("Note");
    shop.write("Payments");
    shop.keys(&[Key::Escape]);
    assert!(!shop.cipo().get_table());
    let from = Some("a".into());
    shop.app.send(Message::Create {
        kind: Kind::Note,
        from,
    });
    mock_elapsed_time(FRAME);
    shop.write("Inside");
    shop.keys(&[Key::Return]);
    assert!(!shop.cipo().get_table());
}

#[test]
fn a_new_kind_and_a_new_note_are_made_with_one_edge_and_undone_together() {
    let shop = open();
    shop.select("a");
    shop.click_on("Show edges");
    shop.click_on("Kind of edge");
    shop.write("Blocks");
    assert_eq!(shop.offers(), ["Create \"Blocks\""]);
    // Tab picks it too.
    shop.keys(&[Key::Tab]);
    assert_eq!(shop.at(), node_field());
    assert!(shop.cipo().get_link_is_new());
    assert_eq!(
        shop.settings(),
        "",
        "nothing is stored before the first edge"
    );

    shop.click_on("Change pattern of Blocks");
    shop.click_on("Dots");
    assert_eq!(shop.cipo().get_link_look().pattern, Pattern::Dots);
    assert_eq!(shop.at(), node_field(), "back from the menu");
    shop.write("Payments");
    assert_eq!(shop.offers(), ["Create note \"Payments\""]);
    shop.keys(&[Key::Return]);
    let id = shop.id_of("Payments");
    assert_eq!(
        shop.edges("a"),
        [edge("branches", "b"), edge("Blocks", &id)]
    );
    assert!(
        shop.settings().contains("[edges.Blocks]\nline = \"dots\""),
        "{}",
        shop.settings()
    );
    assert_eq!(shop.toast(), "", "nothing is lost");

    // The field is empty, so there's no typing to undo.
    shop.undo_keys();
    assert_eq!(shop.toast(), "Added \"Payments\"");
    shop.undo_keys();
    assert!(!shop.has(&id));
    assert_eq!(shop.edges("a"), [edge("branches", "b")]);
    assert_eq!(shop.settings(), "");
    assert_eq!((shop.toast(), shop.at()), ("".into(), node_field()));
    assert_eq!(shop.cipo().get_selected().title, "Alpha");
}

#[test]
fn a_kind_that_was_only_typed_is_not_made() {
    let shop = open();
    shop.select("a");
    shop.click_on("Show edges");
    shop.click_on("Kind of edge");
    shop.write("bra");
    shop.click_on("Other node");
    shop.write("Tasks");
    shop.keys(&[Key::Return]);
    assert_eq!(shop.edges("a").len(), 1, "the kind comes first");
    assert_eq!(shop.at(), (Keyboard::Link, "kind".into()));
    assert_eq!(shop.offers(), ["Branches", "Create \"Bra\""]);
    shop.keys(&[Key::Return]);
    assert_eq!(
        shop.edges("a"),
        [edge("branches", "b"), edge("branches", "t")]
    );
    assert_eq!(shop.at(), node_field());
}

#[test]
fn an_edge_is_removed_with_the_keyboard_and_the_next_row_follows() {
    let shop = open();
    for to in ["e", "t"] {
        shop.claude(Command::AddEdge(cipo_core::NewEdge {
            node: "a".into(),
            way: cipo_core::EdgeDirection::Out,
            other: cipo_core::OtherEnd::Node(to.into()),
            kind: "groups".into(),
            line: None,
        }));
    }
    shop.select("a");
    shop.edge_keys();
    assert_eq!(
        shop.rows(),
        ["Branches Beta", "Groups Empty", "Groups Tasks"]
    );
    let key = |to: &str, kind: &str| format!("a\n{to}\n{kind}");
    // Back over the fields, and up the rows.
    while shop.at() != cell(&key("t", "groups"), "remove") {
        shop.keys(&[Key::Shift, Key::Backtab]);
    }
    shop.keys(&[Key::UpArrow]);
    shop.keys(&[Key::Return]);
    assert_eq!(shop.rows(), ["Branches Beta", "Groups Tasks"]);
    assert_eq!(shop.toast(), "Removed \"Alpha\" → \"Empty\"");
    assert_eq!(shop.at(), cell(&key("t", "groups"), "remove"));
    shop.keys(&[Key::Return]);
    assert_eq!(shop.rows(), ["Branches Beta"]);
    assert_eq!(shop.at(), node_field(), "it was the last row");
    shop.undo_keys();
    assert_eq!(shop.rows(), ["Branches Beta", "Groups Tasks"]);
    assert_eq!(shop.toast(), "Removed \"Alpha\" → \"Empty\"");
    shop.undo_keys();
    assert_eq!(shop.rows().len(), 3);
    assert_eq!(shop.toast(), "");
}

#[test]
fn a_click_right_after_the_rows_have_moved_does_nothing() {
    let shop = open();
    shop.select("a");
    shop.click_on("Show edges");
    mock_elapsed_time(PAUSE);
    let remove = centre(&shop.find("Remove edge to Beta").unwrap());
    shop.claude(Command::RemoveEdge(link("a", "b", "branches")));
    shop.claude(Command::AddEdge(cipo_core::NewEdge {
        node: "a".into(),
        way: cipo_core::EdgeDirection::Out,
        other: cipo_core::OtherEnd::Node("t".into()),
        kind: "groups".into(),
        line: None,
    }));
    shop.click(remove);
    assert_eq!(shop.edges("a").len(), 1, "it was meant for another edge");
    mock_elapsed_time(PAUSE);
    shop.click(remove);
    assert_eq!(shop.edges("a").len(), 0);
}

#[test]
fn the_keyboard_goes_on_when_somebody_else_removes_its_row() {
    let shop = open();
    shop.select("a");
    shop.edge_keys();
    while shop.at().0 != Keyboard::Edge {
        shop.keys(&[Key::Shift, Key::Backtab]);
    }
    shop.claude(Command::RemoveEdge(link("a", "b", "branches")));
    assert_eq!(shop.at(), node_field());
    shop.write("ta");
    assert_eq!(shop.cipo().get_link_node(), "ta");
}

#[test]
fn a_kind_is_renamed_from_its_row() {
    let shop = open();
    shop.select("a");
    shop.click_on("Show edges");
    mock_elapsed_time(PAUSE);
    let kind = ElementHandle::find_by_accessible_label(shop.app.window(), "Branches");
    let mut kind = kind.filter(|e| e.accessible_role() == Some(AccessibleRole::Button));
    let kind = centre(&kind.next().unwrap());
    shop.click(kind);
    assert!(!shop.cipo().get_naming());
    shop.click(kind);
    assert_eq!(shop.at().0, Keyboard::Name);
    shop.write("Leads to");
    shop.keys(&[Key::Return]);
    assert_eq!(shop.edges("a"), [edge("Leads to", "b")]);
    assert_eq!(shop.toast(), "Renamed \"Branches\" to \"Leads to\"");
    assert_eq!(
        shop.cipo().get_followed().label,
        "Leads to",
        "the tree goes on with it"
    );
    assert_eq!(shop.at(), cell("a\nb\nLeads to", "kind"));

    // With the keyboard, and Escape.
    shop.keys(&[Key::F2]);
    shop.write("X");
    shop.keys(&[Key::Escape]);
    assert_eq!(shop.edges("a"), [edge("Leads to", "b")]);
    assert_eq!(shop.at(), cell("a\nb\nLeads to", "kind"));
    shop.undo_keys();
    assert_eq!(shop.edges("a"), [edge("branches", "b")]);
    assert_eq!(shop.cipo().get_followed().label, "Branches");
}

#[test]
fn a_name_that_another_kind_has_stays_in_its_field() {
    let shop = open();
    shop.replace(
        "a",
        "kind = \"branches\" }",
        "kind = \"branches\" }, { to = \"t\", kind = \"groups\" }",
    );
    shop.reload();
    shop.select("a");
    shop.edge_keys();
    shop.app.send(Message::Table(TableMessage::Rename(
        "a\nb\nbranches".into(),
    )));
    mock_elapsed_time(FRAME);
    shop.write("Groups");
    shop.keys(&[Key::Return]);
    assert_eq!(shop.cipo().get_problem(), "\"Groups\" already exists.");
    assert_eq!(shop.at().0, Keyboard::Name);
    shop.write("2");
    shop.keys(&[Key::Return]);
    assert_eq!(shop.edges("a")[0], edge("Groups2", "b"));
    assert_eq!(shop.cipo().get_problem(), "");
}

#[test]
fn a_renamed_kinds_field_moves_when_its_row_goes() {
    let shop = open();
    shop.replace(
        "a",
        "kind = \"branches\" }",
        "kind = \"branches\" }, { to = \"t\", kind = \"branches\" }",
    );
    shop.reload();
    shop.select("a");
    shop.edge_keys();
    shop.app.send(Message::Table(TableMessage::Rename(
        "a\nb\nbranches".into(),
    )));
    mock_elapsed_time(FRAME);
    shop.write("Leads");
    shop.claude(Command::RemoveEdge(link("a", "b", "branches")));
    shop.write(" to");
    shop.keys(&[Key::Return]);
    assert_eq!(shop.edges("a"), [edge("Leads to", "t")]);
}

#[test]
fn another_pattern_for_a_kind_shows_everywhere() {
    let shop = open();
    shop.select("a");
    shop.click_on("Show edges");
    mock_elapsed_time(PAUSE);
    shop.click_on("Change pattern of Branches");
    shop.click_on("Dash, dot");
    assert!(shop.settings().contains("line = \"dash-dot\""));
    let cipo = shop.cipo();
    assert_eq!(
        cipo.get_edges().row_data(0).unwrap().kind.pattern,
        Pattern::DashDot
    );
    assert!(
        cipo.get_lines()
            .iter()
            .all(|line| line.pattern == Pattern::DashDot)
    );
    assert_eq!(cipo.get_followed().pattern, Pattern::DashDot);
    assert_eq!(shop.toast(), "Changed the look of \"Branches\"");
    shop.undo_keys();
    assert_eq!(cipo.get_followed().pattern, Pattern::Solid);
}

#[test]
fn another_colour_for_a_kind_shows_everywhere_and_keeps_its_pattern() {
    let shop = open();
    shop.select("a");
    shop.click_on("Show edges");
    mock_elapsed_time(PAUSE);
    let cipo = shop.cipo();
    assert_eq!(cipo.get_followed().hue, Hue::Rose);
    shop.click_on("Change colour of Branches");
    shop.click_on("Green");
    let settings = shop.settings();
    assert!(settings.contains("color = \"green\""), "{settings}");
    assert!(settings.contains("line = \"solid\""), "{settings}");
    assert_eq!(cipo.get_edges().row_data(0).unwrap().kind.hue, Hue::Green);
    assert!(cipo.get_lines().iter().all(|line| line.hue == Hue::Green));
    assert_eq!(cipo.get_followed().hue, Hue::Green);
    assert_eq!(cipo.get_followed().pattern, Pattern::Solid);
    assert_eq!(shop.toast(), "Changed the look of \"Branches\"");
    shop.undo_keys();
    assert_eq!(cipo.get_followed().hue, Hue::Rose);
}

#[test]
fn tab_stays_in_the_settings_and_reaches_every_colour() {
    let shop = open_with_two_kinds();
    shop.keys(&[Key::Escape]);
    shop.click_on("Settings");
    mock_elapsed_time(FRAME);
    let mut reached = Vec::new();
    for _ in 0..60 {
        shop.keys(&[Key::Tab]);
        let (keyboard, key) = shop.at();
        assert_ne!(keyboard, Keyboard::Sidebar, "Tab left the card for {key:?}");
        reached.push(key);
    }
    for key in [
        "settings-color\ngroups\nBlue",
        "settings-color\nbranches\nRose",
        "settings-close",
    ] {
        assert!(
            reached.iter().any(|reached| reached == key),
            "{key:?} in {reached:?}"
        );
    }
    shop.keys(&[Key::Escape]);
    shop.click_on("Settings");
    mock_elapsed_time(FRAME);
    shop.keys(&[Key::Backtab]);
    assert_eq!(
        shop.at().1,
        "settings-close",
        "Shift+Tab from the first control"
    );
}

#[test]
fn the_settings_card_stays_inside_a_short_window() {
    let shop = open_with_two_kinds();
    shop.keys(&[Key::Escape]);
    let (width, height) = (700., 360.);
    shop.app
        .window()
        .window()
        .set_size(LogicalSize::new(width, height));
    mock_elapsed_time(FRAME);
    shop.send(WindowEvent::KeyPressed {
        text: Key::Control.into(),
    });
    shop.write(",");
    shop.send(WindowEvent::KeyReleased {
        text: Key::Control.into(),
    });
    mock_elapsed_time(FRAME);
    let card = shop.find("Settings card").expect("the settings are open");
    let card_top = card.absolute_position().y;
    let card_bottom = card_top + card.size().height;
    assert!(
        card_top >= 0. && card_bottom <= height,
        "{card_top} to {card_bottom}"
    );
    shop.keys(&[Key::Backtab]);
    mock_elapsed_time(FRAME);
    let close = shop.find("Close").unwrap();
    let close_bottom = close.absolute_position().y + close.size().height;
    assert!(
        close_bottom <= card_bottom + 0.5,
        "Close is scrolled into view: {close_bottom} below {card_bottom}"
    );
}

#[test]
fn the_settings_screen_recolours_every_kind_in_use() {
    let shop = open_with_two_kinds();
    shop.keys(&[Key::Escape]);
    shop.click_on("Settings");
    mock_elapsed_time(FRAME);
    assert!(
        shop.find("Working agents, at most").is_some(),
        "the gear opens it"
    );
    shop.click_on("Blue for Groups");
    let settings = shop.settings();
    assert!(settings.contains("[edges.groups]"), "{settings}");
    assert!(settings.contains("color = \"blue\""), "{settings}");
    let groups = shop
        .cipo()
        .get_kinds()
        .iter()
        .find(|kind| kind.name == "groups");
    assert_eq!(groups.unwrap().hue, Hue::Blue);
    assert!(
        shop.find("Working agents, at most").is_some(),
        "the settings stay open"
    );
}

#[test]
fn the_table_gives_the_keyboard_back() {
    let shop = open();
    shop.app.send(Message::Open("b".into()));
    mock_elapsed_time(FRAME);
    shop.edge_keys();
    assert_eq!(shop.at(), node_field());
    assert!(shop.cipo().get_focus());
    shop.keys(&[Key::Escape]);
    assert!(!shop.cipo().get_table());
    assert_eq!(shop.cipo().get_keyboard(), Keyboard::Content);

    shop.edge_keys();
    assert_eq!(shop.at(), node_field());
    shop.edge_keys();
    assert!(!shop.cipo().get_table(), "from inside, it closes");
    assert_eq!(shop.cipo().get_keyboard(), Keyboard::Content);
}

#[test]
fn half_typed_text_stays_when_files_change() {
    let shop = open();
    shop.select("a");
    shop.edge_keys();
    shop.write("tas");
    shop.replace("a", "title = \"Alpha\"", "title = \"Alpha 2\"");
    shop.reload();
    assert_eq!(shop.cipo().get_link_node(), "tas");
    shop.write("k");
    assert_eq!(shop.cipo().get_link_node(), "task");
    assert_eq!(shop.offers()[0], "Tasks");
    assert_eq!(shop.at(), node_field());
    // The chosen one is gone, and what Enter picks now is no longer it.
    shop.claude_deletes("t");
    shop.reload();
    assert_eq!(shop.offers(), ["Create note \"task\""]);
    shop.keys(&[Key::Return]);
    assert_eq!(shop.edges("a").len(), 1, "nobody chose to make a note");
}

#[test]
fn a_click_in_the_list_picks_and_a_click_elsewhere_closes_it() {
    let shop = open();
    shop.select("a");
    shop.edge_keys();
    shop.click_on("Other node");
    let is_open = || shop.cipo().get_link_list() == LinkList::Nodes;
    assert!(is_open());
    assert_eq!(shop.cipo().get_marked(), -1, "Enter alone adds nothing");
    shop.keys(&[Key::Return]);
    assert_eq!(shop.edges("a").len(), 1);
    shop.click(slint::LogicalPosition::new(600., 100.));
    assert!(!is_open());
    assert!(!shop.cipo().get_has_selection(), "it's on the empty map");
    shop.write("Stray");
    shop.keys(&[Key::Return]);
    assert!(
        shop.project()
            .nodes
            .iter()
            .all(|n| !n.title.contains("Stray"))
    );

    shop.select("a");
    shop.edge_keys();
    shop.click_on("Other node");
    mock_elapsed_time(PAUSE);
    let offers = ElementHandle::find_by_accessible_label(shop.app.window(), "Tasks");
    let mut offers = offers.filter(|e| e.accessible_role() == Some(AccessibleRole::ListItem));
    shop.click(centre(&offers.next().unwrap()));
    assert_eq!(shop.edges("a").len(), 2);
}

#[test]
fn a_click_on_a_card_beside_the_list_takes_the_keyboard_there() {
    let shop = open();
    shop.select("a");
    shop.edge_keys();
    shop.write("Str");
    assert!(shop.cipo().get_link_list() == LinkList::Nodes);
    let table = shop.find("Edges").unwrap().absolute_position().y;
    let buttons = ElementHandle::find_by_accessible_label(shop.app.window(), "Beta");
    let buttons = buttons.filter(|e| e.accessible_role() == Some(AccessibleRole::Button));
    // Its row is in the tree, and it's in the table too.
    let mut cards = buttons
        .map(|button| centre(&button))
        .filter(|at| at.x > 264. && at.y < table);
    shop.click(cards.next().unwrap());
    assert_eq!(shop.at(), (Keyboard::Card, "b".into()));
    assert_eq!(shop.cipo().get_selected().title, "Beta");
    let count = shop.project().nodes.len();
    shop.write("ay");
    shop.keys(&[Key::Return]);
    assert_eq!(shop.project().nodes.len(), count);
    assert!(shop.cipo().get_focus(), "Enter opens the card");
}

#[test]
fn everything_in_the_table_fits_the_smallest_window() {
    let shop = open();
    shop.select("a");
    shop.app
        .window()
        .window()
        .set_size(LogicalSize::new(560., 320.));
    shop.click_on("Show edges");
    shop.keys(&[]);
    shop.click_on("Kind of edge");
    shop.write("New");
    shop.keys(&[Key::Return]);
    for label in [
        "Change pattern of Branches",
        "Change colour of Branches",
        "Remove edge to Beta",
        "To the other node",
        "Change pattern of New",
        "Kind of edge",
        "Other node",
    ] {
        let element = shop.find(label).expect(label);
        let (at, size) = (element.absolute_position(), element.size());
        assert!(
            at.x >= 264. && at.x + size.width <= 560.,
            "{label}: {at:?} {size:?}"
        );
        assert!(
            at.y >= 100. && at.y + size.height <= 320.,
            "{label}: {at:?} {size:?}"
        );
        assert!(size.width >= 28. && size.height >= 30., "{label}: {size:?}");
    }
}

#[test]
fn a_long_list_shows_what_is_marked() {
    let shop = open();
    for n in 0..1000 {
        let text = format!("+++\nkind = \"note\"\ntitle = \"Item {n:03}\"\n+++\n");
        fs::write(shop.file(&format!("n{n}")), text).unwrap();
    }
    shop.reload();
    shop.select("a");
    shop.edge_keys();
    shop.write("item");
    for _ in 0..40 {
        shop.keys(&[Key::DownArrow]);
    }
    let mark = shop.cipo().get_offers().row_data(40).unwrap().label;
    let element = ElementHandle::find_by_accessible_label(shop.app.window(), &mark)
        .find(|e| e.accessible_role() == Some(AccessibleRole::ListItem))
        .expect("it's drawn");
    assert_eq!(element.accessible_item_selected(), Some(true));
    // Up from the first one goes round to the last.
    for _ in 0..41 {
        shop.keys(&[Key::UpArrow]);
    }
    assert_eq!(shop.cipo().get_marked(), 1000);
}

#[test]
fn a_terminal_in_focus_keeps_the_keyboard_when_the_mouse_opens_the_table() {
    let shop = open();
    fs::write(
        shop.file("s"),
        "+++\nkind = \"terminal\"\ntitle = \"Shell\"\n+++\n",
    )
    .unwrap();
    shop.reload();
    shop.app.send(Message::Open("s".into()));
    mock_elapsed_time(FRAME);
    let keys = std::rc::Rc::new(std::cell::Cell::new(0));
    let count = keys.clone();
    shop.cipo()
        .on_screen_key(move |_, down| count.set(count.get() + usize::from(down)));
    shop.write("a");
    assert_eq!(keys.get(), 1);
    shop.click_on("Show edges");
    shop.write("b");
    assert_eq!(keys.get(), 2);

    // The shortcut works there too, and Escape gives the keyboard back.
    shop.edge_keys();
    assert_eq!(shop.at(), node_field());
    let before = keys.get();
    shop.write("c");
    assert_eq!(keys.get(), before);
    shop.keys(&[Key::Escape]);
    shop.keys(&[Key::Escape]);
    assert!(!shop.cipo().get_table());
    shop.write("d");
    assert_eq!(keys.get(), before + 1);
}

#[test]
fn the_other_node_is_selected_from_its_row_and_the_table_follows() {
    let shop = open();
    shop.select("a");
    shop.edge_keys();
    shop.write("half");
    while shop.at() != cell("a\nb\nbranches", "node") {
        shop.keys(&[Key::Shift, Key::Backtab]);
    }
    shop.keys(&[Key::Return]);
    assert_eq!(shop.cipo().get_selected().title, "Beta");
    assert_eq!(shop.rows(), ["Branches Alpha"]);
    assert_eq!(
        shop.cipo().get_link_node(),
        "",
        "that was for the other one"
    );
    assert_eq!(
        shop.at(),
        cell("a\nb\nbranches", "node"),
        "it's the same edge"
    );
    shop.keys(&[Key::Return]);
    assert_eq!(shop.cipo().get_selected().title, "Alpha");
}

#[test]
fn what_was_written_in_a_note_is_saved_when_the_table_gets_the_keyboard() {
    let shop = open();
    shop.edit("e");
    shop.write("Mine");
    shop.edge_keys();
    assert_eq!(shop.body("e"), "Mine");
    assert_eq!(shop.at(), node_field());
}

#[test]
fn an_untouched_field_follows_somebody_elses_name() {
    let shop = open_with_two_kinds();
    start_rename(&shop, "a\ne\ngroups");
    shop.claude(rename_kind("groups", "sets"));
    shop.click_on("Tasks");
    assert_eq!(shop.edges("a")[2], edge("sets", "e"));
    assert_eq!(shop.cipo().get_problem(), "");
}

#[test]
fn a_typed_name_asks_before_it_replaces_somebody_elses() {
    let shop = open_with_two_kinds();
    start_rename(&shop, "a\ne\ngroups");
    shop.write("Bundles");
    shop.claude(rename_kind("groups", "sets"));
    shop.keys(&[Key::Return]);
    assert_eq!(shop.edges("a")[2], edge("sets", "e"));
    assert_eq!(
        shop.cipo().get_problem(),
        "\"Groups\" is now called \"Sets\". Enter renames it anyway."
    );
    shop.keys(&[Key::Return]);
    assert_eq!(shop.edges("a")[2], edge("Bundles", "e"));
    assert_eq!(shop.cipo().get_problem(), "");
}

#[test]
fn a_typed_name_that_must_wait_says_so_when_its_row_goes_out_of_sight() {
    let shop = open_with_two_kinds();
    start_rename(&shop, "a\ne\ngroups");
    shop.write("Bundles");
    shop.claude(rename_kind("groups", "sets"));
    shop.click_on("Tasks");
    assert_eq!(shop.edges("a")[2], edge("sets", "e"));
    assert!(!shop.cipo().get_naming());
    assert_eq!(
        shop.cipo().get_problem(),
        "\"Groups\" isn't renamed: it's now called \"Sets\"."
    );
}

#[test]
fn the_rest_of_a_name_goes_nowhere_when_its_row_goes() {
    let shop = open_with_two_kinds();
    let nodes = shop.project().nodes.len();
    start_rename(&shop, "a\ne\ngroups");
    shop.write("Waits");
    shop.claude(Command::RemoveEdge(link("a", "e", "groups")));
    shop.write(" for me");
    shop.keys(&[Key::Return]);
    assert_eq!(shop.cipo().get_link_node(), "");
    assert_eq!(shop.project().nodes.len(), nodes);
    assert_eq!(
        shop.edges("a"),
        [edge("branches", "b"), edge("branches", "t")]
    );
}

#[test]
fn a_click_on_another_row_of_a_kind_works_right_after_its_new_name() {
    let shop = open_with_two_kinds();
    start_rename(&shop, "a\nb\nbranches");
    shop.write("Leads to");
    shop.click_on("Remove edge to Tasks");
    assert_eq!(
        shop.edges("a"),
        [edge("Leads to", "b"), edge("groups", "e")]
    );
    assert_eq!(shop.cipo().get_problem(), "");
}

#[test]
fn a_pattern_can_be_chosen_right_after_a_new_name() {
    let shop = open_with_two_kinds();
    start_rename(&shop, "a\nb\nbranches");
    shop.write("Leads to");
    shop.click_on("Change pattern of Branches");
    shop.click_on("Dots");
    assert_eq!(shop.edges("a")[0], edge("Leads to", "b"));
    let settings = shop.settings();
    assert!(settings.contains("Leads to"), "{settings}");
    assert!(settings.contains("dots"), "{settings}");
    assert_eq!(shop.cipo().get_problem(), "");
}

#[test]
fn an_arrow_leads_to_where_a_nodes_inside_is_listed() {
    let shop = open_with_two_kinds();
    shop.keys(&[Key::Escape]);
    assert!(!shop.cipo().get_table());
    // Alpha leads to Tasks itself, so that's the main place, though Beta comes before it.
    let branch = |from: &str, to: &str| {
        Command::AddEdge(NewEdge {
            node: from.into(),
            way: EdgeDirection::Out,
            other: OtherEnd::Node(to.into()),
            kind: "branches".into(),
            line: None,
        })
    };
    shop.claude(branch("t", "e"));
    shop.claude(branch("b", "t"));
    let keys = || {
        let rows = shop.cipo().get_rows();
        let keys = rows.iter().map(|row| row.key.to_string());
        keys.collect::<Vec<_>>()
    };
    assert_eq!(keys(), ["a", "a/b", "a/b/t", "a/t", "a/t/e"]);
    assert_eq!(
        shop.cipo().get_rows().row_data(2).unwrap().inside_tip,
        "1 inside, shown under \"Alpha\""
    );
    assert!(shop.find("Collapse Tasks").is_some());
    shop.click_on("Go to what's inside Tasks");
    assert_eq!(shop.at(), (Keyboard::Row, "a/t".into()));
    assert_eq!(shop.cipo().get_selected_row(), "a/t");
    assert_eq!(shop.cipo().get_selected().title, "Tasks");
}

#[test]
fn a_taken_name_says_why_it_is_gone_after_any_click() {
    let shop = open_with_two_kinds();
    for elsewhere in ["Tasks", "Other node", "Remove edge to Empty"] {
        start_rename(&shop, "a\nb\nbranches");
        shop.write("Groups");
        shop.click_on(elsewhere);
        assert_eq!(shop.edges("a")[0], edge("branches", "b"));
        assert_eq!(
            shop.cipo().get_problem(),
            "\"Groups\" already exists.",
            "{elsewhere}"
        );
        // Only a click into a field takes two: it does nothing itself, so the reason waits for a step.
        shop.select("b");
        shop.select("a");
        assert_eq!(shop.cipo().get_problem(), "", "{elsewhere}");
        if !shop.cipo().get_table() {
            shop.edge_keys();
        }
        mock_elapsed_time(PAUSE);
    }
}
