use super::*;
use crate::programs::{ObservedActivity, ProgramActivity};
use crate::undo_toast::Loss;
use cipo_core::hand_placed_cards::HowADroppedCardIsPlaced;
use cipo_core::{Actor, NodeRunState, ProgramStatus};
use rex_client::{ListeningAddress, ListeningPort};
use std::{iter, path::Path};

pub(crate) fn sample() -> Model {
    let folder = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../examples/bike-shop");
    Model::new(loaded(Project::load(&folder).unwrap()))
}

pub(crate) fn loaded(project: Project) -> LoadedProject {
    LoadedProject {
        project,
        local: LocalRunningState::default(),
        undo: vec![],
        at: 0,
    }
}

fn done(verb: Verb, node: &str, project: Project) -> Message {
    Message::Applied(Ok(AppliedChange {
        loaded: loaded(project),
        verb,
        node: node.into(),
        effects: vec![],
        before: sample().project,
        warning: None,
    }))
}

pub(crate) fn ask(model: &mut Model, nodes: &[&str]) {
    let asks = nodes
        .iter()
        .map(|id| (*id, ProgramActivity::NeedsYou("Which?".into())));
    update(model, says(asks));
}

pub(crate) fn terminal_of(node: &str) -> RexTerminalAddress {
    ("s".to_owned(), format!("of {node}")).into()
}

/// What Rex tells of some nodes.
pub(crate) fn says<'a>(doing: impl IntoIterator<Item = (&'a str, ProgramActivity)>) -> Message {
    let seen = |(id, doing): (&str, ProgramActivity)| {
        let terminal = terminal_of(id);
        let listening_ports = Vec::new();
        let seen = ObservedActivity {
            doing,
            terminal,
            listening_ports,
        };
        (id.to_owned(), seen)
    };
    Message::News(ConnectionNews::Doing(doing.into_iter().map(seen).collect()))
}

/// What Rex tells of one node whose terminal listens on these ports, such as a dev server.
pub(crate) fn listens(node: &str, ports: Vec<ListeningPort>) -> Message {
    let seen = ObservedActivity {
        doing: ProgramActivity::Working(String::new()),
        terminal: terminal_of(node),
        listening_ports: ports,
    };
    Message::News(ConnectionNews::Doing([(node.to_owned(), seen)].into()))
}

pub(crate) fn port(number: u16, bound_to: ListeningAddress) -> ListeningPort {
    ListeningPort {
        number,
        bound_to,
        program_name: Some("vite".into()),
    }
}

#[test]
fn a_port_opens_in_the_browser_by_its_number_or_the_first_that_can() {
    let mut model = sample();
    let ports = vec![
        port(1234, ListeningAddress::Unusable),
        port(5173, ListeningAddress::ThisComputerOnly),
        port(8080, ListeningAddress::EveryAddress),
    ];
    update(&mut model, listens("dev", ports));
    let open = |model: &mut Model, number| {
        let node = "dev".into();
        let effects = update(model, Message::OpenListeningPort { node, number });
        match effects.as_slice() {
            [Effect::OpenInBrowser(address)] => address.clone(),
            [] => String::new(),
            _ => panic!("one effect at most: {}", effects.len()),
        }
    };
    assert_eq!(open(&mut model, Some(8080)), "http://localhost:8080/");
    assert_eq!(open(&mut model, None), "http://localhost:5173/");
    assert_eq!(
        open(&mut model, Some(1234)),
        "",
        "the browser can't reach it"
    );
    assert_eq!(open(&mut model, Some(9999)), "", "nothing listens there");

    update(&mut model, says([("dev", ProgramActivity::Ended)]));
    assert_eq!(
        open(&mut model, None),
        "",
        "ended, so the ports are old news"
    );
}

/// "mail" with a conversation that can go on.
fn asleep() -> Model {
    let mut model = sample();
    let mail = NodeRunState {
        claude_session: Some("talk".into()),
        socket: Some("/tmp/1.sock".into()),
        ..Default::default()
    };
    model.local.nodes.insert("mail".into(), mail);
    update(&mut model, Message::Transcripts(["talk".into()].into()));
    model
}

#[test]
fn a_menu_acts_on_its_own_node_and_only_if_that_still_fits() {
    let mut model = asleep();
    let act = |model: &mut Model, verb| {
        let node = "mail".into();
        let effects = update(model, Message::Do { verb, node });
        assert!(effects.len() < 2);
        match effects.into_iter().next() {
            Some(Effect::Start(node)) => format!("start {node}"),
            Some(Effect::Sleep(node)) => format!("sleep {node}"),
            Some(Effect::Recap(node)) => format!("recap {node}"),
            None => model.problems.refused.clone().unwrap_or_default(),
            _ => "something else".into(),
        }
    };
    // The selection can have moved on by itself.
    update(&mut model, Message::Select("card".into()));
    assert_eq!(act(&mut model, Verb::Resume), "start mail");
    assert_eq!(act(&mut model, Verb::Sleep), "", "it sleeps already");
    assert_eq!(act(&mut model, Verb::Recap), "", "nobody would hear it");

    let mail = model.local.nodes.get_mut("mail").unwrap();
    mail.terminal = Some(terminal_of("mail"));
    update(&mut model, says([("mail", ProgramActivity::Idle)]));
    assert_eq!(act(&mut model, Verb::Resume), "", "it's on already");
    assert_eq!(act(&mut model, Verb::Sleep), "sleep mail");
    update(
        &mut model,
        says([("mail", ProgramActivity::Working("Tests".into()))]),
    );
    assert!(act(&mut model, Verb::Sleep).contains("is working: Tests"));
    assert_eq!(act(&mut model, Verb::Recap), "recap mail");
}

