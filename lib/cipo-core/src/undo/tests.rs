use super::*;
use crate::{
    Command, Edit, Kind, LocalRunningState, NewNode, ProgramStatuses, RexTerminalAddress, Version,
    project::tests::sample, store, store::AppliedChange, store::load, store::trash_file,
};
use std::{fs, path::PathBuf};

fn claude(id: &str) -> Actor {
    Actor::Agent(id.into())
}

fn change(folder: &Path, command: Command, actor: &Actor) -> AppliedChange {
    let programs = ProgramStatuses::new();
    let done = store::change(folder, command, actor, &programs);
    done.unwrap().unwrap()
}

fn delete(folder: &Path, id: &str, actor: &Actor) -> UndoableChange {
    let (node, seen) = (id.into(), None);
    let done = change(folder, Command::Delete { node, seen }, actor);
    done.loaded.undo[0].clone()
}

fn edit(folder: &Path, id: &str, title: &str) {
    let node = load(folder).unwrap().project.get(id).unwrap().clone();
    let edit = Edit {
        node: node.id.clone(),
        seen: node.version(),
        title: Some(title.into()),
        text: None,
        dir: None,
    };
    change(folder, Command::Edit(edit), &Actor::User);
}

fn undo(folder: &Path, offer: &UndoableChange) -> Result<AppliedChange, Refusal> {
    store::undo(folder, offer, &Actor::User).unwrap()
}

fn file(folder: &Path, id: &str) -> PathBuf {
    folder.join(format!(".cipo/nodes/{id}.md"))
}

fn read(folder: &Path, id: &str) -> String {
    fs::read_to_string(file(folder, id)).unwrap()
}

fn versions(folder: &Path) -> Vec<(String, u64, Version)> {
    let nodes = load(folder).unwrap().project.nodes.into_iter();
    nodes
        .map(|node| (node.id.clone(), node.version, node.version()))
        .collect()
}

/// "a" leads to "b" between two others, and "b" to "c". Both have comments.
fn shop() -> tempfile::TempDir {
    let folder = sample(&[
        ("a", "c needs, b needs, d needs, b groups"),
        ("b", "c needs"),
        ("c", ""),
        ("d", ""),
    ]);
    for id in ["a", "b"] {
        let text = read(folder.path(), id);
        let text = text.replace("title", "# mine\ntitle") + "  Text\n\n";
        fs::write(file(folder.path(), id), text).unwrap();
    }
    folder
}

#[test]
fn a_deleted_node_comes_back_as_it_was() {
    let folder = shop();
    let folder = folder.path();
    let before = ["a", "b"].map(|id| read(folder, id));
    let old = versions(folder);
    let offer = delete(folder, "b", &claude("a"));
    assert_eq!((&offer.node[..], &offer.title[..]), ("b", "b"));
    assert_eq!(load(folder).unwrap().undo, std::slice::from_ref(&offer));

    let done = undo(folder, &offer).unwrap();
    assert_eq!((done.verb, &done.node[..]), (Verb::Undo, "b"));
    assert_eq!(done.loaded.undo, []);
    let without_version = |text: &str| {
        let lines = text.lines().filter(|line| !line.starts_with("version"));
        lines.map(str::to_owned).collect::<Vec<_>>()
    };
    for (id, before) in ["a", "b"].iter().zip(&before) {
        assert_eq!(without_version(&read(folder, id)), without_version(before));
    }
    assert!(!trash_file(folder, "b").exists());
    // Whoever read a node before can still edit it, but its number has gone up.
    for ((id, number, version), (_, old, seen)) in versions(folder).iter().zip(&old) {
        assert!(version.same_content(*seen));
        assert_eq!(number > old, ["a", "b"].contains(&&id[..]), "{id}");
    }
}

fn ids(changes: &[UndoableChange]) -> Vec<&str> {
    changes.iter().map(|change| &change.node[..]).collect()
}

