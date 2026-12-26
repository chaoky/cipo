//! The archive in the real window: how nodes get there and back, and what can be done with them meanwhile.

mod shop;

use cipo::{Message, ui::Keyboard};
use cipo_core::{Actor, Command, LocalRunningState, ProgramStatuses, Verb, store};
use i_slint_backend_testing::mock_elapsed_time;
use shop::*;
use slint::{Model, SharedString, platform::Key, platform::WindowEvent};
use std::{fs, path::PathBuf, time::Duration};

/// Until a menu that has just opened takes a choice, and the map stands still.
const GLIDE: Duration = Duration::from_millis(300);

impl Shop {
    fn select(&self, id: &str) {
        self.app.send(Message::Select(id.into()));
        mock_elapsed_time(GLIDE);
    }

    fn act(&self, verb: Verb, id: &str) {
        let node = id.into();
        self.app.send(Message::Do { verb, node });
        mock_elapsed_time(GLIDE);
    }

    /// As `cipo mcp` does it, in a process of its own.
    fn claude_does(&self, command: Command) {
        let (claude, nothing) = (Actor::Agent("x".into()), ProgramStatuses::new());
        let done = store::change(self.folder.path(), command, &claude, &nothing);
        done.unwrap().unwrap();
        self.reload();
    }

    fn archived_file(&self, id: &str) -> PathBuf {
        self.folder.path().join(format!(".cipo/archive/{id}.md"))
    }

    fn is_archived(&self, id: &str) -> bool {
        self.project().archived(id).is_some()
    }

    /// The rows of the tree, without the dim ones.
    fn tree(&self) -> Vec<String> {
        let cipo = self.cipo();
        let (rows, loose) = (cipo.get_rows(), cipo.get_loose());
        let rows = rows.iter().chain(loose.iter()).filter(|row| !row.dim);
        rows.map(|row| row.node.title.into()).collect()
    }

    fn cards(&self) -> Vec<String> {
        let cards = self.cipo().get_cards();
        let mut titles: Vec<_> = cards.iter().map(|card| card.node.title.into()).collect();
        titles.sort();
        titles
    }

    fn selected(&self) -> String {
        self.cipo().get_selected().title.into()
    }

    fn toast(&self) -> String {
        self.cipo().get_toast().text.into()
    }

    fn others(&self) -> Vec<String> {
        let rows = self.cipo().get_edges();
        rows.iter().map(|row| row.other.title.into()).collect()
    }

    /// Ctrl, and Shift too for a capital.
    fn ctrl(&self, letter: &str) {
        let held = [Key::Control, Key::Shift];
        let is_capital = letter.chars().all(char::is_uppercase);
        let held = &held[..if is_capital { 2 } else { 1 }];
        for key in held {
            self.send(WindowEvent::KeyPressed {
                text: SharedString::from(*key),
            });
        }
        self.write(&letter.to_lowercase());
        for key in held {
            self.send(WindowEvent::KeyReleased {
                text: SharedString::from(*key),
            });
        }
        mock_elapsed_time(GLIDE);
    }

    /// Goes on with Tab until this has the keyboard, and presses it.
    fn press(&self, part: Keyboard, key: &str) {
        let cipo = self.cipo();
        for _ in 0..60 {
            if cipo.get_keyboard() == part && (key.is_empty() || cipo.get_keyboard_key() == key) {
                self.keys(&[Key::Return]);
                return mock_elapsed_time(PAUSE);
            }
            self.keys(&[Key::Tab]);
        }
        panic!("{key:?} never gets the keyboard");
    }

    /// With the menu of the selected node, and only the keyboard.
    fn choose(&self, label: &str) {
        self.press(Keyboard::Actions, "");
        let labels = self.cipo().get_actions();
        let at = labels.iter().position(|action| action.label == label);
        for _ in 0..at.expect(label) {
            self.keys(&[Key::DownArrow]);
        }
        self.keys(&[Key::Return]);
        mock_elapsed_time(GLIDE);
    }

    fn assert_keys_arrive(&self) {
        let before = self.cipo().get_table();
        self.ctrl("E");
        assert_ne!(self.cipo().get_table(), before, "nobody has the keyboard");
        self.ctrl("E");
    }
}

fn archive(id: &str) -> Command {
    let (node, kind) = (id.into(), "branches".into());
    Command::Archive { node, kind }
}

fn restore(id: &str) -> Command {
    let (node, kind) = (id.into(), "branches".into());
    Command::Restore { node, kind }
}

