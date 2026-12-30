//! Dragging rows in the tree, in the real window, on Slint's testing backend.

mod shop;

use i_slint_backend_testing::{AccessibleRole, ElementHandle, mock_elapsed_time};
use shop::*;
use slint::{
    LogicalPosition, Model,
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

    /// The key of the row that the line is drawn against, or empty, and how far it's indented.
    fn drop_line(&self) -> (String, i32) {
        let landing = self.cipo().get_tree_row_drop_landing();
        (landing.line_row_key.into(), landing.line_depth)
    }

    fn first_row_key(&self) -> String {
        self.row_keys()[0].clone()
    }

    fn row_keys(&self) -> Vec<String> {
        let rows = self.cipo().get_rows();
        rows.iter().map(|row| row.key.into()).collect()
    }
}

/// On the line below the row's bottom edge, moved sideways by this many levels.
fn below(row: LogicalPosition, levels: f32) -> LogicalPosition {
    LogicalPosition::new(row.x + 24. * levels, row.y + 20.)
}

/// On the line above the row's top edge, moved sideways by this many levels.
fn above(row: LogicalPosition, levels: f32) -> LogicalPosition {
    LogicalPosition::new(row.x + 24. * levels, row.y - 20.)
}

#[test]
fn a_row_from_no_edges_dropped_on_a_line_goes_there() {
    let shop = open();
    // Below Beta, one level to the right: after Beta under Alpha.
    let after_beta = below(shop.tree_row_centre("Beta"), 1.);
    shop.drag_tree_row("Empty", after_beta);
    assert_eq!(shop.drop_line(), ("a/b".to_owned(), 1));
    shop.let_go(after_beta);
    assert_eq!(shop.targets_of("a"), ["b", "e"]);
    assert_eq!(shop.drop_line().0, "", "the line goes with the drag");
}

#[test]
fn a_row_moved_left_to_the_top_level_loses_its_edge_and_is_pinned_at_the_top() {
    let shop = open();
    let above_alpha = above(shop.tree_row_centre("Alpha"), -1.);
    shop.drag_tree_row("Beta", above_alpha);
    assert_eq!(shop.drop_line(), ("a".to_owned(), 0));
    shop.let_go(above_alpha);
    assert!(shop.targets_of("a").is_empty());
    assert_eq!(shop.first_row_key(), "b", "pinned, it leads the tree");
    assert_eq!(shop.cipo().get_pinned_rows(), 1);
}

#[test]
fn a_pinned_node_shows_flat_above_the_tree_and_nowhere_in_it() {
    let shop = open();
    // The pin shows only on hover, so press it the way its click does.
    shop.cipo().invoke_pin("a".into());
    mock_elapsed_time(FRAME);
    assert_eq!(shop.row_keys(), ["a"], "Beta isn't under Alpha any more");
    let loose = shop.cipo().get_loose();
    let beta_is_under_no_edges =
        (0..loose.row_count()).any(|at| loose.row_data(at).is_some_and(|row| row.node.id == "b"));
    assert!(
        beta_is_under_no_edges,
        "only Alpha led to Beta, so without Alpha it has no edges in the tree"
    );
    assert_eq!(shop.cipo().get_pinned_rows(), 1);
    let alpha = shop.cipo().get_rows().row_data(0).unwrap();
    assert_eq!(alpha.inside, 0, "flat: nothing shows inside it");
}

#[test]
fn escape_lets_go_of_a_tree_row_drag() {
    let shop = open();
    let after_beta = below(shop.tree_row_centre("Beta"), 1.);
    shop.drag_tree_row("Empty", after_beta);
    shop.keys(&[Key::Escape]);
    assert_eq!(shop.drop_line().0, "", "the line goes at once");
    // The button is still down, and the hand still moves.
    shop.send(WindowEvent::PointerMoved {
        position: after_beta,
    });
    mock_elapsed_time(FRAME);
    assert_eq!(shop.drop_line().0, "", "and doesn't come back");
    shop.let_go(after_beta);
    assert_eq!(shop.targets_of("a"), ["b"], "nothing moved");

    // The next drag is a drag again.
    let after_beta = below(shop.tree_row_centre("Beta"), 1.);
    shop.drag_tree_row("Empty", after_beta);
    shop.let_go(after_beta);
    assert_eq!(shop.targets_of("a"), ["b", "e"]);
}
