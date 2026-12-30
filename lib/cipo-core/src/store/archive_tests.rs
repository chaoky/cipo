//! Archiving and restoring: several nodes at once, wherever it's interrupted and whatever is in the way.

use super::*;
use crate::{Detail, Edit, ProgramStatus, project::tests::sample};
use std::{collections::BTreeMap, fs, thread};

/// `a` leads to `b`, and that to `c` and `d`. `b` needs `e`, which needs `c`.
fn shop() -> tempfile::TempDir {
    sample(&[
        ("a", "b branches"),
        ("b", "c branches, d branches, e needs"),
        ("c", ""),
        ("d", ""),
        ("e", "c needs"),
    ])
}

fn archive(id: &str) -> Command {
    let (node, kind) = (id.into(), "branches".into());
    Command::Archive { node, kind }
}

fn restore(id: &str) -> Command {
    let (node, kind) = (id.into(), "branches".into());
    Command::Restore { node, kind }
}

fn delete(id: &str) -> Command {
    let (node, seen) = (id.into(), None);
    Command::Delete { node, seen }
}

fn by_user(folder: &Path, command: Command) -> Result<AppliedChange, Refusal> {
    change(folder, command, &Actor::User, &resting(folder)).unwrap()
}

fn undo_latest(folder: &Path) -> Result<AppliedChange, Refusal> {
    let offer = load(folder).unwrap().undo[0].clone();
    undo(folder, &offer, &Actor::User).unwrap()
}

fn terminal(id: &str) -> RexTerminalAddress {
    ("s".to_owned(), id.to_owned()).into()
}

fn give_terminal(folder: &Path, id: &str) {
    let give = |local: &mut LocalRunningState| {
        let running = local.nodes.entry(id.into()).or_default();
        running.terminal = Some(terminal(id));
        running.claude_session = Some("talk".into());
    };
    LocalRunningState::update(folder, give).unwrap();
}

/// What Rex says of every terminal.
fn resting(folder: &Path) -> ProgramStatuses {
    let local = LocalRunningState::load(folder).unwrap();
    let terminals = local.terminals().cloned();
    terminals.map(|t| (t, ProgramStatus::Resting)).collect()
}

/// The files of both folders, by name.
fn files(folder: &Path) -> BTreeMap<String, String> {
    let names = |shelf: &'static str| {
        let files = fs::read_dir(folder.join(".cipo").join(shelf)).into_iter();
        let files = files
            .flatten()
            .map(|entry| entry.unwrap().file_name().into_string());
        files.map(move |name| format!("{shelf}/{}", name.unwrap()))
    };
    let names = names("nodes").chain(names("archive"));
    names
        .map(|name| {
            let text = fs::read_to_string(folder.join(".cipo").join(&name)).unwrap();
            (name, text)
        })
        .collect()
}

fn write(folder: &Path, name: &str, text: &str) {
    let path = folder.join(".cipo").join(name);
    fs::create_dir_all(path.parent().unwrap()).unwrap();
    fs::write(path, text).unwrap();
}

/// The nodes in `nodes/`, then those in `archive/`.
fn places(folder: &Path) -> String {
    let project = Project::load(folder).unwrap();
    let ids = |nodes: &[Node]| nodes.iter().map(|n| &n.id[..]).collect::<String>();
    format!("{}|{}", ids(&project.nodes), ids(&project.archived))
}

fn mistakes(folder: &Path) -> Vec<String> {
    let mistakes = Project::load(folder).unwrap().mistakes();
    mistakes.into_iter().map(|flaw| flaw.reason).collect()
}

#[test]
fn a_node_goes_with_everything_inside_and_comes_back_the_same() {
    let folder = shop();
    let folder = folder.path();
    let before = files(folder);
    give_terminal(folder, "c");
    let done = by_user(folder, archive("b")).unwrap();
    assert_eq!(places(folder), "ae|bcd");
    assert_eq!(done.effects, [Effect::Close(terminal("c"))]);
    assert_eq!(done.loaded.local.closing, [terminal("c")]);
    assert_eq!(done.loaded.undo[0].detail, Some(Detail::Inside(2)));
    let after = files(folder);
    assert_eq!(after["archive/b.md"], before["nodes/b.md"]);
    assert!(mistakes(folder).is_empty(), "edges can cross");

    by_user(folder, restore("b")).unwrap();
    assert_eq!(files(folder), before);
    // It isn't closed yet, so its node has it again.
    assert_eq!(load(folder).unwrap().local.closing, []);
    assert_eq!(load(folder).unwrap().undo, []);

    by_user(folder, archive("b")).unwrap();
    let closing = start_closing(folder, &terminal("c")).unwrap().unwrap();
    closing.end(folder, true).unwrap();
    undo_latest(folder).unwrap();
    assert_eq!(files(folder), before);
    let running = &load(folder).unwrap().local.nodes["c"];
    assert_eq!(
        (running.terminal.as_ref(), &running.claude_session),
        (None, &Some("talk".into()))
    );
}

