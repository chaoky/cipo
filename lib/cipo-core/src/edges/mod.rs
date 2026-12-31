//! What the commands about edges and their kinds change. Every kind works alike: none has rules of its own.

pub(crate) mod kinds;
pub(crate) mod moves;
pub(crate) mod offers;
pub(crate) mod sections;

use crate::{
    Actor, Detail, Edge, EdgeColor, EdgeDirection, EdgeLinePattern, Kind, Link, NewEdge, NewNode,
    Node, OtherEnd, Refusal, RuleContext, Verb, command::Change, command::Write, command::allowed,
    command::edge_kind, command::one_line, command::plan, command::with_edge,
    edges::kinds::Restyle, is_same_kind, label,
};

pub(crate) fn add(now: &RuleContext, new: NewEdge, actor: &Actor) -> Result<Change, Refusal> {
    let find = |id: &str| allowed(now, Verb::AddEdge, id, actor);
    let node = find(&new.node)?;
    let kind = edge_kind(now.project, &new.kind)?;
    let line = new.line.filter(|_| now.project.find_kind(&kind).is_none());
    let restyle = line.map(|line| Restyle {
        kind: kind.clone(),
        was: None,
        line: Some(line),
        color: None,
    });
    let (writes, detail) = match new.other {
        OtherEnd::Node(other) => between(node, new.way, find(&other)?, kind)?,
        OtherEnd::NewNote(title) => {
            let note = NewNode {
                kind: Kind::Note,
                title,
                text: String::new(),
                from: None,
            };
            let note = plan(now, note, Some(node))?;
            let title = note.title.clone();
            (
                with_note(node, new.way, note, kind),
                Some(Detail::NewNote { title }),
            )
        }
    };
    Ok(Change {
        node: node.id.clone(),
        writes,
        detail,
        restyle,
        ..Change::new(Verb::AddEdge)
    })
}

/// Like `add`, with the new edge at `place_among_its_kind` among its source's edges of that kind. Only for an edge
/// that goes out of `new.node` to a node that's there.
pub(crate) fn add_at_place(
    now: &RuleContext,
    new: NewEdge,
    place_among_its_kind: usize,
    actor: &Actor,
) -> Result<Change, Refusal> {
    let source = new.node.clone();
    let mut change = add(now, new, actor)?;
    for write in &mut change.writes {
        if let Write::Save(node) = write
            && node.id == source
            && let Some(added) = node.edges.last().cloned()
        {
            moves::put_edge_at_place_among_its_kind(node, &added, place_among_its_kind);
        }
    }
    Ok(change)
}

fn between(
    node: &Node,
    way: EdgeDirection,
    other: &Node,
    kind: String,
) -> Result<(Vec<Write>, Option<Detail>), Refusal> {
    if other.id == node.id {
        return Err(Refusal::OwnEdge);
    }
    let (from, to) = match way {
        EdgeDirection::Out => (node, other),
        EdgeDirection::In => (other, node),
    };
    let edge = Edge {
        to: to.id.clone(),
        kind,
    };
    if from.edges.contains(&edge) {
        return Err(Refusal::SameEdge(named(&edge.kind, &from.title, &to.title)));
    }
    let detail = Detail::Edge {
        from: from.title.clone(),
        to: to.title.clone(),
    };
    Ok((vec![Write::Save(with_edge(from, edge))], Some(detail)))
}

/// The note comes before an edge that leads to it.
fn with_note(node: &Node, way: EdgeDirection, note: Node, kind: String) -> Vec<Write> {
    match way {
        EdgeDirection::Out => {
            let to = note.id.clone();
            let source = with_edge(node, Edge { to, kind });
            vec![Write::Save(note), Write::Save(source)]
        }
        EdgeDirection::In => {
            let to = node.id.clone();
            let edges = vec![Edge { to, kind }];
            vec![Write::Save(Node { edges, ..note })]
        }
    }
}

