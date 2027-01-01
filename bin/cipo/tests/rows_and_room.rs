//! What a click on a row or a card does with the keyboard, what comes into view, and where everything goes in a
//! narrow window. In the real window, on Slint's testing backend.

mod shop;

use cipo::{
    Message,
    ui::{Cipo, ColorThemeChoice, Keyboard, Theme},
};
use i_slint_backend_testing::{AccessibleRole, ElementHandle, mock_elapsed_time};
use shop::*;
use slint::{
    Color, ComponentHandle, LogicalPosition, LogicalSize, Model,
    platform::{Key, PointerEventButton, WindowEvent},
};
use std::{cell::RefCell, fs, rc::Rc, time::Duration};

/// Until the map has moved.
const GLIDE: Duration = Duration::from_millis(400);

#[derive(Debug)]
struct Place {
    left: f32,
    top: f32,
    right: f32,
    bottom: f32,
}

impl Shop {
    fn size(&self, width: f32, height: f32) {
        self.app
            .window()
            .window()
            .set_size(LogicalSize::new(width, height));
        mock_elapsed_time(GLIDE);
    }

    fn all(&self, label: &str) -> Vec<Place> {
        self.elements(label).iter().map(place).collect()
    }

    fn elements(&self, label: &str) -> Vec<ElementHandle> {
        let found = ElementHandle::find_by_accessible_label(self.app.window(), label);
        // Not the words in a button, which have the same label.
        found
            .filter(|element| element.accessible_role() != Some(AccessibleRole::Text))
            .collect()
    }

    /// The rows come before the cards. Nothing finds what's scrolled away.
    fn row(&self, label: &str) -> Place {
        self.all(label).swap_remove(0)
    }

    fn card(&self, label: &str) -> Place {
        self.all(label).pop().unwrap()
    }

    fn keyboard(&self) -> (Keyboard, String) {
        let cipo = self.cipo();
        (cipo.get_keyboard(), cipo.get_keyboard_key().into())
    }

    /// Enough loose notes to fill the tree several times.
    fn add_many(&self) {
        for n in 0..40 {
            let text = format!("+++\nkind = \"note\"\ntitle = \"Many {n:02}\"\n+++\nText\n");
            fs::write(self.file(&format!("n{n:02}")), text).unwrap();
        }
        self.reload();
        self.click_on("Fit all");
    }

    /// Everything that's typed, wherever it could end up.
    fn texts(&self) -> Vec<(String, String)> {
        let nodes = self.project().nodes.into_iter();
        nodes.map(|node| (node.title, node.body)).collect()
    }
}

fn place(element: &ElementHandle) -> Place {
    let (at, size) = (element.absolute_position(), element.size());
    Place {
        left: at.x,
        top: at.y,
        right: at.x + size.width,
        bottom: at.y + size.height,
    }
}

fn middle(place: &Place) -> LogicalPosition {
    LogicalPosition::new(
        (place.left + place.right) / 2.,
        (place.top + place.bottom) / 2.,
    )
}

#[test]
fn a_click_on_a_row_or_a_card_moves_the_keyboard_there() {
    let shop = open();
    shop.click(middle(&shop.row("Alpha")));
    assert_eq!(shop.keyboard(), (Keyboard::Row, "a".into()));
    shop.click(middle(&shop.row("Tasks")));
    assert_eq!(shop.keyboard(), (Keyboard::Row, "t".into()));
    shop.keys(&[Key::Return]);
    assert!(shop.cipo().get_focus());
    assert_eq!(shop.cipo().get_selected().title, "Tasks");

    // In Focus too, with a text that's only read.
    shop.click(middle(&shop.row("Alpha")));
    assert_eq!(shop.keyboard(), (Keyboard::Row, "a".into()));
    shop.switch_view();
    shop.click(middle(&shop.card("Beta")));
    assert_eq!(shop.keyboard(), (Keyboard::Card, "b".into()));
    shop.keys(&[Key::Return]);
    assert!(shop.cipo().get_focus());
    assert_eq!(shop.cipo().get_selected().title, "Beta");
}

#[test]
fn a_click_on_a_row_saves_a_name_and_the_next_letters_go_nowhere() {
    let shop = open();
    shop.double_click_on("Beta");
    shop.write("Gamma");
    shop.click(middle(&shop.row("Tasks")));
    assert_eq!(shop.title("b"), "Gamma");
    assert!(!shop.cipo().get_naming());
    let before = shop.texts();
    shop.write("lost");
    mock_elapsed_time(SAVED);
    assert_eq!(shop.texts(), before);
    assert_eq!(shop.cipo().get_search(), "");
    assert_eq!(shop.keyboard(), (Keyboard::Row, "t".into()));
}

