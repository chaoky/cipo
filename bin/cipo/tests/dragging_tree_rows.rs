//! Dragging rows in the tree, in the real window, on Slint's testing backend.

mod shop;

use i_slint_backend_testing::{AccessibleRole, ElementHandle, mock_elapsed_time};
use shop::*;
use slint::{
    LogicalPosition,
    platform::{Key, PointerEventButton, WindowEvent},
};

impl Shop {
    /// The row in the tree, not the card on the map, which has the same label and is further right.
    fn tree_row_centre(&self, title: &str) -> LogicalPosition {
        let found = ElementHandle::find_by_accessible_label(self.app.window(), title);
        let buttons =
            found.filter(|element| element.accessible_role() == Some(AccessibleRole::Button));
        let leftmost = buttons.min_by(|one, other| {
            let x = |element: &ElementHandle| element.absolute_position().x;
            x(one).total_cmp(&x(other))
        });
        centre(&leftmost.expect(title))
    }

    /// Holds the button down on the row, and moves the pointer to `to` in a few steps.
    fn drag_tree_row(&self, title: &str, to: LogicalPosition) {
        let from = self.tree_row_centre(title);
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

    /// The IDs that the node's file leads to.
    fn targets_of(&self, id: &str) -> Vec<String> {
        let node = self.project().get(id).unwrap().clone();
        node.edges.into_iter().map(|edge| edge.to).collect()
    }

    /// The key of the row that the dragged row would go into, or empty.
    fn ringed_row(&self) -> String {
        self.cipo().get_tree_row_drop_landing().ring_row_key.into()
    }
}

#[test]
fn a_row_from_no_edges_dragged_into_a_row_gets_an_edge_from_it() {
    let shop = open();
    let alpha = shop.tree_row_centre("Alpha");
    shop.drag_tree_row("Empty", alpha);
    assert_eq!(
        shop.ringed_row(),
        "a",
        "a ring round Alpha while it's held there"
    );
    shop.let_go(alpha);
    assert_eq!(shop.targets_of("a"), ["b", "e"]);
    assert_eq!(shop.ringed_row(), "", "the ring goes with the drag");
}

#[test]
fn escape_lets_go_of_a_tree_row_drag() {
    let shop = open();
    let alpha = shop.tree_row_centre("Alpha");
    shop.drag_tree_row("Empty", alpha);
    shop.keys(&[Key::Escape]);
    assert_eq!(shop.ringed_row(), "", "the ring goes at once");
    // The button is still down, and the hand still moves.
    shop.send(WindowEvent::PointerMoved { position: alpha });
    mock_elapsed_time(FRAME);
    assert_eq!(shop.ringed_row(), "", "and doesn't come back");
    shop.let_go(alpha);
    assert_eq!(shop.targets_of("a"), ["b"], "nothing moved");

    // The next drag is a drag again.
    let alpha = shop.tree_row_centre("Alpha");
    shop.drag_tree_row("Empty", alpha);
    shop.let_go(alpha);
    assert_eq!(shop.targets_of("a"), ["b", "e"]);
}
