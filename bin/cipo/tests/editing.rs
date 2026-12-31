//! Names and notes, edited in the real window on Slint's testing backend. Whatever happens to the files
//! meanwhile, nothing that's typed may be lost.

mod shop;

use cipo::{Message, ui::Kind};
use i_slint_backend_testing::{ElementHandle, mock_elapsed_time};
use shop::*;
use slint::{
    ComponentHandle, LogicalPosition,
    platform::{Key, PointerEventButton, WindowEvent},
};
use std::{
    cell::Cell,
    fs::{self, Permissions},
    os::unix::fs::PermissionsExt,
    rc::Rc,
};

#[test]
fn a_text_with_a_link_can_be_double_clicked_and_the_link_still_leads_on() {
    let shop = open();
    let cipo = shop.cipo();
    let place = |x: f32| {
        let mut texts = ElementHandle::find_by_element_type_name(shop.app.window(), "StyledText");
        let text = texts.next().unwrap();
        let (at, size) = (text.absolute_position(), text.size());
        LogicalPosition::new(at.x + x, at.y + size.height / 2.)
    };
    shop.app.send(Message::Open("a".into()));
    mock_elapsed_time(FRAME);

    shop.click(place(200.));
    mock_elapsed_time(PAUSE);
    shop.click(place(200.));
    assert!(!cipo.get_writing(), "two slow clicks aren't a double click");
    shop.click(place(200.));
    // The source, marks and all, with the cursor on the line that was clicked.
    assert!(cipo.get_writing());
    assert_eq!(cipo.get_draft(), "See [Beta](node:b) and more of it");
    shop.keys(&[Key::Escape]);
    assert!(!cipo.get_writing());
    mock_elapsed_time(PAUSE);

    shop.click(place(45.));
    assert_eq!(cipo.get_selected().title, "Beta");
    assert!(!cipo.get_writing() && cipo.get_focus());
}

#[test]
fn typed_text_is_saved_in_a_moment_and_when_the_user_goes_on() {
    let shop = open();
    shop.app.send(Message::Open("b".into()));
    mock_elapsed_time(FRAME);
    let text = shop.find("Text of Beta").unwrap();
    text.invoke_accessible_default_action();
    mock_elapsed_time(FRAME);
    shop.write(" one");
    assert_eq!(shop.body("b"), "First\n\nSecond");
    mock_elapsed_time(SAVED);
    assert_eq!(shop.body("b"), "First\n\nSecond one");
    let log = shop.folder.path().join(".cipo/.local/log.jsonl");
    assert_eq!(fs::read_to_string(log).unwrap().lines().count(), 1);

    // Another node, by mouse, in Focus.
    shop.write(" two");
    shop.click_on("Alpha");
    assert_eq!(shop.body("b"), "First\n\nSecond one two");
    assert_eq!(shop.cipo().get_selected().title, "Alpha");
    assert!(shop.cipo().get_focus() && !shop.cipo().get_writing());

    // The other view, by keyboard. The shortcuts go on working.
    shop.edit("b");
    shop.write(" three");
    shop.switch_view();
    assert!(!shop.cipo().get_focus());
    assert!(shop.body("b").ends_with(" three"));
    shop.switch_view();
    assert!(shop.cipo().get_focus());

    // Escape leaves the keyboard with the text, so Enter opens it again.
    shop.edit("b");
    shop.write(" four");
    shop.keys(&[Key::Escape]);
    assert!(shop.body("b").ends_with(" four"));
    assert!(!shop.cipo().get_writing());
    shop.keys(&[Key::Return]);
    assert!(shop.cipo().get_writing());
    shop.write(" five");
    assert!(!shop.stays_open());
    assert!(shop.body("b").ends_with(" four five"));
}

#[test]
fn another_program_in_front_leaves_the_text_open() {
    let shop = open();
    shop.edit("b");
    shop.write("1");
    shop.send(WindowEvent::WindowActiveChanged(false));
    mock_elapsed_time(FRAME);
    assert!(shop.cipo().get_writing());
    mock_elapsed_time(SAVED);
    assert!(shop.body("b").ends_with("Second1"));
    shop.send(WindowEvent::WindowActiveChanged(true));
    mock_elapsed_time(FRAME);
    shop.write("2");
    shop.keys(&[Key::Escape]);
    assert!(shop.body("b").ends_with("Second12"));
}

#[test]
fn what_does_not_touch_the_text_does_not_get_in_the_way() {
    let shop = open();
    shop.edit("b");
    shop.write("1");
    shop.replace("b", "Beta", "Gamma");
    shop.reload();
    shop.write("2");
    // The window doesn't hear of this one before it saves.
    shop.claude_edits("b", Some("Delta"), None);
    mock_elapsed_time(SAVED);
    assert_eq!(shop.title("b"), "Delta");
    assert!(shop.body("b").ends_with("Second12"));
    assert_eq!(
        (shop.conflict(), shop.cipo().get_problem()),
        ("".into(), "".into())
    );
}

