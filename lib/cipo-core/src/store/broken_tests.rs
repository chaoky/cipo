//! Files with a mistake in them, and edges that lead nowhere. The rest goes on, and Cipó leaves them alone.

use super::*;
use crate::{
    EdgeDirection, Edit, FileProblem, Kind, Link, NewEdge, NewNode, OtherEnd, ProgramStatus,
    Source, project::tests::sample,
};
use std::{
    fs::{self, Permissions},
    os::unix::fs::{PermissionsExt, symlink},
};

/// `a` needs `b`, which leads to `c`. `d` is loose.
fn shop() -> tempfile::TempDir {
    sample(&[("a", "b needs"), ("b", "c needs"), ("c", ""), ("d", "")])
}

fn file(folder: &Path, id: &str) -> PathBuf {
    folder.join(format!(".cipo/nodes/{id}.md"))
}

fn write(folder: &Path, id: &str, text: impl AsRef<[u8]>) {
    fs::write(file(folder, id), text).unwrap();
}

fn by_user(folder: &Path, command: Command) -> Result<AppliedChange, Refusal> {
    change(folder, command, &Actor::User, &ProgramStatuses::new()).unwrap()
}

fn delete(id: &str) -> Command {
    let (node, seen) = (id.into(), None);
    Command::Delete { node, seen }
}

fn rename(folder: &Path, id: &str, title: &str) -> Command {
    let text = fs::read_to_string(file(folder, id)).unwrap();
    let node = Node::parse(id, &text);
    let seen = node.map_or("1-00000000".parse().unwrap(), |node| node.version());
    Command::Edit(Edit {
        node: id.into(),
        seen,
        title: Some(title.into()),
        text: None,
        dir: None,
    })
}

fn add(node: &str, other: OtherEnd) -> Command {
    Command::AddEdge(NewEdge {
        node: node.into(),
        way: EdgeDirection::Out,
        other,
        kind: "groups".into(),
        line: None,
    })
}

fn remove(from: &str, to: &str) -> Command {
    Command::RemoveEdge(Link {
        from: from.into(),
        to: to.into(),
        kind: "needs".into(),
    })
}

fn new(from: Option<&str>) -> Command {
    Command::Create(NewNode {
        kind: Kind::Note,
        title: "New".into(),
        text: String::new(),
        from: from.map(|node| Source {
            node: node.into(),
            kind: "needs".into(),
        }),
    })
}

/// Everything that would change `b`, or make somebody else depend on it.
fn about_b(folder: &Path) -> Vec<Command> {
    vec![
        delete("b"),
        rename(folder, "b", "B"),
        new(Some("b")),
        add("b", OtherEnd::Node("d".into())),
        add("d", OtherEnd::Node("b".into())),
        add("b", OtherEnd::NewNote("New".into())),
        remove("a", "b"),
        remove("b", "c"),
        Command::Sleep { node: "b".into() },
    ]
}

fn mistakes(folder: &Path) -> Vec<String> {
    let mistakes = load(folder).unwrap().project.mistakes();
    mistakes.into_iter().map(|flaw| flaw.reason).collect()
}

fn ids(folder: &Path) -> String {
    let project = load(folder).unwrap().project;
    project.nodes.iter().map(|node| &node.id[..]).collect()
}

fn terminal(block: &str) -> RexTerminalAddress {
    ("s".to_owned(), block.to_owned()).into()
}

fn give_terminal(folder: &Path, id: &str) {
    LocalRunningState::update(folder, |local| {
        local.nodes.entry(id.into()).or_default().terminal = Some(terminal(id));
    })
    .unwrap();
}