#[test]
fn a_click_on_a_row_saves_a_text_and_the_next_letters_go_nowhere() {
    let shop = open();
    shop.edit("b");
    shop.write(" more");
    shop.click(middle(&shop.row("Tasks")));
    assert_eq!(shop.body("b"), "First\n\nSecond more");
    assert_eq!(shop.cipo().get_selected().title, "Tasks");
    let before = shop.texts();
    shop.write("lost");
    mock_elapsed_time(SAVED);
    assert_eq!(shop.texts(), before);
    assert_eq!(shop.keyboard(), (Keyboard::Row, "t".into()));

    // The note's own row ends writing too, and Enter doesn't fold or open another one.
    shop.edit("b");
    shop.write("!");
    shop.click(middle(&shop.row("Beta")));
    assert_eq!(shop.body("b"), "First\n\nSecond more!");
    assert!(!shop.cipo().get_writing());

    // An empty note opens for writing, so that's where the letters go.
    shop.click(middle(&shop.row("Empty")));
    shop.write("new");
    shop.keys(&[Key::Escape]);
    assert_eq!(shop.body("e"), "new");
    assert_eq!(shop.body("b"), "First\n\nSecond more!");
}

#[test]
fn in_focus_a_click_on_a_terminals_row_types_into_that_terminal() {
    let shop = open();
    for id in ["one", "two"] {
        let text = format!("+++\nkind = \"terminal\"\ntitle = \"{id}\"\n+++\n");
        fs::write(shop.file(id), text).unwrap();
    }
    shop.reload();
    let typed = Rc::new(RefCell::new(String::new()));
    shop.cipo().on_screen_key({
        let typed = typed.clone();
        move |event, down| {
            if down {
                typed.borrow_mut().push_str(&event.text);
            }
        }
    });
    shop.edit("b");
    shop.write("!");
    shop.click(middle(&shop.row("one")));
    shop.write("1");
    shop.click(middle(&shop.row("two")));
    shop.write("2");
    assert_eq!(*typed.borrow(), "12");
    assert_eq!(shop.body("b"), "First\n\nSecond!");
    shop.click(middle(&shop.row("Tasks")));
    shop.write("3");
    assert_eq!(*typed.borrow(), "12");
}

#[test]
fn what_is_selected_elsewhere_comes_into_view_in_the_tree() {
    let shop = open();
    shop.add_many();
    let bottom = shop.app.window().window().size().height as f32;
    let is_whole = |label: &str| {
        let row = shop.row(label);
        row.left < 50. && row.top > 100. && row.bottom <= bottom
    };
    shop.click(middle(&shop.card("Many 39")));
    mock_elapsed_time(FRAME);
    assert!(is_whole("Many 39"));
    shop.click(middle(&shop.card("Alpha")));
    mock_elapsed_time(FRAME);
    assert!(is_whole("Alpha"));

    // A note that Claude deleted comes back with Undo, and its row too.
    shop.claude_deletes("n38");
    shop.reload();
    shop.undo_keys();
    assert_eq!(shop.cipo().get_selected().title, "Many 38");
    mock_elapsed_time(FRAME);
    assert!(is_whole("Many 38"));
}

#[test]
fn the_selected_row_is_in_view_when_the_tree_comes_back_or_moves() {
    let shop = open();
    shop.add_many();
    shop.app.send(Message::Select("n30".into()));
    let is_whole = |bottom: f32| {
        let row = shop.row("Many 30");
        row.left < 50. && row.top > 100. && row.bottom <= bottom
    };
    for (width, bottom) in [(1280., 760.), (560., 260.), (900., 760.)] {
        shop.size(width, 760.);
        assert!(is_whole(bottom), "{width}");
        for has_tree in [false, true] {
            shop.cipo().set_sidebar(has_tree);
            mock_elapsed_time(FRAME);
        }
        assert!(is_whole(bottom), "{width}, shown again");
    }
}

#[test]
fn the_field_for_a_new_nodes_name_is_all_in_view() {
    let shop = open();
    shop.add_many();
    shop.click_on("New node");
    shop.click_on("Terminal");
    mock_elapsed_time(FRAME);
    let bottom = shop.app.window().window().size().height as f32;
    let name = place(&shop.find("Name").unwrap());
    assert!(name.top > 100. && name.bottom <= bottom, "{}", name.bottom);
}