#[test]
fn with_nothing_unsaved_the_new_text_shows() {
    let shop = open();
    shop.edit("b");
    shop.claude_edits("b", None, Some("Theirs"));
    shop.reload();
    assert_eq!(shop.cipo().get_draft(), "Theirs");
    assert_eq!(shop.conflict(), "");
    shop.write("1");
    shop.keys(&[Key::Escape]);
    assert_eq!(shop.body("b").len(), "Theirs1".len());
}

#[test]
fn the_user_chooses_when_claude_changes_the_text_they_are_typing() {
    let shop = open();
    let cipo = shop.cipo();
    for (heard, button, result) in [
        (true, "Keep mine", "First\n\nSecond, mine and more"),
        (
            false,
            "Keep mine",
            "First\n\nSecond, mine and more, mine and more",
        ),
        (true, "Use theirs", "Theirs"),
    ] {
        shop.edit("b");
        shop.write(", mine");
        shop.claude_edits("b", None, Some("Theirs"));
        if heard {
            shop.reload();
        }
        mock_elapsed_time(SAVED);
        assert_eq!(shop.conflict(), "\"Beta\" was changed");
        shop.write(" and more");
        mock_elapsed_time(SAVED);
        assert_eq!(shop.body("b"), "Theirs");

        // It waits for them elsewhere, too.
        shop.click_on("Alpha");
        assert_eq!(shop.body("b"), "Theirs");
        shop.click_on("Beta");
        assert!(!shop.conflict().is_empty());
        shop.click_on(button);
        assert_eq!(shop.body("b"), result);
        assert_eq!(shop.conflict(), "");
        assert_eq!(cipo.get_problem(), "");
    }
}

#[test]
fn an_answer_leaves_the_cursor_in_the_text() {
    let shop = open();
    shop.edit("b");
    shop.write("1");
    shop.replace("b", "First", "1st");
    shop.reload();
    shop.click_on("Keep mine");
    assert!(shop.cipo().get_writing());
    shop.write("2");
    shop.keys(&[Key::Escape]);
    assert_eq!(shop.body("b"), "First\n\nSecond12");
}

#[test]
fn text_for_a_deleted_note_can_become_a_new_one() {
    let shop = open();
    shop.edit("b");
    shop.write("1");
    shop.replace("a", "edges = [{ to = \"b\", kind = \"branches\" }]\n", "");
    fs::remove_file(shop.file("b")).unwrap();
    shop.reload();
    assert_eq!(shop.conflict(), "\"Beta\" was deleted");
    shop.write("2");
    assert_eq!(shop.cipo().get_draft(), "First\n\nSecond12");
    mock_elapsed_time(SAVED);
    assert!(shop.project().get("b").is_none());
    shop.click_on("Keep as new");
    let project = shop.project();
    let kept = project
        .nodes
        .iter()
        .find(|node| node.title == "Beta")
        .unwrap();
    assert_eq!(kept.body, "First\n\nSecond12");
    assert_eq!(shop.conflict(), "");
    shop.write("3");
    shop.keys(&[Key::Escape]);
    assert!(shop.body(&kept.id).ends_with("Second123"));
}

#[test]
fn a_note_deleted_elsewhere_can_be_dropped_and_the_shortcuts_still_work() {
    let shop = open();
    shop.edit("e");
    shop.write("1");
    fs::remove_file(shop.file("e")).unwrap();
    shop.reload();
    shop.click_on("Drop");
    assert!(!shop.cipo().get_focus() && shop.conflict().is_empty());
    assert!(!shop.stays_open());
    shop.app.window().show().unwrap();
    shop.app.send(Message::Select("a".into()));
    shop.switch_view();
    assert!(shop.cipo().get_focus());
}

#[test]
fn text_that_cannot_be_saved_stays_until_it_can() {
    let shop = open();
    let local = shop.folder.path().join(".cipo/.local");
    let allow = |mode| fs::set_permissions(&local, Permissions::from_mode(mode)).unwrap();
    // The first change makes the folder.
    shop.claude_edits("a", Some("Alpha 1"), None);
    shop.reload();
    shop.edit("b");
    allow(0o500);
    shop.write("1");
    mock_elapsed_time(SAVED);
    let problem = shop.cipo().get_problem();
    assert!(problem.contains("\"Beta\" isn't saved: "), "{problem}");
    shop.click_on("Tasks");
    assert!(shop.cipo().get_problem().contains("\"Beta\" isn't saved: "));
    shop.click_on("Beta");
    let shown = shop.cipo().get_text();
    assert_eq!(slint::Model::row_data(&shown, 1).unwrap().plain, "Second1");

    // The window doesn't close without a word.
    assert!(shop.stays_open());
    let problem = shop.cipo().get_problems();
    assert!(problem.contains("Close again"), "{problem}");
    shop.edit("b");
    shop.write("2");
    assert!(shop.stays_open(), "there's something new to lose");

    allow(0o700);
    shop.reload();
    mock_elapsed_time(SAVED);
    assert!(shop.body("b").ends_with("Second12"));
    assert_eq!(shop.cipo().get_problem(), "");
    assert!(!shop.stays_open());
}

