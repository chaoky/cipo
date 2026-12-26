use super::*;
use crate::{ChangeableFile, FileProblem, Moved, NodeRunState, map::graph::tests::project};

pub(crate) fn terminal_of(id: &str) -> RexTerminalAddress {
    ("s".to_owned(), format!("of {id}")).into()
}

fn local(nodes: &[&str]) -> LocalRunningState {
    let running = |id: &&str| {
        let terminal = Some(terminal_of(id));
        let claude_session = Some("talk".into());
        let running = NodeRunState {
            terminal,
            claude_session,
            ..Default::default()
        };
        (id.to_string(), running)
    };
    LocalRunningState {
        nodes: nodes.iter().map(running).collect(),
        ..Default::default()
    }
}

fn agent(id: &str) -> Actor {
    Actor::Agent(id.into())
}

fn delete(id: &str) -> Command {
    Command::Delete {
        node: id.into(),
        seen: None,
    }
}

fn archive(id: &str) -> Command {
    Command::Archive {
        node: id.into(),
        kind: "Leads to".into(),
    }
}

fn nothing_new(node: &Node) -> Edit {
    Edit {
        node: node.id.clone(),
        seen: node.version(),
        title: None,
        text: None,
        dir: None,
    }
}

fn new(title: &str, from: Option<(&str, &str)>) -> NewNode {
    NewNode {
        kind: Kind::Note,
        title: title.into(),
        text: "Text".into(),
        from: from.map(|(node, kind)| Source {
            node: node.into(),
            kind: kind.into(),
        }),
    }
}

fn saved<'a>(change: &'a Change) -> Vec<&'a Node> {
    let node = |write: &'a Write| match write {
        Write::Save(node) => Some(node),
        Write::Remove(_) => None,
    };
    change.writes.iter().filter_map(node).collect()
}

/// What deleting `a` is refused for, after checking that `available` says the same.
fn refused(
    local: &LocalRunningState,
    programs: &ProgramStatuses,
    kind: Kind,
    actor: &Actor,
) -> Option<Refusal> {
    let mut project = project(&[("a", "b"), ("b", "")]);
    project.nodes[0].kind = kind;
    let now = RuleContext {
        project: &project,
        local,
        programs,
        conversation_states: &NO_CONVERSATION_STATES,
        has_rex: true,
    };
    let node = &project.nodes[0];
    for Action { verb, refused } in available(&now, node, "leads to", actor) {
        let command = match verb {
            Verb::Create => Command::Create(new("X", Some(("a", "leads to")))),
            Verb::Edit => Command::Edit(Edit {
                title: Some("New".into()),
                ..nothing_new(node)
            }),
            Verb::Delete => delete("a"),
            Verb::Sleep => Command::Sleep { node: "a".into() },
            Verb::Archive => archive("a"),
            // It's no command, and never refused while Rex is there.
            Verb::Recap => continue,
            // An edit of the folder, once git has made the worktree.
            Verb::Worktree => continue,
            _ => unreachable!("menus don't have it"),
        };
        assert_eq!(apply(&now, command, actor).err(), refused);
    }
    apply(&now, delete("a"), actor).err()
}

#[test]
fn a_menu_and_the_change_itself_agree() {
    let (runs, nothing) = (local(&["a"]), LocalRunningState::default());
    let says = |program| ProgramStatuses::from([(terminal_of("a"), program)]);
    let title = || "a".to_owned();
    for kind in [Kind::Agent, Kind::Note, Kind::Terminal] {
        for actor in [Actor::User, agent("b")] {
            let refused = |local, programs| refused(local, &programs, kind, &actor);
            assert_eq!(
                refused(&runs, says(ProgramStatus::Working("a test".into()))),
                Some(Refusal::Working {
                    title: title(),
                    kind,
                    doing: "a test".into()
                })
            );
            assert_eq!(
                refused(&runs, ProgramStatuses::new()),
                Some(Refusal::Unknown)
            );
            let older = [(terminal_of("a before"), ProgramStatus::Resting)];
            assert_eq!(refused(&runs, older.into()), Some(Refusal::Unknown));
            assert_eq!(refused(&runs, says(ProgramStatus::Resting)), None);
            assert_eq!(
                refused(&runs, says(ProgramStatus::Unsent)),
                Some(Refusal::Unsent { title: title() })
            );
            assert_eq!(refused(&nothing, ProgramStatuses::new()), None);
        }
        // An agent is working when it asks, whatever Rex says.
        for programs in [says(ProgramStatus::Resting), ProgramStatuses::new()] {
            let own = refused(&runs, &programs, kind, &agent("a"));
            assert_eq!(own, Some(Refusal::Own(Verb::Delete)));
        }
    }
}