#[test]
fn a_fork_is_a_new_agent_under_its_source_that_copies_the_conversation() {
    let mut model = asleep();
    let fork = |model: &mut Model| {
        let node = "mail".into();
        update(
            model,
            Message::Do {
                verb: Verb::Fork,
                node,
            },
        )
    };
    let effects = fork(&mut model);
    let [
        Effect::Fork {
            command: Command::Create(new),
            from,
        },
    ] = &effects[..]
    else {
        panic!("{effects:?}");
    };
    assert_eq!(from, "talk");
    assert_eq!(
        (new.kind, &new.title[..]),
        (Kind::Agent, "Email receipts fork")
    );
    let source = new.from.as_ref().unwrap();
    assert_eq!((&source.node[..], &source.kind[..]), ("mail", "branches"));

    // A conversation that's gone can't be copied.
    update(&mut model, Message::Transcripts(BTreeSet::new()));
    assert!(fork(&mut model).is_empty());
}

#[test]
fn an_agent_that_does_not_hear_is_named_until_the_next_step() {
    let mut model = asleep();
    update(
        &mut model,
        Message::News(ConnectionNews::Unreached("mail".into())),
    );
    let why = "\"Email receipts\" can't take messages. Sleep and resume it.";
    assert_eq!(model.problems.refused.as_deref(), Some(why));
    update(&mut model, Message::Select("card".into()));
    assert_eq!(model.problems.refused, None);
}

#[test]
fn going_to_a_node_looks_up_its_conversation() {
    let id = || "mail".to_owned();
    for message in [
        Message::Select(id()),
        Message::GoTo(id()),
        Message::GoToMain(id()),
        Message::NextNeeding,
        Message::NextMatch { back: false },
        Message::NextMatch { back: true },
    ] {
        assert!(message.needs_transcripts());
    }
    assert!(!Message::Search(id()).needs_transcripts(), "with every key");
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
        update(
            model,
            Message::News(ConnectionNews::Failed { node, reason }),
        );
    };
    fail(&mut model, "dev", "no folder");
    fail(&mut model, "card", "no shell");
    fail(&mut model, "dev", "no room");
    ask(&mut model, &["mail", "card"]);
    let [dev, card] = model.problems.all(&[])[..] else {
        panic!("one for each node");
    };
    assert!(dev.ends_with("didn't start: no room"), "{dev}");
    assert!(card.ends_with("didn't start: no shell"), "{card}");

    update(
        &mut model,
        Message::News(ConnectionNews::Opened("dev".into())),
    );
    assert_eq!(model.problems.all(&[]).len(), 1);
    let mut project = model.project.clone();
    project.nodes.retain(|n| n.id != "card");
    update(&mut model, Message::Loaded(Ok(loaded(project))));
    assert!(model.problems.all(&[]).is_empty());
}

#[test]
fn files_that_kept_a_command_from_working_are_reported_until_mended_or_the_next_try() {
    let mut model = sample();
    let project = model.project.clone();
    let fail = || Message::Applied(Err(Failed::Broken("the disk is full".into())));
    update(&mut model, fail());
    update(&mut model, Message::Loaded(Ok(loaded(project.clone()))));
    ask(&mut model, &["dev"]);
    assert_eq!(model.problems.all(&[]), ["the disk is full"]);
    create(&mut model);
    update(&mut model, done(Verb::Create, "dev", project.clone()));
    assert!(model.problems.all(&[]).is_empty());

    // The files were the reason, so mending them is enough.
    update(&mut model, Message::Loaded(Err("pay.md".into())));
    update(&mut model, fail());
    update(&mut model, Message::Loaded(Ok(loaded(project))));
    assert!(model.problems.all(&[]).is_empty());
}

fn create(model: &mut Model) {
    let (kind, from) = (Kind::Note, None);
    update(model, Message::Create { kind, from });
}

#[test]
fn a_refusal_comes_first_and_stays_until_the_user_goes_on() {
    let mut model = sample();
    let away = ConnectionNews::Offline("Rex isn't running".into());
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
    assert_eq!(model.problems.all(&[]), both);
    update(&mut model, Message::Select("dev".into()));
    assert_eq!(model.problems.all(&[]), ["Rex isn't running"]);

    refuse(&mut model);
    create(&mut model);
    assert_eq!(model.problems.all(&[]), ["Rex isn't running"]);
    update(&mut model, still_open("no"));
    let still_open = "A terminal is still open: no";
    assert_eq!(model.problems.all(&[])[0], still_open);
}

#[test]
fn a_deleted_nodes_terminal_is_closed_and_it_is_no_longer_open() {
    let mut model = sample();
    update(&mut model, Message::Open("dev".into()));
    let project = without(&model, "dev", Actor::User).project;
    let terminal: RexTerminalAddress = ("s".to_owned(), "b".to_owned()).into();
    let deleted = AppliedChange {
        loaded: loaded(project),
        verb: Verb::Delete,
        node: "dev".into(),
        effects: vec![Outside::Close(terminal.clone())],
        before: model.project.clone(),
        warning: Some("no log".into()),
    };
    let effects = update(&mut model, Message::Applied(Ok(deleted)));
    assert!(
        matches!(&effects[..], [Effect::Close(t), Effect::Reveal, Effect::RevealRow] if *t == terminal)
    );
    assert!(model.selected.as_deref() != Some("dev") && !model.focus);
    assert_eq!(model.problems.all(&[]), ["no log"]);
}

#[test]
fn programs_are_asked_before_archiving_and_nobody_without_one() {
    let mut model = sample();
    let archive = |node: &str| {
        let node = node.into();
        let verb = Verb::Archive;
        Message::Do { verb, node }
    };
    let effects = update(&mut model, archive("dev"));
    assert!(matches!(
        &effects[..],
        [Effect::Apply(Command::Archive { .. })]
    ));

    let mut local = model.local.clone();
    local.nodes.entry("mail".into()).or_default().terminal = Some(terminal_of("mail"));
    update(&mut model, Message::Local(local));
    assert!(update(&mut model, archive("mail")).is_empty());
    assert!(
        model.problems.refused.is_some(),
        "nobody knows what it does"
    );
    update(&mut model, says([("mail", ProgramActivity::Idle)]));
    let effects = update(&mut model, archive("mail"));
    let [Effect::LookFirst { command, nodes }] = &effects[..] else {
        panic!("it isn't asked");
    };
    assert!(nodes.contains(&"mail".into()));
    let (command, programs) = (command.clone(), ProgramStatuses::new());
    let looked = Message::News(ConnectionNews::Looked { command, programs });
    let effects = update(&mut model, looked);
    assert!(matches!(&effects[..], [Effect::ApplyKnowing(..)]));
}