type Prepare = fn(&Path) -> Entry;

fn planned(folder: &Path, command: Command) -> Entry {
    let plan = plan(folder, command, &Actor::User, &resting(folder));
    plan.unwrap().unwrap().entry
}

/// Each of them moves three nodes.
const MOVES: [Prepare; 3] = [
    |folder| planned(folder, archive("b")),
    |folder| {
        by_user(folder, archive("b")).unwrap();
        planned(folder, restore("b"))
    },
    |folder| {
        by_user(folder, archive("b")).unwrap();
        let offer = load(folder).unwrap().undo[0].clone();
        let plan = plan_undo(folder, &offer, &Actor::User).unwrap();
        plan.unwrap().entry
    },
];

#[test]
fn an_interrupted_move_is_finished_by_whoever_comes_next() {
    for prepare in MOVES {
        for stop in 0.. {
            let folder = shop();
            let folder = folder.path();
            give_terminal(folder, "c");
            let entry = prepare(folder);
            let logged = log::backwards(folder).count();
            write_down(folder, &entry).unwrap();
            if stop > steps(&entry).count() {
                break;
            }
            for step in steps(&entry).take(stop) {
                step.take(folder).unwrap();
            }
            let is_archived = entry.moves[0].to == NodeFolder::Archive;
            let expected = if is_archived { "ae|bcd" } else { "abcde|" };
            assert_eq!(places(folder), expected, "stopped after {stop}");
            assert!(!pending_file(folder).exists());
            assert_eq!(load(folder).unwrap().local.closing, entry.close);
            assert_eq!(log::backwards(folder).count(), logged + 1);
        }
    }
}

/// All of them are moved or none, and nobody's file is lost.
#[test]
fn an_interrupted_move_gives_way_to_whoever_was_quicker() {
    type Meddle = fn(&Path, &Move);
    let meddle: [Meddle; 3] = [
        |folder, last| write(folder, &last.place().to_string(), "Mine"),
        |folder, last| write(folder, &last.back().place().to_string(), "Mine"),
        |folder, last| fs::remove_file(last.back().place().find(folder).unwrap()).unwrap(),
    ];
    for prepare in MOVES {
        for meddle in meddle {
            for stop in 0..3 {
                let folder = shop();
                let folder = folder.path();
                let entry = prepare(folder);
                write_down(folder, &entry).unwrap();
                let logged = log::backwards(folder).count();
                for step in steps(&entry).take(stop) {
                    step.take(folder).unwrap();
                }
                meddle(folder, entry.moves.last().unwrap());
                let mut expected = files(folder);
                for one in &entry.moves[..stop] {
                    let text = expected.remove(&one.place().to_string()).unwrap();
                    expected.insert(one.back().place().to_string(), text);
                }
                load(folder).unwrap();
                assert_eq!(files(folder), expected, "stopped after {stop}");
                assert_eq!(log::backwards(folder).count(), logged);
                assert_eq!(load(folder).unwrap().local.closing, []);
            }
        }
    }
}

#[test]
fn a_file_that_comes_between_the_look_and_the_move_stays() {
    let folder = shop();
    let folder = folder.path();
    let plan = plan(folder, archive("b"), &Actor::User, &ProgramStatuses::new());
    let plan = plan.unwrap().unwrap();
    write(folder, "archive/d.md", "Mine");
    let before = files(folder);
    let title = "d".into();
    let refused = plan.carry_out(folder).unwrap().err();
    assert_eq!(refused, Some(Refusal::Changed { title }));
    assert_eq!(files(folder), before);
}

