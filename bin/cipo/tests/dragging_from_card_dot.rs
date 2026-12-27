//! Dragging from the dot under a card on the map, in the real window, on Slint's testing backend.

mod shop;

use i_slint_backend_testing::{AccessibleRole, ElementHandle, mock_elapsed_time};
use shop::*;
use slint::{
    LogicalPosition, LogicalSize,
    platform::{Key, PointerEventButton, WindowEvent},
};

impl Shop {
    /// The card on the map, not the row in the tree, which has the same label.
    fn card_centre(&self, title: &str) -> LogicalPosition {
        let found = ElementHandle::find_by_accessible_label(self.app.window(), title);
        let buttons =
            found.filter(|element| element.accessible_role() != Some(AccessibleRole::Text));
        let card = buttons.last().expect(title);
        centre_of(&card)
    }

    fn card_dot_centre(&self, title: &str) -> LogicalPosition {
        let dot = self
            .find(&format!("Edges of {title}"))
            .expect("a dot under the card");
        centre_of(&dot)
    }

    /// Holds the button down on the card's dot, and moves the pointer to `to` in a few steps.
    fn drag_card_dot(&self, title: &str, to: LogicalPosition) {
        let from = self.card_dot_centre(title);
        let button = PointerEventButton::Left;
        self.send(WindowEvent::PointerMoved { position: from });
        self.send(WindowEvent::PointerPressed {
            position: from,
            button,
        });
        for step in 1..=4 {
            let share = step as f32 / 4.;
            let position = LogicalPosition::new(
                from.x + (to.x - from.x) * share,
                from.y + (to.y - from.y) * share,
            );
            self.send(WindowEvent::PointerMoved { position });
            mock_elapsed_time(FRAME);
        }
    }

    fn let_go(&self, at: LogicalPosition) {
        let button = PointerEventButton::Left;
        self.send(WindowEvent::PointerReleased {
            position: at,
            button,
        });
        mock_elapsed_time(FRAME);
    }

    fn drag_card_dot_and_let_go(&self, title: &str, to: LogicalPosition) {
        self.drag_card_dot(title, to);
        self.let_go(to);
        // A menu's items do nothing at first, so that a click meant for something else doesn't land on them.
        mock_elapsed_time(PAUSE);
    }

    /// The item of the open menu with this label, which may be greyed out.
    fn menu_item(&self, label: &str) -> Option<ElementHandle> {
        let found = ElementHandle::find_by_accessible_label(self.app.window(), label);
        found
            .filter(|element| element.accessible_role() == Some(AccessibleRole::Button))
            .last()
    }

    /// The kinds and the IDs that the node's file leads to.
    fn edges_of(&self, id: &str) -> Vec<(String, String)> {
        let node = self.project().get(id).unwrap().clone();
        let edges = node.edges.into_iter();
        edges.map(|edge| (edge.kind, edge.to)).collect()
    }

    /// Near the right edge of the map, at the height of the card, where holding a dragged dot scrolls the map. The zoom
    /// buttons sit 12 pixels in from the map's corner.
    fn right_edge_of_map_beside(&self, title: &str) -> LogicalPosition {
        let zoom_in = self.find("Zoom in").unwrap();
        let right_edge_of_map = zoom_in.absolute_position().x + zoom_in.size().width + 12.;
        LogicalPosition::new(right_edge_of_map - 4., self.card_centre(title).y)
    }

    /// A small window, zoomed in until the map is wider than its view, with "Beta" partly past the right edge.
    fn open_zoomed_in_past_the_view() -> Shop {
        let shop = open();
        slint::ComponentHandle::window(shop.app.window()).set_size(LogicalSize::new(900., 700.));
        mock_elapsed_time(FRAME);
        for _ in 0..3 {
            shop.click_on("Zoom in");
        }
        shop
    }