#[test]
fn programs_are_asked_before_deleting_and_nobody_without_one() {
    let mut model = sample();
    let delete = |node: &str| {
        let node = node.into();
        let verb = Verb::Delete;
        Message::Do { verb, node }
    };
    let effects = update(&mut model, delete("dev"));
    assert!(matches!(
        &effects[..],
        [Effect::Apply(Command::Delete { .. })]
    ));

    let mut local = model.local.clone();
    local.nodes.entry("mail".into()).or_default().terminal = Some(terminal_of("mail"));
    update(&mut model, Message::Local(local));
    let effects = update(&mut model, delete("mail"));
    let [Effect::LookFirst { command, nodes }] = &effects[..] else {
        panic!("unsent text would be lost: {effects:?}");
    };
    assert!(matches!(command, Command::Delete { node, seen: None } if node == "mail"));
    assert_eq!(nodes, &["mail"]);
}

/// What the window hears once a node is gone.
fn without(model: &Model, id: &str, by: Actor) -> LoadedProject {
    let title = model.project.get(id).unwrap().title.clone();
    let mut project = model.project.clone();
    project.nodes.retain(|node| node.id != id);
    for node in &mut project.nodes {
        node.edges.retain(|edge| edge.to != id);
    }
    let offer = UndoableChange {
        id: 1 + model.undo.len() as u64,
        by,
        did: Verb::Delete,
        node: id.into(),
        title,
        detail: None,
    };
    LoadedProject {
        at: offer.id,
        undo: iter::once(offer).chain(model.undo.clone()).collect(),
        ..loaded(project)
    }
}

fn made(model: &Model, verb: Verb, node: &str, loaded: LoadedProject) -> Message {
    Message::Applied(Ok(AppliedChange {
        loaded,
        verb,
        node: node.into(),
        effects: vec![],
        before: model.project.clone(),
        warning: None,
    }))
}

fn delete(model: &mut Model, id: &str) -> Vec<Effect> {
    let loaded = without(model, id, Actor::User);
    let deleted = made(model, Verb::Delete, id, loaded);
    update(model, deleted)
}

#[test]
fn deleting_goes_to_what_led_there_on_the_map() {
    let mut model = sample();
    update(&mut model, Message::Open("card".into()));
    let message = Message::Do {
        verb: Verb::Delete,
        node: "card".into(),
    };
    assert!(message.ends_typing());
    let asked = update(&mut model, message);
    let [Effect::Apply(Command::Delete { node, seen: None })] = &asked[..] else {
        panic!("{asked:?}");
    };
    assert_eq!(node, "card");
    delete(&mut model, "card");
    assert_eq!(model.selected.as_deref(), Some("pay"));
    assert!(!model.focus);

    update(&mut model, Message::Select("root".into()));
    delete(&mut model, "root");
    assert_eq!(model.selected, None, "nothing led to it");
}

/// The nodes that the toast is about.
fn told(model: &Model) -> Vec<&str> {
    let Some(losses) = &model.notice else {
        return vec![];
    };
    let nodes = losses.iter().map(|loss| match loss {
        Loss::Change(change) => &change.node[..],
        Loss::Text(text) => &text.node[..],
        Loss::CardPlace(forgotten) => &forgotten.node[..],
    });
    nodes.collect()
}

/// The nodes whose change is to be undone.
fn asked(effects: &[Effect]) -> Vec<&str> {
    let nodes = effects.iter().filter_map(|effect| match effect {
        Effect::Undo(change) => Some(&change.node[..]),
        _ => None,
    });
    nodes.collect()
}

#[test]
fn a_change_that_can_be_undone_is_told_once() {
    let mut model = sample();
    let news = without(&model, "card", Actor::Agent("pay".into()));
    assert!(update(&mut model, Message::Undo).is_empty());
    let mut started = Model::new(news.clone());
    assert_eq!(started.notice, None, "it's no news when the window opens");
    let shown = update(&mut started, Message::Undo);
    assert!(matches!(shown[..], [Effect::HideNoticeSoon]));
    assert_eq!(
        told(&started),
        ["card"],
        "it can be old, so it's shown first"
    );
    assert_eq!(asked(&update(&mut started, Message::Undo)), ["card"]);

    let effects = update(&mut model, Message::Loaded(Ok(news.clone())));
    assert!(matches!(effects[..], [Effect::HideNoticeSoon]));
    assert_eq!(told(&model), ["card"]);
    update(&mut model, Message::HideNotice);
    assert!(update(&mut model, Message::Loaded(Ok(news.clone()))).is_empty());
    assert_eq!(model.notice, None);

    // It has become impossible, and then possible again.
    update(
        &mut model,
        Message::Loaded(Ok(LoadedProject {
            at: news.at,
            ..loaded(news.project.clone())
        })),
    );
    assert!(update(&mut model, Message::Undo).is_empty());
    update(&mut model, Message::Loaded(Ok(news)));
    assert_eq!(model.notice, None);
}

/// Nothing is offered until the log can be read again.
#[test]
fn an_old_change_that_is_offered_late_is_no_news() {
    let mut model = sample();
    let news = without(&model, "card", Actor::User);
    let at = news.at;
    let project = news.project.clone();
    model = Model::new(LoadedProject {
        at,
        ..loaded(project)
    });
    let later = LoadedProject { at: at + 9, ..news };
    assert!(update(&mut model, Message::Loaded(Ok(later))).is_empty());
    assert_eq!((model.notice, model.undo.len()), (None, 1));
}

