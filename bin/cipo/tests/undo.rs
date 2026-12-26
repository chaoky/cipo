//! Deleting and undoing in the real window, and who has the keyboard afterwards.

mod shop;

use cipo::{App, Config, Message, ui::Keyboard};
use cipo_core::{Edge, LocalRunningState, RexTerminalAddress};
use i_slint_backend_testing::{ElementHandle, mock_elapsed_time};
use shop::*;
use slint::{
    ComponentHandle, Model,
    platform::{Key, WindowEvent},
};
use std::{fs, fs::Permissions, os::unix::fs::PermissionsExt, time::Duration};

/// Until a toast is gone.
const TOAST: Duration = Duration::from_millis(8100);

impl Shop {
    /// With the mouse, through the menu.
    fn delete(&self, id: &str) {
        self.app.send(Message::Select(id.into()));
        mock_elapsed_time(FRAME);
        self.click_on("Actions");
        self.click_on("Delete");
        mock_elapsed_time(FRAME);
    }

    fn toast(&self) -> String {
        self.cipo().get_toast().text.into()
    }

    fn problem(&self) -> String {
        self.cipo().get_problem().into()
    }

    fn selected(&self) -> String {
        self.cipo().get_selected().title.into()
    }

    /// Goes on with Tab until this has the keyboard.
    fn tab_to(&self, part: Keyboard, key: &str) {
        for _ in 0..60 {
            let cipo = self.cipo();
            if cipo.get_keyboard() == part && (key.is_empty() || cipo.get_keyboard_key() == key) {
                return;
            }
            self.keys(&[Key::Tab]);
        }
        panic!("nothing like that takes the keyboard");
    }

    /// A shortcut works wherever the keyboard is, unless nobody has it.
    fn assert_keys_arrive(&self) {
        if !self.cipo().get_has_selection() {
            self.app.send(Message::Select("a".into()));
        }
        let focus = self.cipo().get_focus();
        self.switch_view();
        assert_ne!(self.cipo().get_focus(), focus, "nobody has the keyboard");
        self.switch_view();
    }
}

#[test]
fn a_node_is_deleted_with_the_mouse_and_comes_back() {
    let shop = open();
    let before = shop.project().get("a").unwrap().edges.clone();
    assert!(shop.find("Actions").is_none(), "nothing is selected");
    shop.delete("b");
    assert!(!shop.has("b"));
    assert!(shop.project().get("a").unwrap().edges.is_empty());
    assert_eq!(shop.selected(), "Alpha");
    assert_eq!(shop.toast(), "Deleted \"Beta\"");
    let toast = shop.find("Deleted \"Beta\"").unwrap().size();
    assert!(toast.height < 60. && toast.width < 400., "{toast:?}");

    shop.click_on("Undo");
    assert_eq!(shop.project().get("a").unwrap().edges, before);
    assert_eq!(shop.body("b"), "First\n\nSecond");
    assert_eq!((shop.selected(), shop.toast()), ("Beta".into(), "".into()));
    assert!(shop.find("Undo").is_none() && !shop.cipo().get_focus());

    // There's nothing more to undo, and that's no problem.
    shop.undo_keys();
    assert!(shop.has("b"));
    assert_eq!(shop.problem(), "");
    mock_elapsed_time(TOAST);
    assert_eq!(shop.toast(), "");
}