/// Each of them changed "a", and so did the user since.
#[test]
fn several_deletions_are_undone_in_any_order_but_only_once() {
    for order in [[2, 1, 0], [0, 1, 2], [1, 2, 0]] {
        let folder = sample(&[
            ("a", "b needs, c needs, b groups, d needs"),
            ("b", ""),
            ("c", ""),
            ("d", ""),
            ("e", ""),
        ]);
        let folder = folder.path();
        let before = load(folder).unwrap().project;
        let offers = ["b", "c", "d"].map(|id| delete(folder, id, &claude("a")));
        edit(folder, "a", "Mine");
        assert_eq!(ids(&load(folder).unwrap().undo), ["d", "c", "b"]);
        for at in order {
            undo(folder, &offers[at]).unwrap();
            assert_eq!(undo(folder, &offers[at]).unwrap_err(), Refusal::Late);
        }
        let after = load(folder).unwrap();
        assert_eq!(after.undo, []);
        let a = after.project.get("a").unwrap();
        assert_eq!(a.title, "Mine");
        let edges = |edges: &[Edge]| {
            let mut edges: Vec<_> = edges
                .iter()
                .map(|e| (e.to.clone(), e.kind.clone()))
                .collect();
            edges.sort();
            edges
        };
        assert_eq!(edges(&a.edges), edges(&before.get("a").unwrap().edges));
        if order == [2, 1, 0] {
            assert_eq!(a.edges, before.get("a").unwrap().edges);
        }
    }
}

/// The first can only come back after the second.
#[test]
fn a_node_that_led_to_a_later_deletion_is_still_offered() {
    let folder = sample(&[("a", "b needs"), ("b", "")]);
    let folder = folder.path();
    let first = delete(folder, "a", &Actor::User);
    let second = delete(folder, "b", &Actor::User);
    assert_eq!(load(folder).unwrap().undo, [second.clone(), first.clone()]);
    let title = "a".into();
    assert_eq!(
        undo(folder, &first).unwrap_err(),
        Refusal::LeadsNowhere { title }
    );
    undo(folder, &second).unwrap();
    undo(folder, &first).unwrap();
    assert_eq!(load(folder).unwrap().project.nodes.len(), 2);
}

fn rewrite(folder: &Path, id: &str, text: &str, actor: &Actor) -> Vec<UndoableChange> {
    let node = load(folder).unwrap().project.get(id).unwrap().clone();
    let edit = Edit {
        node: node.id.clone(),
        seen: node.version(),
        title: None,
        text: Some(text.into()),
        dir: None,
    };
    change(folder, Command::Edit(edit), actor).loaded.undo
}

#[test]
fn what_claude_wrote_over_a_note_is_undone_unless_the_user_went_on_from_it() {
    let folder = shop();
    let folder = folder.path();
    let offers = rewrite(folder, "b", "Theirs", &claude("a"));
    assert_eq!((ids(&offers), offers[0].did), (vec!["b"], Verb::Edit));
    edit(folder, "b", "New title");
    undo(folder, &offers[0]).unwrap();
    let project = load(folder).unwrap().project;
    let b = project.get("b").unwrap();
    assert_eq!((&b.title[..], &b.body[..]), ("New title", "Text"));

    let offers = rewrite(folder, "b", "Theirs", &claude("a"));
    assert_eq!(rewrite(folder, "b", "Theirs, and mine", &Actor::User), []);
    let title = "New title".into();
    assert_eq!(
        undo(folder, &offers[0]).unwrap_err(),
        Refusal::Moved { title }
    );
    assert!(read(folder, "b").ends_with("Theirs, and mine\n"));
}

#[test]
fn a_new_title_is_only_told_if_nothing_else_changed() {
    let folder = shop();
    for (text, is_told) in [(None, true), (Some("Theirs".into()), false)] {
        let b = load(folder.path())
            .unwrap()
            .project
            .get("b")
            .unwrap()
            .clone();
        let edit = Edit {
            node: "b".into(),
            seen: b.version(),
            title: Some(format!("{} more", b.title)),
            text,
            dir: None,
        };
        let done = change(folder.path(), Command::Edit(edit), &claude("a"));
        assert_eq!(done.loaded.undo[0].detail.is_some(), is_told);
    }
}