#[test]
fn several_changes_are_undone_one_by_one_from_the_latest() {
    let mut model = sample();
    // The window reads the files once for the first two.
    let first = without(&model, "card", Actor::User);
    let mut two = sample();
    update(&mut two, Message::Loaded(Ok(first)));
    let both = without(&two, "dev", Actor::Agent("pay".into()));
    update(&mut model, Message::Loaded(Ok(both.clone())));
    assert_eq!(told(&model), ["dev", "card"]);
    let last = without(&model, "mail", Actor::User);
    update(&mut model, Message::Loaded(Ok(last)));
    assert_eq!(told(&model), ["mail", "dev", "card"]);

    assert_eq!(asked(&update(&mut model, Message::Undo)), ["mail"]);
    let mail = model.undo[0].clone();
    let Message::Applied(done) = made(&model, Verb::Undo, "mail", both) else {
        unreachable!()
    };
    let effects = update(&mut model, Message::Undone(mail, done));
    assert!(matches!(effects.last(), Some(Effect::HideNoticeSoon)));
    assert_eq!(told(&model), ["dev", "card"], "it goes on to the next");
}

/// The toast stays, and so does what its button does.
#[test]
fn a_later_change_leaves_the_offer() {
    let mut model = sample();
    delete(&mut model, "card");
    let mut news = loaded(model.project.clone());
    let edge = UndoableChange {
        id: 9,
        did: Verb::AddEdge,
        node: "pay".into(),
        ..model.undo[0].clone()
    };
    news.undo = iter::once(edge).chain(model.undo.clone()).collect();
    news.at = 9;
    let effects = update(&mut model, Message::Loaded(Ok(news)));
    assert!(effects.is_empty(), "nothing is lost with a new edge");
    assert_eq!(told(&model), ["card"]);
    assert_eq!(asked(&update(&mut model, Message::Undo)), ["card"]);

    update(&mut model, Message::HideNotice);
    update(&mut model, Message::Undo);
    assert_eq!(told(&model), ["pay"], "a new edge is told only then");
}

#[test]
fn a_text_that_was_given_up_comes_back_with_its_question() {
    let mut model = sample();
    write(&mut model, "paynote", "Mine");
    let project = with_text(&model, "paynote", "Theirs");
    update(&mut model, Message::Loaded(Ok(loaded(project))));
    let has_question = |model: &Model| model.typing.conflict(None).is_some();
    assert!(has_question(&model));
    update(&mut model, Message::UseTheirs("paynote".into()));
    assert!(!has_question(&model));
    assert_eq!(told(&model), ["paynote"]);
    update(&mut model, Message::Undo);
    assert!(has_question(&model) && model.notice.is_none());
    assert_eq!(model.typing.drafts["paynote"].text, "Mine");

    // What's typed since isn't replaced, and a later deletion comes first.
    update(&mut model, Message::UseTheirs("paynote".into()));
    write(&mut model, "paynote", "Newer");
    update(&mut model, Message::Undo);
    assert_eq!(model.typing.drafts["paynote"].text, "Newer");
    assert!(model.problems.all(&[])[0].contains("has changed since"));
    delete(&mut model, "card");
    assert_eq!(told(&model), ["card", "paynote"]);
    assert_eq!(asked(&update(&mut model, Message::Undo)), ["card"]);

    // It goes with its toast, so it never comes up between changes.
    update(&mut model, Message::HideNotice);
    update(&mut model, Message::Undo);
    assert_eq!(told(&model), ["card"]);
}

/// The question is in place of the toast, so nobody sees what would be undone.
#[test]
fn nothing_is_undone_behind_a_question() {
    let mut model = sample();
    write(&mut model, "paynote", "Mine");
    delete(&mut model, "card");
    let mut news = loaded(with_text(&model, "paynote", "Theirs"));
    news.undo = model.undo.clone();
    update(&mut model, Message::Loaded(Ok(news)));
    assert!(update(&mut model, Message::Undo).is_empty());
    update(&mut model, Message::KeepMine("paynote".into()));
    assert_eq!(asked(&update(&mut model, Message::Undo)), ["card"]);
}

fn with_text(model: &Model, id: &str, text: &str) -> Project {
    let mut project = model.project.clone();
    let mut nodes = project.nodes.iter_mut();
    nodes.find(|node| node.id == id).unwrap().body = text.into();
    project
}

#[test]
fn a_node_that_comes_back_is_selected_and_what_was_typed_is_saved_after_that() {
    let mut model = sample();
    let before = model.project.clone();
    delete(&mut model, "card");
    let change = model.undo[0].clone();
    write(&mut model, "paynote", "Mine");
    assert!(!Message::Undo.ends_typing());
    let Message::Applied(done) = made(&model, Verb::Undo, "card", loaded(before)) else {
        unreachable!()
    };
    let effects = update(&mut model, Message::Undone(change.clone(), done));
    assert_eq!(saves(&effects), [("paynote", None, Some("Mine"))]);
    assert_eq!(model.selected.as_deref(), Some("card"));
    assert!(!model.focus && model.typing.editing.is_none());
    assert_eq!(model.notice, None, "it worked");
}

#[test]
fn a_name_that_could_not_be_saved_goes_with_its_node() {
    let mut model = sample();
    name(&mut model, "card", "Mine");
    delete(&mut model, "card");
    assert!(model.typing.naming.is_none());
    assert!(model.problems.all(&[]).is_empty());
}

#[test]
fn terminals_that_others_left_are_closed_unless_their_node_is_back() {
    let mut model = sample();
    let [gone, back] = ["gone", "dev"].map(terminal_of);
    let running = NodeRunState {
        terminal: Some(back.clone()),
        ..Default::default()
    };
    let local = LocalRunningState {
        closing: vec![gone.clone(), back],
        nodes: [("dev".into(), running)].into(),
        ..Default::default()
    };
    let project = model.project.clone();
    let effects = update(
        &mut model,
        Message::Loaded(Ok(LoadedProject {
            local,
            ..loaded(project)
        })),
    );
    assert!(matches!(&effects[..], [Effect::Close(t)] if *t == gone));
}

fn still_open(reason: &str) -> Message {
    let (terminal, reason) = (terminal_of("gone"), reason.into());
    Message::News(ConnectionNews::StillOpen { terminal, reason })
}