#[test]
fn a_node_goes_to_the_archive_and_back_with_the_keyboard_alone() {
    let shop = open();
    assert!(!shop.folder.path().join(".cipo/archive").exists());
    shop.select("a");
    shop.choose("Archive with 1 inside");
    assert!(shop.is_archived("a") && shop.is_archived("b"));
    assert_eq!(shop.toast(), "Archived \"Alpha\" with 1 inside");
    assert_eq!(shop.cards(), ["Empty", "Tasks"]);
    assert_eq!(shop.selected(), "");

    shop.press(Keyboard::Sidebar, "archive");
    assert_eq!(shop.tree(), ["Alpha", "Beta"]);
    assert_eq!(shop.cards(), ["Empty", "Tasks"], "the map shows live nodes");
    assert!(shop.find("Hide archive").is_some());
    shop.press(Keyboard::Row, "");
    assert!(shop.cipo().get_focus() && shop.cipo().get_read_only());
    assert_eq!(shop.selected(), "Alpha");

    shop.choose("Restore with 1 inside");
    assert!(shop.has("a") && shop.has("b"));
    assert!(!shop.cipo().get_archive() && !shop.cipo().get_focus());
    assert_eq!(shop.selected(), "Alpha");
    assert_eq!(shop.toast(), "", "nothing was lost");
    shop.assert_keys_arrive();
}

#[test]
fn archiving_is_undone_with_the_toast_and_with_ctrl_z() {
    let shop = open();
    let before = fs::read(shop.file("a")).unwrap();
    shop.act(Verb::Archive, "a");
    shop.click_on("Undo");
    assert_eq!(fs::read(shop.file("a")).unwrap(), before);
    assert_eq!((shop.selected(), shop.toast()), ("Alpha".into(), "".into()));

    shop.act(Verb::Archive, "b");
    assert_eq!(shop.selected(), "Alpha", "the node it came from");
    shop.undo_keys();
    assert!(shop.has("b"));
    assert_eq!(shop.selected(), "Beta");

    // Also for what Claude did.
    shop.claude_does(archive("b"));
    assert!(
        shop.toast().ends_with("rchived \"Beta\""),
        "{}",
        shop.toast()
    );
    shop.undo_keys();
    assert!(shop.has("b") && !shop.cipo().get_archive());
}

#[test]
fn an_archived_node_can_only_be_read_restored_or_deleted() {
    let shop = open();
    shop.act(Verb::Archive, "t");
    let before = fs::read(shop.archived_file("t")).unwrap();
    shop.select("t");
    let cipo = shop.cipo();
    assert!(cipo.get_archive() && cipo.get_focus() && cipo.get_read_only());
    assert!(shop.find("New node").is_none());
    let labels: Vec<_> = cipo.get_actions().iter().map(|it| it.label).collect();
    assert_eq!(labels, ["Restore", "Delete"]);

    shop.app.send(Message::EditText(None));
    assert!(!cipo.get_writing());
    shop.keys(&[Key::F2]);
    shop.write("typed\n");
    shop.double_click_on("One");
    shop.click_on("Tasks");
    shop.app.send(Message::Tick(0));
    mock_elapsed_time(SAVED);
    assert_eq!(fs::read(shop.archived_file("t")).unwrap(), before);

    shop.click_on("Actions");
    shop.click_on("Delete");
    assert!(!shop.archived_file("t").exists());
    assert_eq!(shop.toast(), "Deleted \"Tasks\"");
    shop.undo_keys();
    assert_eq!(
        shop.project().archived("t").unwrap().body,
        "- [ ] One\n- [x] Two"
    );
    assert!(cipo.get_archive());
    assert_eq!(shop.selected(), "Tasks");

    shop.switch_view();
    assert!(!cipo.get_focus());
    shop.assert_keys_arrive();
    shop.switch_view();
    assert!(cipo.get_focus() && cipo.get_read_only());

    // It has no edges, so nothing in the table takes the keyboard.
    shop.ctrl("E");
    assert!(cipo.get_table());
    shop.ctrl("E");
    assert!(!cipo.get_table());
}