#[test]
fn a_save_that_fails_halfway_is_not_taken_for_somebody_elses() {
    let shop = open();
    let nodes = shop.folder.path().join(".cipo/nodes");
    let allow = |mode| fs::set_permissions(&nodes, Permissions::from_mode(mode)).unwrap();
    shop.edit("b");
    allow(0o500);
    for text in ["1", "2", "3"] {
        shop.write(text);
        mock_elapsed_time(SAVED);
        assert!(shop.cipo().get_problem().contains("\"Beta\" isn't saved: "));
    }
    allow(0o700);
    shop.reload();
    assert!(
        shop.body("b").ends_with("Second1"),
        "Cipó finishes the first"
    );
    assert_eq!(shop.conflict(), "");
    shop.keys(&[Key::Escape]);
    assert!(shop.body("b").ends_with("Second123"));
    assert_eq!(shop.cipo().get_problem(), "");
}

#[test]
fn typing_goes_on_while_the_files_cannot_be_read() {
    let shop = open();
    shop.edit("b");
    shop.replace("a", "\"note\"", "\"nte\"");
    shop.reload();
    shop.write("1");
    mock_elapsed_time(SAVED);
    shop.write("2");
    assert!(shop.cipo().get_draft().ends_with("Second12"));
    shop.replace("a", "\"nte\"", "\"note\"");
    shop.reload();
    mock_elapsed_time(SAVED);
    assert!(shop.body("b").ends_with("Second12"));
    assert_eq!(shop.cipo().get_problem(), "");
}

#[test]
fn a_name_that_cannot_be_saved_keeps_its_field() {
    let shop = open();
    let cipo = shop.cipo();
    let local = shop.folder.path().join(".cipo/.local");
    let allow = |mode| fs::set_permissions(&local, Permissions::from_mode(mode)).unwrap();
    shop.claude_edits("a", Some("Alpha 1"), None);
    shop.reload();
    shop.double_click_on("Beta");
    shop.write("Gamma");
    allow(0o500);
    shop.click_on("Tasks");
    let problem = cipo.get_problem();
    assert!(problem.starts_with("\"Beta\" isn't renamed: permission denied"));
    mock_elapsed_time(PAUSE);
    shop.double_click_on("Empty");
    assert_eq!(
        (cipo.get_naming_row(), cipo.get_name()),
        ("a/b".into(), "Gamma".into())
    );
    assert!(shop.stays_open());
    allow(0o700);
    shop.click_on("Tasks");
    assert_eq!(shop.title("b"), "Gamma");
    assert!(!cipo.get_naming() && cipo.get_problem().is_empty());
}

#[test]
fn ctrl_z_takes_back_typing_after_it_was_saved() {
    let shop = open();
    shop.edit("b");
    shop.write("1");
    mock_elapsed_time(SAVED);
    shop.reload();
    shop.send(WindowEvent::KeyPressed {
        text: Key::Control.into(),
    });
    shop.write("z");
    shop.send(WindowEvent::KeyReleased {
        text: Key::Control.into(),
    });
    assert_eq!(shop.cipo().get_draft(), "First\n\nSecond");
    mock_elapsed_time(SAVED);
    assert_eq!(shop.body("b"), "First\n\nSecond");
}

#[test]
fn a_window_with_a_conflict_closes_only_the_second_time() {
    let shop = open();
    shop.edit("b");
    shop.write("1");
    shop.claude_edits("b", None, Some("Theirs"));
    // The window hears of it when it saves.
    assert!(shop.stays_open());
    assert!(!shop.conflict().is_empty());
    assert!(!shop.stays_open());
    assert_eq!(shop.body("b"), "Theirs");
}

#[test]
fn a_task_is_ticked_with_the_mouse_and_the_keyboard() {
    let shop = open();
    shop.app.send(Message::Open("t".into()));
    mock_elapsed_time(FRAME);
    shop.click_on("One");
    assert_eq!(shop.body("t"), "- [x] One\n- [x] Two");
    assert_eq!(shop.find("One").unwrap().accessible_checked(), Some(true));

    // The window doesn't know yet, so the line could be another one.
    shop.claude_edits("t", None, Some("- [ ] New\n- [ ] One"));
    shop.click_on("One");
    assert_eq!(shop.body("t"), "- [ ] New\n- [ ] One");
    assert!(shop.cipo().get_problem().contains("has changed since"));
    shop.click_on("One");
    assert_eq!(shop.body("t"), "- [ ] New\n- [x] One");

    // The first thing after the text itself.
    shop.click(LogicalPosition::new(900., 700.));
    shop.keys(&[Key::Tab]);
    shop.write(" ");
    assert_eq!(shop.body("t"), "- [x] New\n- [x] One");
}

