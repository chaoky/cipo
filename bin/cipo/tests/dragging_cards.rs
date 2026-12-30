//! Dragging a card itself on the map, in the real window, on Slint's testing backend.

mod shop;

use i_slint_backend_testing::{AccessibleRole, ElementHandle, mock_elapsed_time};
use shop::*;
use slint::{
    LogicalPosition, LogicalSize,
    platform::{PointerEventButton, WindowEvent},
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

    /// Holds the button down on the middle of the card, and moves the pointer to `to` in a few steps.
    fn drag_card(&self, title: &str, to: LogicalPosition) {
        let from = self.card_centre(title);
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

    /// Near the right edge of the map, at the height of the card, where holding a dragged card scrolls the map. The
    /// zoom buttons sit 12 pixels in from the map's corner.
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
}

fn centre_of(element: &ElementHandle) -> LogicalPosition {
    let (at, size) = (element.absolute_position(), element.size());
    LogicalPosition::new(at.x + size.width / 2., at.y + size.height / 2.)
}

#[test]
fn a_dragged_card_shows_where_it_would_land_until_it_is_let_go() {
    let shop = open();
    let alpha = shop.card_centre("Alpha");
    let below = LogicalPosition::new(alpha.x, alpha.y + 300.);
    shop.drag_card("Alpha", below);
    assert!(shop.cipo().get_card_drag_landing().shown);
    shop.let_go(below);
    assert!(!shop.cipo().get_card_drag_landing().shown);
}

#[test]
fn holding_a_dragged_card_at_the_edge_of_a_map_wider_than_its_view_scrolls_the_map() {
    let shop = Shop::open_zoomed_in_past_the_view();
    // Held at the right edge, below the cards' row, where nothing is in the way: where it would land is only a
    // matter of how far it has gone over the map.
    let alpha = shop.card_centre("Alpha");
    let right_edge = shop.right_edge_of_map_beside("Alpha");
    let below_the_cards_at_the_right_edge = LogicalPosition::new(right_edge.x, alpha.y + 200.);
    let empty_before = shop.card_centre("Empty");
    shop.drag_card("Alpha", below_the_cards_at_the_right_edge);
    let landing_before_scrolling = shop.cipo().get_card_drag_landing();
    // The hand stays still: the map moves under it by itself.
    shop.wait_frames(30);
    let empty_scrolled = shop.card_centre("Empty");
    assert!(
        empty_scrolled.x < empty_before.x - 20.,
        "the map scrolls left, from {empty_before:?} to {empty_scrolled:?}"
    );
    let landing_after_scrolling = shop.cipo().get_card_drag_landing();
    assert!(
        landing_after_scrolling.x > landing_before_scrolling.x,
        "the card has gone further over the map, and its outline with it: from {} to {}",
        landing_before_scrolling.x,
        landing_after_scrolling.x
    );

    // Let go there, it lands under the hand, not where the map was before it scrolled.
    shop.wait_frames(200);
    shop.let_go(below_the_cards_at_the_right_edge);
    shop.wait_frames(10);
    let alpha_after = shop.card_centre("Alpha");
    assert!(
        (alpha_after.x - right_edge.x).abs() < 60.,
        "it lands under the hand: {alpha_after:?} by {right_edge:?}"
    );
}

#[test]
fn holding_a_dragged_card_at_the_edge_of_a_map_that_fits_its_view_leaves_the_map_still() {
    let shop = open();
    let right_edge = shop.right_edge_of_map_beside("Alpha");
    let beta_before = shop.card_centre("Beta");
    shop.drag_card("Alpha", right_edge);
    shop.wait_frames(30);
    assert_eq!(shop.card_centre("Beta"), beta_before);
}
