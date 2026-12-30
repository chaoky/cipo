use super::*;
use crate::{Kind, NewNode, ProgramStatus, Source, project::tests::sample};
use std::{
    collections::BTreeMap,
    fs::{self, Permissions},
    os::unix::fs::{PermissionsExt, symlink},
};

fn new(title: &str, from: Option<&str>) -> Command {
    Command::Create(NewNode {
        kind: Kind::Note,
        title: title.into(),
        text: "Text".into(),
        from: from.map(|node| Source {
            node: node.into(),
            kind: "needs".into(),
        }),
    })
}

fn delete(id: &str) -> Command {
    Command::Delete {
        node: id.into(),
        seen: None,
    }
}

fn by_user(folder: &Path, command: Command) -> Result<AppliedChange, Refusal> {
    change(folder, command, &Actor::User, &ProgramStatuses::new()).unwrap()
}

fn terminal(block: &str) -> RexTerminalAddress {
    ("s".to_owned(), block.to_owned()).into()
}

fn give_terminal(folder: &Path, id: &str) {
    LocalRunningState::update(folder, |local| {
        let running = local.nodes.entry(id.into()).or_default();
        running.terminal = Some(terminal(id));
        running.claude_session = Some("talk".into());
    })
    .unwrap();
}

fn log(folder: &Path) -> Vec<Entry> {
    let text = fs::read_to_string(folder.join(".cipo/.local/log.jsonl")).unwrap_or_default();
    text.lines()
        .map(|line| serde_json::from_str(line).unwrap())
        .collect()
}

/// Every file Cipó keeps, but the lock.
fn everything(folder: &Path) -> BTreeMap<PathBuf, String> {
    let cipo = folder.join(".cipo");
    let folders = ["", "nodes", ".local", ".local/trash"].map(|name| cipo.join(name));
    folders
        .iter()
        .filter_map(|folder| fs::read_dir(folder).ok())
        .flatten()
        .map(|entry| entry.unwrap().path())
        .filter(|path| path.is_file() && !path.ends_with("lock"))
        .map(|path| (path.clone(), fs::read_to_string(path).unwrap()))
        .collect()
}

/// What Rex says of every node's terminal in these tests.
fn resting(folder: &Path) -> ProgramStatuses {
    let local = LocalRunningState::load(folder).unwrap();
    let terminals = local.terminals().cloned();
    terminals.map(|t| (t, ProgramStatus::Resting)).collect()
}

fn plan(folder: &Path, command: Command) -> Plan {
    super::plan(folder, command, &Actor::User, &resting(folder))
        .unwrap()
        .unwrap()
}

/// A change that's written down, but not made.
fn planned(folder: &Path, command: Command) -> Entry {
    let entry = plan(folder, command).entry;
    write_down(folder, &entry).unwrap();
    entry
}

#[test]
fn sleep_only_takes_the_terminal_also_when_it_was_interrupted() {
    for is_interrupted in [false, true] {
        let folder = sample(&[("a", "b needs"), ("b", "")]);
        let folder = folder.path();
        let note = folder.join(".cipo/nodes/a.md");
        let agent = fs::read_to_string(&note).unwrap();
        fs::write(&note, agent.replace("\"note\"", "\"agent\"") + "Recap\n").unwrap();
        let offers = by_user(folder, delete("b")).unwrap().loaded.undo;
        give_terminal(folder, "a");
        let (files, logged) = (fs::read_to_string(&note).unwrap(), log(folder).len());
        let sleep = Command::Sleep { node: "a".into() };
        if is_interrupted {
            planned(folder, sleep);
        } else {
            let done = change(folder, sleep, &Actor::User, &resting(folder));
            assert_eq!(
                done.unwrap().unwrap().effects,
                [Effect::Close(terminal("a"))]
            );
        }
        let after = load(folder).unwrap();
        assert_eq!(after.local.nodes["a"].terminal, None);
        assert_eq!(after.local.to_close(&after.project), [terminal("a")]);
        assert_eq!(fs::read_to_string(&note).unwrap(), files);
        assert_eq!((log(folder).len(), after.undo), (logged, offers));
    }
}

