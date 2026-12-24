//! What each message changes. Nothing here touches the window, the files or Rex.

use crate::{
    model::{Model, Unopened},
    programs::News,
};
use teia_core::{
    Collapsed, Command, Done, Effect as Outside, Graph, Kind, Loaded, NewNode, Project, Refusal,
    Source, Terminal, Verb,
};

pub enum Message {
    Select(String),
    Deselect,
    /// Selects a node and shows it at full size.
    Open(String),
    /// Hides or shows what's inside a node.
    Toggle(String),
    SwitchView,
    /// Goes to the next node that needs the user.
    NextNeeding,
    Create {
        kind: Kind,
        /// The node whose edge leads to it, of the kind that's followed. A node can do without.
        from: Option<String>,
    },
    /// Goes to the node that a link in a text names.
    GoTo(String),
    /// Shows another kind of edge in the tree and on the map.
    Follow(String),
    /// The project's files were read again.
    Loaded(Result<Loaded, String>),
    /// What became of a command.
    Applied(Result<Done, Failed>),
    News(News),
    /// What Rex sends for a node's terminal can't be shown.
    Unreadable {
        node: String,
        reason: String,
    },
}

pub enum Failed {
    /// The rules say no, and nothing changed.
    Refused(Refusal),
    /// The files can't be read or written.
    Broken(String),
}

/// What's left to do outside the model, in this order.
#[derive(Debug)]
pub enum Effect {
    Apply(Command),
    /// End the program of a node that was deleted.
    Close(Terminal),
    /// Bring the selected node into view.
    Reveal,
}

pub fn update(model: &mut Model, message: Message) -> Vec<Effect> {
    if message.is_from_user() {
        model.problems.refused = None;
        model.problems.broken = None;
    }
    match message {
        Message::Select(id) => return select(model, &id),
        Message::Deselect => deselect(model),
        Message::Open(id) => {
            let effects = select(model, &id);
            model.focus = model.selected.is_some();
            return effects;
        }
        Message::Toggle(id) => toggle(&mut model.collapsed, id),
        Message::SwitchView => model.focus = !model.focus && model.selected.is_some(),
        Message::NextNeeding => {
            if let Some(id) = next_needing(model) {
                return select(model, &id);
            }
        }
        Message::Create { kind, from } => {
            let from = from.map(|node| Source {
                node,
                kind: model.followed.clone(),
            });
            return vec![Effect::Apply(Command::Create(new_node(kind, from)))];
        }
        Message::GoTo(link) => {
            if let Some(id) = link.strip_prefix("node:") {
                return select(model, id);
            }
        }
        Message::Follow(kind) => {
            model.followed = kind;
            show_selected(model);
        }
        Message::Loaded(Ok(loaded)) => {
            // Left by a program that deleted a node and was stopped before it could close them.
            let left = loaded.local.to_close(&loaded.project);
            use_project(model, loaded.project);
            return left.into_iter().map(Effect::Close).collect();
        }
        Message::Loaded(Err(reason)) => model.problems.files = Some(reason),
        Message::Applied(Ok(done)) => return applied(model, done),
        Message::Applied(Err(Failed::Refused(refusal))) => {
            model.problems.refused = Some(refusal.to_string());
        }
        Message::Applied(Err(Failed::Broken(reason))) => model.problems.broken = Some(reason),
        Message::News(news) => take_in(model, news),
        Message::Unreadable { node, reason } => unopened(model, node, "can't be shown", &reason),
    }
    vec![]
}

impl Message {
    /// The others happen by themselves.
    fn is_from_user(&self) -> bool {
        !matches!(
            self,
            Self::Loaded(_) | Self::Applied(_) | Self::News(_) | Self::Unreadable { .. }
        )
    }
}

fn applied(model: &mut Model, done: Done) -> Vec<Effect> {
    use_project(model, done.loaded.project);
    model.problems.refused = done.warning;
    let outside = done.effects.into_iter();
    let mut effects: Vec<_> = outside
        .map(|Outside::Close(terminal)| Effect::Close(terminal))
        .collect();
    if done.verb == Verb::Create {
        effects.extend(select(model, &done.node));
    }
    effects
}

/// Selects a node, or nothing when there is none with this ID.
fn select(model: &mut Model, id: &str) -> Vec<Effect> {
    let Some(node) = model.project.get(id) else {
        deselect(model);
        return vec![];
    };
    model.selected = Some(node.id.clone());
    show_selected(model);
    vec![Effect::Reveal]
}