#[test]
fn a_broken_file_is_told_about_and_never_touched() {
    let half = "+++\nkind = \"note\"\ntitle = \"b\"\ned";
    let conflict = "+++\nkind = \"note\"\n<<<<<<< HEAD\ntitle = \"b\"\n=======\ntitle = \"B\"\n\
                    >>>>>>> theirs\n+++\n";
    for (bytes, reason) in [
        (&b""[..], "b.md: the file is empty"),
        (
            half.as_bytes(),
            "b.md: the header has no closing `+++` line",
        ),
        (
            conflict.as_bytes(),
            "b.md, line 3: git left a conflict here",
        ),
        (
            b"<<<<<<< HEAD\n+++\n",
            "b.md, line 1: git left a conflict here",
        ),
        (b"+++\n\xff\n+++\n", "b.md: the file isn't text in UTF-8"),
        (
            b"+++\nkind = \"note\"\n+++\n",
            "b.md: the field \"title\" is missing",
        ),
    ] {
        let folder = shop();
        let folder = folder.path();
        let good = fs::read(file(folder, "b")).unwrap();
        give_terminal(folder, "b");
        let commands = about_b(folder);
        write(folder, "b", bytes);
        assert_eq!(
            (&ids(folder)[..], &mistakes(folder)[..]),
            ("acd", &[reason.to_owned()][..])
        );

        for command in commands {
            let refused = by_user(folder, command.clone()).unwrap_err();
            assert_eq!(refused, Refusal::Broken(reason.into()), "{command:?}");
        }
        // Everything else works, also what it leads to and what leads to it.
        by_user(folder, rename(folder, "a", "A")).unwrap();
        by_user(folder, delete("c")).unwrap();
        by_user(folder, new(Some("a"))).unwrap();
        by_user(
            folder,
            Command::EditKind {
                kind: "needs".into(),
                name: Some("waits for".into()),
                line: None,
                color: None,
            },
        )
        .unwrap();
        assert_eq!(fs::read(file(folder, "b")).unwrap(), bytes);
        assert!(!trash_file(folder, "b").exists());
        let local = load(folder).unwrap().local;
        assert_eq!(local.closing, []);
        assert_eq!(local.nodes["b"].terminal, Some(terminal("b")));

        write(folder, "b", good);
        assert_eq!(mistakes(folder), ["b.md: there is no node \"c\""]);
        let project = load(folder).unwrap().project;
        assert_eq!(project.incoming("b").count(), 1);
    }
}

#[test]
fn what_cannot_be_read_is_not_replaced() {
    let folder = shop();
    let folder = folder.path();
    let path = file(folder, "b");
    let text = fs::read(&path).unwrap();
    let commands = about_b(folder);
    let refuse_all = |reason: &str| {
        assert_eq!(
            (&ids(folder)[..], &mistakes(folder)[..]),
            ("acd", &[reason.to_owned()][..])
        );
        for command in commands.clone() {
            let refused = by_user(folder, command).unwrap_err();
            assert_eq!(refused, Refusal::Broken(reason.into()));
        }
    };

    fs::set_permissions(&path, Permissions::from_mode(0o0)).unwrap();
    refuse_all("b.md: permission denied");
    assert_eq!(fs::metadata(&path).unwrap().permissions().mode() & 0o777, 0);
    fs::set_permissions(&path, Permissions::from_mode(0o644)).unwrap();
    assert_eq!(fs::read(&path).unwrap(), text);
    assert_eq!((&ids(folder)[..], mistakes(folder).len()), ("abcd", 0));

    fs::remove_file(&path).unwrap();
    symlink("nowhere", &path).unwrap();
    refuse_all("b.md: entity not found");
    assert!(path.is_symlink());

    fs::remove_file(&path).unwrap();
    fs::create_dir(&path).unwrap();
    refuse_all("b.md: is a directory");
    assert!(path.is_dir());
}

#[test]
fn a_conflict_in_the_text_is_only_text() {
    let folder = shop();
    let text = fs::read_to_string(file(folder.path(), "b")).unwrap();
    write(
        folder.path(),
        "b",
        text + "<<<<<<< HEAD\nOne\n=======\n>>>>>>> x\n",
    );
    assert_eq!(mistakes(folder.path()).len(), 0);
}

/// Between reading and writing there's no lock on an editor.
#[test]
fn a_file_that_breaks_while_deciding_is_not_overwritten() {
    for bytes in [&b""[..], b"\xff", b"+++\nhalf"] {
        for command in ["delete", "rename", "remove"] {
            let folder = shop();
            let folder = folder.path();
            let command = match command {
                "delete" => delete("b"),
                "rename" => rename(folder, "b", "B"),
                _ => remove("b", "c"),
            };
            let plan = plan(folder, command, &Actor::User, &ProgramStatuses::new());
            let plan = plan.unwrap().unwrap();
            let a = fs::read(file(folder, "a")).unwrap();
            write(folder, "b", bytes);
            let title = "b".into();
            let refused = plan.carry_out(folder).unwrap().unwrap_err();
            assert_eq!(refused, Refusal::Changed { title });
            assert_eq!(fs::read(file(folder, "b")).unwrap(), bytes);
            assert_eq!(fs::read(file(folder, "a")).unwrap(), a);
            assert!(!pending_file(folder).exists());
        }
    }
}