#[test]
fn a_refusal_changes_nothing() {
    let folder = sample(&[("a", "b needs"), ("b", "")]);
    let folder = folder.path();
    give_terminal(folder, "b");
    let before = everything(folder);
    let working = ProgramStatuses::from([(terminal("b"), ProgramStatus::Working(String::new()))]);
    for (command, actor, programs) in [
        (delete("b"), Actor::User, &working),
        (delete("b"), Actor::User, &ProgramStatuses::new()),
        (
            delete("a"),
            Actor::Agent("a".into()),
            &ProgramStatuses::new(),
        ),
        (delete("x"), Actor::User, &ProgramStatuses::new()),
        (new("X", Some("x")), Actor::User, &ProgramStatuses::new()),
    ] {
        assert!(change(folder, command, &actor, programs).unwrap().is_err());
    }
    assert_eq!(everything(folder), before);
}

#[test]
fn an_edit_is_saved_and_one_without_a_difference_leaves_no_trace() {
    let folder = sample(&[("a", "b needs"), ("b", "")]);
    let folder = folder.path();
    let file = folder.join(".cipo/nodes/a.md");
    let text = fs::read_to_string(&file).unwrap();
    fs::write(&file, text.replace("title", "# mine\ntitle")).unwrap();
    let edit = |text: &str| {
        let a = load(folder).unwrap().project.get("a").unwrap().clone();
        Command::Edit(crate::Edit {
            node: "a".into(),
            seen: a.version(),
            title: None,
            text: Some(text.into()),
            dir: None,
        })
    };
    by_user(folder, edit("New")).unwrap();
    let saved = fs::read_to_string(&file).unwrap();
    assert!(saved.contains("# mine\ntitle") && saved.ends_with("+++\nNew\n"));
    assert_eq!(log(folder)[0].did, Verb::Edit);

    let before = everything(folder);
    let done = by_user(folder, edit("New\n")).unwrap();
    assert_eq!(done.loaded.project.get("a").unwrap().version, 2);
    assert_eq!(everything(folder), before);
}

#[test]
fn a_deleted_node_is_kept_and_its_program_is_noted() {
    let folder = sample(&[
        ("a", "b needs, c needs, b groups"),
        ("b", "c needs"),
        ("c", ""),
    ]);
    let folder = folder.path();
    let file = |name: &str| fs::read_to_string(folder.join(".cipo").join(name)).unwrap();
    let commented = file("nodes/b.md").replace("title", "# mine\ntitle");
    fs::write(folder.join(".cipo/nodes/b.md"), &commented).unwrap();
    let a = file("nodes/a.md");
    give_terminal(folder, "b");
    let actor = Actor::Agent("a".into());
    let done = change(folder, delete("b"), &actor, &resting(folder))
        .unwrap()
        .unwrap();

    assert_eq!(done.before.get("b").unwrap().edges.len(), 1);
    assert_eq!(done.effects, [Effect::Close(terminal("b"))]);
    assert_eq!(done.loaded.local.closing, [terminal("b")]);
    let running = &done.loaded.local.nodes["b"];
    assert_eq!(running.claude_session.as_deref(), Some("talk"));
    assert_eq!(
        fs::read_to_string(trash_file(folder, "b")).unwrap(),
        commented
    );
    let project = load(folder).unwrap().project;
    assert_eq!(project.nodes, done.loaded.project.nodes);
    assert!(project.get("b").is_none());
    assert_eq!(project.get("a").unwrap().edges.len(), 1);
    assert_eq!(project.get("c").unwrap().version, 1);

    let [entry] = &log(folder)[..] else {
        panic!("one line for one change");
    };
    assert_eq!(
        (&entry.by, entry.did, &entry.title[..]),
        (&actor, Verb::Delete, "b")
    );
    let change = |path: &str| {
        let mut files = entry.files.iter();
        files.find(|file| file.path.to_string() == path).unwrap()
    };
    assert_eq!(change("nodes/a.md").before.as_ref(), Some(&a));
    assert_eq!(change("nodes/a.md").after, Some(file("nodes/a.md")));
    assert_eq!(change("nodes/b.md").before.as_ref(), Some(&commented));
    assert_eq!(change("nodes/b.md").after, None);
    assert!(!pending_file(folder).exists());
}

