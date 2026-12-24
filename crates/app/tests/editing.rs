//! Names and notes, edited in the real window on Slint's testing backend. Whatever happens to the files
//! meanwhile, nothing that's typed may be lost.

use app::{
    App, Config, Message,
    ui::{Kind, Teia},
};
use i_slint_backend_testing::{ElementHandle, init_no_event_loop, mock_elapsed_time};
use slint::{
    ComponentHandle, LogicalPosition, SharedString,
    platform::{Key, PointerEventButton, WindowEvent},
};
use std::{
    cell::Cell,
    fs::{self, Permissions},
    os::unix::fs::PermissionsExt,
    path::PathBuf,
    rc::Rc,
    time::Duration,
};
use teia_core::{Actor, Command, Edit, Programs, Project, store};

const FRAME: Duration = Duration::from_millis(16);
/// Long enough for two clicks not to be a double click.
const PAUSE: Duration = Duration::from_millis(600);
/// Until typed text is saved.
const SAVED: Duration = Duration::from_millis(2100);
/// Until a save that failed is tried again.
const AGAIN: Duration = Duration::from_millis(10_100);

struct Shop {
    folder: tempfile::TempDir,
    app: Rc<App>,
}

/// "Alpha" leads to "Beta", and "Empty" and "Tasks" are loose.
fn open() -> Shop {
    init_no_event_loop();
    let folder = tempfile::tempdir().unwrap();
    let nodes = folder.path().join(".teia/nodes");
    fs::create_dir_all(&nodes).unwrap();
    let edge = "edges = [{ to = \"b\", kind = \"branches\" }]\n";
    for (id, title, edges, body) in [
        ("a", "Alpha", edge, "See [Beta](node:b) and more of it"),
        ("b", "Beta", "", "First\n\nSecond"),
        ("e", "Empty", "", ""),
        ("t", "Tasks", "", "- [ ] One\n- [x] Two"),
    ] {
        let text = format!("+++\nkind = \"note\"\ntitle = \"{title}\"\n{edges}+++\n{body}\n");
        fs::write(nodes.join(format!("{id}.md")), text).unwrap();
    }
    let mut config = Config::new(folder.path().into()).unwrap();
    config.socket = folder.path().join("no-rex.sock");
    let app = App::new(config).unwrap();
    app.window().show().unwrap();
    mock_elapsed_time(FRAME);
    Shop { folder, app }
}

impl Shop {
    fn teia(&self) -> Teia<'_> {
        self.app.window().global()
    }

    fn file(&self, id: &str) -> PathBuf {
        self.folder.path().join(format!(".teia/nodes/{id}.md"))
    }

    fn body(&self, id: &str) -> String {
        self.project().get(id).unwrap().body.clone()
    }

    fn title(&self, id: &str) -> String {
        self.project().get(id).unwrap().title.clone()
    }

    fn project(&self) -> Project {
        Project::load(self.folder.path()).unwrap()
    }

    /// As an editor or git does it. The window hears of it later.
    fn replace(&self, id: &str, old: &str, new: &str) {
        let text = fs::read_to_string(self.file(id)).unwrap();
        assert!(text.contains(old), "{text}");
        fs::write(self.file(id), text.replace(old, new)).unwrap();
    }

    fn reload(&self) {
        self.app.reload();
        mock_elapsed_time(FRAME);
    }

    /// As `teia mcp` does it, in a process of its own.
    fn claude_edits(&self, id: &str, title: Option<&str>, text: Option<&str>) {
        let edit = Edit {
            node: id.into(),
            seen: self.project().get(id).unwrap().version(),
            title: title.map(Into::into),
            text: text.map(Into::into),
            dir: None,
        };
        let (claude, nothing) = (Actor::Agent("x".into()), Programs::new());
        let done = store::change(self.folder.path(), Command::Edit(edit), &claude, &nothing);
        done.unwrap().unwrap();
    }

    fn send(&self, event: WindowEvent) {
        self.app.window().window().dispatch_event(event);
    }

    fn click(&self, position: LogicalPosition) {
        let button = PointerEventButton::Left;
        self.send(WindowEvent::PointerMoved { position });
        self.send(WindowEvent::PointerPressed { position, button });
        mock_elapsed_time(Duration::from_millis(50));
        self.send(WindowEvent::PointerReleased { position, button });
        mock_elapsed_time(FRAME);
    }

    fn click_on(&self, label: &str) {
        self.click(centre(&self.find(label).expect(label)));
    }

    fn double_click_on(&self, label: &str) {
        self.click_on(label);
        self.click_on(label);
    }

    fn find(&self, label: &str) -> Option<ElementHandle> {
        ElementHandle::find_by_accessible_label(self.app.window(), label).next()
    }

    /// Holds the first keys down while the last one is typed.
    fn keys(&self, keys: &[Key]) {
        let text = |key: &Key| SharedString::from(*key);
        for key in keys {
            self.send(WindowEvent::KeyPressed { text: text(key) });
        }
        for key in keys.iter().rev() {
            self.send(WindowEvent::KeyReleased { text: text(key) });
        }
        mock_elapsed_time(FRAME);
    }

    fn write(&self, text: &str) {
        for letter in text.chars() {
            let text = SharedString::from(letter);
            self.send(WindowEvent::KeyPressed { text: text.clone() });
            self.send(WindowEvent::KeyReleased { text });
        }
        mock_elapsed_time(FRAME);
    }

    /// Opens a note in Focus, and its text at the end.
    fn edit(&self, id: &str) {
        self.app.send(Message::Open(id.into()));
        self.app.send(Message::EditText(None));
        mock_elapsed_time(FRAME);
        assert!(self.teia().get_writing());
    }

    fn switch_view(&self) {
        self.send(WindowEvent::KeyPressed { text: Key::Control.into() });
        self.send(WindowEvent::KeyPressed { text: Key::Shift.into() });
        self.write(" ");
        self.send(WindowEvent::KeyReleased { text: Key::Shift.into() });
        self.send(WindowEvent::KeyReleased { text: Key::Control.into() });
        mock_elapsed_time(FRAME);
    }

    /// Whether the window is still there after the user has closed it.
    fn stays_open(&self) -> bool {
        self.send(WindowEvent::CloseRequested);
        self.app.window().window().is_visible()
    }

    fn conflict(&self) -> String {
        self.teia().get_conflict().text.into()
    }
}

