//! Edges and their kinds, in the files.

use super::*;
use crate::{
    EdgeColor, EdgeDirection, EdgeLinePattern, Kind, Link, NewEdge, NewNode, OtherEnd, Source,
    project::tests::sample,
};
use std::{collections::BTreeMap, fs, os::unix::fs::symlink};

const LOOKS: &str = r#"# Our shop
max_working_agents = 3 # not more

[edges.needs] # ask Ana
line = "dots"
"#;

/// `a` and `c` need `b`, and `a` also groups it.
fn shop(settings: Option<&str>) -> tempfile::TempDir {
    let folder = sample(&[("a", "b needs, b groups"), ("b", ""), ("c", "b needs")]);
    if let Some(settings) = settings {
        fs::write(folder.path().join(".cipo/cipo.toml"), settings).unwrap();
    }
    for id in ["a", "c"] {
        let file = folder.path().join(format!(".cipo/nodes/{id}.md"));
        let text = fs::read_to_string(&file).unwrap();
        fs::write(file, text.replace("title", "# mine\ntitle")).unwrap();
    }
    folder
}

fn add(kind: &str, other: OtherEnd) -> Command {
    Command::AddEdge(NewEdge {
        node: "c".into(),
        way: EdgeDirection::Out,
        other,
        kind: kind.into(),
        line: Some(EdgeLinePattern::LongDashes),
    })
}

fn to(id: &str) -> OtherEnd {
    OtherEnd::Node(id.into())
}

fn remove(from: &str, kind: &str) -> Command {
    Command::RemoveEdge(Link {
        from: from.into(),
        to: "b".into(),
        kind: kind.into(),
    })
}

fn rename(kind: &str, name: &str) -> Command {
    Command::EditKind {
        kind: kind.into(),
        name: Some(name.into()),
        line: None,
        color: None,
    }
}

fn restyle(kind: &str) -> Command {
    Command::EditKind {
        kind: kind.into(),
        name: None,
        line: Some(EdgeLinePattern::Dots),
        color: None,
    }
}

fn recolor(kind: &str) -> Command {
    Command::EditKind {
        kind: kind.into(),
        name: None,
        line: None,
        color: Some(EdgeColor::Green),
    }
}

fn delete(id: &str) -> Command {
    let (node, seen) = (id.into(), None);
    Command::Delete { node, seen }
}

fn by_user(folder: &Path, command: Command) -> Result<AppliedChange, Refusal> {
    change(folder, command, &Actor::User, &ProgramStatuses::new()).unwrap()
}

fn settings(folder: &Path) -> Option<String> {
    fs::read_to_string(folder.join(".cipo/cipo.toml")).ok()
}

/// The files that git would see, without the versions of nodes.
fn files(folder: &Path) -> BTreeMap<PathBuf, String> {
    let folders = [folder.join(".cipo"), folder.join(".cipo/nodes")];
    let files = folders
        .iter()
        .flat_map(|folder| fs::read_dir(folder).unwrap());
    let files = files
        .map(|file| file.unwrap().path())
        .filter(|path| path.is_file());
    let text = |path: &Path| {
        let text = fs::read_to_string(path).unwrap();
        let lines = text.lines().filter(|line| !line.starts_with("version = "));
        lines.collect::<Vec<_>>().join("\n")
    };
    files.map(|path| (path.clone(), text(&path))).collect()
}

fn kinds(folder: &Path) -> Vec<String> {
    let project = Project::load(folder).unwrap();
    let mut kinds: Vec<_> = project
        .edge_kinds()
        .into_iter()
        .map(str::to_owned)
        .collect();
    kinds.sort();
    kinds
}

#[test]
fn looks_are_written_down_when_a_kind_comes_or_goes() {
    let folder = shop(None);
    let folder = folder.path();
    let look = |kind: &str| Project::load(folder).unwrap().looks([]).of(kind);
    let (needs, groups) = (look("needs"), look("groups"));
    by_user(folder, add("groups", to("b"))).unwrap();
    assert_eq!(settings(folder), None, "both kinds were there");

    // It comes first by name, and would take the looks of the others.
    let done = by_user(folder, add("alternatives", to("a"))).unwrap();
    assert_eq!((look("needs"), look("groups")), (needs, groups));
    assert_eq!(look("alternatives").line, EdgeLinePattern::LongDashes);
    let sections = settings(folder).unwrap().matches("[edges.").count();
    assert_eq!(sections, 3);
    let project = Project::load(folder).unwrap();
    assert_eq!(done.loaded.project.settings, project.settings);

    let link = Link {
        to: "a".into(),
        ..match remove("c", "alternatives") {
            Command::RemoveEdge(link) => link,
            _ => unreachable!(),
        }
    };
    by_user(folder, Command::RemoveEdge(link)).unwrap();
    assert!(!settings(folder).unwrap().contains("alternatives"));
    assert_eq!((look("needs"), look("groups")), (needs, groups));
    by_user(folder, delete("b")).unwrap();
    assert_eq!(
        settings(folder).unwrap(),
        "",
        "the last edges went with their node"
    );
}