#[test]
fn a_node_is_deleted_and_comes_back_with_the_keyboard_alone() {
    let shop = open();
    shop.tab_to(Keyboard::Row, "a/b");
    shop.keys(&[Key::Return]);
    shop.tab_to(Keyboard::Actions, "");
    shop.keys(&[Key::Return]);
    assert!(shop.find("Delete").is_some());
    shop.keys(&[Key::Escape]);
    assert!(shop.find("Delete").is_none());
    assert_eq!(shop.cipo().get_keyboard(), Keyboard::Actions);
    shop.keys(&[Key::Return]);
    shop.keys(&[Key::Return]);
    assert!(!shop.has("b"));
    assert_eq!(
        shop.cipo().get_keyboard(),
        Keyboard::Actions,
        "for what's selected now"
    );

    // The toast goes away on its own, and takes the keyboard from nobody.
    shop.tab_to(Keyboard::Undo, "");
    mock_elapsed_time(TOAST);
    assert_eq!(shop.toast(), "");
    shop.assert_keys_arrive();
    shop.undo_keys();
    shop.undo_keys();
    assert!(shop.has("b"));

    // Without anything that led to it, nothing is selected.
    shop.app.send(Message::Select("e".into()));
    mock_elapsed_time(FRAME);
    shop.tab_to(Keyboard::Actions, "");
    shop.keys(&[Key::Return]);
    shop.keys(&[Key::Return]);
    assert!(!shop.has("e") && !shop.cipo().get_has_selection());
    shop.undo_keys();
    assert!(shop.has("e"));
    shop.assert_keys_arrive();
}

/// Each window needs a thread of its own.
fn in_own_window(check: impl FnOnce(Shop) + Send + 'static) {
    std::thread::spawn(|| check(open())).join().unwrap();
}

#[derive(Clone, Copy, Debug)]
enum How {
    Shortcut,
    Click,
    TabAndEnter,
}

/// Enter opens what has the keyboard.
fn assert_enter_opens_beta(shop: &Shop) {
    assert_eq!(shop.selected(), "Beta");
    shop.keys(&[Key::Return]);
    assert!(shop.cipo().get_focus());
    assert_eq!(shop.selected(), "Beta");
}

#[test]
fn a_node_that_is_back_gets_the_keyboard_from_a_row_a_card_or_the_toast() {
    let (row, card) = ((Keyboard::Row, "a/b"), (Keyboard::Card, "b"));
    for (part, key, how, goes_to) in [
        (Keyboard::Row, "e", How::Shortcut, row),
        (Keyboard::Row, "e", How::Click, row),
        (Keyboard::Card, "a", How::Shortcut, card),
        (Keyboard::Card, "a", How::Click, card),
        (Keyboard::Card, "a", How::TabAndEnter, card),
    ] {
        in_own_window(move |shop| {
            shop.delete("b");
            shop.tab_to(part, key);
            match how {
                How::Shortcut => shop.undo_keys(),
                How::Click => shop.click_on("Undo"),
                How::TabAndEnter => {
                    shop.tab_to(Keyboard::Undo, "");
                    shop.keys(&[Key::Return]);
                }
            }
            assert!(shop.has("b"));
            let cipo = shop.cipo();
            let now = (cipo.get_keyboard(), cipo.get_keyboard_key());
            assert_eq!((now.0, &now.1[..]), goes_to, "from {part:?} by {how:?}");
            assert_enter_opens_beta(&shop);
        });
    }
}

#[test]
fn undo_leaves_the_keyboard_in_the_search() {
    let shop = open();
    shop.delete("b");
    shop.cipo().invoke_enter_search();
    mock_elapsed_time(FRAME);
    shop.write("al");
    shop.click_on("Undo");
    assert!(shop.has("b"));
    shop.write("p");
    assert_eq!(shop.cipo().get_search(), "alp");
    assert_eq!(shop.cipo().get_keyboard(), Keyboard::Search);
}

#[test]
fn undo_leaves_the_keyboard_in_the_table() {
    let shop = open();
    shop.delete("b");
    shop.cipo().invoke_enter_table();
    mock_elapsed_time(FRAME);
    shop.write("Em");
    shop.click_on("Undo");
    assert!(shop.has("b"));
    assert_eq!(shop.cipo().get_keyboard(), Keyboard::Link);
    assert_eq!(shop.cipo().get_keyboard_key(), "node");
    shop.write("p");
    assert!(shop.cipo().get_link_node().ends_with('p'));
}