#[test]
fn a_terminal_that_stays_open_is_told_once_while_it_is_left() {
    let mut model = sample();
    let mut left = model.local.clone();
    left.closing.push(terminal_of("gone"));
    update(&mut model, Message::Local(left.clone()));
    update(&mut model, still_open("no"));
    let told = Some("A terminal is still open: no");
    assert_eq!(model.problems.refused.as_deref(), told);

    model.problems.refused = None;
    update(&mut model, Message::Local(left.clone()));
    update(&mut model, still_open("no"));
    assert_eq!(model.problems.refused, None, "trying again is no news");

    let mut closed = left;
    closed.closing.clear();
    update(&mut model, Message::Local(closed));
    update(&mut model, still_open("no"));
    assert_eq!(model.problems.refused.as_deref(), told, "it's a new one");
}

#[test]
fn mending_a_file_leaves_what_it_has_nothing_to_do_with() {
    let mut model = sample();
    update(&mut model, Message::Loaded(Err("pay.md".into())));
    update(&mut model, still_open("no"));
    let project = model.project.clone();
    update(&mut model, Message::Loaded(Ok(loaded(project))));
    let [problem] = model.problems.all(&[])[..] else {
        panic!("the terminal is still open");
    };
    assert!(problem.starts_with("A terminal is"));
}

/// The project with this node's title or text changed, as if by somebody else.
fn changed(model: &Model, id: &str, change: impl Fn(&mut Node)) -> Project {
    let mut project = model.project.clone();
    change(project.nodes.iter_mut().find(|node| node.id == id).unwrap());
    project
}

fn write(model: &mut Model, id: &str, text: &str) {
    update(model, Message::Open(id.into()));
    update(model, Message::EditText(None));
    update(model, Message::TextTyped(text.into()));
}

fn name(model: &mut Model, id: &str, name: &str) {
    let (node, row) = (id.into(), None);
    update(model, Message::Rename { node, row });
    update(model, Message::NameTyped(name.into()));
}

/// What's saved of each node: its ID, title and text.
fn saves(effects: &[Effect]) -> Vec<(&str, Option<&str>, Option<&str>)> {
    let edits = effects.iter().filter_map(|effect| match effect {
        Effect::Save(Save::Edit(edit)) => Some(edit),
        _ => None,
    });
    edits
        .map(|edit| (&edit.node[..], edit.title.as_deref(), edit.text.as_deref()))
        .collect()
}

#[test]
fn claude_can_rename_a_note_while_the_user_types_in_it() {
    let mut model = sample();
    write(&mut model, "paynote", "Mine");
    let project = changed(&model, "paynote", |node| node.title = "Paying".into());
    let version = project.get("paynote").unwrap().version();
    update(&mut model, Message::Loaded(Ok(loaded(project))));
    let effects = update(&mut model, Message::Save);
    assert_eq!(saves(&effects), [("paynote", None, Some("Mine"))]);
    let [Effect::Save(Save::Edit(edit))] = &effects[..] else {
        panic!("{effects:?}");
    };
    assert!(edit.seen.same_content(version));
    assert!(model.typing.conflict(None).is_none());
}

#[test]
fn a_changed_text_waits_for_the_users_choice() {
    let mut model = sample();
    write(&mut model, "paynote", "Mine");
    let project = changed(&model, "paynote", |node| node.body = "Theirs".into());
    update(&mut model, Message::Loaded(Ok(loaded(project))));
    assert!(update(&mut model, Message::Save).is_empty());
    assert_eq!(model.typing.conflict(None).unwrap().1.text, "Mine");
    let effects = update(&mut model, Message::KeepMine("paynote".into()));
    assert_eq!(saves(&effects), [("paynote", None, Some("Mine"))]);
}

#[test]
fn an_empty_or_unchanged_name_saves_nothing() {
    let mut model = sample();
    let title = model.project.get("card").unwrap().title.clone();
    for text in ["", "  ", &title] {
        name(&mut model, "card", text);
        assert!(update(&mut model, Message::NameDone).is_empty());
        assert!(model.typing.naming.is_none(), "{text:?}");
    }
}

#[test]
fn a_name_that_somebody_else_changed_needs_a_second_enter() {
    let mut model = sample();
    name(&mut model, "card", "Mine");
    let project = changed(&model, "card", |node| node.title = "Theirs".into());
    update(&mut model, Message::Loaded(Ok(loaded(project))));
    assert!(update(&mut model, Message::NameDone).is_empty());
    assert!(update(&mut model, Message::StopTyping).is_empty());
    let effects = update(&mut model, Message::NameDone);
    assert_eq!(saves(&effects), [("card", Some("Mine"), None)]);
}

#[test]
fn the_name_and_the_text_of_a_node_are_one_edit() {
    let mut model = sample();
    write(&mut model, "paynote", "Mine");
    name(&mut model, "paynote", "Paying");
    let effects = update(&mut model, Message::StopTyping);
    assert_eq!(saves(&effects), [("paynote", Some("Paying"), Some("Mine"))]);
}

#[test]
fn the_window_closes_at_once_unless_something_is_unsaved() {
    let mut model = sample();
    update(&mut model, Message::Closing);
    assert!(model.closing == Closing::Yes);

    let mut model = sample();
    write(&mut model, "paynote", "Mine");
    update(&mut model, Message::Closing);
    assert!(model.closing == Closing::Warned);
    update(&mut model, Message::Closing);
    assert!(model.closing == Closing::Yes);
}

#[test]
fn the_rules_hear_of_no_program_while_rex_is_away() {
    let mut model = sample();
    let doing = [
        ("dev", ProgramActivity::Working(String::new())),
        ("card", ProgramActivity::NeedsYou("?".into())),
    ];
    update(&mut model, says(doing));
    let known = model.known_programs();
    assert_eq!(
        (&known[&terminal_of("dev")], &known[&terminal_of("card")]),
        (
            &ProgramStatus::Working(String::new()),
            &ProgramStatus::Resting
        )
    );
    let away = ConnectionNews::Offline("Rex isn't running".into());
    update(&mut model, Message::News(away));
    assert!(model.known_programs().is_empty());
}

#[test]
fn nobody_needs_the_user_while_rex_is_away() {
    let mut model = sample();
    ask(&mut model, &["dev"]);
    let away = ConnectionNews::Offline("Rex isn't running".into());
    update(&mut model, Message::News(away));
    assert!(update(&mut model, Message::NextNeeding).is_empty());
    assert_eq!(model.problems.all(&[]), ["Rex isn't running"]);
    update(&mut model, Message::News(ConnectionNews::Online));
    assert!(!update(&mut model, Message::NextNeeding).is_empty());
}