pub(crate) fn remove(now: &RuleContext, link: &Link, actor: &Actor) -> Result<Change, Refusal> {
    let from = allowed(now, Verb::RemoveEdge, &link.from, actor)?;
    let to = match now.project.find(&link.to) {
        // An edge that's there all the same can go.
        Err(Refusal::NoNode(id)) if from.edges.iter().any(|edge| edge.to == id) => id,
        to => to?.title.clone(),
    };
    let titles = Detail::Edge {
        from: from.title.clone(),
        to: to.clone(),
    };
    let mut edges = from.edges.iter().filter(|edge| edge.to == link.to);
    let exact = edges.clone().find(|edge| edge.kind == link.kind);
    let edge = exact.or_else(|| edges.find(|edge| is_same_kind(&edge.kind, link.kind.trim())));
    let edge = edge.ok_or_else(|| Refusal::NoEdge(named(&link.kind, &from.title, &to)))?;
    let mut source = from.clone();
    source.edges.retain(|other| other != edge);
    source.version += 1;
    Ok(Change {
        node: from.id.clone(),
        writes: vec![Write::Save(source)],
        detail: Some(titles),
        ..Change::new(Verb::RemoveEdge)
    })
}

/// Gives a kind another name, line or colour, for every edge that has it. Without a difference, there's
/// nothing to write.
pub(crate) fn edit_kind(
    now: &RuleContext,
    kind: &str,
    name: Option<&str>,
    line: Option<EdgeLinePattern>,
    color: Option<EdgeColor>,
) -> Result<Change, Refusal> {
    if name.is_none() && line.is_none() && color.is_none() {
        let reason = "Give a name, a line pattern or a colour to change.";
        return Err(Refusal::Wrong(reason.into()));
    }
    let known = now.project.find_kind(kind);
    let was = known.ok_or_else(|| Refusal::NoKind(kind.trim().into()))?;
    let name = name
        .map(|name| one_line(name, "A kind of edge"))
        .transpose()?;
    let name = name.unwrap_or_else(|| was.into());
    let mut others = now
        .project
        .edge_kinds()
        .into_iter()
        .filter(|kind| *kind != was);
    if name != was
        && let Some(other) = others.find(|kind| is_same_kind(kind, &name))
    {
        return Err(Refusal::KindExists(label(other)));
    }
    if let Some(problem) = &now.project.settings_problem {
        return Err(Refusal::Settings(problem.clone()));
    }
    let look_now = now.project.looks([]).of(was);
    let line = line.filter(|line| look_now.line != *line);
    let color = color.filter(|color| look_now.color != *color);
    let renamed = (name != was).then(|| was.to_owned());
    let detail = renamed.as_ref().map(|was| Detail::Renamed {
        from: was.clone(),
        to: name.clone(),
    });
    let sources = now.project.all().filter(|_| renamed.is_some());
    let sources = sources.filter(|node| node.edges.iter().any(|edge| edge.kind == was));
    Ok(Change {
        kind: Some(was.into()),
        writes: sources
            .map(|node| Write::Save(with_kind(node, was, &name)))
            .collect(),
        detail,
        restyle: (renamed.is_some() || line.is_some() || color.is_some()).then_some(Restyle {
            kind: name,
            was: renamed,
            line,
            color,
        }),
        ..Change::new(Verb::EditKind)
    })
}

fn with_kind(node: &Node, old: &str, new: &str) -> Node {
    let mut node = node.clone();
    let edges = node.edges.iter_mut().filter(|edge| edge.kind == old);
    edges.for_each(|edge| edge.kind = new.into());
    node.version += 1;
    node
}