/// Stops after each step, and lets the next reader or writer go on.
#[test]
fn an_interrupted_change_is_finished_by_whoever_comes_next() {
    type Next = fn(&Path);
    let readers: [Next; 3] = [
        |folder| drop(load(folder).unwrap()),
        |folder| drop(Project::load(folder).unwrap()),
        |folder| assert!(by_user(folder, delete("nobody")).is_err()),
    ];
    for (command, count) in [(delete("b"), 2), (new("d", Some("a")), 4)] {
        for next in readers {
            for stop in 0.. {
                let folder = sample(&[("a", "b needs"), ("b", "c needs"), ("c", "")]);
                let folder = folder.path();
                give_terminal(folder, "b");
                let entry = planned(folder, command.clone());
                if stop > steps(&entry).count() {
                    break;
                }
                for step in steps(&entry).take(stop) {
                    step.take(folder).unwrap();
                }
                next(folder);
                assert!(!pending_file(folder).exists());
                let loaded = load(folder).unwrap();
                assert_eq!(loaded.project.nodes.len(), count, "stopped after {stop}");
                assert_eq!(loaded.local.closing, entry.close);
                assert_eq!(log(folder), [entry], "stopped after {stop}");
            }
        }
    }
}

/// Also a terminal that isn't closed yet is the node's again, and what came after the deletion stays.
#[test]
fn an_interrupted_undo_is_finished_by_whoever_comes_next() {
    for is_latest in [true, false] {
        for stop in 0.. {
            let folder = sample(&[("a", "b needs"), ("b", "c needs"), ("c", ""), ("d", "")]);
            let folder = folder.path();
            give_terminal(folder, "b");
            let deleted = change(folder, delete("b"), &Actor::User, &resting(folder));
            let offer = deleted.unwrap().unwrap().loaded.undo[0].clone();
            if !is_latest {
                by_user(folder, new("e", Some("a"))).unwrap();
                by_user(folder, delete("d")).unwrap();
            }
            let plan = plan_undo(folder, &offer, &Actor::User).unwrap().unwrap();
            write_down(folder, &plan.entry).unwrap();
            if stop > steps(&plan.entry).count() {
                break;
            }
            for step in steps(&plan.entry).take(stop) {
                step.take(folder).unwrap();
            }
            let loaded = load(folder).unwrap();
            assert_eq!(
                loaded.project.nodes, plan.after.nodes,
                "stopped after {stop}"
            );
            assert_eq!(loaded.project.nodes.len(), 4);
            assert_eq!(loaded.undo.len(), usize::from(!is_latest));
            assert_eq!(loaded.local.closing, []);
            assert_eq!(log(folder).last(), Some(&plan.entry));
            assert!(!pending_file(folder).exists() && !trash_file(folder, "b").exists());
        }
    }
}

#[test]
fn an_edit_made_since_the_interruption_survives() {
    let folder = sample(&[("a", ""), ("b", "")]);
    let folder = folder.path();
    planned(folder, new("d", Some("a")));
    let a = folder.join(".cipo/nodes/a.md");
    let edited = fs::read_to_string(&a).unwrap() + "By hand\n";
    fs::write(&a, &edited).unwrap();
    assert_eq!(load(folder).unwrap().project.nodes.len(), 3);
    assert_eq!(fs::read_to_string(&a).unwrap(), edited);
    assert_eq!(log(folder).len(), 1);
}

fn append(folder: &Path, id: &str) -> String {
    let path = folder.join(format!(".cipo/nodes/{id}.md"));
    let text = fs::read_to_string(&path).unwrap() + "By hand\n";
    fs::write(&path, &text).unwrap();
    text
}

/// Either all of a deletion happens or nothing, wherever it was interrupted.
#[test]
fn a_deletion_gives_way_to_an_edit_made_since() {
    for edited in ["a", "b"] {
        for stop in 0.. {
            let folder = sample(&[("a", "b needs"), ("b", "c needs"), ("c", "")]);
            let folder = folder.path();
            give_terminal(folder, "b");
            let entry = planned(folder, delete("b"));
            if stop > entry.files.len() {
                break;
            }
            for step in steps(&entry).take(stop) {
                step.take(folder).unwrap();
            }
            let deleted = Project::read(folder).unwrap().get("b").is_none();
            if edited == "b" && deleted {
                break;
            }
            let text = append(folder, edited);
            let loaded = load(folder).unwrap();
            let file = folder.join(format!(".cipo/nodes/{edited}.md"));
            assert_eq!(fs::read_to_string(file).unwrap(), text);
            assert_eq!(
                loaded.project.get("b").is_none(),
                deleted,
                "{edited}, {stop}"
            );
            assert_eq!(
                loaded.local.closing.is_empty(),
                !deleted,
                "{edited}, {stop}"
            );
            assert_eq!(log(folder).is_empty(), !deleted, "{edited}, {stop}");
            assert!(!pending_file(folder).exists());
        }
    }
}