fn centre(element: &ElementHandle) -> LogicalPosition {
    let (at, size) = (element.absolute_position(), element.size());
    LogicalPosition::new(at.x + size.width / 2., at.y + size.height / 2.)
}

#[test]
fn a_text_with_a_link_can_be_double_clicked_and_the_link_still_leads_on() {
    let shop = open();
    let teia = shop.teia();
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
    assert!(!teia.get_writing(), "two slow clicks aren't a double click");
    shop.click(place(200.));
    assert!(teia.get_writing());
    shop.write("!");
    assert!(teia.get_draft().ends_with("more of it!"));
    shop.keys(&[Key::Escape]);
    mock_elapsed_time(PAUSE);

    shop.click(place(45.));
    assert_eq!(teia.get_selected().title, "Beta");
    assert!(!teia.get_writing() && teia.get_focus());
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
    let log = shop.folder.path().join(".teia/.local/log.jsonl");
    assert_eq!(fs::read_to_string(log).unwrap().lines().count(), 1);

    // Another node, by mouse, in Focus.
    shop.write(" two");
    shop.click_on("Alpha");
    assert_eq!(shop.body("b"), "First\n\nSecond one two");
    assert_eq!(shop.teia().get_selected().title, "Alpha");
    assert!(shop.teia().get_focus() && !shop.teia().get_writing());

    // The other view, by keyboard. The shortcuts go on working.
    shop.edit("b");
    shop.write(" three");
    shop.switch_view();
    assert!(!shop.teia().get_focus());
    assert!(shop.body("b").ends_with(" three"));
    shop.switch_view();
    assert!(shop.teia().get_focus());

    // Escape leaves the keyboard with the text, so Enter opens it again.
    shop.edit("b");
    shop.write(" four");
    shop.keys(&[Key::Escape]);
    assert!(shop.body("b").ends_with(" four"));
    assert!(!shop.teia().get_writing());
    shop.keys(&[Key::Return]);
    assert!(shop.teia().get_writing());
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
    assert!(shop.teia().get_writing());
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
    assert_eq!((shop.conflict(), shop.teia().get_problem()), ("".into(), "".into()));
}

#[test]
fn with_nothing_unsaved_the_new_text_shows() {
    let shop = open();
    shop.edit("b");
    shop.claude_edits("b", None, Some("Theirs"));
    shop.reload();
    assert_eq!(shop.teia().get_draft(), "Theirs");
    assert_eq!(shop.conflict(), "");
    shop.write("1");
    shop.keys(&[Key::Escape]);
    assert_eq!(shop.body("b").len(), "Theirs1".len());
}