#[test]
fn a_double_click_on_a_row_renames_it() {
    let shop = open();
    let cipo = shop.cipo();
    shop.double_click_on("Beta");
    assert!(cipo.get_naming() && !cipo.get_focus());
    shop.write("Gamma");
    assert_eq!(shop.title("b"), "Beta");
    shop.keys(&[Key::Return]);
    assert_eq!(shop.title("b"), "Gamma");
    assert!(!cipo.get_naming());
    // The keyboard is on the row again.
    shop.keys(&[Key::F2]);
    assert!(cipo.get_naming());
    shop.write("Nothing");
    shop.keys(&[Key::Escape]);
    assert!(!cipo.get_naming());
    shop.keys(&[Key::Return]);
    assert!(cipo.get_focus(), "Enter opens the row that's selected");
    assert_eq!(shop.title("b"), "Gamma");
    mock_elapsed_time(PAUSE);

    // A click elsewhere saves, and does what it does.
    shop.double_click_on("Gamma");
    shop.write("Delta");
    shop.click_on("Tasks");
    assert_eq!(shop.title("b"), "Delta");
    assert_eq!(cipo.get_selected().title, "Tasks");
    shop.switch_view();
    assert!(!cipo.get_focus(), "the shortcuts still work");
}

#[test]
fn a_row_that_moves_when_it_is_renamed_keeps_the_keyboard() {
    let shop = open();
    shop.double_click_on("Empty");
    shop.write("Zebra");
    shop.keys(&[Key::Return]);
    assert_eq!(shop.title("e"), "Zebra");
    mock_elapsed_time(FRAME);
    shop.keys(&[Key::F2]);
    assert!(shop.cipo().get_naming());
    assert_eq!(shop.cipo().get_naming_row(), "e");
}

#[test]
fn a_name_can_be_edited_in_the_bar() {
    let shop = open();
    let cipo = shop.cipo();
    shop.app.send(Message::Select("b".into()));
    shop.keys(&[Key::F2]);
    assert!(cipo.get_naming() && cipo.get_naming_row().is_empty());
    shop.write("Gamma");
    shop.keys(&[Key::Return]);
    assert_eq!(shop.title("b"), "Gamma");
    shop.keys(&[Key::Return]);
    assert!(cipo.get_naming(), "the title has the keyboard");
    shop.write(" ");
    shop.keys(&[Key::Return]);
    assert_eq!(shop.title("b"), "Gamma", "an empty name is none");
    assert!(!cipo.get_naming());
}

#[test]
fn a_half_typed_name_survives_what_others_do() {
    let shop = open();
    let cipo = shop.cipo();
    shop.double_click_on("Tasks");
    shop.write("To");
    let text = "+++\nkind = \"note\"\ntitle = \"Another\"\n+++\n";
    fs::write(shop.file("new"), text).unwrap();
    shop.replace("t", "Two", "2");
    shop.reload();
    shop.write("do");
    assert_eq!(cipo.get_name(), "Todo");

    // Its row goes to another place, and the field with it.
    shop.replace("t", "Tasks", "A task");
    shop.reload();
    shop.write("s");
    assert_eq!(cipo.get_name(), "Todos");
    shop.keys(&[Key::Return]);
    let problem = cipo.get_problem();
    assert_eq!(
        problem,
        "\"Tasks\" is now called \"A task\". Enter renames it anyway."
    );
    shop.click_on("Beta");
    assert_eq!(shop.title("t"), "A task");
    assert!(cipo.get_naming(), "only Enter replaces the other name");
    shop.click_on("Name");
    shop.keys(&[Key::Return]);
    assert_eq!(shop.title("t"), "Todos");
    assert_eq!(cipo.get_problem(), "");

    shop.double_click_on("Todos");
    shop.write("X");
    fs::remove_file(shop.file("t")).unwrap();
    shop.reload();
    assert!(!cipo.get_naming());
    assert_eq!(cipo.get_problem(), "\"Todos\" was deleted.");
}

#[test]
fn a_new_node_gets_its_name_at_once() {
    let shop = open();
    let cipo = shop.cipo();
    let made = |title: &str| {
        let nodes = shop.project().nodes;
        nodes.into_iter().filter(|node| node.title == title).count()
    };
    shop.click_on("New node");
    shop.keys(&[Key::DownArrow]);
    shop.keys(&[Key::Return]);
    assert_eq!(made("New note"), 1);
    assert!(cipo.get_naming() && !cipo.get_naming_row().is_empty());
    shop.write("Prices");
    shop.keys(&[Key::Return]);
    assert_eq!((made("Prices"), made("New note")), (1, 0));

    // In the bar without the tree, and Escape keeps the node.
    cipo.set_sidebar(false);
    cipo.invoke_create(Kind::Note, "a".into());
    mock_elapsed_time(FRAME);
    shop.write("Nothing");
    assert!(shop.find("Name").unwrap().absolute_position().y < 56.);
    shop.keys(&[Key::Escape]);
    assert_eq!(made("New note"), 1);
}