#[test]
fn undo_saves_a_name_or_a_text_and_gives_its_keyboard_to_no_node() {
    for in_text in [true, false] {
        in_own_window(move |shop| {
            // Beta goes first, because saving would be a later change.
            shop.delete("b");
            if in_text {
                shop.edit("t");
            } else {
                shop.double_click_on("Tasks");
            }
            shop.write("Mine");
            shop.click_on("Undo");
            assert!(shop.has("b"));
            let saved = [shop.body("t"), shop.title("t")];
            assert_eq!(
                saved.iter().filter(|text| text.ends_with("Mine")).count(),
                1
            );
            assert_eq!(shop.cipo().get_keyboard(), Keyboard::Other);

            // It has closed, so what comes next neither ends up elsewhere nor opens anything.
            shop.write("lost");
            shop.keys(&[Key::Return]);
            assert_eq!([shop.body("t"), shop.title("t")], saved);
            assert!(!shop.cipo().get_focus() && shop.cipo().get_search().is_empty());
            shop.assert_keys_arrive();
        });
    }
}

#[test]
fn undo_gives_the_keyboard_of_a_terminal_to_no_node() {
    let shop = with_an_agent_that_is_on();
    shop.switch_view();
    assert!(shop.cipo().get_terminal());
    assert_eq!(shop.cipo().get_keyboard(), Keyboard::Content);
    shop.claude_deletes("b");
    shop.reload();
    shop.click_on("Undo");
    assert_eq!(shop.selected(), "Beta");
    assert!(![Keyboard::Row, Keyboard::Card].contains(&shop.cipo().get_keyboard()));
    shop.keys(&[Key::Return]);
    assert!(!shop.cipo().get_focus(), "Enter was for the terminal");
    shop.assert_keys_arrive();
}

#[test]
fn undoing_in_a_field_is_about_what_was_typed_there() {
    let shop = open();
    shop.delete("e");
    shop.edit("b");
    shop.undo_keys();
    assert!(!shop.has("e") && shop.cipo().get_writing());
    shop.write("12");
    shop.undo_keys();
    assert!(!shop.cipo().get_draft().contains("12"));
    assert!(!shop.has("e"));
    shop.keys(&[Key::Escape]);

    shop.app.send(Message::Rename {
        node: "b".into(),
        row: None,
    });
    mock_elapsed_time(FRAME);
    shop.undo_keys();
    assert!(!shop.has("e") && shop.cipo().get_naming());
    shop.keys(&[Key::Escape]);

    // The text and the name are as they were, so this is still about the deletion.
    shop.undo_keys();
    assert!(shop.has("e"));
}

#[test]
fn what_was_typed_in_a_deleted_note_comes_back_with_it() {
    let shop = open();
    shop.edit("b");
    shop.write(", and more");
    shop.click_on("Actions");
    shop.click_on("Delete");
    assert!(!shop.has("b") && !shop.cipo().get_focus());
    assert_eq!((shop.conflict(), shop.problem()), ("".into(), "".into()));
    shop.undo_keys();
    assert!(shop.body("b").ends_with("Second, and more"));
}

#[test]
fn claudes_deletion_is_undone_from_the_middle_of_a_text() {
    let shop = open();
    shop.edit("t");
    shop.claude_deletes("b");
    shop.reload();
    assert_eq!(shop.toast(), "\"Alpha\" deleted \"Beta\"");
    shop.write("\nThree");
    shop.click_on("Undo");
    assert!(shop.has("b") && shop.body("t").ends_with("Three"));
    assert_eq!(shop.selected(), "Beta");
    shop.assert_keys_arrive();

    // What's saved after it leaves the offer, and stays.
    shop.claude_deletes("b");
    shop.reload();
    shop.edit("t");
    shop.write("\nFour");
    mock_elapsed_time(SAVED);
    assert!(shop.body("t").ends_with("Four"));
    assert_eq!(shop.toast(), "\"Alpha\" deleted \"Beta\"");
    shop.click_on("Undo");
    assert!(shop.has("b") && shop.body("t").ends_with("Four"));
}