/// Without any crash, an editor can save just after the project was read.
#[test]
fn an_edit_made_while_deciding_is_not_overwritten() {
    for (command, edited) in [
        (delete("b"), "a"),
        (delete("b"), "b"),
        (new("d", Some("a")), "a"),
    ] {
        let folder = sample(&[("a", "b needs"), ("b", "")]);
        let folder = folder.path();
        let plan = plan(folder, command);
        append(folder, edited);
        let nodes = || {
            let mut files = everything(folder);
            files.retain(|path, _| path.starts_with(folder.join(".cipo/nodes")));
            files
        };
        let before = nodes();
        let refused = plan.carry_out(folder).unwrap().unwrap_err();
        let title = edited.into();
        assert_eq!(refused, Refusal::Changed { title });
        assert_eq!(nodes(), before);
        assert!(log(folder).is_empty() && !pending_file(folder).exists());
        assert_eq!(load(folder).unwrap().project.nodes.len(), 2);
    }
}

#[test]
fn a_mistake_in_running_toml_keeps_the_terminals_for_later() {
    let folder = sample(&[("a", "b needs"), ("b", "")]);
    let folder = folder.path();
    give_terminal(folder, "b");
    planned(folder, delete("b"));
    let file = folder.join(".cipo/.local/running.toml");
    let good = fs::read_to_string(&file).unwrap();
    fs::write(&file, "?").unwrap();
    assert!(load(folder).unwrap().project.get("b").is_none());

    // The deletion itself is over, so a node that comes back stays.
    fs::copy(trash_file(folder, "b"), folder.join(".cipo/nodes/b.md")).unwrap();
    assert!(load(folder).unwrap().project.get("b").is_some());
    assert!(
        change(
            folder,
            new("c", None),
            &Actor::User,
            &ProgramStatuses::new()
        )
        .is_err()
    );
    fs::write(&file, good).unwrap();
    assert_eq!(load(folder).unwrap().local.closing, [terminal("b")]);
    assert!(!pending_file(folder).exists());
    assert_eq!(log(folder).len(), 1);
}

#[test]
fn a_log_that_cannot_be_written_stops_nothing() {
    let folder = sample(&[("a", "")]);
    let folder = folder.path();
    fs::create_dir_all(folder.join(".cipo/.local/log.jsonl")).unwrap();
    for title in ["b", "c"] {
        let warning = by_user(folder, new(title, None)).unwrap().warning.unwrap();
        assert!(warning.starts_with("Done, but it can't be undone"));
    }
    assert_eq!(load(folder).unwrap().project.nodes.len(), 3);
}

#[test]
fn a_change_that_is_not_in_the_log_ends_the_offer_to_undo_the_one_before() {
    let folder = sample(&[("a", ""), ("b", ""), ("c", "")]);
    let folder = folder.path();
    let offer = by_user(folder, delete("a")).unwrap().loaded.undo[0].clone();
    let path = folder.join(".cipo/.local/log.jsonl");
    let allow = |mode| fs::set_permissions(&path, Permissions::from_mode(mode)).unwrap();
    allow(0o444);
    let done = by_user(folder, delete("b")).unwrap();
    assert!(done.warning.is_some());
    allow(0o644);
    assert_eq!(
        (done.loaded.undo, load(folder).unwrap().undo),
        (vec![], vec![])
    );
    let late = undo(folder, &offer, &Actor::User).unwrap().unwrap_err();
    assert_eq!(late, Refusal::Late);

    // The next change is in the log, so that one can be undone.
    let offer = by_user(folder, delete("c")).unwrap().loaded.undo[0].clone();
    undo(folder, &offer, &Actor::User).unwrap().unwrap();
    assert_eq!(load(folder).unwrap().project.nodes.len(), 1);
}

#[test]
fn a_program_started_for_a_node_that_was_deleted_meanwhile_is_to_be_closed() {
    let folder = sample(&[("a", ""), ("b", "")]);
    let folder = folder.path();
    let start = |id: &str| {
        let started = Started {
            terminal: terminal(id),
            claude_session: Some("talk".into()),
            is_new: true,
        };
        note_started(folder, id, started, |local| {
            local.rex_server_id = "one".into()
        })
        .unwrap()
    };
    assert!(start("a"));
    assert_eq!(load(folder).unwrap().local.closing, []);

    let offer = by_user(folder, delete("b")).unwrap().loaded.undo[0].clone();
    assert!(!start("b"));
    let local = load(folder).unwrap().local;
    assert_eq!(
        (&local.rex_server_id[..], &local.closing),
        ("one", &vec![terminal("b")])
    );
    // Undo still gives it to the node, if it's quicker.
    undo(folder, &offer, &Actor::User).unwrap().unwrap();
    let local = load(folder).unwrap().local;
    assert!(local.closing.is_empty());
    assert_eq!(local.nodes["b"].terminal, Some(terminal("b")));

    fs::write(folder.join(".cipo/nodes/b.md"), "?").unwrap();
    assert!(start("b"), "nobody knows");
}