#[test]
fn in_focus_a_new_note_gets_its_name_and_then_its_text() {
    let shop = open();
    let cipo = shop.cipo();
    let made = |title: &str| {
        let nodes = shop.project().nodes;
        nodes.into_iter().find(|node| node.title == title).unwrap()
    };
    // A terminal has the keyboard first.
    cipo.invoke_create(Kind::Terminal, "a".into());
    mock_elapsed_time(FRAME);
    shop.write("Server");
    shop.keys(&[Key::Return]);
    shop.app.send(Message::Open(made("Server").id));
    mock_elapsed_time(FRAME);
    assert!(cipo.get_terminal());
    cipo.invoke_create(Kind::Note, "a".into());
    mock_elapsed_time(FRAME);
    assert!(cipo.get_naming() && cipo.get_writing());
    shop.write("Prices");
    shop.keys(&[Key::Return]);
    shop.write("From 5");
    shop.keys(&[Key::Escape]);
    assert_eq!(made("Prices").body, "From 5");
}

#[test]
fn the_name_and_the_text_of_one_note_are_saved_together() {
    let shop = open();
    let cipo = shop.cipo();
    shop.app.send(Message::Open("a".into()));
    cipo.invoke_create(Kind::Note, "a".into());
    mock_elapsed_time(FRAME);
    let id = cipo.get_selected().id.to_string();
    shop.write("Prices");
    shop.click_on("Text of the note");
    shop.write("From 5");
    assert_eq!(shop.title(&id), "Prices");
    shop.click_on("Beta");
    assert_eq!(
        (shop.title(&id), shop.body(&id)),
        ("Prices".into(), "From 5".into())
    );
    assert_eq!(cipo.get_problem(), "");
}

#[test]
fn an_empty_note_opens_for_writing() {
    let shop = open();
    let cipo = shop.cipo();
    shop.app.send(Message::Open("e".into()));
    mock_elapsed_time(FRAME);
    assert!(cipo.get_writing());
    shop.keys(&[Key::Escape]);
    assert!(!cipo.get_writing());
    shop.keys(&[Key::F2]);
    shop.write("Here");
    shop.keys(&[Key::Escape]);
    assert_eq!(shop.body("e"), "Here");
}

#[test]
fn a_menu_goes_with_the_keyboard() {
    let shop = open();
    let cipo = shop.cipo();
    let is_open = || shop.find("Terminal").is_some();
    shop.click_on("New node");
    assert!(is_open());
    shop.keys(&[Key::Tab]);
    assert!(!is_open());
    shop.click_on("New node");
    for key in [
        Key::UpArrow,
        Key::Home,
        Key::End,
        Key::DownArrow,
        Key::DownArrow,
    ] {
        shop.keys(&[key]);
    }
    shop.write(" ");
    assert_eq!(cipo.get_selected().title, "New note");
}

/// Selects "Alpha" in Focus and makes a node there, whose name is ready to type.
fn create_in_focus(kind: Kind) -> Shop {
    let shop = open();
    shop.app.send(Message::Open("a".into()));
    mock_elapsed_time(FRAME);
    shop.cipo().invoke_create(kind, "".into());
    mock_elapsed_time(FRAME);
    shop
}

/// "Beta" has a half-typed name that can't be saved, because Claude has given it another one.
fn open_with_a_stuck_name() -> Shop {
    let shop = open();
    shop.double_click_on("Beta");
    shop.write("Mine");
    shop.claude_edits("b", Some("Theirs"), None);
    shop.reload();
    shop.click_on("Tasks");
    assert!(shop.cipo().get_naming());
    mock_elapsed_time(PAUSE);
    shop
}

fn body_of(shop: &Shop, title: &str) -> String {
    let nodes = shop.project().nodes;
    let node = nodes.into_iter().find(|node| node.title == title);
    node.expect(title).body
}

/// Counts the letters that reach the terminal.
fn count_keys(shop: &Shop) -> Rc<Cell<usize>> {
    let count = Rc::new(Cell::new(0));
    let keys = count.clone();
    shop.cipo()
        .on_screen_key(move |_, down| keys.set(keys.get() + usize::from(down)));
    count
}

#[test]
fn a_new_notes_text_gets_the_keyboard_when_its_name_moves_the_row() {
    let shop = create_in_focus(Kind::Note);
    shop.write("Zebra");
    shop.keys(&[Key::Return]);
    // Enter opened the table of edges. From there it's back to the note, and into its text.
    shop.keys(&[Key::Escape]);
    shop.keys(&[Key::Return]);
    shop.write("From 5");
    mock_elapsed_time(SAVED);
    assert_eq!(body_of(&shop, "Zebra"), "From 5");
}

#[test]
fn a_new_terminal_gets_the_keyboard_when_its_name_moves_the_row() {
    let shop = create_in_focus(Kind::Terminal);
    let keys = count_keys(&shop);
    shop.write("Zebra");
    assert_eq!(keys.get(), 0, "the name comes first");
    shop.keys(&[Key::Return]);
    // Enter opened the table of edges.
    shop.keys(&[Key::Escape]);
    let before = keys.get();
    shop.write("ls");
    assert_eq!(keys.get(), before + 2);
}