#[test]
fn deleting_takes_the_edges_along_and_closes_the_program() {
    let project = project(&[("a", "b c b:groups"), ("b", "c"), ("c", "")]);
    let now = RuleContext {
        project: &project,
        local: &local(&["b"]),
        programs: &[(terminal_of("b"), ProgramStatus::Resting)].into(),
        conversation_states: &NO_CONVERSATION_STATES,
        has_rex: true,
    };
    let change = apply(&now, delete("b"), &Actor::User).unwrap();
    let [a] = saved(&change)[..] else {
        panic!("only one node leads to it");
    };
    assert_eq!((&a.id[..], a.version, a.edges.len()), ("a", 2, 1));
    assert!(matches!(change.writes.last(), Some(Write::Remove(id)) if id == "b"));
    let terminal = now.local.nodes["b"].terminal.clone().unwrap();
    assert_eq!(change.effects, [Effect::Close(terminal)]);
    let nobody = apply(&now, delete("x"), &Actor::User).unwrap_err();
    assert_eq!(nobody, Refusal::NoNode("x".into()));
}

#[test]
fn a_node_that_changed_since_it_was_read_is_left_alone() {
    let before = project(&[("a", ""), ("b", "")]);
    let seen = Some(before.nodes[0].version());
    let try_after = |change: fn(&mut Node)| {
        let mut project = before.clone();
        change(&mut project.nodes[0]);
        let now = RuleContext {
            project: &project,
            local: &LocalRunningState::default(),
            programs: &ProgramStatuses::new(),
            conversation_states: &NO_CONVERSATION_STATES,
            has_rex: true,
        };
        let node = "a".into();
        apply(&now, Command::Delete { node, seen }, &Actor::User).err()
    };
    let changed = |title: &str| {
        let title = title.into();
        Some(Refusal::Changed { title })
    };
    assert_eq!(try_after(|_| {}), None);
    // By hand, which leaves the number.
    assert_eq!(try_after(|a| a.body = "New".into()), changed("a"));
    assert_eq!(try_after(|a| a.title = "New".into()), changed("New"));
    assert_eq!(try_after(|a| a.dir = Some("x".into())), changed("a"));
    let edge = |a: &mut Node| {
        *a = with_edge(
            a,
            Edge {
                to: "b".into(),
                kind: "needs".into(),
            },
        )
    };
    assert_eq!(try_after(edge), None);
}

#[test]
fn an_edit_changes_what_it_names_and_nothing_else() {
    let mut project = project(&[("a", "b"), ("b", ""), ("c", "")]);
    project.nodes[0].body = "Old".into();
    project.nodes[1].kind = Kind::Agent;
    project.nodes[2].kind = Kind::Terminal;
    let now = RuleContext {
        project: &project,
        // It works, and Rex doesn't answer.
        local: &local(&["a", "b"]),
        programs: &ProgramStatuses::new(),
        conversation_states: &NO_CONVERSATION_STATES,
        has_rex: true,
    };
    let [note, by, shell] = &project.nodes[..] else {
        panic!("three nodes");
    };
    let try_as = |actor: &Actor, edit: Edit| apply(&now, Command::Edit(edit), actor);
    let edit = |edit: Edit| try_as(&Actor::User, edit);
    let some = |text: &str| Some(text.to_owned());

    let renamed = Edit {
        title: some(" New "),
        ..nothing_new(note)
    };
    let change = edit(renamed.clone()).unwrap();
    let expected = Node {
        title: "New".into(),
        version: note.version + 1,
        ..note.clone()
    };
    assert_eq!(saved(&change), [&expected]);
    let own = Edit {
        dir: some("shop"),
        text: some("Recap"),
        ..nothing_new(by)
    };
    let change = try_as(&agent("b"), own).unwrap();
    let [agent] = saved(&change)[..] else {
        panic!("only its own node");
    };
    assert_eq!(
        (agent.dir.as_deref(), &agent.body[..]),
        (Some("shop"), "Recap")
    );

    // Files are trimmed, so this is the same text.
    let same = Edit {
        text: some("Old\n"),
        title: some("a"),
        ..nothing_new(note)
    };
    assert!(edit(same).unwrap().writes.is_empty());

    let stale = Edit {
        seen: by.version(),
        ..renamed
    };
    let title = "a".into();
    assert_eq!(edit(stale).unwrap_err(), Refusal::Changed { title });
    let nobody = Edit {
        node: "x".into(),
        ..nothing_new(note)
    };
    assert_eq!(edit(nobody).unwrap_err(), Refusal::NoNode("x".into()));
    let nothing = nothing_new(note);
    let with = |title, text, dir| Edit {
        title,
        text,
        dir,
        ..nothing_new(note)
    };
    for (wrong, reason) in [
        (nothing, "Give a title, a text or a folder to change."),
        (with(some(" "), None, None), "A title can't be empty."),
        (with(some("a\nb"), None, None), "A title is one line."),
        (with(None, None, some("")), "A folder can't be empty."),
        (
            Edit {
                text: some("x"),
                ..nothing_new(shell)
            },
            "A terminal has no text.",
        ),
    ] {
        assert_eq!(edit(wrong).unwrap_err(), Refusal::Wrong(reason.into()));
    }
}

