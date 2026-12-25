//! Files with a mistake in them, in the real window. Everything else goes on as before.

mod shop;

use cipo::{App, Config, Message, TableMessage};
use cipo_core::{Actor, Command, Verb, store};
use i_slint_backend_testing::mock_elapsed_time;
use shop::*;
use slint::Model;
use std::{
    fs::{self, Permissions},
    os::unix::fs::PermissionsExt,
    time::Duration,
};

/// Until a mistake is told.
const TOLD: Duration = Duration::from_millis(1010);

impl Shop {
    fn problem(&self) -> String {
        self.cipo().get_problem().into()
    }

    fn titles(&self) -> Vec<String> {
        let (rows, loose) = (self.cipo().get_rows(), self.cipo().get_loose());
        let rows = rows.iter().chain(loose.iter());
        rows.map(|row| row.node.title.into()).collect()
    }

    /// As an editor or git does it, and the window hears of it.
    fn save(&self, id: &str, bytes: impl AsRef<[u8]>) {
        fs::write(self.file(id), bytes).unwrap();
        self.reload();
    }

    fn read(&self, id: &str) -> Vec<u8> {
        fs::read(self.file(id)).unwrap()
    }

    fn table(&self) -> Vec<(String, bool)> {
        let rows = self.cipo().get_edges();
        let row = |row: cipo::ui::EdgeRow| (row.other.title.into(), row.missing);
        rows.iter().map(row).collect()
    }
}

#[test]
fn a_half_saved_file_is_not_noticed() {
    let shop = open();
    let titles = shop.titles();
    shop.app.send(Message::Open("b".into()));
    let good = shop.read("b");
    // Slowly, and for longer than a mistake takes to be told.
    for length in [0, 2, 10, 20, 30] {
        shop.save("b", &good[..length]);
        for _ in 0..4 {
            assert_eq!(
                (shop.problem(), shop.titles()),
                (String::new(), titles.clone())
            );
            assert!(shop.cipo().get_focus());
            assert_eq!(shop.cipo().get_selected().title, "Beta");
            mock_elapsed_time(Duration::from_millis(200));
        }
    }
    shop.save("b", &good);
    mock_elapsed_time(TOLD);
    assert_eq!((shop.problem(), shop.titles()), (String::new(), titles));
}

#[test]
fn a_node_with_a_broken_file_stays_and_says_why_nothing_can_be_done() {
    let shop = open();
    let titles = shop.titles();
    shop.app.send(Message::Open("b".into()));
    let good = shop.read("b");
    let broken = String::from_utf8(good.clone()).unwrap();
    let broken = broken.replace("title", "<<<<<<< HEAD\ntitle");
    shop.save("b", &broken);
    mock_elapsed_time(TOLD);
    let reason = "b.md, line 3: git left a conflict here";
    assert_eq!((shop.problem(), shop.titles()), (reason.into(), titles));
    assert!(shop.cipo().get_focus());
    for action in shop.cipo().get_actions().iter() {
        assert_eq!(action.refused, reason, "{}", action.label);
    }

    // The other nodes can be changed, also those around it, and nothing takes it for a new one.
    shop.app.send(Message::Rename {
        node: "b".into(),
        row: None,
    });
    shop.write("Till");
    shop.app.send(Message::NameDone);
    assert!(shop.problem().contains("\"Beta\" isn't renamed"));
    shop.app.send(Message::NameCancelled);
    shop.app.send(Message::Do {
        verb: Verb::Delete,
        node: "b".into(),
    });
    assert_eq!(shop.problem(), format!("2 problems: {reason}"));
    shop.app.send(Message::Do {
        verb: Verb::Delete,
        node: "e".into(),
    });
    assert_eq!(shop.titles(), ["Alpha", "Beta", "Tasks"]);
    assert_eq!(shop.problem(), reason);
    assert_eq!(shop.read("b"), broken.as_bytes());

    // What's wrong is kept up to date, without a pause.
    shop.save("b", "");
    assert_eq!(shop.problem(), "b.md: the file is empty");
    shop.save("b", good);
    assert_eq!(shop.problem(), "");
}