#[test]
fn a_pinned_row_leads_the_tree_and_a_new_node_is_pinned_until_used() {
    let pinned_ids = |model: &Model| -> Vec<String> {
        let tree = model.tree();
        tree.pinned.iter().map(|node| node.id.clone()).collect()
    };
    let mut model = sample();
    let first = |model: &Model| model.tree().pinned[0].id.clone();
    let mut made = model.project.clone();
    let mut node = made.nodes[0].clone();
    node.id = "fresh".into();
    node.edges.clear();
    made.nodes.push(node);
    let effects = update(&mut model, done(Verb::Create, "fresh", made));
    assert!(effects.iter().any(|e| matches!(e, Effect::SavePins)));
    assert_eq!(first(&model), "fresh", "made with New node, so pinned");
    assert!(model.local.pins[0].new);

    model.local.pins[0].at = 0;
    let effects = update(&mut model, Message::Pin("root".into()));
    assert!(matches!(effects[..], [Effect::SavePins]));
    assert_eq!(first(&model), "root", "the newest pin first");
    let rows = layout::rows(&model.tree(), &model.collapsed);
    assert_eq!(
        rows.iter().filter(|row| row.node.id == "root").count(),
        1,
        "a pinned node is only in the pinned rows"
    );
    update(&mut model, Message::Pin("root".into()));
    assert_eq!(pinned_ids(&model), ["fresh"]);
    assert!(!model.local.is_pinned("root"));
}

#[test]
fn alt_and_the_arrow_keys_move_a_row_as_dragging_does() {
    let mut model = sample();
    let rows: Vec<_> = layout::rows(&model.tree(), &model.collapsed)
        .into_iter()
        .map(|row| row.key)
        .collect();
    // A row two levels down, with a sibling above it.
    let key = rows
        .iter()
        .find(|key| {
            let way: Vec<_> = key.split('/').collect();
            way.len() == 3
                && rows.iter().any(|other| {
                    let o: Vec<_> = other.split('/').collect();
                    o.len() == 3
                        && o[1] == way[1]
                        && rows.iter().position(|r| r == other)
                            < rows.iter().position(|r| r == *key)
                })
        })
        .expect("bike-shop has one")
        .clone();
    let way: Vec<_> = key.split('/').map(String::from).collect();
    let moved = |effects: Vec<Effect>| match &effects[..] {
        [Effect::Apply(Command::MoveEdge(moving))] => moving.clone(),
        other => panic!("{other:?}"),
    };
    let up = moved(update(&mut model, Message::MoveRow(key.clone(), Step::Up)));
    assert_eq!((&up.link.from, &up.link.to), (&way[1], &way[2]));
    assert!(matches!(up.to, cipo_core::Moved::At(_)));
    let out = moved(update(&mut model, Message::MoveRow(key.clone(), Step::Out)));
    assert_eq!(out.to, cipo_core::Moved::Under(way[0].clone()));
    let into = moved(update(&mut model, Message::MoveRow(key.clone(), Step::In)));
    assert!(matches!(into.to, cipo_core::Moved::Under(_)));

    // A row at the top has no source to leave.
    let top = rows.iter().find(|key| key.split('/').count() == 2).unwrap();
    assert!(update(&mut model, Message::MoveRow(top.clone(), Step::Out)).is_empty());
    assert!(
        model
            .problems
            .refused
            .as_ref()
            .unwrap()
            .contains("at the top already")
    );

    // Dropped on the line below the root's row, one level to the left: first under the root.
    let below_the_root = |ctrl| Drop {
        at: 1.0,
        levels_moved_sideways: -1,
        ctrl,
    };
    let dropped = update(
        &mut model,
        Message::DropRow(key.clone(), below_the_root(false)),
    );
    let first_under_the_root = cipo_core::Moved::UnderAtPlace {
        new_source: way[0].clone(),
        place: 0,
    };
    assert_eq!(moved(dropped).to, first_under_the_root);
    let added = update(&mut model, Message::DropRow(key, below_the_root(true)));
    assert!(matches!(
        added[..],
        [Effect::Apply(Command::AddEdgeAtPlace { .. })]
    ));
}

#[test]
fn an_idle_agent_that_is_not_open_dozes_off_once_if_the_settings_say_when() {
    let mut model = asleep();
    let mail = model.local.nodes.get_mut("mail").unwrap();
    mail.terminal = Some(terminal_of("mail"));
    update(&mut model, says([("mail", ProgramActivity::Idle)]));
    let dozes = |model: &mut Model, now: u64| {
        let effects = update(model, Message::Minute(1_000_000 + now));
        effects
            .iter()
            .any(|e| matches!(e, Effect::Doze(node) if node == "mail"))
    };
    assert!(!dozes(&mut model, 0));
    assert!(!dozes(&mut model, 100 * 60), "off without the setting");

    model.project.settings.sleep_after_minutes = Some(30);
    model.auto_sleep = Default::default();
    assert!(!dozes(&mut model, 0), "idle from now");
    assert!(!dozes(&mut model, 29 * 60));
    assert!(dozes(&mut model, 30 * 60));
    assert!(!dozes(&mut model, 31 * 60), "only once while it stays idle");

    // Working again, then idle: it counts from then.
    update(
        &mut model,
        says([("mail", ProgramActivity::Working("Tests".into()))]),
    );
    assert!(!dozes(&mut model, 32 * 60));
    update(&mut model, says([("mail", ProgramActivity::Idle)]));
    assert!(!dozes(&mut model, 33 * 60));
    // Open in Focus, it stays on.
    update(&mut model, Message::Select("mail".into()));
    model.focus = true;
    assert!(!dozes(&mut model, 99 * 60));
    model.focus = false;
    assert!(dozes(&mut model, 99 * 60));
}