#[test]
fn the_user_chooses_when_claude_changes_the_text_they_are_typing() {
    let shop = open();
    let teia = shop.teia();
    for (heard, button, result) in [
        (true, "Keep mine", "First\n\nSecond, mine and more"),
        (false, "Keep mine", "First\n\nSecond, mine and more, mine and more"),
        (true, "Use theirs", "Theirs"),
    ] {
        shop.edit("b");
        shop.write(", mine");
        shop.claude_edits("b", None, Some("Theirs"));
        if heard {
            shop.reload();
        }
        mock_elapsed_time(SAVED);
        assert_eq!(shop.conflict(), "\"Beta\" was changed while you typed");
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
        assert_eq!(teia.get_problem(), "");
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
    assert!(shop.teia().get_writing());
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
    assert_eq!(shop.conflict(), "\"Beta\" was deleted while you typed");
    shop.write("2");
    assert_eq!(shop.teia().get_draft(), "First\n\nSecond12");
    mock_elapsed_time(SAVED);
    assert!(shop.project().get("b").is_none());
    shop.click_on("Keep as a new note");
    let project = shop.project();
    let kept = project.nodes.iter().find(|node| node.title == "Beta").unwrap();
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
    shop.click_on("Drop it");
    assert!(!shop.teia().get_focus() && shop.conflict().is_empty());
    assert!(!shop.stays_open());
    shop.app.window().show().unwrap();
    shop.app.send(Message::Select("a".into()));
    shop.switch_view();
    assert!(shop.teia().get_focus());
}

#[test]
fn text_that_cannot_be_saved_stays_until_it_can() {
    let shop = open();
    let local = shop.folder.path().join(".teia/.local");
    let allow = |mode| fs::set_permissions(&local, Permissions::from_mode(mode)).unwrap();
    // The first change makes the folder.
    shop.claude_edits("a", Some("Alpha 1"), None);
    shop.reload();
    shop.edit("b");
    allow(0o500);
    shop.write("1");
    mock_elapsed_time(SAVED);
    let problem = shop.teia().get_problem();
    assert!(problem.contains("\"Beta\" isn't saved: "), "{problem}");
    shop.click_on("Tasks");
    assert!(shop.teia().get_problem().contains("\"Beta\" isn't saved: "));
    shop.click_on("Beta");
    let shown = shop.teia().get_text();
    assert_eq!(slint::Model::row_data(&shown, 1).unwrap().plain, "Second1");

    // The window doesn't close without a word.
    assert!(shop.stays_open());
    let problem = shop.teia().get_problems();
    assert!(problem.contains("Close the window again"), "{problem}");
    shop.edit("b");
    shop.write("2");
    assert!(shop.stays_open(), "there's something new to lose");

    allow(0o700);
    shop.reload();
    mock_elapsed_time(SAVED);
    assert!(shop.body("b").ends_with("Second12"));
    assert_eq!(shop.teia().get_problem(), "");
    assert!(!shop.stays_open());
}

#[test]
fn a_save_that_fails_halfway_is_not_taken_for_somebody_elses() {
    let shop = open();
    let nodes = shop.folder.path().join(".teia/nodes");
    let allow = |mode| fs::set_permissions(&nodes, Permissions::from_mode(mode)).unwrap();
    shop.edit("b");
    allow(0o500);
    for text in ["1", "2", "3"] {
        shop.write(text);
        mock_elapsed_time(SAVED);
        assert!(shop.teia().get_problem().contains("\"Beta\" isn't saved: "));
    }
    allow(0o700);
    shop.reload();
    assert!(shop.body("b").ends_with("Second1"), "teia finishes the first");
    assert_eq!(shop.conflict(), "");
    shop.keys(&[Key::Escape]);
    assert!(shop.body("b").ends_with("Second123"));
    assert_eq!(shop.teia().get_problem(), "");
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
    assert!(shop.teia().get_draft().ends_with("Second12"));
    shop.replace("a", "\"nte\"", "\"note\"");
    shop.reload();
    mock_elapsed_time(SAVED);
    assert!(shop.body("b").ends_with("Second12"));
    assert_eq!(shop.teia().get_problem(), "");
}

#[test]
fn a_name_that_cannot_be_saved_keeps_its_field() {
    let shop = open();
    let teia = shop.teia();
    let local = shop.folder.path().join(".teia/.local");
    let allow = |mode| fs::set_permissions(&local, Permissions::from_mode(mode)).unwrap();
    shop.claude_edits("a", Some("Alpha 1"), None);
    shop.reload();
    shop.double_click_on("Beta");
    shop.write("Gamma");
    allow(0o500);
    shop.click_on("Tasks");
    let problem = teia.get_problem();
    assert!(problem.starts_with("The new name of \"Beta\" isn't saved: "));
    mock_elapsed_time(PAUSE);
    shop.double_click_on("Empty");
    assert_eq!((teia.get_naming_row(), teia.get_name()), ("a/b".into(), "Gamma".into()));
    assert!(shop.stays_open());
    allow(0o700);
    shop.click_on("Tasks");
    assert_eq!(shop.title("b"), "Gamma");
    assert!(!teia.get_naming() && teia.get_problem().is_empty());
}

#[test]
fn ctrl_z_takes_back_typing_after_it_was_saved() {
    let shop = open();
    shop.edit("b");
    shop.write("1");
    mock_elapsed_time(SAVED);
    shop.reload();
    shop.send(WindowEvent::KeyPressed { text: Key::Control.into() });
    shop.write("z");
    shop.send(WindowEvent::KeyReleased { text: Key::Control.into() });
    assert_eq!(shop.teia().get_draft(), "First\n\nSecond");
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
    assert!(shop.teia().get_problem().contains("has changed since"));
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
    let teia = shop.teia();
    shop.double_click_on("Beta");
    assert!(teia.get_naming() && !teia.get_focus());
    shop.write("Gamma");
    assert_eq!(shop.title("b"), "Beta");
    shop.keys(&[Key::Return]);
    assert_eq!(shop.title("b"), "Gamma");
    assert!(!teia.get_naming());
    // The keyboard is on the row again.
    shop.keys(&[Key::F2]);
    assert!(teia.get_naming());
    shop.write("Nothing");
    shop.keys(&[Key::Escape]);
    assert!(!teia.get_naming());
    shop.keys(&[Key::Return]);
    assert!(teia.get_focus(), "Enter opens the row that's selected");
    assert_eq!(shop.title("b"), "Gamma");
    mock_elapsed_time(PAUSE);

    // A click elsewhere saves, and does what it does.
    shop.double_click_on("Gamma");
    shop.write("Delta");
    shop.click_on("Tasks");
    assert_eq!(shop.title("b"), "Delta");
    assert_eq!(teia.get_selected().title, "Tasks");
    shop.switch_view();
    assert!(!teia.get_focus(), "the shortcuts still work");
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
    assert!(shop.teia().get_naming());
    assert_eq!(shop.teia().get_naming_row(), "e");
}

#[test]
fn a_name_can_be_edited_in_the_bar() {
    let shop = open();
    let teia = shop.teia();
    shop.app.send(Message::Select("b".into()));
    shop.keys(&[Key::F2]);
    assert!(teia.get_naming() && teia.get_naming_row().is_empty());
    shop.write("Gamma");
    shop.keys(&[Key::Return]);
    assert_eq!(shop.title("b"), "Gamma");
    shop.keys(&[Key::Return]);
    assert!(teia.get_naming(), "the title has the keyboard");
    shop.write(" ");
    shop.keys(&[Key::Return]);
    assert_eq!(shop.title("b"), "Gamma", "an empty name is none");
    assert!(!teia.get_naming());
}

#[test]
fn a_half_typed_name_survives_what_others_do() {
    let shop = open();
    let teia = shop.teia();
    shop.double_click_on("Tasks");
    shop.write("To");
    let text = "+++\nkind = \"note\"\ntitle = \"Another\"\n+++\n";
    fs::write(shop.file("new"), text).unwrap();
    shop.replace("t", "Two", "2");
    shop.reload();
    shop.write("do");
    assert_eq!(teia.get_name(), "Todo");

    // Its row goes to another place, and the field with it.
    shop.replace("t", "Tasks", "A task");
    shop.reload();
    shop.write("s");
    assert_eq!(teia.get_name(), "Todos");
    shop.keys(&[Key::Return]);
    let problem = teia.get_problem();
    assert_eq!(
        problem,
        "\"Tasks\" is now called \"A task\". Press Enter to rename it anyway."
    );
    shop.click_on("Beta");
    assert_eq!(shop.title("t"), "A task");
    assert!(teia.get_naming(), "only Enter replaces the other name");
    shop.click_on("Name");
    shop.keys(&[Key::Return]);
    assert_eq!(shop.title("t"), "Todos");
    assert_eq!(teia.get_problem(), "");

    shop.double_click_on("Todos");
    shop.write("X");
    fs::remove_file(shop.file("t")).unwrap();
    shop.reload();
    assert!(!teia.get_naming());
    assert_eq!(teia.get_problem(), "\"Todos\" was deleted.");
}

#[test]
fn a_new_node_gets_its_name_at_once() {
    let shop = open();
    let teia = shop.teia();
    let made = |title: &str| {
        let nodes = shop.project().nodes;
        nodes.into_iter().filter(|node| node.title == title).count()
    };
    shop.click_on("New node");
    shop.keys(&[Key::DownArrow]);
    shop.keys(&[Key::Return]);
    assert_eq!(made("New note"), 1);
    assert!(teia.get_naming() && !teia.get_naming_row().is_empty());
    shop.write("Prices");
    shop.keys(&[Key::Return]);
    assert_eq!((made("Prices"), made("New note")), (1, 0));

    // In the bar without the tree, and Escape keeps the node.
    teia.set_sidebar(false);
    teia.invoke_create(Kind::Note, "a".into());
    mock_elapsed_time(FRAME);
    shop.write("Nothing");
    assert!(shop.find("Name").unwrap().absolute_position().y < 56.);
    shop.keys(&[Key::Escape]);
    assert_eq!(made("New note"), 1);
}

#[test]
fn in_focus_a_new_note_gets_its_name_and_then_its_text() {
    let shop = open();
    let teia = shop.teia();
    let made = |title: &str| {
        let nodes = shop.project().nodes;
        nodes.into_iter().find(|node| node.title == title).unwrap()
    };
    // A terminal has the keyboard first.
    teia.invoke_create(Kind::Terminal, "a".into());
    mock_elapsed_time(FRAME);
    shop.write("Server");
    shop.keys(&[Key::Return]);
    shop.app.send(Message::Open(made("Server").id));
    mock_elapsed_time(FRAME);
    assert!(teia.get_terminal());
    teia.invoke_create(Kind::Note, "a".into());
    mock_elapsed_time(FRAME);
    assert!(teia.get_naming() && teia.get_writing());
    shop.write("Prices");
    shop.keys(&[Key::Return]);
    shop.write("From 5");
    shop.keys(&[Key::Escape]);
    assert_eq!(made("Prices").body, "From 5");
}

#[test]
fn the_name_and_the_text_of_one_note_are_saved_together() {
    let shop = open();
    let teia = shop.teia();
    shop.app.send(Message::Open("a".into()));
    teia.invoke_create(Kind::Note, "a".into());
    mock_elapsed_time(FRAME);
    let id = teia.get_selected().id.to_string();
    shop.write("Prices");
    shop.click_on("Text of the note");
    shop.write("From 5");
    assert_eq!(shop.title(&id), "Prices");
    shop.click_on("Beta");
    assert_eq!((shop.title(&id), shop.body(&id)), ("Prices".into(), "From 5".into()));
    assert_eq!(teia.get_problem(), "");
}

#[test]
fn an_empty_note_opens_for_writing() {
    let shop = open();
    let teia = shop.teia();
    shop.app.send(Message::Open("e".into()));
    mock_elapsed_time(FRAME);
    assert!(teia.get_writing());
    shop.keys(&[Key::Escape]);
    assert!(!teia.get_writing());
    shop.keys(&[Key::F2]);
    shop.write("Here");
    shop.keys(&[Key::Escape]);
    assert_eq!(shop.body("e"), "Here");
}

#[test]
fn a_menu_goes_with_the_keyboard() {
    let shop = open();
    let teia = shop.teia();
    let is_open = || shop.find("Terminal").is_some();
    shop.click_on("New node");
    assert!(is_open());
    shop.keys(&[Key::Tab]);
    assert!(!is_open());
    shop.click_on("New node");
    for key in [Key::UpArrow, Key::Home, Key::End, Key::DownArrow, Key::DownArrow] {
        shop.keys(&[key]);
    }
    shop.write(" ");
    assert_eq!(teia.get_selected().title, "New note");
}

/// Selects "Alpha" in Focus and makes a node there, whose name is ready to type.
fn create_in_focus(kind: Kind) -> Shop {
    let shop = open();
    shop.app.send(Message::Open("a".into()));
    mock_elapsed_time(FRAME);
    shop.teia().invoke_create(kind, "".into());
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
    assert!(shop.teia().get_naming());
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
    shop.teia().on_screen_key(move |_, down| keys.set(keys.get() + usize::from(down)));
    count
}

#[test]
fn a_new_notes_text_gets_the_keyboard_when_its_name_moves_the_row() {
    let shop = create_in_focus(Kind::Note);
    shop.write("Zebra");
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
    let before = keys.get();
    shop.write("ls");
    assert_eq!(keys.get(), before + 2);
}

#[test]
fn a_row_that_is_made_anew_leaves_the_keyboard_to_the_text() {
    let shop = create_in_focus(Kind::Note);
    shop.write("New notes");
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
    assert!(shop.teia().get_writing());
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
    let teia = shop.teia();
    shop.edit("t");
    shop.write("one ");
    // Its row goes from the tree to the loose ones, so the field moves to the bar.
    shop.replace("a", "edges = [{ to = \"b\", kind = \"branches\" }]\n", "");
    shop.reload();
    shop.write("two");
    assert!(teia.get_draft().ends_with("one two"));
    assert_eq!(teia.get_name(), "Mine");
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
    assert_eq!((keys.get(), shop.teia().get_name()), (2, "Mine".into()));
}

#[test]
fn a_text_that_is_opened_while_a_name_is_stuck_gets_the_keyboard() {
    let shop = open_with_a_stuck_name();
    let teia = shop.teia();
    shop.app.send(Message::Open("a".into()));
    mock_elapsed_time(FRAME);
    // The hover tip's comes first.
    let text = ElementHandle::find_by_element_type_name(shop.app.window(), "StyledText").last();
    let text = text.unwrap();
    let (at, size) = (text.absolute_position(), text.size());
    let place = LogicalPosition::new(at.x + 200., at.y + size.height / 2.);
    shop.click(place);
    shop.click(place);
    shop.write("kept");
    assert!(teia.get_draft().ends_with("kept"), "{}", teia.get_draft());
    assert_eq!(teia.get_name(), "Mine");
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
    assert!(!shop.teia().get_focus() && shop.conflict().is_empty());
    shop.app.send(Message::Select("a".into()));
    shop.switch_view();
    assert!(shop.teia().get_focus());
}

#[test]
fn a_text_kept_as_a_new_note_leaves_the_open_one_alone() {
    let shop = open();
    let teia = shop.teia();
    shop.edit("e");
    shop.write("kept");
    fs::remove_file(shop.file("e")).unwrap();
    shop.reload();
    shop.click_on("Beta");
    shop.edit("b");
    shop.write("1");
    shop.click_on("Keep as a new note");
    assert_eq!(body_of(&shop, "Empty"), "kept");
    assert_eq!((teia.get_selected().id, teia.get_writing_node()), ("b".into(), "b".into()));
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
    assert_eq!(shop.conflict(), "\"Beta\" stopped being a note while you typed");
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
    let local = shop.folder.path().join(".teia/.local");
    let allow = |mode| fs::set_permissions(&local, Permissions::from_mode(mode)).unwrap();
    shop.claude_edits("a", Some("Alpha 1"), None);
    shop.reload();
    shop.edit("b");
    allow(0o500);
    shop.write("1");
    mock_elapsed_time(SAVED);
    assert!(shop.teia().get_problem().contains("isn't saved"));
    mock_elapsed_time(AGAIN);
    assert!(shop.teia().get_problem().contains("isn't saved"));
    allow(0o700);
    mock_elapsed_time(AGAIN);
    assert!(shop.body("b").ends_with("Second1"));
    assert_eq!(shop.teia().get_problem(), "");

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
    assert!(!shop.teia().get_writing());
    assert!(shop.body("b").ends_with("Second1"));
    // The text as a whole has the keyboard now.
    shop.keys(&[Key::Return]);
    assert!(shop.teia().get_writing());
}

#[test]
fn a_long_note_loses_its_colours_but_not_its_text() {
    let shop = open();
    shop.claude_edits("b", None, Some(&"word ".repeat(1599)));
    shop.reload();
    shop.edit("b");
    assert!(shop.teia().get_draft_colored());
    shop.write(" and more");
    assert!(!shop.teia().get_draft_colored());
    shop.keys(&[Key::Escape]);
    assert!(shop.body("b").ends_with("word and more"));
}