/// The note has a text by now, or something leads to it.
#[test]
fn a_note_that_came_with_an_edge_is_not_taken_back_once_it_is_used() {
    for is_written in [true, false] {
        let folder = shop();
        let folder = folder.path();
        let edge = |node: &str, other| {
            Command::AddEdge(crate::NewEdge {
                node: node.into(),
                way: crate::EdgeDirection::Out,
                other,
                kind: "needs".into(),
                line: None,
            })
        };
        let made = change(
            folder,
            edge("a", crate::OtherEnd::NewNote("New".into())),
            &Actor::User,
        );
        let project = &made.loaded.project;
        let new = project
            .nodes
            .iter()
            .find(|node| node.title == "New")
            .unwrap();
        if is_written {
            rewrite(folder, &new.id, "Precious", &Actor::User);
        } else {
            change(
                folder,
                edge("d", crate::OtherEnd::Node(new.id.clone())),
                &Actor::User,
            );
        }
        let title = "New".into();
        let refused = undo(folder, &made.loaded.undo[0]).unwrap_err();
        assert_eq!(refused, Refusal::Moved { title });
        assert!(load(folder).unwrap().project.get(&new.id).is_some());
    }
}

#[test]
fn a_new_node_is_never_taken_back() {
    let folder = shop();
    let folder = folder.path();
    let own = || own_latest(folder, "a").map(|change| change.node);
    delete(folder, "b", &claude("a"));
    assert_eq!(own().as_deref(), Some("b"));
    let new = NewNode {
        kind: Kind::Note,
        title: "New".into(),
        text: "Precious".into(),
        from: None,
    };
    let made = change(folder, Command::Create(new), &claude("a"));
    assert_eq!(ids(&made.loaded.undo), ["b"]);
    assert_eq!(own(), None, "that would be older than what it means");
}

#[test]
fn an_agent_undoes_only_its_own_and_the_user_everything() {
    let folder = shop();
    let folder = folder.path();
    let by = |actor: Actor, offer: &UndoableChange| store::undo(folder, offer, &actor).unwrap();
    for owner in [Actor::User, claude("d")] {
        let offer = delete(folder, "b", &owner);
        assert_eq!(by(claude("a"), &offer).unwrap_err(), Refusal::NotYours);
        by(Actor::User, &offer).unwrap();
    }
    let offer = delete(folder, "b", &claude("a"));
    by(claude("a"), &offer).unwrap();
    assert!(load(folder).unwrap().project.get("b").is_some());
}

/// The edge is as Claude left it, but because the user wanted that.
#[test]
fn an_agent_does_not_override_what_was_chosen_later() {
    let folder = shop();
    let folder = folder.path();
    let link = |kind: &str| crate::Link {
        from: "a".into(),
        to: "c".into(),
        kind: kind.into(),
    };
    let remove = |by: Actor| change(folder, Command::RemoveEdge(link("needs")), &by).loaded;
    let offer = remove(claude("a")).undo[0].clone();
    let again = crate::NewEdge {
        node: "a".into(),
        way: crate::EdgeDirection::Out,
        other: crate::OtherEnd::Node("c".into()),
        kind: "needs".into(),
        line: None,
    };
    change(folder, Command::AddEdge(again), &Actor::User);
    remove(Actor::User);
    let title = "a".into();
    let refused = store::undo(folder, &offer, &claude("a")).unwrap();
    assert_eq!(refused.unwrap_err(), Refusal::Moved { title });
    undo(folder, &offer).unwrap();
}

/// By hand or with git, which the log doesn't know about.
#[test]
fn what_changed_since_is_left_alone() {
    let folder = shop();
    let folder = folder.path();
    let offer = delete(folder, "b", &Actor::User);
    fs::copy(trash_file(folder, "b"), file(folder, "b")).unwrap();
    let title = "b".into();
    assert_eq!(undo(folder, &offer).unwrap_err(), Refusal::Moved { title });
    assert_eq!(load(folder).unwrap().undo, []);
    fs::remove_file(file(folder, "b")).unwrap();

    // Whatever else is in the files stays, also in the one that gets its edge back.
    for id in ["a", "c", "d"] {
        fs::write(file(folder, id), read(folder, id) + "By hand\n").unwrap();
    }
    undo(folder, &offer).unwrap();
    let a = load(folder).unwrap().project.get("a").unwrap().clone();
    assert_eq!(a.edges.len(), 4);
    assert!(read(folder, "a").contains("# mine") && a.body.ends_with("By hand"));
}

#[test]
fn a_node_does_not_come_back_with_an_edge_to_nowhere() {
    let folder = sample(&[("a", ""), ("b", "a needs")]);
    let folder = folder.path();
    let offer = delete(folder, "b", &Actor::User);
    fs::remove_file(file(folder, "a")).unwrap();
    let title = "b".into();
    let refused = undo(folder, &offer).unwrap_err();
    assert_eq!(refused, Refusal::LeadsNowhere { title });
    assert!(load(folder).unwrap().project.nodes.is_empty());
}

