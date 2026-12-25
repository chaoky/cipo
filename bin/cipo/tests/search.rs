//! The search in the real window: who has the keyboard, what the tree and the map show, and what's back after it.

mod shop;

use cipo::{Message, ui::Keyboard};
use i_slint_backend_testing::{ElementHandle, mock_elapsed_time};
use shop::*;
use slint::{LogicalPosition, Model, SharedString, platform::Key, platform::WindowEvent};
use std::{cell::RefCell, fs, rc::Rc, time::Duration};

const SIDEBAR: f32 = 264.;
const BAR: f32 = 56.;
/// Until the map has stopped moving.
const GLIDE: Duration = Duration::from_millis(300);

impl Shop {
    fn select(&self, id: &str) {
        self.app.send(Message::Select(id.into()));
        mock_elapsed_time(GLIDE);
    }

    fn ctrl(&self, letter: &str) {
        let text: SharedString = Key::Control.into();
        self.send(WindowEvent::KeyPressed { text: text.clone() });
        self.write(letter);
        self.send(WindowEvent::KeyReleased { text });
        mock_elapsed_time(GLIDE);
    }

    fn typed(&self) -> String {
        self.cipo().get_search().into()
    }

    fn selected(&self) -> String {
        self.cipo().get_selected().id.into()
    }

    /// The titles of the rows that aren't dim.
    fn bright(&self) -> Vec<String> {
        let cipo = self.cipo();
        let (rows, loose) = (cipo.get_rows(), cipo.get_loose());
        let rows = rows.iter().chain(loose.iter()).filter(|row| !row.dim);
        rows.map(|row| row.node.title.into()).collect()
    }

    fn keyboard(&self) -> Keyboard {
        self.cipo().get_keyboard()
    }

    /// Where a node's row is, if it's in view: nothing finds what's scrolled away.
    fn row(&self, title: &str) -> Option<LogicalPosition> {
        self.place(title, |at| at.x < SIDEBAR)
    }

    fn card(&self, title: &str) -> Option<LogicalPosition> {
        self.place(title, |at| at.x >= SIDEBAR && at.y > BAR)
    }

    fn place(&self, title: &str, test: fn(&LogicalPosition) -> bool) -> Option<LogicalPosition> {
        let found = ElementHandle::find_by_accessible_label(self.app.window(), title);
        found.map(|e| e.absolute_position()).find(test)
    }

    /// The places of some rows and cards.
    fn places(&self) -> Vec<Option<LogicalPosition>> {
        let many = (0..300).step_by(7).map(|n| format!("Many {n:03}"));
        let titles = many.chain(["Alpha".into(), "Beta".into()]);
        titles
            .flat_map(|title| [self.row(&title), self.card(&title)])
            .collect()
    }

    /// 300 more loose notes. The last ones are far below what the window shows.
    fn add_many(&self) {
        for n in 0..300 {
            let text = format!("+++\nkind = \"note\"\ntitle = \"Many {n:03}\"\n+++\nText\n");
            fs::write(self.file(&format!("n{n:03}")), text).unwrap();
        }
        self.reload();
    }
}

#[test]
fn finds_a_node_with_the_keyboard_alone() {
    let shop = open();
    shop.app.send(Message::Toggle("a".into()));
    shop.cipo().set_sidebar(false);
    mock_elapsed_time(FRAME);
    shop.ctrl("k");
    assert!(shop.cipo().get_sidebar());
    // It's in the text of one, and the title of another.
    shop.write("BETA");
    assert_eq!(shop.bright(), ["Alpha", "Beta"]);
    assert_eq!(shop.selected(), "");
    shop.write(" second");
    assert_eq!(shop.bright(), ["Beta"]);
    shop.keys(&[Key::Return]);
    assert_eq!(
        (shop.selected(), shop.typed()),
        ("b".into(), "BETA second".into())
    );
    assert!(!shop.cipo().get_focus());
    assert_eq!(shop.keyboard(), Keyboard::Search);

    // Ctrl+K again selects the text, so typing replaces it.
    shop.ctrl("k");
    shop.write("o");
    assert_eq!(shop.typed(), "o");
    let next = || {
        shop.keys(&[Key::Return]);
        shop.selected()
    };
    assert_eq!([next(), next(), next()], ["t", "a", "b"]);
    shop.keys(&[Key::Shift, Key::Return]);
    assert_eq!(shop.selected(), "a");
}