/// Claude deletes several at once, and the window hears of them together or one by one.
#[test]
fn several_deletions_are_undone_from_one_toast() {
    let shop = open();
    let before = shop.project();
    shop.claude_deletes("b");
    shop.claude_deletes("e");
    shop.reload();
    shop.claude_deletes("t");
    shop.reload();
    assert_eq!(shop.toast(), "\"Alpha\" deleted \"Tasks\"");
    assert!(
        shop.find("\"Alpha\" deleted \"Tasks\", and 2 more")
            .is_some()
    );
    mock_elapsed_time(PAUSE);
    for (id, title) in [("t", "Empty"), ("e", "Beta")] {
        shop.click_on("Undo");
        assert!(shop.has(id));
        assert_eq!(shop.toast(), format!("\"Alpha\" deleted \"{title}\""));
        // A double click would otherwise bring back one more.
        shop.click_on("Undo");
        assert!(!shop.has("b"));
        mock_elapsed_time(PAUSE);
    }
    shop.click_on("Undo");
    assert_eq!(shop.toast(), "");
    let edges = |project: &cipo_core::Project| project.get("a").unwrap().edges.clone();
    assert_eq!(shop.project().nodes.len(), 4);
    assert_eq!(edges(&shop.project()), edges(&before));
    assert_enter_opens_beta_from_its_card(&shop);
}

fn assert_enter_opens_beta_from_its_card(shop: &Shop) {
    shop.tab_to(Keyboard::Card, "b");
    assert_enter_opens_beta(shop);
}

/// Also with the keyboard alone, once the toast is gone. Each is shown before it's undone.
#[test]
fn several_deletions_are_undone_with_the_shortcut() {
    let shop = open();
    for id in ["b", "e", "t"] {
        shop.claude_deletes(id);
    }
    shop.reload();
    mock_elapsed_time(TOAST);
    assert_eq!(shop.toast(), "");
    for id in ["t", "e", "b"] {
        shop.undo_keys();
        assert!(!shop.has(id) && shop.toast().contains(" deleted "));
        shop.undo_keys();
        assert!(shop.has(id), "{id}");
        assert_eq!(shop.selected(), shop.title(id));
    }
    shop.undo_keys();
    shop.undo_keys();
    assert_eq!((shop.project().nodes.len(), shop.problem()), (4, "".into()));
}

#[test]
fn what_claude_wrote_over_is_undone() {
    let shop = open();
    shop.claude_edits("b", None, Some("Theirs"));
    shop.reload();
    assert_eq!(shop.toast(), "An agent changed \"Beta\"");
    shop.click_on("Undo");
    assert_eq!(shop.body("b"), "First\n\nSecond");
    shop.claude_edits("b", Some("Gamma"), None);
    shop.reload();
    assert_eq!(shop.toast(), "An agent renamed \"Beta\" to \"Gamma\"");
    shop.click_on("Undo");
    assert_eq!(shop.title("b"), "Beta");

    // The user goes on from it, so it can't be undone without losing what they wrote.
    mock_elapsed_time(PAUSE);
    shop.claude_edits("b", None, Some("Theirs"));
    shop.reload();
    shop.edit("b");
    shop.write(" and mine");
    mock_elapsed_time(SAVED);
    assert_eq!(shop.toast(), "");
    shop.keys(&[Key::Escape]);
    shop.undo_keys();
    assert_eq!(shop.body("b"), "Theirs and mine");
}

/// Another process undoes it while the toast is still there.
#[test]
fn what_somebody_else_has_undone_is_not_undone_twice() {
    let shop = open();
    shop.delete("e");
    mock_elapsed_time(TOAST);
    shop.claude_deletes("b");
    shop.reload();
    let offer = cipo_core::store::own_latest(shop.folder.path(), "a").unwrap();
    let claude = cipo_core::Actor::Agent("a".into());
    let undone = cipo_core::store::undo(shop.folder.path(), &offer, &claude);
    undone.unwrap().unwrap();
    shop.click_on("Undo");
    assert_eq!(shop.problem(), "This can't be undone any more.");
    assert!(shop.has("b") && !shop.has("e"), "nothing older instead");
    assert_eq!(shop.toast(), "");
}