#[test]
fn a_missing_or_damaged_log_offers_nothing_and_stops_nothing() {
    let folder = shop();
    let folder = folder.path();
    let log = folder.join(".cipo/.local/log.jsonl");
    let offer = delete(folder, "b", &Actor::User);
    let good = fs::read_to_string(&log).unwrap();
    for damaged in ["", "?\n", "{}\n", good.trim_end(), &good[..40]] {
        fs::write(&log, damaged).unwrap();
        assert_eq!(load(folder).unwrap().undo, [], "{damaged}");
        assert_eq!(undo(folder, &offer).unwrap_err(), Refusal::Late);
    }
    fs::remove_file(&log).unwrap();
    assert_eq!(load(folder).unwrap().undo, []);
    fs::create_dir(&log).unwrap();
    assert_eq!(load(folder).unwrap().undo, []);
    fs::remove_dir(&log).unwrap();
    fs::write(&log, good).unwrap();
    undo(folder, &offer).unwrap();
}

fn terminal() -> RexTerminalAddress {
    ("s".to_owned(), "t".to_owned()).into()
}

/// "b" is deleted while it has a terminal that rests.
fn delete_with_terminal(folder: &Path) -> UndoableChange {
    LocalRunningState::update(folder, |local| {
        let running = local.nodes.entry("b".into()).or_default();
        running.terminal = Some(terminal());
        running.claude_session = Some("talk".into());
    })
    .unwrap();
    let programs = [(terminal(), crate::ProgramStatus::Resting)].into();
    let (node, seen) = ("b".into(), None);
    let command = Command::Delete { node, seen };
    let done = store::change(folder, command, &Actor::User, &programs);
    done.unwrap().unwrap().loaded.undo[0].clone()
}

#[test]
fn a_node_that_is_back_keeps_a_terminal_that_is_not_closed_yet() {
    let folder = shop();
    let folder = folder.path();
    let offer = delete_with_terminal(folder);
    let local = undo(folder, &offer).unwrap().loaded.local;
    assert!(local.closing.is_empty());
    assert_eq!(local.nodes["b"].terminal, Some(terminal()));
    // Whoever wanted to close it comes too late.
    assert!(store::start_closing(folder, &terminal()).unwrap().is_none());
}

#[test]
fn a_node_that_is_back_does_not_get_a_terminal_that_is_closing() {
    for closes in [true, false] {
        let folder = shop();
        let folder = folder.path();
        let offer = delete_with_terminal(folder);
        let closing = store::start_closing(folder, &terminal()).unwrap().unwrap();
        let local = undo(folder, &offer).unwrap().loaded.local;
        assert_eq!(local.nodes["b"].terminal, None);
        assert_eq!(local.nodes["b"].claude_session.as_deref(), Some("talk"));
        assert_eq!(local.closing, [terminal()]);

        // One that stays open after all is the node's again.
        closing.end(folder, closes).unwrap();
        let local = store::settle(folder).unwrap().local;
        assert!(local.closing.is_empty());
        assert_eq!(local.nodes["b"].terminal.is_none(), closes);
    }
}

#[test]
fn only_the_terminal_of_the_node_that_is_back_stays_open() {
    let folder = shop();
    let folder = folder.path();
    let older = delete_with_terminal(folder);
    LocalRunningState::update(folder, |local| {
        let other = ("s".to_owned(), "other".to_owned()).into();
        local.nodes.entry("d".into()).or_default().terminal = Some(other);
    })
    .unwrap();
    let other = RexTerminalAddress::from(("s".to_owned(), "other".to_owned()));
    let programs = [(other.clone(), crate::ProgramStatus::Resting)].into();
    let (node, seen) = ("d".into(), None);
    let command = Command::Delete { node, seen };
    let done = store::change(folder, command, &Actor::User, &programs);
    done.unwrap().unwrap();

    let local = undo(folder, &older).unwrap().loaded.local;
    assert_eq!(local.closing, std::slice::from_ref(&other));
    assert!(store::start_closing(folder, &terminal()).unwrap().is_none());
    assert!(store::start_closing(folder, &other).unwrap().is_some());
}