#[test]
fn escape_clears_and_then_leaves() {
    let shop = open();
    shop.app.send(Message::Toggle("a".into()));
    shop.ctrl("k");
    shop.write("nothing has this");
    assert!(shop.find("No matches").is_some());
    assert!(shop.bright().is_empty());
    shop.keys(&[Key::Return]);
    assert_eq!(shop.selected(), "");
    shop.keys(&[Key::Escape]);
    assert_eq!(
        (shop.typed(), shop.keyboard()),
        ("".into(), Keyboard::Search)
    );
    assert!(shop.find("No matches").is_none());
    assert_eq!(shop.bright().len(), 3, "Alpha is collapsed again");
    shop.write("beta");
    shop.keys(&[Key::Return]);
    shop.keys(&[Key::Escape]);
    shop.keys(&[Key::Escape]);
    assert_eq!(shop.keyboard(), Keyboard::Card);
    // The shortcuts work, and F2 is one of them.
    shop.keys(&[Key::F2]);
    assert!(shop.cipo().get_naming());
}

#[test]
fn escape_without_a_selection_goes_to_the_shortcuts() {
    let shop = open();
    shop.ctrl("k");
    shop.keys(&[Key::Escape]);
    assert_eq!(shop.keyboard(), Keyboard::Other);
    shop.ctrl("k");
    shop.write("a");
    assert_eq!(shop.typed(), "a");
}

#[test]
fn a_button_clears_it_too() {
    let shop = open();
    assert!(shop.find("Clear search").is_none());
    shop.click_on("Search nodes");
    shop.write("alpha");
    shop.click_on("Clear search");
    assert_eq!(
        (shop.typed(), shop.keyboard()),
        ("".into(), Keyboard::Search)
    );
    shop.write("b");
    assert_eq!(shop.typed(), "b");

    // With the keyboard on that button, which goes away.
    shop.keys(&[Key::Tab]);
    shop.app.send(Message::ClearSearch);
    mock_elapsed_time(FRAME);
    shop.write("c");
    assert_eq!(shop.typed(), "c");
}

#[test]
fn hiding_the_tree_ends_the_search() {
    let shop = open();
    shop.ctrl("k");
    shop.write("beta");
    shop.click_on("Hide tree");
    mock_elapsed_time(FRAME);
    assert_eq!(shop.typed(), "");
    assert!(shop.cipo().get_cards().iter().all(|card| !card.dim));
    shop.select("a");
    shop.keys(&[Key::F2]);
    assert!(shop.cipo().get_naming(), "the shortcuts work");
}

/// What a terminal in Focus gets, without a program.
fn open_terminal(shop: &Shop) -> Rc<RefCell<String>> {
    shop.replace("b", "\"note\"", "\"terminal\"");
    shop.replace("b", "First\n\nSecond\n", "");
    shop.reload();
    let got = Rc::new(RefCell::new(String::new()));
    let keys = got.clone();
    shop.cipo().on_screen_key(move |event, down| {
        if down {
            keys.borrow_mut().push_str(&event.text);
        }
    });
    shop.app.send(Message::Open("b".into()));
    mock_elapsed_time(FRAME);
    assert!(shop.cipo().get_terminal());
    got
}

#[test]
fn a_terminal_gives_the_keyboard_and_gets_it_back() {
    let shop = open();
    let got = open_terminal(&shop);
    shop.write("x");
    assert_eq!(*got.borrow(), "x");
    shop.ctrl("k");
    shop.write("al");
    assert_eq!(shop.typed(), "al");
    assert!(shop.cipo().get_focus());
    shop.keys(&[Key::Escape]);
    shop.keys(&[Key::Escape]);
    got.borrow_mut().clear();
    shop.write("y");
    assert_eq!(*got.borrow(), "y");

    // Enter leaves it for the map, and doesn't open what it finds.
    shop.ctrl("k");
    shop.write("beta");
    shop.keys(&[Key::Return]);
    assert_eq!(
        (shop.selected(), shop.cipo().get_focus()),
        ("a".into(), false)
    );
    shop.keys(&[Key::Return]);
    assert_eq!(
        (shop.selected(), shop.cipo().get_focus()),
        ("b".into(), false)
    );
    // This opens it, and it gets what's typed next.
    shop.switch_view();
    got.borrow_mut().clear();
    shop.write("z");
    assert_eq!((&got.borrow()[..], shop.typed()), ("z", "beta".into()));
}