#[test]
fn a_question_about_typed_text_comes_before_news() {
    let shop = open();
    shop.edit("b");
    shop.write("Mine");
    shop.claude_deletes("b");
    shop.reload();
    assert!(shop.find("Drop").is_some() && shop.find("Undo").is_none());
    shop.click_on("Drop");
    assert!(shop.find("Drop").is_none());

    // The text can come back too, and then the note itself.
    assert_eq!(shop.toast(), "Dropped your text of \"Beta\"");
    shop.click_on("Undo");
    shop.click_on("Drop");
    shop.click_on("Undo");
    assert!(!shop.conflict().is_empty() && !shop.has("b"));
    shop.undo_keys();
    assert!(!shop.has("b"), "nobody sees what would be undone");
    shop.click_on("Drop");
    shop.app.send(Message::HideNotice);
    shop.undo_keys();
    assert_eq!(shop.toast(), "\"Alpha\" deleted \"Beta\"");
    shop.undo_keys();
    assert_eq!(shop.body("b"), "First\n\nSecond");
}

#[test]
fn files_that_changed_since_are_not_overwritten() {
    let shop = open();
    let text = fs::read_to_string(shop.file("b")).unwrap();
    shop.delete("b");
    shop.replace("a", "more of it", "more by hand");
    shop.click_on("Undo");
    assert!(shop.has("b") && shop.body("a").ends_with("more by hand"));

    mock_elapsed_time(TOAST);
    shop.delete("b");
    fs::write(shop.file("b"), text.replace("First", "By hand")).unwrap();
    shop.click_on("Undo");
    let why = "Can't undo: \"Beta\" has changed since.";
    assert_eq!((shop.problem(), shop.toast()), (why.into(), "".into()));
    assert!(shop.body("b").starts_with("By hand"));
}

#[test]
fn a_change_that_the_window_has_not_heard_of_is_not_undone_instead() {
    let shop = open();
    shop.delete("b");
    shop.claude_deletes("e");
    shop.click_on("Undo");
    assert!(shop.has("b") && !shop.has("e"));
    assert_eq!(shop.toast(), "\"Alpha\" deleted \"Empty\"");
    mock_elapsed_time(PAUSE);
    shop.click_on("Undo");
    assert!(shop.has("e"));
}

#[test]
fn the_latest_deletion_can_be_undone_after_a_restart() {
    let Shop { folder, app } = open();
    let shop = Shop { folder, app };
    shop.delete("b");
    let Shop { folder, app } = shop;
    drop(app);
    let mut config = Config::new(folder.path().into()).unwrap();
    config.socket = folder.path().join("no-rex.sock");
    let app = App::new(config).unwrap();
    app.window().show().unwrap();
    mock_elapsed_time(FRAME);
    let shop = Shop { folder, app };
    assert_eq!(shop.toast(), "");

    // It's older than what the user has just done, so nothing happens out of sight.
    shop.app.send(Message::Open("t".into()));
    shop.app.send(Message::Tick(0));
    mock_elapsed_time(FRAME);
    shop.undo_keys();
    assert_eq!(shop.toast(), "Deleted \"Beta\"");
    assert!(!shop.has("b") && shop.body("t").starts_with("- [x]"));
    shop.undo_keys();
    let edge = Edge {
        to: "b".into(),
        kind: "branches".into(),
    };
    assert_eq!(shop.project().get("a").unwrap().edges, [edge]);
}