#[test]
fn the_search_looks_in_both() {
    let shop = open();
    shop.act(Verb::Archive, "b");
    shop.ctrl("k");
    // Alpha's text has it, and Beta's title.
    shop.write("beta");
    assert_eq!(shop.tree(), ["Alpha"]);
    assert!(shop.find("In the archive (1)").is_some());
    shop.press(Keyboard::Sidebar, "in-archive");
    assert!(shop.cipo().get_archive());
    assert!(shop.find("In the archive (1)").is_none());
    assert_eq!(shop.cipo().get_keyboard(), Keyboard::Search);
    shop.keys(&[Key::Return]);
    assert_eq!(shop.selected(), "Beta");
    assert_eq!(shop.tree(), ["Beta"], "Alpha is there for its edge only");

    shop.ctrl("k");
    shop.write("second");
    shop.click_on("Hide archive");
    assert!(shop.tree().is_empty());
    assert!(shop.find("No matches").is_none(), "the archive has one");
    shop.ctrl("k");
    shop.write("nowhere");
    assert!(shop.find("No matches").is_some());
    assert_eq!(shop.cipo().get_in_archive(), 0);
}

#[test]
fn edges_between_live_and_archived_nodes_show_in_the_archive() {
    let shop = open();
    shop.select("a");
    shop.ctrl("E");
    assert_eq!(shop.others(), ["Beta"]);
    shop.act(Verb::Archive, "b");
    assert_eq!(shop.selected(), "Alpha");
    assert!(shop.others().is_empty());
    shop.replace("a", "See", "Look at");
    shop.reload();
    assert_eq!(shop.project().get("a").unwrap().edges.len(), 1, "it's kept");

    shop.select("b");
    assert_eq!(shop.others(), ["Alpha"]);
    assert!(shop.find("Remove edge from Alpha").is_none());
    // The live one is there for its edge only.
    assert_eq!(shop.tree(), ["Beta"]);
    assert_eq!(shop.cipo().get_rows().row_count(), 2);
    shop.ctrl("E");
    assert_eq!(shop.cipo().get_keyboard(), Keyboard::Edge);
    shop.keys(&[Key::Return]);
    mock_elapsed_time(GLIDE);
    assert_eq!(shop.selected(), "Alpha");
    assert!(!shop.cipo().get_read_only());
}

#[test]
fn what_others_archive_and_restore_shows() {
    let shop = open();
    shop.select("b");
    shop.claude_does(archive("b"));
    assert_eq!(shop.selected(), "", "it left the map");
    // Without a selection there's no table, so another shortcut tells.
    shop.ctrl("k");
    assert_eq!(shop.cipo().get_keyboard(), Keyboard::Search);

    shop.click_on("Show archive");
    shop.select("b");
    assert!(shop.cipo().get_focus());
    shop.claude_does(restore("b"));
    assert!(shop.has("b"));
    assert!(!shop.cipo().get_focus(), "opening it would start it");
}

#[test]
fn text_that_is_being_typed_outlives_an_archiving() {
    let shop = open();
    shop.edit("b");
    shop.write(" mine");
    shop.claude_does(archive("b"));
    mock_elapsed_time(SAVED);
    assert!(
        shop.conflict().contains("was archived"),
        "{}",
        shop.conflict()
    );
    let archived = fs::read_to_string(shop.archived_file("b")).unwrap();
    assert!(!archived.contains("mine"));
}

#[test]
fn an_empty_archive_says_so_and_git_can_fill_it() {
    let shop = open();
    let button = shop.find("Show archive").unwrap();
    assert!(
        button.absolute_position().x + button.size().width <= 264.,
        "in the sidebar"
    );
    shop.click_on("Show archive");
    assert!(shop.find("Nothing archived").is_some());
    let text = "+++\nkind = \"note\"\ntitle = \"Pulled\"\n+++\n";
    fs::create_dir(shop.folder.path().join(".cipo/archive")).unwrap();
    fs::write(shop.archived_file("p"), text).unwrap();
    shop.reload();
    assert_eq!(shop.tree(), ["Pulled"]);
    assert!(shop.find("Nothing archived").is_none());
    assert!(!shop.cards().contains(&"Pulled".into()));
}

#[test]
fn nothing_is_archived_while_a_program_cannot_be_asked() {
    let shop = open();
    let local = |local: &mut LocalRunningState| {
        let terminal = ("s".to_owned(), "b".to_owned()).into();
        local.nodes.entry("b".into()).or_default().terminal = Some(terminal);
    };
    LocalRunningState::update(shop.folder.path(), local).unwrap();
    shop.reload();
    shop.act(Verb::Archive, "a");
    assert!(shop.has("a") && shop.has("b"));
    let problem = shop.cipo().get_problem();
    assert!(problem.starts_with("Rex isn't"), "{problem}");
}