#[test]
fn a_terminal_that_opens_by_itself_does_not_take_the_keyboard() {
    let shop = open();
    shop.app.send(Message::Open("b".into()));
    mock_elapsed_time(FRAME);
    shop.ctrl("k");
    shop.write("al");
    shop.replace("b", "\"note\"", "\"terminal\"");
    shop.replace("b", "First\n\nSecond\n", "");
    shop.reload();
    assert!(shop.cipo().get_terminal());
    shop.write("pha");
    assert_eq!(shop.typed(), "alpha");
}

#[test]
fn an_open_menu_closes() {
    let shop = open();
    shop.click_on("New node");
    assert!(shop.find("Terminal").is_some());
    shop.ctrl("k");
    assert!(shop.find("Terminal").is_none());
    shop.write("be");
    assert_eq!(
        (shop.typed(), shop.keyboard()),
        ("be".into(), Keyboard::Search)
    );

    // After a menu that's dismissed, the text isn't replaced.
    shop.click_on("New node");
    shop.keys(&[Key::Escape]);
    shop.write("t");
    assert_eq!(shop.typed(), "bet");
}

#[test]
fn a_new_node_ends_it_and_its_name_can_be_typed() {
    let shop = open();
    shop.ctrl("k");
    shop.write("beta");
    shop.click_on("New node");
    shop.click_on("Note");
    mock_elapsed_time(FRAME);
    shop.write("Fresh");
    assert_eq!(
        (shop.typed(), shop.cipo().get_name()),
        ("".into(), "Fresh".into())
    );
    shop.keys(&[Key::Return]);
    assert_eq!(shop.title(&shop.selected()), "Fresh");
}

#[test]
fn what_was_typed_elsewhere_is_saved() {
    let shop = open();
    shop.edit("b");
    shop.write("!");
    shop.ctrl("k");
    shop.write("t");
    assert_eq!(shop.body("b"), "First\n\nSecond!");
    assert_eq!(shop.typed(), "t");
    assert!(!shop.cipo().get_writing());

    shop.app.send(Message::Rename {
        node: "b".into(),
        row: None,
    });
    mock_elapsed_time(FRAME);
    shop.write("Gamma");
    shop.ctrl("k");
    shop.write("gam");
    assert_eq!(
        (shop.title("b"), shop.typed()),
        ("Gamma".into(), "gam".into())
    );
    assert!(!shop.cipo().get_naming());
}

#[test]
fn a_text_that_cannot_be_saved_is_still_there() {
    let shop = open();
    shop.edit("b");
    shop.write(" mine");
    shop.claude_edits("b", None, Some("Theirs"));
    shop.ctrl("k");
    shop.write("al");
    assert_eq!(shop.typed(), "al");
    assert!(
        shop.conflict().contains("was changed"),
        "{}",
        shop.conflict()
    );
    shop.click_on("Keep mine");
    assert_eq!(shop.body("b"), "First\n\nSecond mine");
    shop.write("p");
    assert_eq!(shop.typed(), "alp", "the keyboard hasn't moved");
}

#[test]
fn changes_by_claude_keep_the_text_the_cursor_and_the_keyboard() {
    let shop = open();
    shop.app.send(Message::Toggle("a".into()));
    shop.ctrl("k");
    shop.write("bta");
    shop.keys(&[Key::LeftArrow]);
    shop.keys(&[Key::LeftArrow]);
    shop.claude_edits("t", Some("Betatron"), None);
    shop.reload();
    shop.write("e");
    assert_eq!(shop.typed(), "beta");
    assert_eq!(shop.bright(), ["Alpha", "Beta", "Betatron"]);
    shop.claude_deletes("b");
    shop.reload();
    shop.write("tr");
    assert_eq!(shop.typed(), "betrta");
    assert_eq!(shop.keyboard(), Keyboard::Search);
}