/// Its corner and the map's width, as the map shows it now.
fn card_on_map(model: &Model, id: &str) -> (f32, f32, f32) {
    let map = layout::map(&model.graph(), &model.collapsed);
    let map = layout::placed(map, &model.local.places);
    let card = map.cards.into_iter().find(|card| card.id == id).unwrap();
    (card.x, card.y, map.width)
}

fn no_card_on_map_covers_another(model: &Model) {
    let map = layout::map(&model.graph(), &model.collapsed);
    let map = layout::placed(map, &model.local.places);
    for (index, first) in map.cards.iter().enumerate() {
        for second in &map.cards[index + 1..] {
            let apart = (first.x - second.x).abs() >= layout::CARD.width
                || (first.y - second.y).abs() >= layout::CARD.height;
            assert!(apart, "{} is over {}", first.id, second.id);
        }
    }
}

fn dragged(node: &str, dx: f32, dy: f32, how: HowADroppedCardIsPlaced) -> Message {
    Message::PlaceCard {
        node: node.into(),
        dx,
        dy,
        how,
    }
}

#[test]
fn a_card_that_is_dragged_with_ctrl_stays_exactly_where_it_was_let_go() {
    let mut model = sample();
    let (x, y, width) = card_on_map(&model, "mail");
    let far_from_the_others = 3000.;
    let moved = dragged(
        "mail",
        far_from_the_others,
        13.,
        HowADroppedCardIsPlaced::ExactlyWhereLetGo,
    );
    assert!(matches!(
        update(&mut model, moved)[..],
        [Effect::SavePlaces]
    ));
    let (new_x, new_y, new_width) = card_on_map(&model, "mail");
    assert_eq!(
        (new_x, new_y),
        ((x + far_from_the_others).round(), (y + 13.).round())
    );
    assert!(new_width > width, "the map grows to hold it");
}

#[test]
fn a_card_that_is_dragged_near_another_lines_up_with_it() {
    let mut model = sample();
    let map = layout::placed(
        layout::map(&model.graph(), &model.collapsed),
        &model.local.places,
    );
    let rightmost = map.cards.iter().filter(|card| card.id != "mail");
    let rightmost = rightmost.max_by(|a, b| a.x.total_cmp(&b.x)).unwrap();
    let (x, y, _) = card_on_map(&model, "mail");
    // Right of every card, not quite a column away, with its top a little below the rightmost card's.
    let wanted_x = rightmost.x + layout::CARD.width + 60.;
    let wanted_y = rightmost.y + 9.;
    let moved = dragged(
        "mail",
        wanted_x - x,
        wanted_y - y,
        HowADroppedCardIsPlaced::LinedUpWithNearbyCards,
    );
    update(&mut model, moved);
    let (new_x, new_y, _) = card_on_map(&model, "mail");
    assert_eq!(new_x, wanted_x.round(), "not close enough to a column");
    assert_eq!(new_y, rightmost.y.round(), "the tops line up");
}

#[test]
fn a_card_that_is_dragged_onto_another_comes_to_rest_beside_it() {
    for how in [
        HowADroppedCardIsPlaced::LinedUpWithNearbyCards,
        HowADroppedCardIsPlaced::ExactlyWhereLetGo,
    ] {
        let mut model = sample();
        let (other_x, other_y, _) = card_on_map(&model, "cart");
        let (x, y, _) = card_on_map(&model, "mail");
        update(
            &mut model,
            dragged("mail", other_x - x + 5., other_y - y + 5., how),
        );
        assert_ne!(card_on_map(&model, "mail"), card_on_map(&model, "cart"));
        no_card_on_map_covers_another(&model);
    }
}

#[test]
fn back_to_layout_is_offered_only_for_a_card_placed_by_hand_and_puts_it_back() {
    let mut model = sample();
    let laid_out = card_on_map(&model, "mail");
    let offers_back_to_layout = |model: &mut Model| {
        update(model, Message::Select("mail".into()));
        let menu = crate::view::view(model).actions;
        menu.iter()
            .any(|action| action.verb == crate::ui::Verb::BackToLayout)
    };
    assert!(!offers_back_to_layout(&mut model));
    assert!(
        update(&mut model, Message::PutCardBackInLayout("mail".into())).is_empty(),
        "nothing to save"
    );
    update(
        &mut model,
        dragged(
            "mail",
            3000.,
            0.,
            HowADroppedCardIsPlaced::ExactlyWhereLetGo,
        ),
    );
    assert!(offers_back_to_layout(&mut model));
    assert!(matches!(
        update(&mut model, Message::PutCardBackInLayout("mail".into()))[..],
        [Effect::SavePlaces, Effect::HideNoticeSoon]
    ));
    assert_eq!(card_on_map(&model, "mail"), laid_out);
    assert!(!offers_back_to_layout(&mut model));
}

/// Where the window draws the card, which is under the pointer while it's held.
fn card_drawn_on_map(model: &Model, id: &str) -> (f32, f32) {
    let map = crate::view::view(model).map;
    let card = map
        .cards
        .into_iter()
        .find(|card| card.node.id == id)
        .unwrap();
    (card.x, card.y)
}

#[test]
fn a_held_card_follows_the_pointer_lined_up_and_shows_no_outline_where_nothing_is_in_the_way() {
    let mut model = sample();
    // Over to the column of the "pay" card, between it and the card below it, where there's room.
    let (other_x, other_y, _) = card_on_map(&model, "pay");
    let (x, y, _) = card_on_map(&model, "mail");
    let between_it_and_the_card_below = other_y + 116. - y;
    update(
        &mut model,
        Message::CardDragged {
            node: "mail".into(),
            dx: other_x - x + 7.,
            dy: between_it_and_the_card_below,
            how: HowADroppedCardIsPlaced::LinedUpWithNearbyCards,
        },
    );
    assert_eq!(
        card_drawn_on_map(&model, "mail"),
        (other_x, y + between_it_and_the_card_below),
        "drawn under the pointer, lined up under the other card as it goes"
    );
    assert_eq!(
        crate::view::view(&model).map.card_drag_landing,
        None,
        "it comes to rest where it's drawn, so nothing else is shown"
    );
    assert_eq!(card_on_map(&model, "mail").0, x, "nothing is placed yet");

    update(
        &mut model,
        Message::CardDragged {
            node: "mail".into(),
            dx: other_x - x + 7.,
            dy: between_it_and_the_card_below,
            how: HowADroppedCardIsPlaced::ExactlyWhereLetGo,
        },
    );
    assert_eq!(
        card_drawn_on_map(&model, "mail"),
        (other_x + 7., y + between_it_and_the_card_below),
        "with Shift held it moves freely"
    );
}