/// Opens what hides the selected node, if nothing else leads to it.
fn show_selected(model: &mut Model) {
    let Some(id) = &model.selected else { return };
    let graph = Graph::new(&model.project, &model.followed);
    if graph.way_to(id, &model.collapsed).is_none() {
        let way = graph.way_to(id, &Collapsed::new());
        for node in way.into_iter().flatten().filter(|node| node.id != *id) {
            model.collapsed.remove(&node.id);
        }
    }
}

fn deselect(model: &mut Model) {
    model.selected = None;
    model.focus = false;
}

fn toggle(collapsed: &mut Collapsed, id: String) {
    if !collapsed.remove(&id) {
        collapsed.insert(id);
    }
}

/// In the order of the tree, from the selected node on and round again.
fn next_needing(model: &Model) -> Option<String> {
    let nodes = model.graph().in_order();
    let selected = nodes.iter().position(|node| model.is_selected(node));
    let start = selected.map_or(0, |at| at + 1);
    let mut round = nodes.iter().cycle().skip(start).take(nodes.len());
    round
        .find(|node| model.needs_you(node))
        .map(|node| node.id.clone())
}

fn new_node(kind: Kind, from: Option<Source>) -> NewNode {
    let title = match kind {
        Kind::Agent => "New agent",
        Kind::Note => "New note",
        Kind::Terminal => "New terminal",
    };
    NewNode {
        kind,
        title: title.into(),
        text: String::new(),
        from,
    }
}

fn use_project(model: &mut Model, mut project: Project) {
    let problems = &mut model.problems;
    problems.settings = project.settings_problem.clone();
    if problems.settings.is_some() {
        project.settings = model.project.settings.clone();
    }
    if problems.files.take().is_some() {
        problems.broken = None;
    }
    problems.unopened.retain(|u| project.get(&u.node).is_some());
    model.project = project;
    if model.selected().is_none() {
        deselect(model);
    }
}

fn take_in(model: &mut Model, news: News) {
    match news {
        News::Online => model.problems.offline = None,
        News::Offline(reason) => model.problems.offline = Some(reason),
        News::Doing(programs) => model.programs = programs,
        News::Opened(node) => opened(model, &node),
        News::Failed { node, reason } => unopened(model, node, "didn't start", &reason),
        News::StillOpen(reason) => {
            let problem = format!("Deleted, but its terminal is still open: {reason}");
            model.problems.refused = Some(problem);
        }
    }
}

/// Stays until the node opens after all, or is gone.
fn unopened(model: &mut Model, node: String, what: &str, reason: &str) {
    opened(model, &node);
    let title = model.project.get(&node).map_or(&node, |n| &n.title);
    let problem = format!("{title} {what}: {reason}");
    model
        .problems
        .unopened
        .insert(0, Unopened { node, problem });
}

fn opened(model: &mut Model, node: &str) {
    model.problems.unopened.retain(|u| u.node != node);
}

#[cfg(test)]
pub mod tests {
    use super::*;
    use crate::programs::{Doing, Seen};
    use std::path::Path;
    use teia_core::{Local, Program, Running};

    pub fn sample() -> Model {
        let folder = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../examples/bike-shop");
        Model::new(Project::load(&folder).unwrap())
    }

    fn loaded(project: Project) -> Loaded {
        let local = Local::default();
        Loaded { project, local }
    }

    fn done(verb: Verb, node: &str, project: Project) -> Message {
        Message::Applied(Ok(Done {
            loaded: loaded(project),
            verb,
            node: node.into(),
            effects: vec![],
            before: sample().project,
            warning: None,
        }))
    }

    pub fn ask(model: &mut Model, nodes: &[&str]) {
        let asks = nodes
            .iter()
            .map(|id| (*id, Doing::NeedsYou("Which?".into())));
        update(model, says(asks));
    }

    fn terminal_of(node: &str) -> Terminal {
        ("s".to_owned(), format!("of {node}")).into()
    }