#[test]
fn archives_that_overlap_take_every_node_once() {
    for _ in 0..20 {
        let folder = shop();
        let folder = folder.path();
        thread::scope(|scope| {
            for id in ["b", "c", "a", "d"] {
                // One that's in the archive already is refused, which is no error.
                scope.spawn(move || drop(by_user(folder, archive(id))));
            }
        });
        assert_eq!(places(folder), "e|abcd");
        assert!(mistakes(folder).is_empty());
        // They're undone one after the other.
        while !load(folder).unwrap().undo.is_empty() {
            undo_latest(folder).unwrap();
        }
        assert_eq!(places(folder), "abcde|");
    }
}

#[test]
fn nothing_is_archived_while_something_inside_is_busy() {
    let folder = shop();
    let folder = folder.path();
    give_terminal(folder, "d");
    let before = files(folder);
    let refused = |program: Option<ProgramStatus>, actor| {
        let programs = program.map(|program| (terminal("d"), program));
        let programs = programs.into_iter().collect();
        let refused = change(folder, archive("a"), &actor, &programs)
            .unwrap()
            .err();
        assert_eq!(files(folder), before);
        refused.unwrap().to_string()
    };
    let working = ProgramStatus::Working("a test".into());
    assert!(refused(Some(working), Actor::User).starts_with("\"d\" is"));
    let unsent = refused(Some(ProgramStatus::Unsent), Actor::User);
    assert_eq!(unsent, "\"d\" has unsent text.");
    assert_eq!(refused(None, Actor::User), Refusal::Unknown.to_string());
    let own = refused(Some(ProgramStatus::Resting), Actor::Agent("c".into()));
    assert_eq!(own, Refusal::Own(Verb::Archive).to_string());
    let done = change(folder, archive("c"), &Actor::User, &ProgramStatuses::new());
    done.unwrap().unwrap();
}

/// It isn't known what's in them, so they stay where they are, and as they are.
#[test]
fn broken_files_are_told_about_and_never_moved() {
    let folder = shop();
    let folder = folder.path();
    write(folder, "archive/e.md", "Twin");
    write(folder, "archive/x.md", "?");
    write(folder, "nodes/d.md", "??");
    let told = mistakes(folder);
    let twin = "archive/e.md: this node is also in nodes/".to_owned();
    assert!(told.contains(&twin));
    assert!(
        told.iter().any(|told| told.starts_with("archive/x.md")),
        "{told:?}"
    );
    assert_eq!(told.len(), 3);
    let reason = |command| by_user(folder, command).err().unwrap().to_string();
    assert!(reason(restore("x")).starts_with("archive/x.md"));
    assert!(reason(delete("x")).starts_with("archive/x.md"));
    assert!(reason(archive("d")).starts_with("d.md"));
    assert_eq!(reason(archive("e")), twin);
    let project = Project::load(folder).unwrap();
    assert!(project.find("e").is_ok() && project.has("d") && !project.has("x"));

    by_user(folder, archive("b")).unwrap();
    assert_eq!(places(folder), "ae|bc");
    // The one in `nodes/` counts, though it can't be used.
    write(folder, "nodes/c.md", "In the way");
    let before = files(folder);
    assert_eq!(places(folder), "ae|b");
    assert!(reason(restore("c")).starts_with("c.md"));
    let offers = load(folder).unwrap().undo;
    assert_eq!(offers, [], "undo would have to move c");
    by_user(folder, restore("b")).unwrap();
    let after = files(folder);
    for name in ["nodes/c.md", "nodes/d.md", "archive/c.md", "archive/x.md"] {
        assert_eq!(after[name], before[name]);
    }
}

#[test]
fn only_restoring_and_deleting_work_in_the_archive() {
    let folder = shop();
    let folder = folder.path();
    let seen = Project::load(folder).unwrap().get("c").unwrap().version();
    let not_archived = by_user(folder, restore("b")).err().unwrap();
    assert_eq!(not_archived.to_string(), "\"b\" isn't archived.");
    by_user(folder, archive("b")).unwrap();
    let edit = Command::Edit(Edit {
        node: "c".into(),
        seen,
        title: Some("New".into()),
        text: None,
        dir: None,
    });
    for command in [archive("c"), edit, Command::Sleep { node: "c".into() }] {
        let title = "c".into();
        let refused = by_user(folder, command).err();
        assert_eq!(refused, Some(Refusal::Archived { title }));
    }
    let before = files(folder);
    by_user(folder, delete("c")).unwrap();
    assert_eq!(places(folder), "ae|bd");
    let project = Project::load(folder).unwrap();
    assert!(
        project
            .all()
            .all(|node| node.edges.iter().all(|edge| edge.to != "c"))
    );
    undo_latest(folder).unwrap();
    assert_eq!(places(folder), "ae|bcd");
    let without_version = |files: BTreeMap<String, String>| -> Vec<String> {
        let lines = files.into_values().map(|text| {
            let lines = text.lines().filter(|line| !line.starts_with("version"));
            lines.collect::<Vec<_>>().join("\n")
        });
        lines.collect()
    };
    assert_eq!(without_version(files(folder)), without_version(before));
    undo_latest(folder).unwrap();
    assert_eq!(places(folder), "abcde|");
}