/// The first click brings all of the row into view. That moves it, but not from under the mouse.
#[test]
fn a_double_click_on_a_row_at_the_edge_stays_on_it() {
    let shop = open();
    shop.add_many();
    // The tree ends above the settings button at the sidebar's foot.
    let tree_bottom = place(&shop.find("Settings").unwrap()).top - 2.;
    let title = (0..40).map(|n| format!("Many {n:02}")).find(|title| {
        let row = shop.row(title);
        row.left < 50. && row.top < tree_bottom - 4. && row.bottom > tree_bottom
    });
    let title = title.expect("a row is cut off at the bottom");
    let before = shop.row(&title).top;
    // The middle of what's in view of it.
    let position = LogicalPosition::new(120., (before + tree_bottom) / 2.);
    shop.click(position);
    for _ in 0..30 {
        let row = shop.row(&title);
        assert!(row.top <= position.y && position.y < row.bottom);
        mock_elapsed_time(FRAME);
    }
    assert!(shop.row(&title).top < before, "it was cut off");
    shop.click(position);
    // As one double click, whatever the time between them.
    shop.click(position);
    assert!(shop.cipo().get_naming());
    assert_eq!(shop.cipo().get_name(), title);
}

#[test]
fn only_the_clicked_row_of_a_node_is_selected() {
    let shop = open();
    let edge = "title = \"Tasks\"\nedges = [{ to = \"b\", kind = \"branches\" }]";
    shop.replace("t", "title = \"Tasks\"", edge);
    shop.reload();
    let marks = || {
        let rows = shop.cipo().get_rows();
        let rows = rows.iter().filter(|row| row.node.title == "Beta");
        rows.map(|row| (row.selected, row.also)).collect::<Vec<_>>()
    };
    shop.click(middle(&shop.all("Beta")[1]));
    assert_eq!(marks(), [(false, true), (true, false)]);
    assert_eq!(shop.keyboard(), (Keyboard::Row, "t/b".into()));
    let described = |at: usize| {
        let row = shop.elements("Beta").swap_remove(at);
        row.accessible_description().unwrap()
    };
    assert!(described(0).starts_with("Also selected"));
    assert!(!described(1).contains("Also selected"));
    shop.app.send(Message::Select("a".into()));
    shop.click(middle(&shop.card("Beta")));
    assert_eq!(marks(), [(true, false), (false, true)]);
}

#[test]
fn a_menu_has_tips_only_for_a_reason() {
    let shop = open();
    let tips = || ElementHandle::find_by_element_type_name(shop.app.window(), "Tip").count();
    let hover = |label: &str| {
        let element = shop.find(label).unwrap();
        let position = centre(&element);
        shop.send(slint::platform::WindowEvent::PointerMoved { position });
        mock_elapsed_time(Duration::from_secs(2));
    };
    hover("Hide tree");
    let before = tips();
    assert!(before > 0, "an icon has one");
    hover("New node");
    assert_eq!(tips(), 0, "it would only repeat the button");
    shop.click_on("New node");
    hover("Agent");
    assert_eq!(tips(), 0);
    shop.keys(&[Key::Escape]);

    // Without Rex, this agent can't resume.
    let text = "+++\nkind = \"agent\"\ntitle = \"Helper\"\n+++\nText\n";
    fs::write(shop.file("h"), text).unwrap();
    shop.reload();
    shop.app.send(Message::Select("h".into()));
    mock_elapsed_time(FRAME);
    shop.click_on("Actions");
    hover("Delete");
    assert_eq!(tips(), 0);
    hover("Resume");
    assert_eq!(tips(), 1);
}

#[test]
fn the_map_keeps_its_zoom_while_the_table_grows() {
    let shop = open();
    shop.add_many();
    let width = || {
        let card = shop.card("Alpha");
        card.right - card.left
    };
    let whole = width();
    shop.app.send(Message::Select("a".into()));
    shop.cipo().invoke_enter_table();
    mock_elapsed_time(GLIDE);
    let with_table = width();
    for n in 0..3 {
        shop.write(&format!("Many {n:02}"));
        shop.keys(&[Key::Return]);
        mock_elapsed_time(GLIDE);
        assert_eq!(shop.cipo().get_edges().row_count(), n + 2);
        assert_eq!(width(), with_table);
    }
    shop.cipo().invoke_close_table();
    mock_elapsed_time(GLIDE);
    assert!(width() >= with_table && whole >= with_table);
}

/// With many notes, Alpha selected and the table open.
fn open_with_table() -> Shop {
    let shop = open();
    shop.add_many();
    shop.app.send(Message::Select("a".into()));
    shop.cipo().invoke_toggle_table();
    mock_elapsed_time(GLIDE);
    shop
}