    /// Frame by frame, because the mocked clock fires a repeating timer only once for each step it takes.
    fn wait_frames(&self, frames: usize) {
        for _ in 0..frames {
            mock_elapsed_time(FRAME);
        }
    }

    /// An empty place on the map, below all of the cards.
    fn empty_map(&self) -> LogicalPosition {
        let below = self.card_centre("Tasks");
        let zoom_buttons = centre_of(&self.find("Fit all").unwrap());
        LogicalPosition::new(below.x, (below.y + zoom_buttons.y) / 2.)
    }
}

fn centre_of(element: &ElementHandle) -> LogicalPosition {
    let (at, size) = (element.absolute_position(), element.size());
    LogicalPosition::new(at.x + size.width / 2., at.y + size.height / 2.)
}

#[test]
fn a_card_dot_let_go_on_another_card_asks_for_a_kind_and_adds_that_edge() {
    let shop = open();
    let tasks = shop.card_centre("Tasks");
    shop.drag_card_dot_and_let_go("Alpha", tasks);
    let branches = shop.menu_item("Branches").expect("the menu of kinds");
    assert_eq!(branches.accessible_enabled(), Some(true));
    branches.invoke_accessible_default_action();
    mock_elapsed_time(FRAME);
    assert!(shop.menu_item("Branches").is_none(), "the menu closes");
    let leads_to_tasks = ("branches".to_owned(), "t".to_owned());
    assert!(shop.edges_of("a").contains(&leads_to_tasks));
    assert!(
        shop.edges_of("t").is_empty(),
        "the edge goes out of the dragged card"
    );
}

#[test]
fn the_menu_of_kinds_greys_out_an_edge_that_is_there_already() {
    let shop = open();
    let beta = shop.card_centre("Beta");
    shop.drag_card_dot_and_let_go("Alpha", beta);
    let branches = shop.menu_item("Branches").expect("the menu of kinds");
    assert_eq!(branches.accessible_enabled(), Some(false));
    let why = branches.accessible_description().unwrap_or_default();
    assert!(why.contains("already leads from"), "{why}");
}

#[test]
fn a_card_dot_let_go_on_empty_map_adds_a_child_of_the_followed_kind() {
    let shop = open();
    let before = shop.project().nodes.len();
    shop.drag_card_dot_and_let_go("Alpha", shop.empty_map());
    shop.menu_item("Note")
        .expect("the menu for a new node")
        .invoke_accessible_default_action();
    mock_elapsed_time(FRAME);
    let project = shop.project();
    assert_eq!(project.nodes.len(), before + 1);
    let old = ["a", "b", "e", "t"];
    let new = project
        .nodes
        .iter()
        .find(|node| !old.contains(&node.id.as_str()));
    let new = new.expect("a new note").id.clone();
    assert!(shop.edges_of("a").contains(&("branches".to_owned(), new)));
}

#[test]
fn a_card_dot_let_go_on_its_own_card_does_nothing() {
    let shop = open();
    shop.drag_card_dot_and_let_go("Alpha", shop.card_centre("Alpha"));
    assert!(shop.menu_item("Branches").is_none());
    assert!(shop.menu_item("Note").is_none());
}

#[test]
fn escape_lets_go_of_a_card_dot_drag() {
    let shop = open();
    let empty_map = shop.empty_map();
    shop.drag_card_dot("Alpha", empty_map);
    shop.keys(&[Key::Escape]);
    // The button is still down, and the hand still moves.
    shop.send(WindowEvent::PointerMoved {
        position: empty_map,
    });
    shop.let_go(empty_map);
    mock_elapsed_time(PAUSE);
    assert!(shop.menu_item("Note").is_none(), "no menu for a new node");

    // The next drag is a drag again.
    shop.drag_card_dot_and_let_go("Alpha", empty_map);
    assert!(shop.menu_item("Note").is_some());
}