#[test]
fn a_file_that_turns_up_or_locks_while_deciding_is_not_overwritten() {
    let folder = shop();
    let folder = folder.path();
    let created = plan(
        folder,
        new(Some("a")),
        &Actor::User,
        &ProgramStatuses::new(),
    );
    let created = created.unwrap().unwrap();
    let id = created.entry.node.clone();
    write(folder, &id, "?");
    created.carry_out(folder).unwrap().unwrap_err();
    assert_eq!(fs::read(file(folder, &id)).unwrap(), b"?");
    assert_eq!(
        load(folder).unwrap().project.get("a").unwrap().edges.len(),
        1
    );

    let renamed = rename(folder, "b", "B");
    let renamed = plan(folder, renamed, &Actor::User, &ProgramStatuses::new());
    let path = file(folder, "b");
    let before = fs::read(&path).unwrap();
    fs::set_permissions(&path, Permissions::from_mode(0o0)).unwrap();
    let refused = renamed.unwrap().unwrap().carry_out(folder).unwrap();
    assert!(matches!(refused, Err(Refusal::Changed { .. })));
    assert!(!pending_file(folder).exists());
    fs::set_permissions(&path, Permissions::from_mode(0o644)).unwrap();
    assert_eq!(fs::read(&path).unwrap(), before);
}

/// Cipó was stopped at any moment of a deletion, and then one of its files broke.
#[test]
fn an_interrupted_deletion_leaves_a_broken_file_alone() {
    for broken in ["a", "b"] {
        for stop in 0..=4 {
            let folder = shop();
            let folder = folder.path();
            give_terminal(folder, "b");
            let programs = [(terminal("b"), ProgramStatus::Resting)].into();
            let plan = plan(folder, delete("b"), &Actor::User, &programs);
            let entry = plan.unwrap().unwrap().entry;
            write_down(folder, &entry).unwrap();
            for step in steps(&entry).take(stop) {
                step.take(folder).unwrap();
            }
            write(folder, broken, "?");
            let loaded = load(folder).unwrap();
            assert!(!pending_file(folder).exists());
            assert_eq!(fs::read(file(folder, broken)).unwrap(), b"?");
            // Nobody knows whether `a` still leads there, so it's back.
            assert!(loaded.project.has("b"), "{broken}, {stop}");
            assert_eq!(loaded.local.closing, [], "{broken}, {stop}");
        }
    }
}

#[test]
fn undo_leaves_a_broken_file_alone_and_works_once_it_is_fixed() {
    let folder = shop();
    let folder = folder.path();
    let offers = |folder: &Path| load(folder).unwrap().undo;
    by_user(folder, delete("c")).unwrap();
    by_user(folder, delete("d")).unwrap();
    let [of_d, of_c] = &offers(folder)[..] else {
        panic!()
    };
    let good = fs::read(file(folder, "b")).unwrap();
    write(folder, "b", "?");
    // Deleting `c` also changed `b`.
    assert_eq!(offers(folder), std::slice::from_ref(of_d));
    let refused = undo(folder, of_c, &Actor::User).unwrap().unwrap_err();
    assert!(matches!(refused, Refusal::Broken(_)), "{refused}");
    undo(folder, of_d, &Actor::User).unwrap().unwrap();
    assert_eq!(fs::read(file(folder, "b")).unwrap(), b"?");
    assert_eq!(ids(folder), "ad");

    write(folder, "b", good);
    assert_eq!(offers(folder), std::slice::from_ref(of_c));
    undo(folder, of_c, &Actor::User).unwrap().unwrap();
    assert_eq!((&ids(folder)[..], mistakes(folder).len()), ("abcd", 0));

    // It breaks after it was decided.
    by_user(folder, delete("c")).unwrap();
    let plan = plan_undo(folder, &offers(folder)[0], &Actor::User);
    write(folder, "b", "?");
    let refused = plan.unwrap().unwrap().carry_out(folder).unwrap();
    assert!(refused.is_err());
    assert_eq!((&ids(folder)[..], mistakes(folder).len()), ("ad", 1));
}

/// The file of a deleted node can come back broken, for example from git.
#[test]
fn undo_does_not_replace_a_broken_file_that_came_back() {
    let folder = shop();
    let folder = folder.path();
    let offer = by_user(folder, delete("d")).unwrap().loaded.undo[0].clone();
    write(folder, "d", "?");
    assert_eq!(load(folder).unwrap().undo, []);
    undo(folder, &offer, &Actor::User).unwrap().unwrap_err();
    assert_eq!(fs::read(file(folder, "d")).unwrap(), b"?");
    assert!(trash_file(folder, "d").exists());
}