#[test]
fn a_kind_counts_and_changes_in_the_archive_too() {
    let folder = sample(&[
        ("a", "b groups, b needs"),
        ("b", "a groups"),
        ("c", "a needs"),
    ]);
    let folder = folder.path();
    let archive = Command::Archive {
        node: "a".into(),
        kind: "none".into(),
    };
    by_user(folder, archive).unwrap();
    let rename = |kind: &str, name: &str| Command::EditKind {
        kind: kind.into(),
        name: Some(name.into()),
        line: None,
        color: None,
    };
    let kinds = || -> Vec<String> {
        let project = Project::load(folder).unwrap();
        project.edge_kinds().into_iter().map(Into::into).collect()
    };
    let before = kinds();
    by_user(folder, rename("groups", "holds")).unwrap();
    assert_eq!(kinds(), ["holds", "needs"]);
    let taken = by_user(folder, rename("holds", "needs")).err();
    assert!(matches!(taken, Some(Refusal::KindExists(_))));
    // Also after one of its nodes is somewhere else.
    by_user(folder, restore("a")).unwrap();
    undo_latest(folder).unwrap();
    assert_eq!((kinds(), places(folder)), (before, "abc|".into()));
    assert!(
        Project::load(folder)
            .unwrap()
            .settings
            .edges
            .keys()
            .all(|kind| kind != "holds")
    );
}

#[test]
fn an_archive_is_undone_only_while_its_nodes_are_still_there() {
    type Meddle = fn(&Path);
    let cases: [(Meddle, bool); 5] = [
        (|_| {}, true),
        // By hand, but it's still a node.
        (
            |folder| {
                let text = files(folder)["archive/c.md"].clone();
                write(folder, "archive/c.md", &(text + "Mine\n"));
            },
            true,
        ),
        (|folder| drop(by_user(folder, restore("c")).unwrap()), false),
        (|folder| write(folder, "archive/c.md", "?"), false),
        (|folder| write(folder, "nodes/c.md", "Mine"), false),
    ];
    for (meddle, is_possible) in cases {
        let folder = shop();
        let folder = folder.path();
        let offer = by_user(folder, archive("b")).unwrap().loaded.undo[0].clone();
        meddle(folder);
        let before = files(folder);
        assert_eq!(load(folder).unwrap().undo.len(), usize::from(is_possible));
        let undone = undo(folder, &offer, &Actor::User).unwrap();
        assert_eq!(undone.is_ok(), is_possible, "{:?}", undone.err());
        let after = files(folder);
        assert!(before.values().eq(after.values()) || is_possible);
        assert_eq!(before == after, !is_possible);
    }
}

#[test]
fn older_changes_are_undone_wherever_their_node_is_now() {
    let folder = shop();
    let folder = folder.path();
    let agent = Actor::Agent("a".into());
    let seen = Project::load(folder).unwrap().get("c").unwrap().version();
    let edit = Command::Edit(Edit {
        node: "c".into(),
        seen,
        title: Some("New".into()),
        text: None,
        dir: None,
    });
    let edited = change(folder, edit, &agent, &ProgramStatuses::new());
    let edited = edited.unwrap().unwrap().loaded.undo[0].clone();
    by_user(folder, archive("b")).unwrap();
    // Somebody else has done something with it since.
    let theirs = undo(folder, &edited, &agent).unwrap().err();
    assert!(matches!(theirs, Some(Refusal::Moved { .. })));
    undo(folder, &edited, &Actor::User).unwrap().unwrap();
    assert_eq!(places(folder), "ae|bcd");
    assert_eq!(Project::load(folder).unwrap().node("c").unwrap().title, "c");
}