#[test]
fn whatever_is_written_down_can_be_read_again() {
    let folder = sample(&[("a", ""), ("b", "")]);
    let nodes = folder.path().join(".cipo/nodes");
    fs::rename(nodes.join("b.md"), nodes.join("b\\c.md")).unwrap();
    planned(folder.path(), delete("b\\c"));
    assert_eq!(load(folder.path()).unwrap().project.nodes.len(), 1);
}

#[test]
fn a_linked_local_folder_is_refused() {
    let folder = sample(&[("a", "")]);
    let outside = tempfile::tempdir().unwrap();
    symlink(outside.path(), folder.path().join(".cipo/.local")).unwrap();
    let made = change(
        folder.path(),
        new("b", None),
        &Actor::User,
        &ProgramStatuses::new(),
    );
    assert_eq!(fs::read_dir(outside.path()).unwrap().count(), 0);
    let error = format!("{:#}", made.unwrap_err());
    assert!(error.contains(".local is a link"), "{error}");
}

/// A project from somebody else can bring any `pending.json`.
#[test]
fn a_hostile_pending_change_writes_nothing() {
    let folder = sample(&[("a", "")]);
    let outside = tempfile::tempdir().unwrap();
    let absolute = outside.path().join("a.md");
    let local = local_folder(folder.path()).unwrap();
    let hostile = |path: &str| {
        let file =
            |path: &str| serde_json::json!({ "path": path, "before": null, "after": "evil" });
        // The first one is fine, and isn't written either.
        let entry = serde_json::json!({
            "at": 1, "by": "user", "did": "create", "node": "z", "title": "Z",
            "files": [file("nodes/z.md"), file(path)], "close": [],
        });
        fs::write(local.join(PENDING), entry.to_string()).unwrap();
        let before = everything(folder.path());
        let error = format!("{:#}", load(folder.path()).unwrap_err());
        assert!(error.contains("pending.json"), "{error}");
        assert!(
            change(
                folder.path(),
                new("b", None),
                &Actor::User,
                &ProgramStatuses::new()
            )
            .is_err()
        );
        assert_eq!(everything(folder.path()), before);
        assert_eq!(fs::read_dir(outside.path()).unwrap().count(), 0, "{path}");
    };
    hostile(absolute.to_str().unwrap());
    hostile("../a.md");
    hostile("nodes/../../../a.md");
    hostile(".local/running.toml");

    // A link to a file, and one to the folder it would be in.
    let link = folder.path().join(".cipo/nodes/link.md");
    symlink(&absolute, &link).unwrap();
    hostile("nodes/link.md");
    fs::remove_file(link).unwrap();
    let settings = folder.path().join(".cipo/cipo.toml");
    symlink(&absolute, &settings).unwrap();
    hostile("cipo.toml");
    fs::remove_file(settings).unwrap();
    symlink(outside.path(), local.join("trash")).unwrap();
    hostile(".local/trash/a.md");

    fs::write(local.join(PENDING), "not json").unwrap();
    assert!(load(folder.path()).is_err());
    fs::remove_file(local.join(PENDING)).unwrap();
    assert_eq!(load(folder.path()).unwrap().project.nodes.len(), 1);
}

#[test]
fn a_linked_folder_of_nodes_is_left_alone() {
    let folder = sample(&[("a", "")]);
    let cipo = folder.path().join(".cipo");
    fs::rename(cipo.join("nodes"), folder.path().join("elsewhere")).unwrap();
    symlink(folder.path().join("elsewhere"), cipo.join("nodes")).unwrap();
    let error = change(
        folder.path(),
        delete("a"),
        &Actor::User,
        &ProgramStatuses::new(),
    );
    let error = format!("{:#}", error.unwrap_err());
    assert!(error.contains("nodes is a link"), "{error}");
    assert_eq!(load(folder.path()).unwrap().project.nodes.len(), 1);
}