#[test]
fn a_new_edge_is_found_beside_a_broken_file() {
    let shop = open();
    shop.save("a", "?");
    mock_elapsed_time(TOLD);
    shop.app.send(Message::Select("e".into()));
    shop.app.send(Message::Table(TableMessage::Enter));
    shop.app
        .send(Message::Table(TableMessage::NodeTyped("Tasks".into())));
    shop.app.send(Message::Table(TableMessage::Choose(None)));
    let rows = shop.cipo().get_rows();
    let born: Vec<_> = rows.iter().filter(|row| row.born).collect();
    assert_eq!(born.len(), 1);
    assert_eq!(born[0].node.title, "Tasks");
}

#[test]
fn a_text_waits_until_its_file_is_fixed() {
    let shop = open();
    let good = shop.read("b");
    shop.edit("b");
    shop.write(" and more");
    for (bytes, mode) in [(&b"?"[..], 0o644), (&good, 0)] {
        shop.save("b", bytes);
        fs::set_permissions(shop.file("b"), Permissions::from_mode(mode)).unwrap();
        shop.reload();
        mock_elapsed_time(AGAIN);
        assert!(shop.problem().contains("\"Beta\" isn't saved: b.md: "));
        assert!(shop.cipo().get_writing());
        fs::set_permissions(shop.file("b"), Permissions::from_mode(0o644)).unwrap();
        assert_eq!(shop.read("b"), bytes);
    }
    // The user doesn't lose it by closing the window.
    shop.save("b", "?");
    assert!(shop.stays_open());
    shop.save("b", &good);
    mock_elapsed_time(SAVED);
    assert_eq!(shop.body("b"), "First\n\nSecond and more");
    assert_eq!(shop.problem(), "");
}

#[test]
fn an_edge_to_a_missing_node_can_be_removed_and_comes_back() {
    let shop = open();
    shop.replace("a", "\"b\"", "\"7f3a\"");
    shop.reload();
    mock_elapsed_time(TOLD);
    assert_eq!(shop.problem(), "a.md: there is no node \"7f3a\"");
    assert_eq!(shop.titles(), ["Alpha", "Beta", "Empty", "Tasks"]);
    let before = shop.project().get("a").unwrap().edges.clone();
    shop.app.send(Message::Select("a".into()));
    shop.app.send(Message::Table(TableMessage::Enter));
    mock_elapsed_time(FRAME);
    let missing = ("Missing: 7f3a".to_owned(), true);
    assert_eq!(shop.table(), std::slice::from_ref(&missing));

    // There's nothing to go to.
    mock_elapsed_time(PAUSE);
    shop.click_on("Missing: 7f3a");
    assert_eq!(shop.cipo().get_selected().title, "Alpha");
    shop.click_on("Remove edge to Missing: 7f3a");
    assert_eq!((shop.table(), shop.problem()), (vec![], String::new()));
    assert_eq!(shop.cipo().get_toast().text, "Removed \"Alpha\" → \"7f3a\"");
    shop.app.send(Message::Undo);
    assert_eq!(shop.table(), [missing]);
    assert_eq!(shop.project().get("a").unwrap().edges, before);

    // Its node comes back, from git.
    let text = String::from_utf8(shop.read("b")).unwrap();
    shop.save("7f3a", text.replace("Beta", "Back"));
    assert_eq!(shop.table(), [("Back".to_owned(), false)]);
    assert_eq!(shop.problem(), "");
}

/// Another Cipó knows nothing of what this window last saw.
#[test]
fn a_second_window_opens_without_the_broken_node() {
    let shop = open();
    let good = shop.read("b");
    shop.save("b", b"\xff");
    let mut config = Config::new(shop.folder.path().into()).unwrap();
    config.socket = shop.folder.path().join("no-rex.sock");
    // One at a time can hear of timers and news, so the first one is only looked at.
    let (first, app) = (shop.app, App::new(config).unwrap());
    let second = Shop {
        app,
        folder: shop.folder,
    };
    assert_eq!(second.problem(), "b.md: the file isn't text in UTF-8");
    assert_eq!(second.titles(), ["Alpha", "Empty", "Tasks"]);
    second.app.send(Message::Select("b".into()));
    assert!(!second.cipo().get_focus());

    let (node, seen) = ("b".into(), None);
    let command = Command::Delete { node, seen };
    let refused = store::change(
        second.folder.path(),
        command,
        &Actor::User,
        &Default::default(),
    );
    refused.unwrap().unwrap_err();
    assert_eq!(second.read("b"), b"\xff");

    second.save("b", good);
    assert_eq!(second.problem(), "");
    assert_eq!(second.titles(), ["Alpha", "Beta", "Empty", "Tasks"]);
    drop(first);
}