#[test]
fn a_row_that_is_made_anew_leaves_the_keyboard_to_the_text() {
    let shop = create_in_focus(Kind::Note);
    shop.write("New notes");
    shop.keys(&[Key::Return]);
    // Enter opened the table of edges. From there it's back to the note, and into its text.
    shop.keys(&[Key::Escape]);
    shop.keys(&[Key::Return]);
    shop.write("From ");
    shop.claude_edits("e", Some("Zulu"), None);
    shop.reload();
    shop.write("5");
    mock_elapsed_time(SAVED);
    assert_eq!(body_of(&shop, "New notes"), "From 5");
}

#[test]
fn an_empty_note_that_is_opened_from_its_row_keeps_the_keyboard() {
    let shop = open();
    shop.click_on("Empty");
    mock_elapsed_time(PAUSE);
    // From the name back to its row, and into the note.
    shop.keys(&[Key::F2]);
    shop.keys(&[Key::Escape]);
    shop.double_click_on("Empty");
    shop.keys(&[Key::Escape]);
    shop.keys(&[Key::Return]);
    assert!(shop.cipo().get_writing());
    shop.write("1");
    shop.claude_edits("e", Some("Aardvark"), None);
    shop.claude_edits("t", Some("Zulu"), None);
    shop.reload();
    shop.write("2");
    mock_elapsed_time(SAVED);
    assert_eq!(shop.body("e"), "12");
}

#[test]
fn a_stuck_name_that_moves_leaves_the_keyboard_to_the_text() {
    let shop = open_with_a_stuck_name();
    let cipo = shop.cipo();
    shop.edit("t");
    shop.write("one ");
    // Its row goes from the tree to the loose ones, so the field moves to the bar.
    shop.replace("a", "edges = [{ to = \"b\", kind = \"branches\" }]\n", "");
    shop.reload();
    shop.write("two");
    assert!(cipo.get_draft().ends_with("one two"));
    assert_eq!(cipo.get_name(), "Mine");
    shop.keys(&[Key::Return]);
    assert_eq!(shop.title("b"), "Theirs");
}

#[test]
fn a_stuck_name_leaves_the_keyboard_to_the_terminal() {
    let shop = open_with_a_stuck_name();
    let keys = count_keys(&shop);
    let text = "+++\nkind = \"terminal\"\ntitle = \"Shell\"\n+++\n";
    fs::write(shop.file("s"), text).unwrap();
    shop.reload();
    shop.app.send(Message::Open("s".into()));
    mock_elapsed_time(FRAME);
    shop.write("a");
    // Hides the row, so that the field moves to the bar.
    shop.app.send(Message::Toggle("a".into()));
    mock_elapsed_time(FRAME);
    shop.write("b");
    assert_eq!((keys.get(), shop.cipo().get_name()), (2, "Mine".into()));
}

#[test]
fn a_text_that_is_opened_while_a_name_is_stuck_gets_the_keyboard() {
    let shop = open_with_a_stuck_name();
    let cipo = shop.cipo();
    shop.app.send(Message::Open("a".into()));
    mock_elapsed_time(FRAME);
    // The hover tip's comes first.
    let text = ElementHandle::find_by_element_type_name(shop.app.window(), "StyledText").last();
    let text = text.unwrap();
    let (at, size) = (text.absolute_position(), text.size());
    let place = LogicalPosition::new(at.x + 200., at.y + size.height / 2.);
    shop.click(place);
    shop.click(place);
    assert!(cipo.get_writing());
    shop.write("kept");
    mock_elapsed_time(SAVED);
    assert!(shop.body("a").contains("kept"), "{}", shop.body("a"));
    assert_eq!(cipo.get_name(), "Mine");
}

#[test]
fn an_answer_with_the_keyboard_gives_it_back_to_the_text() {
    let shop = open();
    shop.edit("b");
    shop.write("1");
    shop.claude_edits("b", None, Some("Theirs"));
    shop.reload();
    shop.keys(&[Key::Tab]);
    shop.keys(&[Key::Return]);
    assert_eq!(shop.conflict(), "");
    shop.write("2");
    shop.keys(&[Key::Escape]);
    assert_eq!(shop.body("b"), "First\n\nSecond12");
}

#[test]
fn an_answer_that_closes_the_text_leaves_the_shortcuts_working() {
    let shop = open();
    shop.edit("e");
    shop.write("1");
    fs::remove_file(shop.file("e")).unwrap();
    shop.reload();
    shop.keys(&[Key::Tab]);
    shop.keys(&[Key::Tab]);
    shop.keys(&[Key::Return]);
    assert!(!shop.cipo().get_focus() && shop.conflict().is_empty());
    shop.app.send(Message::Select("a".into()));
    shop.switch_view();
    assert!(shop.cipo().get_focus());
}