#[test]
fn undo_belongs_to_the_text_until_there_is_none() {
    let shop = open();
    shop.claude_deletes("e");
    shop.reload();
    shop.ctrl("k");
    shop.write("al");
    shop.undo_keys();
    assert!(!shop.has("e"));
    shop.keys(&[Key::Escape]);
    shop.undo_keys();
    assert!(shop.has("e"));
}

#[test]
fn a_match_far_down_comes_into_view_and_the_rest_comes_back() {
    let shop = open();
    shop.add_many();
    shop.click_on("Fit all");
    let before = shop.places();
    assert!(before.iter().flatten().count() > 5);
    shop.ctrl("k");
    shop.write("many 290");
    mock_elapsed_time(GLIDE);
    assert!(shop.row("Many 290").is_some() && shop.card("Many 290").is_some());
    shop.keys(&[Key::Backspace]);
    shop.write("7");
    mock_elapsed_time(GLIDE);
    assert!(shop.row("Many 297").is_some() && shop.card("Many 297").is_some());
    assert_eq!(shop.selected(), "");

    // Nothing moves because of Claude.
    let place = shop.row("Many 297");
    shop.claude_edits("n100", Some("Many 100, as many 297"), None);
    shop.reload();
    assert_eq!(shop.row("Many 297"), place);

    shop.keys(&[Key::Escape]);
    mock_elapsed_time(GLIDE);
    assert_eq!(shop.places(), before);

    // Once the user has gone there, it stays in view.
    shop.write("many 298");
    shop.keys(&[Key::Return]);
    shop.keys(&[Key::Escape]);
    mock_elapsed_time(GLIDE);
    assert!(shop.row("Many 298").is_some() && shop.card("Many 298").is_some());
}

#[test]
fn a_view_that_the_user_moved_comes_back_too() {
    let shop = open();
    shop.add_many();
    shop.select("n150");
    shop.click_on("Zoom out");
    let before = shop.places();
    assert!(shop.card("Many 150").is_some());
    shop.ctrl("k");
    shop.write("alpha");
    mock_elapsed_time(GLIDE);
    assert_eq!(shop.card("Many 150"), None);
    assert!(shop.card("Alpha").is_some());
    shop.keys(&[Key::Escape]);
    mock_elapsed_time(GLIDE);
    assert_eq!(shop.places(), before);
    assert_eq!(shop.selected(), "n150");
}

#[test]
fn a_tree_that_the_user_scrolls_stays_there() {
    let shop = open();
    shop.add_many();
    let rows = || {
        let titles = (0..300).step_by(3).map(|n| format!("Many {n:03}"));
        titles.map(|title| shop.row(&title)).collect::<Vec<_>>()
    };
    let start = rows();
    shop.ctrl("k");
    shop.write("many 200");
    mock_elapsed_time(GLIDE);
    let found = rows();
    let position = LogicalPosition::new(100., 500.);
    let (delta_x, delta_y) = (0., -400.);
    shop.send(WindowEvent::PointerMoved { position });
    shop.send(WindowEvent::PointerScrolled {
        position,
        delta_x,
        delta_y,
    });
    mock_elapsed_time(Duration::from_millis(500));
    let scrolled = rows();
    assert!(scrolled != found && scrolled != start);
    shop.keys(&[Key::Escape]);
    mock_elapsed_time(GLIDE);
    assert_eq!(rows(), scrolled);
}

#[test]
fn a_note_made_in_the_table_is_not_dim() {
    let shop = open();
    shop.select("a");
    shop.ctrl("k");
    shop.write("beta");
    shop.cipo().invoke_enter_table();
    mock_elapsed_time(FRAME);
    shop.write("Fresh");
    shop.keys(&[Key::Return]);
    // Longer than its row is marked.
    mock_elapsed_time(Duration::from_secs(4));
    assert_eq!(shop.typed(), "beta");
    assert!(shop.bright().contains(&"Fresh".into()));
    let cards = shop.cipo().get_cards();
    assert!(
        cards
            .iter()
            .any(|card| card.node.title == "Fresh" && !card.dim)
    );

    // Then the user looks for something else.
    shop.ctrl("k");
    shop.write("tasks");
    assert_eq!(shop.bright(), ["Alpha", "Tasks"]);
}