#[test]
fn an_agent_gets_a_text_only_once_it_has_a_conversation() {
    let mut project = project(&[("a", "")]);
    project.nodes[0].kind = Kind::Agent;
    let mut local = LocalRunningState::default();
    let edited = |project: &Project, local: &LocalRunningState| {
        let now = RuleContext {
            project,
            local,
            programs: &ProgramStatuses::new(),
            conversation_states: &NO_CONVERSATION_STATES,
            has_rex: true,
        };
        let recap = Edit {
            text: Some("Recap".into()),
            ..nothing_new(&project.nodes[0])
        };
        apply(&now, Command::Edit(recap), &agent("b"))
    };
    // Otherwise it could never start: it would look like a recap from another computer.
    let why = "An agent has no text before its first conversation.";
    assert_eq!(
        edited(&project, &local).unwrap_err(),
        Refusal::Wrong(why.into())
    );
    local.nodes.entry("a".into()).or_default().claude_session = Some("talk".into());
    edited(&project, &local).unwrap();
    // One from another computer.
    project.nodes[0].body = "Old".into();
    edited(&project, &LocalRunningState::default()).unwrap();
}

#[test]
fn a_new_node_gets_its_edge_and_its_folder() {
    let mut project = project(&[("a", "b:needs"), ("b", "")]);
    project.nodes[0].dir = Some("shop".into());
    let now = RuleContext {
        project: &project,
        local: &LocalRunningState::default(),
        programs: &ProgramStatuses::new(),
        conversation_states: &NO_CONVERSATION_STATES,
        has_rex: true,
    };
    let create = |new| apply(&now, Command::Create(new), &agent("a"));
    let change = create(new("Payments", Some(("a", "Needs")))).unwrap();
    let [node, a] = saved(&change)[..] else {
        panic!("the new node first, and then what leads to it");
    };
    assert_eq!((&node.title[..], &node.body[..]), ("Payments", "Text"));
    assert_eq!(
        (&node.id, node.dir.as_deref()),
        (&change.node, Some("shop"))
    );
    let last = a.edges.last().unwrap();
    assert_eq!(
        (&last.to, &last.kind[..], a.version),
        (&node.id, "needs", 2)
    );
    assert_eq!(saved(&create(new("Alone", None)).unwrap()).len(), 1);

    let nobody = create(new("X", Some(("nobody", "needs")))).unwrap_err();
    assert_eq!(nobody, Refusal::NoNode("nobody".into()));
    let agent_with_text = NewNode {
        kind: Kind::Agent,
        ..new("X", None)
    };
    for (wrong, reason) in [
        (new("X", Some(("a", " "))), "A kind of edge can't be empty."),
        (new("  ", None), "A title can't be empty."),
        (new("a\nb", None), "A title is one line."),
        (
            agent_with_text,
            "Only a note can be given a text. Agents and terminals start empty.",
        ),
    ] {
        assert_eq!(create(wrong).unwrap_err(), Refusal::Wrong(reason.into()));
    }
}