#[test]
fn a_text_kept_as_a_new_note_leaves_the_open_one_alone() {
    let shop = open();
    let cipo = shop.cipo();
    shop.edit("e");
    shop.write("kept");
    fs::remove_file(shop.file("e")).unwrap();
    shop.reload();
    shop.click_on("Beta");
    shop.edit("b");
    shop.write("1");
    shop.click_on("Keep as new");
    assert_eq!(body_of(&shop, "Empty"), "kept");
    assert_eq!(
        (cipo.get_selected().id, cipo.get_writing_node()),
        ("b".into(), "b".into())
    );
    shop.write("2");
    shop.keys(&[Key::Escape]);
    assert!(shop.body("b").ends_with("Second12"));
}

#[test]
fn more_of_a_name_renews_the_warning_before_closing() {
    let shop = open_with_a_stuck_name();
    assert!(shop.stays_open());
    shop.click_on("Name");
    shop.write(" more");
    assert!(shop.stays_open(), "there's more to lose");
    assert!(!shop.stays_open());
}

#[test]
fn text_for_a_note_of_another_kind_can_become_a_new_one() {
    let shop = open();
    shop.edit("b");
    shop.write("1");
    shop.replace("b", "\"note\"", "\"agent\"");
    shop.reload();
    assert_eq!(shop.conflict(), "\"Beta\" is no longer a note");
    mock_elapsed_time(SAVED);
    assert_eq!(shop.body("b"), "First\n\nSecond");
    // Mended by hand, so there's nothing left to choose.
    shop.replace("b", "\"agent\"", "\"note\"");
    shop.reload();
    assert_eq!(shop.conflict(), "");
    mock_elapsed_time(SAVED);
    assert!(shop.body("b").ends_with("Second1"));
}

#[test]
fn a_failed_save_is_tried_again_on_its_own() {
    let shop = open();
    let local = shop.folder.path().join(".cipo/.local");
    let allow = |mode| fs::set_permissions(&local, Permissions::from_mode(mode)).unwrap();
    shop.claude_edits("a", Some("Alpha 1"), None);
    shop.reload();
    shop.edit("b");
    allow(0o500);
    shop.write("1");
    mock_elapsed_time(SAVED);
    assert!(shop.cipo().get_problem().contains("isn't saved"));
    mock_elapsed_time(AGAIN);
    assert!(shop.cipo().get_problem().contains("isn't saved"));
    allow(0o700);
    mock_elapsed_time(AGAIN);
    assert!(shop.body("b").ends_with("Second1"));
    assert_eq!(shop.cipo().get_problem(), "");

    // Typing doesn't have to wait for that.
    allow(0o500);
    shop.write("2");
    mock_elapsed_time(SAVED);
    allow(0o700);
    shop.write("3");
    mock_elapsed_time(SAVED);
    assert!(shop.body("b").ends_with("Second123"));
}

#[test]
fn a_click_beside_the_text_leaves_it() {
    let shop = open();
    shop.edit("b");
    shop.write("1");
    shop.click(LogicalPosition::new(1200., 400.));
    assert!(!shop.cipo().get_writing());
    assert!(shop.body("b").ends_with("Second1"));
    // The text as a whole has the keyboard now.
    shop.keys(&[Key::Return]);
    assert!(shop.cipo().get_writing());
}

#[test]
fn a_long_note_loses_its_colours_but_not_its_text() {
    let shop = open();
    shop.claude_edits("b", None, Some(&"word ".repeat(1599)));
    shop.reload();
    shop.edit("b");
    assert!(shop.cipo().get_draft_colored());
    shop.write(" and more");
    assert!(!shop.cipo().get_draft_colored());
    shop.keys(&[Key::Escape]);
    assert!(shop.body("b").ends_with("word and more"));
}

#[test]
fn in_the_source_lists_go_on_and_marks_come_in_pairs() {
    let shop = open();
    shop.edit("t");
    shop.keys(&[Key::Return]);
    shop.write("Three");
    shop.keys(&[Key::Tab]);
    // A new item at the same level, then out a level, then out of the list.
    shop.keys(&[Key::Return]);
    shop.keys(&[Key::Return]);
    shop.keys(&[Key::Return]);
    shop.keys(&[Key::Return]);
    shop.write("See [Card](node:a) and `code`");
    assert_eq!(
        shop.cipo().get_draft(),
        "- [ ] One\n- [x] Two\n  - [ ] Three\n\nSee [Card](node:a) and `code`"
    );
    shop.keys(&[Key::Escape]);
    assert_eq!(
        shop.body("t"),
        "- [ ] One\n- [x] Two\n  - [ ] Three\n\nSee [Card](node:a) and `code`"
    );
}

#[test]
fn in_the_source_the_marks_show_fully_only_on_the_line_with_the_cursor() {
    let shop = open();
    shop.claude_edits("b", None, Some("**One**\n\n**Two**"));
    shop.reload();
    shop.edit("b");
    let on_last_line = shop.cipo().get_draft_colors();
    shop.keys(&[Key::UpArrow]);
    shop.keys(&[Key::UpArrow]);
    let on_first_line = shop.cipo().get_draft_colors();
    assert_ne!(on_first_line, on_last_line);
    shop.keys(&[Key::DownArrow]);
    shop.keys(&[Key::DownArrow]);
    assert_eq!(shop.cipo().get_draft_colors(), on_last_line);
}