#[test]
fn comments_and_other_settings_survive() {
    let folder = shop(Some(LOOKS));
    let folder = folder.path();
    for command in [
        add("blocks", to("a")),
        restyle("groups"),
        recolor("groups"),
        rename("needs", "waits for"),
    ] {
        by_user(folder, command).unwrap();
        let text = settings(folder).unwrap();
        assert!(text.starts_with("# Our shop\nmax_working_agents = 3 # not more\n\n[edges."));
        assert!(text.contains("] # ask Ana\nline = \"dots\"\n"), "{text}");
    }
    assert!(
        settings(folder)
            .unwrap()
            .contains("\n[edges.\"waits for\"] # ask Ana")
    );
    assert_eq!(kinds(folder), ["blocks", "groups", "waits for"]);
    for id in ["a", "c"] {
        let text = fs::read_to_string(folder.join(format!(".cipo/nodes/{id}.md"))).unwrap();
        assert!(text.contains("# mine\ntitle"), "{text}");
    }
}

#[test]
fn another_colour_for_a_kind_is_written_down_and_keeps_its_pattern() {
    let folder = shop(Some(LOOKS));
    let folder = folder.path();
    let before = Project::load(folder).unwrap().looks([]).of("groups");
    by_user(folder, recolor("groups")).unwrap();
    let after = Project::load(folder).unwrap().looks([]).of("groups");
    assert_eq!((after.line, after.color), (before.line, EdgeColor::Green));
    let text = settings(folder).unwrap();
    assert!(text.contains("color = \"green\""), "{text}");
    assert!(text.contains("] # ask Ana\nline = \"dots\"\n"), "{text}");
    let needs = Project::load(folder).unwrap().looks([]).of("needs");
    assert_ne!(needs.color, EdgeColor::Green, "only that kind changes");
}

#[test]
fn a_change_to_a_kind_that_changes_nothing_leaves_no_trace() {
    let folder = shop(None);
    let folder = folder.path();
    let look = Project::load(folder).unwrap().looks([]).of("needs");
    let same = Command::EditKind {
        kind: "needs".into(),
        name: Some("needs".into()),
        line: Some(look.line),
        color: None,
    };
    by_user(folder, same).unwrap();
    assert_eq!(settings(folder), None);
    let same_color = Command::EditKind {
        kind: "needs".into(),
        name: None,
        line: None,
        color: Some(look.color),
    };
    by_user(folder, same_color).unwrap();
    assert_eq!(settings(folder), None);
    assert!(!folder.join(".cipo/.local/log.jsonl").exists());
}

/// One of each command that can be undone, on the edges of the shop.
fn everything() -> Vec<Command> {
    vec![
        add("groups", to("b")),
        add("blocks", to("a")),
        add("blocks", OtherEnd::NewNote("Pay".into())),
        remove("a", "groups"),
        remove("c", "needs"),
        rename("needs", "waits for"),
        rename("needs", "NEEDS"),
        restyle("groups"),
        recolor("groups"),
        delete("b"),
    ]
}

#[test]
fn undo_brings_every_file_back() {
    for settings in [None, Some(LOOKS)] {
        for command in everything() {
            let folder = shop(settings);
            let folder = folder.path();
            let before = files(folder);
            let done = by_user(folder, command.clone()).unwrap();
            assert_ne!(files(folder), before, "{command:?}");
            let offer = done.loaded.undo[0].clone();
            let undone = undo(folder, &offer, &Actor::User).unwrap().unwrap();
            assert_eq!(files(folder), before, "{command:?}");
            assert_eq!(self::settings(folder).as_deref(), settings);
            let project = Project::load(folder).unwrap();
            assert_eq!(undone.loaded.project.nodes, project.nodes);
            assert_eq!(undone.loaded.project.settings, project.settings);
        }
    }
}