#[test]
fn a_new_id_is_nobodys_and_never_was() {
    let ids = ["a", "gone", "gone", "free"];
    let project = project(&[("a", "")]);
    let local = local(&["gone"]);
    let taken = |id: &str| project.get(id).is_some() || local.nodes.contains_key(id);
    assert_eq!(first_free(taken, |n| ids[n as usize].into()), "free");

    // With all but a few IDs taken by deleted nodes, only those few are given out.
    let all = (0..=u16::MAX).map(|n| format!("{n:04x}"));
    let nodes = all
        .skip(64)
        .map(|id| (id, NodeRunState::default()))
        .collect();
    let now = RuleContext {
        project: &project,
        local: &LocalRunningState {
            nodes,
            ..Default::default()
        },
        programs: &ProgramStatuses::new(),
        conversation_states: &NO_CONVERSATION_STATES,
        has_rex: true,
    };
    let id = free_id(&now, "New");
    assert!(id < "0040".into(), "{id}");

    // Nor is one that's archived, or whose file is broken, or in the trash, or that an edge still
    // leads to.
    let mut damaged = project.clone();
    damaged.nodes[0].edges = (0..30)
        .map(|n| Edge {
            to: format!("{n:04x}"),
            kind: "needs".into(),
        })
        .collect();
    damaged.broken = (30..60)
        .map(|n| FileProblem {
            place: ChangeableFile::Node(format!("{n:04x}")),
            reason: "?".into(),
        })
        .collect();
    damaged.archived = damaged.nodes.split_off(0);
    let trashed = LocalRunningState {
        trashed: (60..62).map(|n| format!("{n:04x}")).collect(),
        ..now.local.clone()
    };
    let id = free_id(
        &RuleContext {
            project: &damaged,
            local: &trashed,
            ..now
        },
        "New",
    );
    assert!("003e" <= &id[..] && id < "0040".into(), "{id}");
}

/// One node of this kind, with this text.
fn kinds(kind: Kind, body: &str) -> Project {
    let mut project = project(&[("a", "")]);
    project.nodes[0].kind = kind;
    project.nodes[0].body = body.into();
    project
}

/// What the menu says about these two, or nothing if it doesn't have them.
fn offered(project: &Project, now: &RuleContext) -> Vec<(Verb, Option<Refusal>)> {
    let actions = available(now, &project.nodes[0], "leads to", &Actor::User).into_iter();
    let ours = [Verb::Resume, Verb::Sleep, Verb::Recap];
    let actions = actions.filter(|action| ours.contains(&action.verb));
    actions
        .map(|action| (action.verb, action.refused))
        .collect()
}

#[test]
fn an_agent_can_sleep_and_recap_or_resume() {
    let title = || "a".to_owned();
    let (starting, off) = (local(&["a"]), LocalRunningState::default());
    let mut on = starting.clone();
    on.nodes.get_mut("a").unwrap().socket = Some("/tmp/1.sock".into());
    let offered = |kind,
                   body,
                   local: &LocalRunningState,
                   program: Option<ProgramStatus>,
                   conversation_state,
                   has_rex| {
        let project = kinds(kind, body);
        let programs = program.map(|program| (terminal_of("a"), program));
        let now = RuleContext {
            project: &project,
            local,
            programs: &programs.into_iter().collect(),
            conversation_states: &[("a".to_owned(), conversation_state)].into(),
            has_rex,
        };
        let sleep = Command::Sleep { node: "a".into() };
        let offered = offered(&project, &now);
        if let [(Verb::Sleep, refused), ..] = &offered[..] {
            assert_eq!(apply(&now, sleep, &Actor::User).err(), *refused);
        }
        offered
    };
    let agent = |body, local, program, conversation_state| {
        offered(Kind::Agent, body, local, program, conversation_state, true)
    };
    assert_eq!(
        agent("Text", &off, None, ConversationState::Here),
        [(Verb::Resume, None)]
    );
    assert_eq!(
        agent("", &off, None, ConversationState::New),
        [],
        "opening it does"
    );
    let mut slept = local(&["a"]);
    slept.nodes.get_mut("a").unwrap().terminal = None;
    for conversation_state in [ConversationState::Here, ConversationState::New] {
        assert_eq!(
            agent("", &slept, None, conversation_state),
            [(Verb::Resume, None)]
        );
    }
    let expired = Some(Refusal::Expired { title: title() });
    for body in ["", "Text"] {
        let resume = agent(body, &slept, None, ConversationState::Expired);
        assert_eq!(resume, [(Verb::Resume, expired.clone())]);
    }
    let elsewhere = Some(Refusal::Elsewhere { title: title() });
    assert_eq!(
        agent("Text", &off, None, ConversationState::Elsewhere),
        [(Verb::Resume, elsewhere)]
    );
    assert_eq!(
        offered(
            Kind::Agent,
            "Text",
            &off,
            None,
            ConversationState::Here,
            false
        ),
        [(Verb::Resume, Some(Refusal::NoRex))]
    );

    let doing = || "1 shell still running".to_owned();
    let working = Refusal::Working {
        title: title(),
        kind: Kind::Agent,
        doing: doing(),
    };
    assert_eq!(
        working.to_string(),
        "\"a\" is working: 1 shell still running."
    );
    let command = Refusal::Working {
        title: title(),
        kind: Kind::Terminal,
        doing: String::new(),
    };
    assert_eq!(command.to_string(), "\"a\" is running a command.");
    for (program, refused) in [
        (Some(ProgramStatus::Resting), None),
        (Some(ProgramStatus::Working(doing())), Some(working)),
        (
            Some(ProgramStatus::Unsent),
            Some(Refusal::Unsent { title: title() }),
        ),
        (None, Some(Refusal::Unknown)),
    ] {
        let sleep = agent("Text", &on, program, ConversationState::Here);
        assert_eq!(sleep, [(Verb::Sleep, refused), (Verb::Recap, None)]);
    }
    let early = agent(
        "",
        &starting,
        Some(ProgramStatus::Resting),
        ConversationState::New,
    );
    assert_eq!(early, [(Verb::Sleep, None)], "it can't take messages yet");
    let ended = agent(
        "Text",
        &on,
        Some(ProgramStatus::Ended),
        ConversationState::Here,
    );
    assert_eq!(ended, [(Verb::Sleep, None)], "nobody is there to write one");
    let away = offered(
        Kind::Agent,
        "Text",
        &on,
        None,
        ConversationState::Here,
        false,
    );
    assert_eq!(away[1], (Verb::Recap, Some(Refusal::NoRex)));
    for kind in [Kind::Note, Kind::Terminal] {
        let resting = Some(ProgramStatus::Resting);
        assert_eq!(
            offered(kind, "", &on, resting, ConversationState::New, true),
            []
        );
    }
}