#[test]
fn a_click_on_a_card_dot_shows_the_node_edges_in_the_table() {
    let shop = open();
    shop.click(shop.card_dot_centre("Tasks"));
    assert_eq!(shop.cipo().get_selected().title, "Tasks");
    assert!(shop.cipo().get_table());
}

#[test]
fn holding_a_card_dot_at_the_edge_of_a_map_wider_than_its_view_scrolls_the_map_until_it_ends() {
    let shop = Shop::open_zoomed_in_past_the_view();
    let right_edge = shop.right_edge_of_map_beside("Alpha");
    let beta_before = shop.card_centre("Beta");
    shop.drag_card_dot("Alpha", right_edge);
    // The hand stays still: the map moves under it by itself.
    shop.wait_frames(10);
    let beta_scrolled = shop.card_centre("Beta");
    assert!(
        beta_scrolled.x < beta_before.x - 20.,
        "the map scrolls left, from {beta_before:?} to {beta_scrolled:?}"
    );
    shop.wait_frames(200);
    let beta_at_end = shop.card_centre("Beta");
    shop.wait_frames(10);
    assert_eq!(
        shop.card_centre("Beta"),
        beta_at_end,
        "it stops where the map ends"
    );

    // Let go there, past the cards, it's empty map. After that, nothing scrolls.
    shop.let_go(right_edge);
    shop.wait_frames(10);
    assert_eq!(shop.card_centre("Beta"), beta_at_end);
}

#[test]
fn holding_a_card_dot_at_the_edge_of_a_map_that_fits_its_view_leaves_the_map_still() {
    let shop = open();
    let right_edge = shop.right_edge_of_map_beside("Alpha");
    let beta_before = shop.card_centre("Beta");
    shop.drag_card_dot("Alpha", right_edge);
    shop.wait_frames(30);
    assert_eq!(shop.card_centre("Beta"), beta_before);
}

#[test]
fn a_card_dot_let_go_on_a_card_that_scrolled_into_view_adds_an_edge_to_it() {
    let shop = Shop::open_zoomed_in_past_the_view();
    // Scrolled so that the right column of cards is past the edge of the view.
    let empty = shop.card_centre("Empty");
    let below_empty = LogicalPosition::new(empty.x, empty.y + 80.);
    shop.send(WindowEvent::PointerMoved {
        position: below_empty,
    });
    shop.send(WindowEvent::PointerScrolled {
        position: below_empty,
        delta_x: 250.,
        delta_y: 0.,
    });
    mock_elapsed_time(FRAME);
    let right_edge = shop.right_edge_of_map_beside("Tasks");
    assert!(shop.card_centre("Tasks").x > right_edge.x, "out of view");
    shop.drag_card_dot("Empty", right_edge);
    shop.wait_frames(200);
    let tasks = shop.card_centre("Tasks");
    assert!(tasks.x < right_edge.x, "scrolled into view");
    shop.send(WindowEvent::PointerMoved { position: tasks });
    shop.let_go(tasks);
    mock_elapsed_time(PAUSE);
    shop.menu_item("Branches")
        .expect("the menu of kinds")
        .invoke_accessible_default_action();
    mock_elapsed_time(FRAME);
    assert!(
        shop.edges_of("e")
            .contains(&("branches".to_owned(), "t".to_owned()))
    );
}

#[test]
fn a_card_dot_let_go_over_the_zoom_buttons_does_not_press_them() {
    let shop = Shop::open_zoomed_in_past_the_view();
    let zoom_in = centre_of(&shop.find("Zoom in").unwrap());
    shop.drag_card_dot("Alpha", zoom_in);
    // The buttons sit in the corner, where holding the dot also scrolls the map until it ends.
    shop.wait_frames(200);
    let beta_before_letting_go = shop.card_centre("Beta");
    shop.let_go(zoom_in);
    shop.wait_frames(10);
    assert_eq!(
        shop.card_centre("Beta"),
        beta_before_letting_go,
        "the map keeps its zoom"
    );
}