/// A kind that would fall in two stays as it is.
#[test]
fn undo_leaves_everything_alone_if_what_it_is_about_has_changed_since() {
    let waits = "kind = \"waits for\"";
    for (edited, old, new, title) in [
        ("nodes/c.md", waits, "kind = \"blocks\"", "c"),
        ("nodes/c.md", "title = \"c\"", "title = \"c\" # mine", ""),
        ("cipo.toml", "# not more", "# mine", ""),
        ("cipo.toml", "dots", "dashes", "cipo.toml"),
        (
            "nodes/b.md",
            "edges = []",
            "edges = [{ to = \"a\", kind = \"waits for\" }]",
            "Waits for",
        ),
    ] {
        let folder = shop(Some(LOOKS));
        let folder = folder.path();
        let renamed = by_user(folder, rename("needs", "waits for")).unwrap();
        let file = folder.join(".cipo").join(edited);
        let text = fs::read_to_string(&file).unwrap();
        assert!(text.contains(old), "{text}");
        fs::write(&file, text.replace(old, new)).unwrap();
        let before = files(folder);
        let undone = undo(folder, &renamed.loaded.undo[0], &Actor::User).unwrap();
        if title.is_empty() {
            undone.unwrap();
            let text = fs::read_to_string(&file).unwrap();
            assert!(
                text.contains("# mine") && !text.contains("waits for"),
                "{text}"
            );
            continue;
        }
        let title = title.into();
        assert_eq!(undone.unwrap_err(), Refusal::Moved { title });
        assert_eq!(files(folder), before);
    }
}

/// The second edit makes the undo go around the exact text from before.
#[test]
fn a_kind_keeps_its_look_when_its_name_comes_back() {
    let folder = shop(None);
    let folder = folder.path();
    let look = |kind: &str| Project::load(folder).unwrap().looks([]).of(kind);
    let needs = look("needs");
    let renamed = by_user(folder, rename("needs", "zeta")).unwrap();
    by_user(folder, remove("a", "groups")).unwrap();
    undo(folder, &renamed.loaded.undo[0], &Actor::User)
        .unwrap()
        .unwrap();
    assert_eq!(
        (kinds(folder), look("needs")),
        (vec!["needs".into()], needs)
    );
    let settings = settings(folder).unwrap();
    assert!(settings.contains("[edges.needs]") && !settings.contains("zeta"));
}

/// Only a hand writes two names that differ in case.
#[test]
fn kinds_that_look_alike_already_do_not_end_undo() {
    let folder = sample(&[("a", "b needs, c Needs"), ("b", ""), ("c", ""), ("d", "")]);
    let folder = folder.path();
    let deleted = by_user(folder, delete("d")).unwrap().loaded;
    undo(folder, &deleted.undo[0], &Actor::User)
        .unwrap()
        .unwrap();

    // Here the undo itself would make them.
    let folder = sample(&[("a", "b needs"), ("b", ""), ("c", "b groups")]);
    let folder = folder.path();
    let removed = by_user(folder, remove("a", "needs")).unwrap().loaded;
    by_user(folder, add("Needs", to("a"))).unwrap();
    let refused = undo(folder, &removed.undo[0], &Actor::User).unwrap();
    assert!(matches!(refused, Err(Refusal::Moved { .. })));
}

fn plan(folder: &Path, command: Command) -> Plan {
    super::plan(folder, command, &Actor::User, &ProgramStatuses::new())
        .unwrap()
        .unwrap()
}

#[test]
fn a_rename_that_was_interrupted_is_finished() {
    for command in everything() {
        for stop in 0.. {
            let folder = shop(Some(LOOKS));
            let folder = folder.path();
            let plan = plan(folder, command.clone());
            if stop > steps(&plan.entry).count() {
                break;
            }
            write_down(folder, &plan.entry).unwrap();
            for step in steps(&plan.entry).take(stop) {
                step.take(folder).unwrap();
            }
            let project = load(folder).unwrap().project;
            assert_eq!(project.nodes, plan.after.nodes, "{command:?}, {stop}");
            assert_eq!(project.settings, plan.after.settings, "{command:?}, {stop}");
        }
    }
}

/// Whatever is edited, and whenever, a kind never falls in two.
#[test]
fn a_rename_that_was_interrupted_gives_way_to_an_edit_as_a_whole() {
    for edited in ["nodes/a.md", "nodes/c.md", "cipo.toml"] {
        for stop in 0..=3 {
            let folder = shop(Some(LOOKS));
            let folder = folder.path();
            let plan = plan(folder, rename("needs", "waits for"));
            assert_eq!(plan.entry.files.len(), 3);
            write_down(folder, &plan.entry).unwrap();
            for step in steps(&plan.entry).take(stop) {
                step.take(folder).unwrap();
            }
            let file = folder.join(".cipo").join(edited);
            let text = fs::read_to_string(&file).unwrap() + "# By hand\n";
            fs::write(&file, &text).unwrap();
            let kinds = kinds(folder);
            assert_eq!(kinds.len(), 2, "{edited}, {stop}: {kinds:?}");
            assert_eq!(fs::read_to_string(&file).unwrap(), text, "{edited}, {stop}");
            assert!(!pending_file(folder).exists());
        }
    }
}