#[test]
fn undo_makes_no_edge_to_a_node_that_has_broken_or_gone_since() {
    let folder = shop();
    let folder = folder.path();
    let offer = by_user(folder, remove("a", "b")).unwrap().loaded.undo[0].clone();
    let before = fs::read(file(folder, "a")).unwrap();
    let good = fs::read(file(folder, "b")).unwrap();
    write(folder, "b", "?");
    assert_eq!(load(folder).unwrap().undo, []);
    let refused = undo(folder, &offer, &Actor::User).unwrap().unwrap_err();
    assert!(matches!(refused, Refusal::Broken(_)), "{refused}");
    fs::remove_file(file(folder, "b")).unwrap();
    let refused = undo(folder, &offer, &Actor::User).unwrap().unwrap_err();
    assert!(matches!(refused, Refusal::LeadsNowhere { .. }), "{refused}");
    assert_eq!(fs::read(file(folder, "a")).unwrap(), before);
    write(folder, "b", good);
    undo(folder, &offer, &Actor::User).unwrap().unwrap();
}

#[test]
fn an_edge_that_leads_nowhere_stays_until_somebody_removes_it() {
    for (edges, to, loose) in [
        ("x needs, b needs", "x", 1),
        ("a needs, b needs", "a", 1),
        ("b needs, b needs", "b", 1),
    ] {
        let folder = sample(&[("a", edges), ("b", "")]);
        let folder = folder.path();
        by_user(folder, rename(folder, "a", "A")).unwrap();
        by_user(folder, add("a", OtherEnd::Node("b".into()))).unwrap();
        assert_eq!(mistakes(folder).len(), loose);
        let edges = |folder: &Path| {
            let project = load(folder).unwrap().project;
            project.get("a").unwrap().edges.clone()
        };
        let before = edges(folder);
        assert_eq!(before.len(), 3);

        // A slip can be taken back, and then the edge is as it was.
        let offer = by_user(folder, remove("a", to)).unwrap().loaded.undo[0].clone();
        assert_eq!(mistakes(folder), [""; 0]);
        undo(folder, &offer, &Actor::User).unwrap().unwrap();
        assert_eq!(edges(folder), before);

        // So does a deleted node.
        let offer = by_user(folder, delete("a")).unwrap().loaded.undo[0].clone();
        assert_eq!(ids(folder), "b");
        undo(folder, &offer, &Actor::User).unwrap().unwrap();
        assert_eq!((edges(folder), mistakes(folder).len()), (before, loose));
    }
}

/// The net for Cipó's own slips.
#[test]
fn no_change_may_leave_an_edge_behind_or_touch_a_broken_file() {
    let folder = shop();
    let folder = folder.path();
    write(folder, "d", "?");
    let project = Project::load(folder).unwrap();
    let removal = |id: &str| FileChange {
        path: ChangeableFile::Node(id.into()),
        before: None,
        after: None,
    };
    let refused = |id: &str| with_changes(&project, &[removal(id)], &[], &[]).unwrap_err();
    assert_eq!(refused("b").to_string(), "a.md would lead nowhere: \"b\"");
    assert!(refused("d").to_string().starts_with("d.md has a mistake"));
}

#[test]
fn the_window_keeps_what_it_last_knew() {
    let folder = shop();
    let folder = folder.path();
    let before = Project::load(folder).unwrap();
    let read = |before: &Project| Project::load(folder).unwrap().keep_last_good(before);
    write(folder, "b", "");
    let kept = read(&before);
    assert_eq!(kept.nodes, before.nodes);
    let flaw = FileProblem {
        place: ChangeableFile::Node("b".into()),
        reason: "b.md: the file is empty".into(),
    };
    assert_eq!(kept.mistakes(), std::slice::from_ref(&flaw));
    // For as long as it's broken.
    by_user(folder, rename(folder, "a", "A")).unwrap();
    assert_eq!(read(&kept).get("b"), before.get("b"));
    assert_eq!(
        read(&kept).find("b").unwrap_err(),
        Refusal::Broken(flaw.reason)
    );
    fs::remove_file(file(folder, "b")).unwrap();
    assert!(!read(&kept).has("b"));
}

#[test]
fn the_program_of_a_broken_node_is_never_closed() {
    let folder = shop();
    let folder = folder.path();
    give_terminal(folder, "b");
    let programs = [(terminal("b"), ProgramStatus::Resting)].into();
    let deleted = change(folder, delete("b"), &Actor::User, &programs);
    assert_eq!(deleted.unwrap().unwrap().loaded.local.closing.len(), 1);
    // git brings its file back before its terminal is closed.
    write(folder, "b", "?");
    assert!(start_closing(folder, &terminal("b")).unwrap().is_none());
    assert_eq!(settle(folder).unwrap().local.closing, []);

    let started = Started {
        terminal: terminal("newer"),
        claude_session: None,
        is_new: false,
    };
    assert!(note_started(folder, "b", started, |_| {}).unwrap());
    assert_eq!(settle(folder).unwrap().local.closing, []);
}