#[test]
fn a_block_dragged_by_its_handle_goes_where_it_is_let_go_and_escape_leaves_it() {
    let shop = open();
    shop.app.send(Message::Open("t".into()));
    mock_elapsed_time(FRAME);
    let handles =
        || ElementHandle::find_by_accessible_label(shop.app.window(), "Drag to move this block");
    assert_eq!(handles().count(), 2, "one for each task");
    let first_handle = centre(&handles().next().unwrap());
    let below_the_second_item = {
        let mut texts = ElementHandle::find_by_element_type_name(shop.app.window(), "StyledText");
        let second = texts.nth(1).unwrap();
        let (at, size) = (second.absolute_position(), second.size());
        LogicalPosition::new(at.x + 10., at.y + size.height * 0.8)
    };
    let button = PointerEventButton::Left;
    let drag = |escape: bool| {
        shop.send(WindowEvent::PointerMoved {
            position: first_handle,
        });
        shop.send(WindowEvent::PointerPressed {
            position: first_handle,
            button,
        });
        for step in 1..=4 {
            let share = step as f32 / 4.;
            let y = first_handle.y + (below_the_second_item.y - first_handle.y) * share;
            let position = LogicalPosition::new(first_handle.x, y);
            shop.send(WindowEvent::PointerMoved { position });
            mock_elapsed_time(FRAME);
        }
        assert!(shop.cipo().get_section_dragged_from_line() == 0 || escape);
        if escape {
            assert_eq!(shop.cipo().get_section_dragged_from_line(), 0);
            shop.keys(&[Key::Escape]);
        }
        let position = LogicalPosition::new(first_handle.x, below_the_second_item.y);
        shop.send(WindowEvent::PointerReleased { position, button });
        mock_elapsed_time(FRAME);
    };

    drag(true);
    assert_eq!(shop.body("t"), "- [ ] One\n- [x] Two", "Escape leaves it");
    assert_eq!(shop.cipo().get_section_dragged_from_line(), -1);
    drag(false);
    assert_eq!(shop.body("t"), "- [x] Two\n- [ ] One");
}

#[test]
fn a_block_dragged_further_right_goes_a_level_under_the_one_above() {
    let shop = open();
    shop.app.send(Message::Open("t".into()));
    mock_elapsed_time(FRAME);
    let handles =
        || ElementHandle::find_by_accessible_label(shop.app.window(), "Drag to move this block");
    let second_handle = centre(&handles().nth(1).unwrap());
    let right_of_the_first_item = {
        let mut texts = ElementHandle::find_by_element_type_name(shop.app.window(), "StyledText");
        let first = texts.next().unwrap();
        let (at, size) = (first.absolute_position(), first.size());
        LogicalPosition::new(second_handle.x + 90., at.y + size.height * 0.8)
    };
    let button = PointerEventButton::Left;
    shop.send(WindowEvent::PointerMoved {
        position: second_handle,
    });
    shop.send(WindowEvent::PointerPressed {
        position: second_handle,
        button,
    });
    for step in 1..=4 {
        let share = step as f32 / 4.;
        let position = LogicalPosition::new(
            second_handle.x + (right_of_the_first_item.x - second_handle.x) * share,
            second_handle.y + (right_of_the_first_item.y - second_handle.y) * share,
        );
        shop.send(WindowEvent::PointerMoved { position });
        mock_elapsed_time(FRAME);
    }
    assert!(
        shop.cipo().get_section_drop_nests(),
        "the drop line moves in"
    );
    shop.send(WindowEvent::PointerReleased {
        position: right_of_the_first_item,
        button,
    });
    mock_elapsed_time(FRAME);
    assert_eq!(shop.body("t"), "- [ ] One\n  - [x] Two");
}

#[test]
fn ctrl_z_takes_back_a_list_that_went_on_and_a_pair_as_it_does_typing() {
    let shop = open();
    shop.edit("t");
    shop.write(" end");
    shop.keys(&[Key::Return]);
    shop.write("Three");
    assert_eq!(
        shop.cipo().get_draft(),
        "- [ ] One\n- [x] Two end\n- [ ] Three"
    );
    shop.undo_keys();
    assert_eq!(shop.cipo().get_draft(), "- [ ] One\n- [x] Two end\n");
    shop.undo_keys();
    assert_eq!(shop.cipo().get_draft(), "- [ ] One\n- [x] Two end");
    // The pair joins the typing just before it, as the next letter would.
    shop.write(" (");
    assert_eq!(shop.cipo().get_draft(), "- [ ] One\n- [x] Two end ()");
    shop.undo_keys();
    assert_eq!(shop.cipo().get_draft(), "- [ ] One\n- [x] Two");
}