impl Shop {
    /// Claude gives Alpha so many more edges, of a kind that the map doesn't follow.
    fn grow_table(&self, count: usize) {
        let before = self.cipo().get_edges().row_count();
        let edges = (0..count).map(|n| format!("{{ to = \"n{n:02}\", kind = \"needs\" }}"));
        let edges = edges.collect::<Vec<_>>().join(", ");
        let first = "{ to = \"b\", kind = \"branches\" }";
        self.replace("a", first, &format!("{first}, {edges}"));
        self.reload();
        mock_elapsed_time(GLIDE);
        assert_eq!(self.cipo().get_edges().row_count(), before + count);
    }

    fn scroll_map(&self, down: f32) {
        self.send(WindowEvent::PointerScrolled {
            position: LogicalPosition::new(600., 100.),
            delta_x: 0.,
            delta_y: down,
        });
        mock_elapsed_time(GLIDE);
    }

    /// Where the map is, even when a card is out of sight: from one that isn't.
    fn cards(&self) -> Vec<(String, f32, f32)> {
        let titles = (0..40).map(|n| format!("Many {n:02}"));
        let titles = titles.chain(["Alpha".into(), "Tasks".into()]);
        titles
            .flat_map(|title| {
                let cards = self
                    .all(&title)
                    .into_iter()
                    .filter(|at| at.left > 264. && at.top > 60.);
                cards
                    .map(move |at| (title.clone(), at.left, at.top))
                    .collect::<Vec<_>>()
            })
            .filter(|(_, _, top)| *top < 300.)
            .collect()
    }

    fn table_top(&self) -> f32 {
        self.row("Edges").top
    }
}

#[test]
fn the_map_stays_where_the_user_has_moved_it_while_the_table_grows() {
    let shop = open_with_table();
    for _ in 0..3 {
        shop.click_on("Zoom in");
    }
    shop.scroll_map(-700.);
    assert!(!shop.cards().iter().any(|(title, ..)| title == "Alpha"));
    let before = shop.cards();
    assert!(!before.is_empty());
    let top = shop.table_top();
    shop.grow_table(5);
    assert!(shop.table_top() < top);
    let after = shop.cards();
    assert!(!after.is_empty() && after.iter().all(|card| before.contains(card)));
}

#[test]
fn the_selected_card_stays_in_view_while_the_table_grows() {
    let shop = open_with_table();
    // Just above the table, where the next rows would cover it.
    let gap = shop.table_top() - shop.card("Alpha").bottom - 10.;
    shop.scroll_map(gap);
    assert!((shop.table_top() - shop.card("Alpha").bottom - 10.).abs() < 1.);
    shop.grow_table(5);
    let card = shop.card("Alpha");
    assert!(card.top > 60., "that's the title in the bar");
    assert!(card.bottom <= shop.table_top());
}

#[test]
fn the_map_does_not_jump_under_a_hand() {
    let shop = open_with_table();
    let gap = shop.table_top() - shop.card("Alpha").bottom - 10.;
    shop.scroll_map(gap);
    let from = LogicalPosition::new(280., 70.);
    let button = PointerEventButton::Left;
    let drag = |x: f32| {
        let position = LogicalPosition::new(from.x + x, from.y);
        shop.send(WindowEvent::PointerMoved { position });
        mock_elapsed_time(FRAME);
    };
    drag(0.);
    shop.send(WindowEvent::PointerPressed {
        position: from,
        button,
    });
    drag(20.);
    let before = shop.card("Alpha");
    // It's still partly in view.
    shop.grow_table(1);
    assert!(shop.table_top() < before.bottom);
    let after = shop.card("Alpha");
    assert_eq!((after.left, after.top), (before.left, before.top));
    drag(30.);
    let moved = shop.card("Alpha");
    assert!((moved.left - before.left - 10.).abs() < 0.1 && moved.top == before.top);
}

#[test]
fn the_map_fits_a_taller_window_with_the_table_open_unless_the_user_has_zoomed() {
    let shop = open_with_table();
    let width = || {
        let card = shop.card("Alpha");
        card.right - card.left
    };
    shop.size(1200., 500.);
    let low = width();
    shop.size(1200., 1100.);
    assert!(width() > low, "{} {low}", width());
    shop.click_on("Zoom in");
    mock_elapsed_time(GLIDE);
    let zoomed = width();
    shop.size(1200., 700.);
    assert_eq!(width(), zoomed);
}