#[test]
fn a_card_held_over_another_shows_where_it_would_come_to_rest_and_comes_to_rest_there() {
    let mut model = sample();
    let (other_x, other_y, _) = card_on_map(&model, "cart");
    let (x, y, _) = card_on_map(&model, "mail");
    let onto_the_other = Message::CardDragged {
        node: "mail".into(),
        dx: other_x - x + 5.,
        dy: other_y - y + 5.,
        how: HowADroppedCardIsPlaced::LinedUpWithNearbyCards,
    };
    assert!(
        update(&mut model, onto_the_other).is_empty(),
        "nothing is saved yet"
    );
    assert_eq!(
        card_drawn_on_map(&model, "mail"),
        (other_x, other_y),
        "it's drawn over the other card while it's held"
    );
    let landing = crate::view::view(&model)
        .map
        .card_drag_landing
        .expect("it shows where it would come to rest");
    assert_ne!(
        (landing.x, landing.y),
        (other_x, other_y),
        "not on the other card"
    );
    assert_eq!(
        card_on_map(&model, "mail").0,
        x,
        "nothing is placed until it's let go"
    );
    update(
        &mut model,
        dragged(
            "mail",
            other_x - x + 5.,
            other_y - y + 5.,
            HowADroppedCardIsPlaced::LinedUpWithNearbyCards,
        ),
    );
    let (new_x, new_y, _) = card_on_map(&model, "mail");
    assert_eq!((new_x, new_y), (landing.x.round(), landing.y.round()));
    assert_eq!(model.card_being_dragged, None, "letting go ends the drag");
    assert_eq!(card_drawn_on_map(&model, "mail"), (new_x, new_y));
}

#[test]
fn a_card_drag_that_is_cancelled_puts_the_card_back_where_it_was() {
    let mut model = sample();
    let before = card_drawn_on_map(&model, "mail");
    update(
        &mut model,
        Message::CardDragged {
            node: "mail".into(),
            dx: 300.,
            dy: 0.,
            how: HowADroppedCardIsPlaced::ExactlyWhereLetGo,
        },
    );
    assert_ne!(card_drawn_on_map(&model, "mail"), before);
    assert!(update(&mut model, Message::CardDragCancelled).is_empty());
    assert_eq!(model.card_being_dragged, None);
    assert_eq!(card_drawn_on_map(&model, "mail"), before);
    assert!(model.local.places.is_empty(), "nothing was placed");
}

#[test]
fn back_to_layout_has_a_toast_whose_undo_puts_the_card_where_the_user_had_it() {
    let mut model = sample();
    update(
        &mut model,
        dragged(
            "mail",
            3000.,
            0.,
            HowADroppedCardIsPlaced::ExactlyWhereLetGo,
        ),
    );
    let placed = card_on_map(&model, "mail");
    update(&mut model, Message::PutCardBackInLayout("mail".into()));
    let toast = crate::view::view(&model).toast.expect("a toast");
    assert_eq!(toast.text, "Put \"Email receipts\" back in the layout");
    assert!(matches!(
        update(&mut model, Message::Undo)[..],
        [Effect::SavePlaces, Effect::HideNoticeSoon]
    ));
    assert_eq!(card_on_map(&model, "mail"), placed);
    assert_eq!(model.notice, None);
}

#[test]
fn undoing_a_row_moved_to_the_top_level_takes_its_pin_off_too() {
    let mut model = sample();
    let rows: Vec<_> = layout::rows(&model.tree(), &model.collapsed)
        .into_iter()
        .map(|row| row.key)
        .collect();
    let key = rows
        .iter()
        .find(|key| key.split('/').count() == 2)
        .expect("bike-shop has a row under a root")
        .clone();
    let way: Vec<String> = key.split('/').map(String::from).collect();
    let (source, moved_node) = (&way[0], &way[1]);
    // The pins are saved, so what's loaded after each change keeps them.
    let with_its_edge = model.project.clone();
    let to_the_top_level = Drop {
        at: 0.0,
        levels_moved_sideways: -10,
        ctrl: false,
    };
    let effects = update(&mut model, Message::DropRow(key.clone(), to_the_top_level));
    assert!(
        effects
            .iter()
            .any(|effect| matches!(effect, Effect::Apply(Command::RemoveEdge(_)))),
        "{effects:?}"
    );
    assert!(model.local.is_pinned(moved_node));

    let mut without_its_edge = with_its_edge.clone();
    let source_node = without_its_edge
        .nodes
        .iter_mut()
        .find(|node| &node.id == source)
        .unwrap();
    source_node.edges.retain(|edge| &edge.to != moved_node);
    let removed = made(
        &model,
        Verb::RemoveEdge,
        source,
        LoadedProject {
            local: model.local.clone(),
            ..loaded(without_its_edge)
        },
    );
    update(&mut model, removed);
    assert!(
        model.local.is_pinned(moved_node),
        "still pinned after the drop"
    );

    let change = UndoableChange {
        id: 1,
        by: Actor::User,
        did: Verb::RemoveEdge,
        node: source.clone(),
        title: String::new(),
        detail: None,
    };
    let Message::Applied(done) = made(
        &model,
        Verb::Undo,
        source,
        LoadedProject {
            local: model.local.clone(),
            ..loaded(with_its_edge)
        },
    ) else {
        unreachable!()
    };
    let effects = update(&mut model, Message::Undone(change, done));
    assert!(
        !model.local.is_pinned(moved_node),
        "the pin went with the undo"
    );
    assert!(
        effects
            .iter()
            .any(|effect| matches!(effect, Effect::SavePins))
    );
    let rows_now = layout::rows(&model.tree(), &model.collapsed);
    assert!(
        rows_now.into_iter().any(|row| row.key == key),
        "back where it was"
    );
}