#[test]
fn an_impossible_action_is_greyed_out_and_says_why() {
    let shop = open();
    let local = "[nodes.b]\nterminal = [\"s\", \"b\"]\n";
    fs::create_dir_all(shop.folder.path().join(".cipo/.local")).unwrap();
    fs::write(shop.folder.path().join(".cipo/.local/running.toml"), local).unwrap();
    shop.reload();
    shop.app.send(Message::Select("b".into()));
    mock_elapsed_time(FRAME);
    shop.click_on("Actions");
    let delete = shop.find("Delete").unwrap();
    assert_eq!(delete.accessible_enabled(), Some(false));
    let why = delete.accessible_description().unwrap();
    assert!(why.starts_with("Rex isn't answering"), "{why}");
    shop.click_on("Delete");
    shop.keys(&[Key::Return]);
    assert!(shop.has("b") && shop.find("Delete").is_some());

    // The menu goes with its node.
    fs::remove_file(shop.file("b")).unwrap();
    shop.replace("a", "edges = [{ to = \"b\", kind = \"branches\" }]\n", "");
    shop.reload();
    assert!(shop.find("Delete").is_none());
    shop.assert_keys_arrive();
}

#[test]
fn the_keyboard_goes_on_when_what_had_it_disappears() {
    let shop = open();
    shop.app.send(Message::Select("a".into()));
    mock_elapsed_time(FRAME);
    let vanish = |part, key: &str| {
        shop.tab_to(part, key);
        shop.claude_deletes("b");
        shop.reload();
        let cipo = shop.cipo();
        let now = (cipo.get_keyboard(), cipo.get_keyboard_key().to_string());
        shop.assert_keys_arrive();
        shop.undo_keys();
        assert!(shop.has("b"));
        shop.app.send(Message::Select("a".into()));
        mock_elapsed_time(FRAME);
        now
    };
    assert_eq!(vanish(Keyboard::Row, "a/b"), (Keyboard::Row, "a".into()));
    assert_eq!(vanish(Keyboard::Card, "b"), (Keyboard::Card, "a".into()));

    // The tree itself, the map, and parts of the bar.
    shop.tab_to(Keyboard::Row, "a/b");
    shop.cipo().set_sidebar(false);
    mock_elapsed_time(FRAME);
    shop.assert_keys_arrive();
    shop.cipo().set_sidebar(true);
    mock_elapsed_time(FRAME);
    shop.tab_to(Keyboard::Card, "a");
    shop.keys(&[Key::Return]);
    assert!(shop.cipo().get_focus());
    shop.keys(&[Key::Return]);
    assert!(shop.cipo().get_writing(), "the text has it now");
    shop.keys(&[Key::Escape]);
    shop.switch_view();
    for part in [Keyboard::Title, Keyboard::Actions] {
        shop.tab_to(part, "");
        shop.app.send(Message::Deselect);
        mock_elapsed_time(FRAME);
        shop.app.send(Message::Select("a".into()));
        mock_elapsed_time(FRAME);
        shop.assert_keys_arrive();
    }
    let settings = shop.folder.path().join(".cipo/cipo.toml");
    fs::write(&settings, "?").unwrap();
    shop.reload();
    mock_elapsed_time(Duration::from_secs(1));
    shop.tab_to(Keyboard::Problem, "");
    fs::remove_file(&settings).unwrap();
    shop.reload();
    shop.assert_keys_arrive();
}

#[test]
fn a_new_element_does_not_take_the_keyboard_from_a_text() {
    let shop = open();
    shop.tab_to(Keyboard::Card, "b");
    shop.edit("t");
    shop.claude_deletes("b");
    shop.reload();
    shop.write("1");
    shop.claude_edits("e", Some("Aaa"), None);
    shop.reload();
    shop.write("2");
    assert!(shop.cipo().get_writing() && shop.cipo().get_draft().ends_with("12"));
    let cards = ElementHandle::find_by_accessible_label(shop.app.window(), "Aaa");
    assert!(cards.count() > 0);
}