#[test]
fn an_agent_cannot_put_itself_to_sleep_but_can_close_a_terminal() {
    let project = kinds(Kind::Terminal, "");
    let now = RuleContext {
        project: &project,
        local: &local(&["a"]),
        programs: &[(terminal_of("a"), ProgramStatus::Resting)].into(),
        conversation_states: &NO_CONVERSATION_STATES,
        has_rex: true,
    };
    let sleep = |by: &str| apply(&now, Command::Sleep { node: "a".into() }, &agent(by));
    assert_eq!(
        sleep("b").unwrap().effects,
        [Effect::Close(terminal_of("a"))]
    );
    let own = sleep("a").unwrap_err();
    assert!(own.to_string().ends_with("The user can put it to sleep."));
}

#[test]
fn an_edge_moves_to_another_source_or_place_but_never_into_its_own_inside() {
    let project = project(&[("a", "b c d"), ("b", "e"), ("c", ""), ("d", ""), ("e", "")]);
    let (local, programs) = (LocalRunningState::default(), ProgramStatuses::new());
    let now = RuleContext {
        project: &project,
        local: &local,
        programs: &programs,
        conversation_states: &NO_CONVERSATION_STATES,
        has_rex: true,
    };
    let moving = |from: &str, to: &str, moved| {
        let link = Link {
            from: from.into(),
            to: to.into(),
            kind: "leads to".into(),
        };
        let command = Command::MoveEdge(crate::EdgeMove { link, to: moved });
        apply(&now, command, &Actor::User)
    };
    let targets = |node: &Node| node.edges.iter().map(|e| e.to.clone()).collect::<Vec<_>>();

    let change = moving("a", "d", Moved::At(0)).unwrap();
    assert_eq!(targets(saved(&change)[0]), ["d", "b", "c"]);
    let change = moving("a", "b", Moved::At(9)).unwrap();
    assert_eq!(
        targets(saved(&change)[0]),
        ["c", "d", "b"],
        "past the end is last"
    );

    let change = moving("a", "c", Moved::Under("b".into())).unwrap();
    let [old, new] = saved(&change)[..] else {
        panic!()
    };
    assert_eq!(
        (targets(old), targets(new)),
        (vec!["b".into(), "d".into()], vec!["e".into(), "c".into()])
    );
    assert!(Verb::MoveEdge.is_destructive(&Actor::User));

    let between_a_and_its_first = Moved::UnderAtPlace {
        new_source: "a".into(),
        place: 0,
    };
    let change = moving("b", "e", between_a_and_its_first).unwrap();
    let [old, new] = saved(&change)[..] else {
        panic!()
    };
    assert_eq!(
        (targets(old), targets(new)),
        (vec![], vec!["e".into(), "b".into(), "c".into(), "d".into()]),
        "at the place it was dropped, not last"
    );

    assert_eq!(
        moving("a", "b", Moved::Under("e".into())).err(),
        Some(Refusal::IntoItself { title: "b".into() })
    );
    assert_eq!(
        moving("a", "b", Moved::Under("b".into())).err(),
        Some(Refusal::OwnEdge)
    );
    assert!(matches!(
        moving("c", "a", Moved::At(0)),
        Err(Refusal::NoEdge(_))
    ));
}