/// Without any crash, an editor can save just after the project was read.
#[test]
fn a_rename_does_not_overwrite_an_edit_made_while_deciding() {
    for (edited, title) in [("nodes/c.md", "c"), ("cipo.toml", "cipo.toml")] {
        let folder = shop(Some(LOOKS));
        let folder = folder.path();
        let plan = plan(folder, rename("needs", "waits for"));
        let file = folder.join(".cipo").join(edited);
        let text = fs::read_to_string(&file).unwrap();
        fs::write(&file, text + "# By hand\n").unwrap();
        let before = files(folder);
        let refused = plan.carry_out(folder).unwrap().unwrap_err();
        let title = title.into();
        assert_eq!(refused, Refusal::Changed { title });
        assert_eq!(files(folder), before);
    }
}

#[test]
fn edges_can_change_while_the_settings_cannot_be_used() {
    let folder = shop(Some("[edges.needs]\nline = \"wavy\"\n"));
    let folder = folder.path();
    let text = settings(folder);
    by_user(folder, add("blocks", to("a"))).unwrap();
    by_user(folder, remove("a", "groups")).unwrap();
    let refused = by_user(folder, rename("needs", "x"))
        .unwrap_err()
        .to_string();
    let reason = "Kinds can't be changed: cipo.toml, line 2: \"wavy\" isn't a line pattern";
    assert!(refused.starts_with(reason), "{refused}");
    assert_eq!((settings(folder), kinds(folder).len()), (text, 2));

    // Behind a link they can be read, but a project from somebody else could lead anywhere.
    let folder = shop(None);
    let outside = folder.path().join("cipo.toml");
    fs::write(&outside, LOOKS).unwrap();
    symlink(&outside, folder.path().join(".cipo/cipo.toml")).unwrap();
    by_user(folder.path(), add("blocks", to("a"))).unwrap();
    let nothing = ProgramStatuses::new();
    let error = change(folder.path(), restyle("needs"), &Actor::User, &nothing).map(drop);
    assert!(error.is_ok(), "it has dots already");
    let error = change(folder.path(), restyle("groups"), &Actor::User, &nothing).unwrap_err();
    assert!(
        format!("{error:#}").contains("cipo.toml is a link"),
        "{error:#}"
    );
    assert_eq!(fs::read_to_string(outside).unwrap(), LOOKS);
}

#[test]
fn a_new_node_with_a_new_kind_gets_its_look_too() {
    let folder = shop(None);
    let new = NewNode {
        kind: Kind::Note,
        title: "d".into(),
        text: String::new(),
        from: Some(Source {
            node: "a".into(),
            kind: "blocks".into(),
        }),
    };
    by_user(folder.path(), Command::Create(new)).unwrap();
    assert!(settings(folder.path()).unwrap().contains("[edges.blocks]"));
}

#[test]
fn a_moved_edge_can_be_undone() {
    let folder = shop(None);
    let folder = folder.path();
    let moving = crate::EdgeMove {
        link: Link {
            from: "a".into(),
            to: "b".into(),
            kind: "needs".into(),
        },
        to: crate::Moved::Under("c".into()),
    };
    let refused = change(
        folder,
        Command::MoveEdge(moving.clone()),
        &Actor::User,
        &ProgramStatuses::new(),
    );
    assert!(
        matches!(refused.unwrap(), Err(Refusal::SameEdge(_))),
        "c needs b already"
    );
    let moving = crate::EdgeMove {
        link: Link {
            kind: "groups".into(),
            ..moving.link
        },
        ..moving
    };
    let moved = change(
        folder,
        Command::MoveEdge(moving),
        &Actor::User,
        &ProgramStatuses::new(),
    );
    let moved = moved.unwrap().unwrap();
    let kinds = |project: &Project, id: &str| {
        let node = project.get(id).unwrap();
        node.edges
            .iter()
            .map(|e| e.kind.clone())
            .collect::<Vec<_>>()
    };
    assert_eq!(kinds(&moved.loaded.project, "a"), ["needs"]);
    assert_eq!(kinds(&moved.loaded.project, "c"), ["needs", "groups"]);
    let offer = &moved.loaded.undo[0];
    let undone = undo(folder, offer, &Actor::User).unwrap().unwrap();
    assert_eq!(kinds(&undone.loaded.project, "a"), ["needs", "groups"]);
    assert_eq!(kinds(&undone.loaded.project, "c"), ["needs"]);
}