/// Opens the note with two tasks, and goes to the box of the first with Tab.
fn on_the_first_box() -> Shop {
    let shop = open();
    open_at_the_first_box(&shop);
    shop.write(" ");
    assert_eq!(shop.body("t"), "- [x] One\n- [x] Two");
    shop
}

#[test]
fn the_keyboard_goes_on_when_the_box_that_had_it_disappears() {
    let shop = on_the_first_box();
    shop.claude_deletes("t");
    shop.reload();
    shop.undo_keys();
    assert!(shop.has("t"));
    shop.assert_keys_arrive();

    open_at_the_first_box(&shop);
    shop.claude_edits("t", None, Some("Plain"));
    shop.reload();
    assert_eq!(shop.cipo().get_keyboard(), Keyboard::Content);
    shop.keys(&[Key::Return]);
    assert!(shop.cipo().get_writing(), "the text itself has it");
}

fn open_at_the_first_box(shop: &Shop) {
    shop.app.send(Message::Open("t".into()));
    mock_elapsed_time(FRAME);
    shop.tab_to(Keyboard::Task, "0");
}

#[test]
fn a_box_that_moves_keeps_the_keyboard_or_hands_it_on() {
    let shop = on_the_first_box();
    for text in [
        "New\n\n- [ ] One",
        "- [ ] New\n- [ ] One",
        "- [ ] One",
        "None",
    ] {
        shop.claude_edits("t", None, Some(text));
        shop.reload();
        let now = shop.cipo().get_keyboard();
        assert!([Keyboard::Task, Keyboard::Content].contains(&now), "{text}");
        shop.assert_keys_arrive();
        on_the_text(&shop);
    }
}

/// Goes to a box if there's one, and to the text otherwise.
fn on_the_text(shop: &Shop) {
    shop.app.send(Message::Open("t".into()));
    mock_elapsed_time(FRAME);
    if shop.body("t").contains("- [") {
        for _ in 0..60 {
            if shop.cipo().get_keyboard() == Keyboard::Task {
                return;
            }
            shop.keys(&[Key::Tab]);
        }
        panic!("no box takes the keyboard");
    }
}

#[test]
fn the_keyboard_goes_on_when_buttons_beside_the_tree_or_on_the_map_are_hidden() {
    let shop = open();
    shop.app.send(Message::Select("a".into()));
    mock_elapsed_time(FRAME);
    shop.tab_to(Keyboard::Sidebar, "new");
    shop.cipo().set_sidebar(false);
    mock_elapsed_time(FRAME);
    shop.assert_keys_arrive();
    shop.tab_to(Keyboard::Map, "Fit all");
    shop.app.send(Message::Open("a".into()));
    mock_elapsed_time(FRAME);
    assert_eq!(shop.cipo().get_keyboard(), Keyboard::Content);
    shop.assert_keys_arrive();
}

#[test]
fn a_menu_goes_away_when_another_node_gets_selected() {
    let shop = open();
    shop.edit("b");
    shop.write("Mine");
    shop.claude_edits("b", None, Some("Theirs"));
    shop.reload();
    shop.app.send(Message::Select("a".into()));
    mock_elapsed_time(FRAME);
    shop.click_on("Actions");
    assert!(shop.find("Delete").is_some());
    // What isn't saved is shown instead of closing the window.
    assert!(shop.stays_open());
    assert_eq!(shop.selected(), "Beta");
    // Before the window has drawn anything new, and after.
    shop.keys(&[Key::Return]);
    shop.keys(&[Key::Return]);
    assert!(shop.has("a") && shop.has("b"));
    assert!(shop.find("Delete").is_none());
}