#[test]
fn a_mistake_in_the_settings_leaves_the_nodes_usable() {
    let folder = sample(&[("a", "")]);
    fs::write(folder.path().join(".cipo/cipo.toml"), "max = 3").unwrap();
    by_user(folder.path(), new("b", None)).unwrap();
    let project = Project::load(folder.path()).unwrap();
    assert_eq!(project.nodes.len(), 2);
    assert_eq!(project.settings, Settings::default());
    let problem = project.settings_problem.unwrap();
    assert!(problem.starts_with("cipo.toml, line 1: "), "{problem}");
}

#[test]
fn a_mistake_in_running_toml_stops_changes_but_not_reading() {
    let folder = sample(&[("a", "")]);
    fs::write(
        local_folder(folder.path()).unwrap().join("running.toml"),
        "?",
    )
    .unwrap();
    assert_eq!(load(folder.path()).unwrap().project.nodes.len(), 1);
    let error = change(
        folder.path(),
        delete("a"),
        &Actor::User,
        &ProgramStatuses::new(),
    );
    assert!(format!("{:#}", error.unwrap_err()).starts_with("running.toml, line 1: "));
    assert_eq!(load(folder.path()).unwrap().project.nodes.len(), 1);
}

#[test]
fn a_reader_never_sees_half_a_change() {
    let folder = sample(&[("a", "")]);
    let path = folder.path();
    std::thread::scope(|s| {
        let writer = s.spawn(|| {
            for n in 0..20 {
                by_user(path, new(&n.to_string(), Some("a"))).unwrap();
            }
        });
        while !writer.is_finished() {
            let project = Project::load(path).unwrap();
            let edges = project.get("a").unwrap().edges.len();
            assert!(edges == 0 || edges == project.nodes.len() - 1);
        }
    });
}

#[test]
fn many_writers_lose_nothing() {
    let folder = sample(&[("a", "")]);
    std::thread::scope(|s| {
        for n in 0..8 {
            let path = folder.path();
            s.spawn(move || {
                for m in 0..5 {
                    by_user(path, new(&format!("{n}-{m}"), Some("a"))).unwrap();
                }
            });
        }
    });
    let project = Project::load(folder.path()).unwrap();
    assert_eq!(project.nodes.len(), 41);
    assert_eq!(project.get("a").unwrap().edges.len(), 40);
    assert_eq!(log(folder.path()).len(), 40);
}

#[test]
fn only_one_of_many_undoes_a_change() {
    let folder = sample(&[("a", "b needs, c needs"), ("b", ""), ("c", "")]);
    let path = folder.path();
    let offers = ["b", "c"].map(|id| by_user(path, delete(id)).unwrap().loaded.undo[0].clone());
    let undone = std::thread::scope(|s| {
        let undo = |offer| undo(path, offer, &Actor::User).unwrap().is_ok();
        let tries = [0, 1, 0, 1, 0, 1].map(|at| (&offers[at], undo));
        let tries = tries.map(|(offer, undo)| s.spawn(move || undo(offer)));
        let tries = tries.map(|t| t.join().unwrap());
        tries.iter().filter(|ok| **ok).count()
    });
    assert_eq!((undone, log(path).len()), (2, 4));
    assert_eq!(
        Project::load(path).unwrap().get("a").unwrap().edges.len(),
        2
    );
}

#[test]
fn only_one_of_many_deletes_a_node() {
    let folder = sample(&[("a", "b needs"), ("b", "")]);
    let path = folder.path();
    let deleted = std::thread::scope(|s| {
        let tries = [(); 8].map(|()| s.spawn(|| by_user(path, delete("b")).is_ok()));
        tries
            .map(|t| t.join().unwrap())
            .iter()
            .filter(|ok| **ok)
            .count()
    });
    assert_eq!((deleted, log(path).len()), (1, 1));
    assert_eq!(Project::load(path).unwrap().get("a").unwrap().version, 2);
}

#[test]
fn opening_a_folder_writes_nothing_until_the_first_node() {
    let folder = tempfile::tempdir().unwrap();
    let folder = folder.path();
    load(folder).unwrap();
    settle(folder).unwrap();
    let local =
        LocalRunningState::update(folder, |local| local.rex_server_id = "rex".into()).unwrap();
    assert_eq!(local.rex_server_id, "rex", "kept in memory");
    assert!(!folder.join(".cipo").exists(), "nothing written yet");

    by_user(folder, new("First", None)).unwrap();
    assert!(crate::map_has_started(folder));
    assert_eq!(settle(folder).unwrap().project.all().count(), 1);
}