#[test]
fn a_narrow_window_has_room_for_everything() {
    let shop = open();
    shop.app.send(Message::Open("b".into()));
    for (width, is_stacked) in [(560., true), (700., true), (900., false)] {
        for has_tree in [true, false] {
            for is_focus in [true, false] {
                shop.size(width, 760.);
                shop.cipo().set_sidebar(has_tree);
                if shop.cipo().get_focus() != is_focus {
                    shop.switch_view();
                }
                if !shop.cipo().get_table() {
                    shop.cipo().invoke_toggle_table();
                }
                mock_elapsed_time(GLIDE);
                let case = format!("{width}, tree {has_tree}, Focus {is_focus}");
                let table = shop.row("Edges");
                let beside = if has_tree && !is_stacked { 264. } else { 0. };
                assert_eq!((table.left, table.right), (beside, width), "{case}");
                assert_eq!(table.bottom, 760., "{case}");
                let switch = ["Focus on this node", "Back to the map"][usize::from(is_focus)];
                let controls = shop.row(switch);
                let title = title_place(&shop);
                assert_eq!(title.top >= controls.bottom, is_stacked, "{case}");
                let room = table.top - title.bottom;
                assert!(room > 150., "{case}: {room}");
                if has_tree && is_stacked {
                    assert!(controls.top >= 260., "{case}");
                    let row = shop.row("Alpha");
                    assert!(row.right > width - 20. && row.bottom <= 260., "{case}");
                }
            }
        }
    }
}

#[test]
fn in_a_window_as_small_as_a_phone_the_tree_takes_turns_with_the_rest() {
    let shop = open();
    shop.size(360., 420.);
    let controls = shop.row("Hide tree");
    let row = shop.row("Alpha");
    assert!(
        row.left < 20. && row.right > 340. && row.top >= controls.bottom,
        "the tree has all the room below the bar"
    );
    assert_eq!(shop.all("Alpha").len(), 1, "no card beside the row");
    let edges = shop.row("Edges: Branches");
    assert!(
        edges.top - controls.bottom < 80.,
        "with nothing selected the bar has no empty row for a title: {edges:?}"
    );
    assert!(shop.find("Zoom in").is_none(), "the map is hidden");

    shop.click_on("Hide tree");
    mock_elapsed_time(GLIDE);
    assert!(shop.find("Zoom in").is_some(), "the map has its turn");
    let card = shop.card("Alpha");
    assert!(card.left >= 0. && card.top >= controls.bottom, "{card:?}");

    shop.click_on("Show tree");
    mock_elapsed_time(GLIDE);
    shop.app.send(Message::Open("b".into()));
    mock_elapsed_time(GLIDE);
    assert!(shop.cipo().get_focus(), "Beta is open");
    assert!(
        !shop.cipo().get_sidebar(),
        "the tree makes way for what was opened"
    );
}

#[test]
fn a_window_too_low_to_stack_keeps_the_tree_beside_down_to_560_wide() {
    let shop = open();
    for (width, tree_is_beside) in [(560., true), (559., false), (360., false)] {
        shop.size(width, 420.);
        shop.cipo().set_sidebar(true);
        mock_elapsed_time(GLIDE);
        let row = shop.row("Alpha");
        assert_eq!(row.right <= 264., tree_is_beside, "{width}: {row:?}");
    }
}

fn title_place(shop: &Shop) -> Place {
    let menu = shop.row("Actions");
    let mut titles = shop.all("Beta").into_iter();
    titles
        .find(|title| title.left < menu.left && (title.bottom - menu.bottom).abs() < 1.)
        .unwrap()
}

#[test]
fn the_marks_in_a_notes_source_can_be_read() {
    let shop = open();
    let window = shop.app.window();
    let theme = window.global::<Theme>();
    for (choice, light) in [
        (ColorThemeChoice::Light, true),
        (ColorThemeChoice::Dark, false),
        (ColorThemeChoice::BlackAndWhite, true),
    ] {
        window.global::<Cipo>().set_color_theme(choice);
        mock_elapsed_time(Duration::from_millis(16));
        assert_eq!(theme.get_is_light(), light, "{choice:?}");
        let ratio = contrast(theme.get_mark(), theme.get_card_asleep());
        assert!(ratio >= 4.5, "{choice:?}: {ratio}");
    }
}

/// As WCAG defines it.
fn contrast(a: Color, b: Color) -> f32 {
    let part = |value: u8| {
        let value = f32::from(value) / 255.;
        if value <= 0.04045 {
            value / 12.92
        } else {
            ((value + 0.055) / 1.055).powf(2.4)
        }
    };
    let light =
        |c: Color| 0.2126 * part(c.red()) + 0.7152 * part(c.green()) + 0.0722 * part(c.blue());
    let (a, b) = (light(a), light(b));
    (a.max(b) + 0.05) / (a.min(b) + 0.05)
}