#[test]
fn an_item_that_has_just_become_another_one_is_not_chosen() {
    let shop = open();
    shop.replace(
        "t",
        "+++\n- [",
        "edges = [{ to = \"e\", kind = \"groups\" }]\n+++\n- [",
    );
    shop.reload();
    shop.click_on("Edges: Branches");
    shop.keys(&[Key::DownArrow]);
    assert_eq!(labels(&shop), ["Branches", "Groups"]);
    // "Branches" becomes the second item instead of "Groups".
    shop.replace(
        "e",
        "+++\n\n",
        "edges = [{ to = \"b\", kind = \"alternatives\" }]\n+++\n\n",
    );
    shop.reload();
    assert_eq!(labels(&shop), ["Alternatives", "Branches", "Groups"]);
    shop.keys(&[Key::Return]);
    assert!(shop.find("Alternatives").is_some(), "the menu stays open");
    mock_elapsed_time(PAUSE);
    shop.keys(&[Key::DownArrow, Key::Return]);
    assert_eq!(shop.cipo().get_followed().label, "Groups");
}

#[test]
fn a_toast_that_has_just_changed_does_nothing_yet() {
    let shop = open();
    shop.delete("b");
    shop.claude_deletes("e");
    shop.reload();
    shop.click_on("Undo");
    assert!(!shop.has("e"), "the user meant the other one");
    mock_elapsed_time(PAUSE);
    shop.click_on("Undo");
    assert!(shop.has("e") && !shop.has("b"));

    // The buttons of a question become others when the note is deleted too.
    shop.edit("t");
    shop.write("Mine");
    shop.claude_edits("t", None, Some("Theirs"));
    shop.reload();
    assert!(shop.find("Use theirs").is_some());
    shop.claude_deletes("t");
    shop.reload();
    shop.click_on("Drop");
    assert!(shop.cipo().get_draft().ends_with("Mine") && !shop.conflict().is_empty());
    mock_elapsed_time(PAUSE);
    shop.click_on("Drop");
    assert_eq!(shop.conflict(), "");
}

#[test]
fn a_deletion_that_is_not_in_the_log_does_not_bring_back_the_one_before() {
    let shop = open();
    shop.delete("t");
    let log = shop.folder.path().join(".cipo/.local/log.jsonl");
    fs::set_permissions(&log, Permissions::from_mode(0o444)).unwrap();
    shop.delete("e");
    assert!(shop.problem().contains("can't be undone"));
    assert_eq!(shop.toast(), "");
    shop.undo_keys();
    shop.undo_keys();
    assert!(!shop.has("t") && !shop.has("e"));
}

fn labels(shop: &Shop) -> Vec<String> {
    let kinds = shop.cipo().get_kinds();
    kinds.iter().map(|kind| kind.label.to_string()).collect()
}

/// "Gamma" is an agent without a recap, so its menu only has Sleep while it has a terminal.
fn with_an_agent_that_is_on() -> Shop {
    let shop = open();
    let text = "+++\nkind = \"agent\"\ntitle = \"Gamma\"\n+++\n";
    fs::write(shop.file("g"), text).unwrap();
    set_terminal(&shop, Some(("s".to_owned(), "b".to_owned()).into()));
    shop.click_on("Gamma");
    shop
}

fn set_terminal(shop: &Shop, terminal: Option<RexTerminalAddress>) {
    let change = |local: &mut LocalRunningState| {
        local.nodes.entry("g".into()).or_default().terminal = terminal;
    };
    LocalRunningState::update(shop.folder.path(), change).unwrap();
    shop.reload();
}

#[test]
fn a_click_on_sleep_does_not_archive_when_the_menu_has_just_changed() {
    let shop = with_an_agent_that_is_on();
    shop.click_on("Actions");
    let position = centre(&shop.find("Sleep").unwrap());
    shop.send(WindowEvent::PointerMoved { position });
    // Somebody else puts it to sleep, and Archive takes that place.
    set_terminal(&shop, None);
    assert!(shop.find("Sleep").is_none());
    let archive = shop.find("Archive").unwrap();
    assert_eq!(centre(&archive), position);
    shop.click(position);
    assert!(shop.has("g"), "the user can't have read it");
    mock_elapsed_time(PAUSE);
    shop.click(position);
    assert!(!shop.has("g"));
}