/// As the user reads it.
fn named(kind: &str, from: &str, to: &str) -> Link {
    Link {
        from: from.into(),
        to: to.into(),
        kind: label(kind),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{
        Command, LocalRunningState, NodeRunState, ProgramStatus, ProgramStatuses, Project,
        command::NO_CONVERSATION_STATES, command::apply, command::tests::terminal_of,
        map::graph::tests::project,
    };

    fn sample() -> Project {
        let mut project = project(&[("a", "b:needs c:needs"), ("b", "c:groups"), ("c", "")]);
        project.nodes[0].dir = Some("shop".into());
        project
    }

    /// Every node has a program that works, which stands in no edge's way.
    fn try_in(project: &Project, command: Command) -> Result<Change, Refusal> {
        let ids = ["a", "b", "c"];
        let running = |id: &str| NodeRunState {
            terminal: Some(terminal_of(id)),
            ..Default::default()
        };
        let local = LocalRunningState {
            nodes: ids.map(|id| (id.to_owned(), running(id))).into(),
            ..Default::default()
        };
        let programs: ProgramStatuses = ids
            .map(|id| (terminal_of(id), ProgramStatus::Working(String::new())))
            .into();
        let now = RuleContext {
            project,
            local: &local,
            programs: &programs,
            conversation_states: &NO_CONVERSATION_STATES,
            has_rex: true,
        };
        apply(&now, command, &Actor::Agent("a".into()))
    }

    fn new(node: &str, way: EdgeDirection, other: &str, kind: &str) -> NewEdge {
        NewEdge {
            node: node.into(),
            way,
            other: OtherEnd::Node(other.into()),
            kind: kind.into(),
            line: None,
        }
    }

    fn try_add(new: NewEdge) -> Result<Change, Refusal> {
        try_in(&sample(), Command::AddEdge(new))
    }

    /// The edges of the nodes that are saved: `a: b needs, c needs`.
    fn saved(change: &Change) -> Vec<String> {
        let node = |write: &Write| match write {
            Write::Save(node) => {
                let edges = node
                    .edges
                    .iter()
                    .map(|edge| format!("{} {}", edge.to, edge.kind));
                format!("{}: {}", node.title, edges.collect::<Vec<_>>().join(", "))
            }
            Write::Remove(id) => panic!("{id} is removed"),
        };
        change.writes.iter().map(node).collect()
    }

    fn link(from: &str, to: &str, kind: &str) -> Link {
        Link {
            from: from.into(),
            to: to.into(),
            kind: kind.into(),
        }
    }

    #[test]
    fn a_new_edge_can_go_at_a_place_among_its_kind() {
        let first = Command::AddEdgeAtPlace {
            new_edge: new("b", EdgeDirection::Out, "a", "groups"),
            place_among_its_kind: 0,
        };
        let change = try_in(&sample(), first).unwrap();
        assert_eq!(saved(&change), ["b: a groups, c groups"]);
        assert_eq!(
            change.verb,
            Verb::AddEdge,
            "undone and shown as any new edge"
        );
    }

    #[test]
    fn a_new_edge_goes_last_in_its_source() {
        let out = try_add(new("b", EdgeDirection::Out, "a", " NEEDS ")).unwrap();
        assert_eq!(
            saved(&out),
            ["b: c groups, a needs"],
            "a loop, and a known kind"
        );
        let into = try_add(new("b", EdgeDirection::In, "a", "blocks")).unwrap();
        assert_eq!(saved(&into), ["a: b needs, c needs, b blocks"]);
        assert_eq!((&into.node[..], into.restyle), ("b", None));
    }

    #[test]
    fn a_line_is_only_for_a_new_kind() {
        let line = Some(EdgeLinePattern::Dots);
        let known = NewEdge {
            line,
            ..new("b", EdgeDirection::Out, "a", "Needs")
        };
        assert_eq!(try_add(known).unwrap().restyle, None);
        let fresh = NewEdge {
            line,
            ..new("b", EdgeDirection::Out, "a", "Blocks")
        };
        let restyle = try_add(fresh).unwrap().restyle.unwrap();
        assert_eq!((&restyle.kind[..], restyle.line), ("Blocks", line));
    }

    #[test]
    fn a_note_comes_with_its_edge_and_its_folder() {
        for (way, expected) in [
            (
                EdgeDirection::Out,
                vec!["Pay: ", "a: b needs, c needs, NEW groups"],
            ),
            (EdgeDirection::In, vec!["Pay: a groups"]),
        ] {
            let note = NewEdge {
                other: OtherEnd::NewNote(" Pay ".into()),
                ..new("a", way, "", "groups")
            };
            let change = try_add(note).unwrap();
            let Write::Save(note) = &change.writes[0] else {
                panic!("the note comes first");
            };
            let saved: Vec<_> = saved(&change)
                .iter()
                .map(|s| s.replace(&note.id, "NEW"))
                .collect();
            assert_eq!(saved, expected);
            assert_eq!(note.dir.as_deref(), Some("shop"));
            assert_eq!(change.node, "a");
            let title = "Pay".into();
            assert_eq!(change.detail, Some(Detail::NewNote { title }));
        }
    }

    #[test]
    fn an_edge_that_makes_no_sense_is_refused() {
        let nameless = NewEdge {
            other: OtherEnd::NewNote(" ".into()),
            ..new("a", EdgeDirection::Out, "", "needs")
        };
        for (edge, reason) in [
            (
                new("x", EdgeDirection::Out, "a", "needs"),
                "There is no node \"x\".",
            ),
            (
                new("a", EdgeDirection::In, "x", "needs"),
                "There is no node \"x\".",
            ),
            (
                new("a", EdgeDirection::In, "a", "needs"),
                "An edge can't lead to its own node.",
            ),
            (
                new("a", EdgeDirection::Out, "b", " "),
                "A kind of edge can't be empty.",
            ),
            (
                new("b", EdgeDirection::In, "a", "NEEDS"),
                "\"Needs\" already leads from \"a\" to \"b\".",
            ),
            (nameless, "A title can't be empty."),
        ] {
            assert_eq!(try_add(edge).unwrap_err().to_string(), reason);
        }
    }

    #[test]
    fn one_edge_is_removed_and_its_neighbours_stay() {
        let remove = |link| try_in(&sample(), Command::RemoveEdge(link));
        assert_eq!(
            saved(&remove(link("a", "b", "Needs")).unwrap()),
            ["a: c needs"]
        );
        let gone = remove(link("b", "a", "needs")).unwrap_err().to_string();
        assert_eq!(gone, "There is no \"Needs\" edge from \"b\" to \"a\".");
        let nobody = remove(link("a", "x", "needs")).unwrap_err();
        assert_eq!(nobody, Refusal::NoNode("x".into()));
    }

    #[test]
    fn a_kind_changes_for_all_its_edges() {
        let edit = |project: &Project, kind: &str, name: Option<&str>, line| {
            let (kind, name) = (kind.into(), name.map(Into::into));
            let color = None;
            try_in(
                project,
                Command::EditKind {
                    kind,
                    name,
                    line,
                    color,
                },
            )
        };
        let mut project = sample();
        project.nodes[2].edges.push(Edge {
            to: "a".into(),
            kind: "needs".into(),
        });
        let renamed = edit(&project, "Needs", Some(" waits for "), None).unwrap();
        assert_eq!(
            saved(&renamed),
            ["a: b waits for, c waits for", "c: a waits for"]
        );
        let restyle = Restyle {
            kind: "waits for".into(),
            was: Some("needs".into()),
            line: None,
            color: None,
        };
        assert_eq!(renamed.restyle, Some(restyle));
        let capitals = edit(&project, "needs", Some("NEEDS"), None).unwrap();
        assert_eq!(capitals.writes.len(), 2);

        let dots = edit(&project, "needs", None, Some(EdgeLinePattern::Dots)).unwrap();
        assert!(dots.writes.is_empty() && dots.restyle.is_some());
        let same = project.looks([]).of("needs").line;
        let nothing = edit(&project, "needs", Some("needs"), Some(same)).unwrap();
        assert!(nothing.writes.is_empty() && nothing.restyle.is_none());

        let recolor = |color| {
            let (kind, name, line) = ("needs".into(), None, None);
            try_in(
                &project,
                Command::EditKind {
                    kind,
                    name,
                    line,
                    color,
                },
            )
        };
        let green = recolor(Some(EdgeColor::Green)).unwrap();
        let wanted = (None, Some(EdgeColor::Green));
        let restyle = green.restyle.unwrap();
        assert!(green.writes.is_empty());
        assert_eq!((restyle.line, restyle.color), wanted);
        let same_color = project.looks([]).of("needs").color;
        assert!(recolor(Some(same_color)).unwrap().restyle.is_none());

        let refused = |kind, name, line| edit(&project, kind, name, line).unwrap_err().to_string();
        assert_eq!(
            refused("needs", Some("GROUPS"), None),
            "\"Groups\" already exists."
        );
        assert_eq!(
            refused("x", Some("y"), None),
            "There is no kind of edge called \"x\"."
        );
        assert_eq!(
            refused("needs", None, None),
            "Give a name, a line pattern or a colour to change."
        );
        project.settings_problem = Some("cipo.toml, line 3: what?".into());
        let broken = edit(&project, "needs", None, Some(EdgeLinePattern::Dots)).unwrap_err();
        assert_eq!(
            broken.to_string(),
            "Kinds can't be changed: cipo.toml, line 3: what?"
        );
        let add = Command::AddEdge(new("b", EdgeDirection::Out, "a", "blocks"));
        assert!(try_in(&project, add).is_ok());
    }
}