    /// What Rex tells of some nodes.
    pub fn says<'a>(doing: impl IntoIterator<Item = (&'a str, Doing)>) -> Message {
        let seen = |(id, doing): (&str, Doing)| {
            let terminal = terminal_of(id);
            (id.to_owned(), Seen { doing, terminal })
        };
        Message::News(News::Doing(doing.into_iter().map(seen).collect()))
    }

    #[test]
    fn next_needing_goes_round() {
        let mut model = sample();
        assert!(update(&mut model, Message::NextNeeding).is_empty());
        ask(&mut model, &["dev", "card"]);
        let mut visit = || {
            update(&mut model, Message::NextNeeding);
            model.selected.clone().unwrap()
        };
        assert_eq!([visit(), visit(), visit()], ["card", "dev", "card"]);
    }

    #[test]
    fn selecting_opens_what_hides_the_node() {
        let mut model = sample();
        update(&mut model, Message::Toggle("root".into()));
        update(&mut model, Message::Toggle("pay".into()));
        update(&mut model, Message::Select("card".into()));
        assert!(model.collapsed.is_empty());
        update(&mut model, Message::GoTo("node:nobody".into()));
        assert_eq!(model.selected, None);
    }

    #[test]
    fn a_node_that_two_lead_to_stays_in_sight() {
        let mut model = sample();
        update(&mut model, Message::Follow("groups".into()));
        update(&mut model, Message::Toggle("sale".into()));
        update(&mut model, Message::Select("mail".into()));
        assert!(model.collapsed.contains("sale"), "Payments leads to it too");
        update(&mut model, Message::Select("stock".into()));
        assert!(model.collapsed.is_empty());
    }

    #[test]
    fn a_new_node_gets_an_edge_of_the_followed_kind() {
        let mut model = sample();
        update(&mut model, Message::Follow("groups".into()));
        let mut create = |from: Option<&str>| {
            let from = from.map(Into::into);
            let kind = Kind::Note;
            match &update(&mut model, Message::Create { kind, from })[..] {
                [Effect::Apply(Command::Create(node))] => {
                    node.from.clone().map(|from| (from.node, from.kind))
                }
                _ => panic!("nothing to create"),
            }
        };
        assert_eq!(create(Some("sale")), Some(("sale".into(), "groups".into())));
        assert_eq!(create(None), None);
    }

    #[test]
    fn a_node_that_disappears_is_closed() {
        let mut model = sample();
        update(&mut model, Message::Open("mail".into()));
        let mut project = model.project.clone();
        project.nodes.retain(|n| n.id != "mail");
        update(&mut model, Message::Loaded(Ok(loaded(project))));
        assert!(model.selected.is_none() && !model.focus);
    }

    #[test]
    fn a_node_that_did_not_open_is_reported_until_it_does() {
        let mut model = sample();
        let fail = |model: &mut Model, node: &str, reason: &str| {
            let (node, reason) = (node.into(), reason.into());
            update(model, Message::News(News::Failed { node, reason }));
        };
        fail(&mut model, "dev", "no folder");
        fail(&mut model, "card", "no shell");
        fail(&mut model, "dev", "no room");
        ask(&mut model, &["mail", "card"]);
        let [dev, card] = model.problems.all()[..] else {
            panic!("one for each node");
        };
        assert!(dev.ends_with("didn't start: no room"), "{dev}");
        assert!(card.ends_with("didn't start: no shell"), "{card}");

        update(&mut model, Message::News(News::Opened("dev".into())));
        assert_eq!(model.problems.all().len(), 1);
        let mut project = model.project.clone();
        project.nodes.retain(|n| n.id != "card");
        update(&mut model, Message::Loaded(Ok(loaded(project))));
        assert!(model.problems.all().is_empty());
    }

    #[test]
    fn files_that_kept_a_command_from_working_are_reported_until_mended_or_the_next_try() {
        let mut model = sample();
        let project = model.project.clone();
        let fail = || Message::Applied(Err(Failed::Broken("the disk is full".into())));
        update(&mut model, fail());
        update(&mut model, Message::Loaded(Ok(loaded(project.clone()))));
        ask(&mut model, &["dev"]);
        assert_eq!(model.problems.all(), ["the disk is full"]);
        create(&mut model);
        update(&mut model, done(Verb::Create, "dev", project.clone()));
        assert!(model.problems.all().is_empty());

        // The files were the reason, so mending them is enough.
        update(&mut model, Message::Loaded(Err("pay.md".into())));
        update(&mut model, fail());
        update(&mut model, Message::Loaded(Ok(loaded(project))));
        assert!(model.problems.all().is_empty());
    }

    fn create(model: &mut Model) {
        let (kind, from) = (Kind::Note, None);
        update(model, Message::Create { kind, from });
    }

    #[test]
    fn a_refusal_comes_first_and_stays_until_the_user_goes_on() {
        let mut model = sample();
        let away = News::Offline("Rex isn't running".into());
        update(&mut model, Message::News(away));
        let refuse = |model: &mut Model| {
            let refusal = Refusal::NoNode("x".into());
            update(model, Message::Applied(Err(Failed::Refused(refusal))));
        };
        refuse(&mut model);
        ask(&mut model, &["dev"]);
        let project = model.project.clone();
        update(&mut model, Message::Loaded(Ok(loaded(project))));
        let both = ["There is no node \"x\".", "Rex isn't running"];
        assert_eq!(model.problems.all(), both);
        update(&mut model, Message::Select("dev".into()));
        assert_eq!(model.problems.all(), ["Rex isn't running"]);

        refuse(&mut model);
        create(&mut model);
        assert_eq!(model.problems.all(), ["Rex isn't running"]);
        update(&mut model, Message::News(News::StillOpen("no".into())));
        let still_open = "Deleted, but its terminal is still open: no";
        assert_eq!(model.problems.all()[0], still_open);
    }

    #[test]
    fn a_deleted_nodes_terminal_is_closed_and_it_is_no_longer_open() {
        let mut model = sample();
        update(&mut model, Message::Open("dev".into()));
        let mut project = model.project.clone();
        project.nodes.retain(|node| node.id != "dev");
        let terminal: Terminal = ("s".to_owned(), "b".to_owned()).into();
        let deleted = Done {
            loaded: loaded(project),
            verb: Verb::Delete,
            node: "dev".into(),
            effects: vec![Outside::Close(terminal.clone())],
            before: model.project.clone(),
            warning: Some("no log".into()),
        };
        let effects = update(&mut model, Message::Applied(Ok(deleted)));
        assert!(matches!(&effects[..], [Effect::Close(t)] if *t == terminal));
        assert!(model.selected.is_none() && !model.focus);
        assert_eq!(model.problems.all(), ["no log"]);
    }

    #[test]
    fn terminals_that_others_left_are_closed_unless_their_node_is_back() {
        let mut model = sample();
        let [gone, back] = ["gone", "dev"].map(terminal_of);
        let running = Running {
            terminal: Some(back.clone()),
            ..Default::default()
        };
        let local = Local {
            closing: vec![gone.clone(), back],
            nodes: [("dev".into(), running)].into(),
            ..Default::default()
        };
        let project = model.project.clone();
        let effects = update(&mut model, Message::Loaded(Ok(Loaded { project, local })));
        assert!(matches!(&effects[..], [Effect::Close(t)] if *t == gone));
    }

    #[test]
    fn mending_a_file_leaves_what_it_has_nothing_to_do_with() {
        let mut model = sample();
        update(&mut model, Message::Loaded(Err("pay.md".into())));
        update(&mut model, Message::News(News::StillOpen("no".into())));
        let project = model.project.clone();
        update(&mut model, Message::Loaded(Ok(loaded(project))));
        let [problem] = model.problems.all()[..] else {
            panic!("the terminal is still open");
        };
        assert!(problem.starts_with("Deleted, but"));
    }

    #[test]
    fn the_rules_hear_of_no_program_while_rex_is_away() {
        let mut model = sample();
        let doing = [
            ("dev", Doing::Working),
            ("card", Doing::NeedsYou("?".into())),
        ];
        update(&mut model, says(doing));
        let known = model.known_programs();
        assert_eq!(
            (known[&terminal_of("dev")], known[&terminal_of("card")]),
            (Program::Working, Program::Resting)
        );
        let away = News::Offline("Rex isn't running".into());
        update(&mut model, Message::News(away));
        assert!(model.known_programs().is_empty());
    }

    #[test]
    fn nobody_needs_the_user_while_rex_is_away() {
        let mut model = sample();
        ask(&mut model, &["dev"]);
        let away = News::Offline("Rex isn't running".into());
        update(&mut model, Message::News(away));
        assert!(update(&mut model, Message::NextNeeding).is_empty());
        assert_eq!(model.problems.all(), ["Rex isn't running"]);
        update(&mut model, Message::News(News::Online));
        assert!(!update(&mut model, Message::NextNeeding).is_empty());
    }
}
