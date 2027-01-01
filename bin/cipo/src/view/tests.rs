use super::*;
use crate::{
    programs::ConnectionNews, update::Effect, update::Message, update::tests::ask,
    update::tests::listens, update::tests::port, update::tests::sample, update::tests::says,
    update::tests::terminal_of, update::update,
};
use cipo_core::{Edge, LocalRunningState, NodeRunState};

fn row<'a>(shown: &'a WindowContents, id: &str) -> &'a NodeInfo {
    let row = shown.rows.iter().find(|row| row.node.id == id);
    &row.unwrap().node
}

#[test]
fn nodes_with_one_title_are_told_apart() {
    let mut model = sample();
    let mail = model.project.get("mail").unwrap().clone();
    let source = source(&model, &mail).unwrap().to_owned();
    model.project.nodes.push(Node {
        id: "mail2".into(),
        title: mail.title.to_uppercase(),
        edges: vec![],
        ..mail
    });
    let titles = |model: &Model| {
        let titles = Titles::new(model);
        ["mail", "mail2", "sale"].map(|id| titles.more(model, model.project.get(id).unwrap()))
    };
    assert_eq!(
        titles(&model),
        [source.clone(), "mail2".into(), String::new()]
    );

    // Once they're in the same node, that's not enough.
    let mut nodes = model.project.nodes.iter_mut();
    let above = nodes.find(|node| {
        node.edges
            .iter()
            .any(|edge| edge.to == "mail" && edge.kind == model.followed)
    });
    above.unwrap().edges.push(Edge {
        to: "mail2".into(),
        kind: model.followed.clone(),
    });
    let both = ["mail", "mail2"].map(|id| format!("{source}, {id}"));
    assert_eq!(titles(&model)[..2], both);
}

#[test]
fn a_question_shows_on_the_node_or_on_what_hides_it() {
    let mut model = sample();
    ask(&mut model, &["card", "mail", "dev"]);
    let open = view(&model);
    assert_eq!(open.needing, 3);
    assert_eq!(row(&open, "card").attention, "Needs you");
    assert_eq!(row(&open, "card").tip, "Needs you\nWhich?");
    assert_eq!(row(&open, "pay").attention, "");

    update(&mut model, Message::Toggle("pay".into()));
    let closed = view(&model);
    assert_eq!(closed.needing, 3);
    assert_eq!(row(&closed, "pay").attention, "2 need you");
    assert_eq!(row(&closed, "dev").attention, "Needs you");
}

#[test]
fn the_bar_has_one_line_for_every_problem() {
    assert_eq!(summary(&[]), "");
    assert_eq!(
        summary(&["cipo.toml: line 1\n  | max = 3"]),
        "cipo.toml: line 1"
    );
    assert_eq!(
        summary(&["Rex is away", "pay.md"]),
        "2 problems: Rex is away"
    );
}

#[test]
fn only_agents_at_work_count_and_there_can_be_more_than_the_limit() {
    let mut model = sample();
    model.project.settings.max_working_agents = 1;
    let doing = [
        ("card", ProgramActivity::Working(String::new())),
        ("cart", ProgramActivity::Working(String::new())),
        ("mail", ProgramActivity::Idle),
        ("pay", ProgramActivity::NeedsYou("Which?".into())),
        ("dev", ProgramActivity::Working(String::new())),
    ];
    update(&mut model, says(doing));
    let shown = view(&model);
    assert_eq!((shown.working, shown.max_working), (2, 1));
}

#[test]
fn each_kind_of_edge_makes_its_own_tree() {
    let mut model = sample();
    let labels = |shown: &WindowContents| -> Vec<String> {
        shown.kinds.iter().map(|k| k.label.to_string()).collect()
    };
    let branches = view(&model);
    assert_eq!(labels(&branches), ["Branches", "Depends on", "Groups"]);
    assert_eq!((branches.rows.len(), branches.loose.len()), (22, 0));

    update(&mut model, Message::Follow("groups".into()));
    let groups = view(&model);
    let mail = |rows: &[TreeRow]| rows.iter().filter(|r| r.node.id == "mail").count();
    assert_eq!((mail(&groups.rows), mail(&groups.loose)), (2, 0));
    assert_eq!(groups.map.cards.len(), 22);

    model.followed = "blocks".into();
    assert_eq!(view(&model).loose.len(), 22);
    assert_eq!(labels(&view(&model)).last().unwrap(), "Blocks");
}

#[test]
fn an_action_that_is_impossible_says_why() {
    let mut model = sample();
    let refused = |model: &Model| {
        let shown = view(model);
        let mut actions = shown.actions.iter();
        let delete = actions.find(|action| action.label == "Delete");
        delete.unwrap().refused.to_string()
    };
    assert!(view(&model).actions.is_empty(), "nothing is selected");
    update(&mut model, Message::Select("card".into()));
    assert_eq!(refused(&model), "");

    let running = NodeRunState {
        terminal: Some(terminal_of("card")),
        ..Default::default()
    };
    let local = LocalRunningState {
        nodes: [("card".into(), running)].into(),
        ..Default::default()
    };
    update(&mut model, Message::Local(local));
    assert!(refused(&model).starts_with("Rex isn't answering"));
    update(
        &mut model,
        says([("card", ProgramActivity::Working(String::new()))]),
    );
    assert!(refused(&model).starts_with("\"Card provider setup\" is working"));
    update(&mut model, says([("card", ProgramActivity::Idle)]));
    assert_eq!(refused(&model), "");
    update(
        &mut model,
        Message::News(ConnectionNews::Offline("gone".into())),
    );
    assert!(refused(&model).starts_with("Rex isn't answering"));
}

fn menu(model: &Model) -> Vec<(String, String)> {
    let actions = view(model).actions.into_iter();
    actions
        .map(|action| (action.label.into(), action.refused.into()))
        .collect()
}

fn change_running(model: &mut Model, id: &str, change: impl FnOnce(&mut NodeRunState)) {
    let mut local = model.local.clone();
    change(local.nodes.entry(id.into()).or_default());
    update(model, Message::Local(local));
}

fn told(model: &Model, id: &str) -> (Status, String) {
    let shown = view(model);
    let node = row(&shown, id);
    (node.status, node.tip.to_string())
}

#[test]
fn a_menu_has_fork_sleep_and_recap_or_resume_or_the_reason_against_it() {
    let mut model = sample();
    update(&mut model, Message::Select("mail".into()));
    let pair = |label: &str, refused: &str| (label.to_owned(), refused.to_owned());
    let archive = || pair("Archive", "");
    let delete = || pair("Delete", "");
    let worktree = || pair("Own worktree", "");
    let elsewhere = pair("Resume", "transcript not on this computer");
    assert_eq!(menu(&model), [elsewhere, worktree(), archive(), delete()]);
    change_running(&mut model, "mail", |mail| {
        mail.claude_session = Some("talk".into());
    });
    let expired = pair("Resume", "transcript expired");
    assert_eq!(menu(&model), [expired, worktree(), archive(), delete()]);
    update(&mut model, Message::Transcripts(["talk".into()].into()));
    let fork = || pair("Fork", "");
    let resume = pair("Resume", "");
    assert_eq!(
        menu(&model),
        [resume, fork(), worktree(), archive(), delete()]
    );
    update(
        &mut model,
        Message::News(ConnectionNews::Offline("gone".into())),
    );
    assert_eq!(menu(&model)[0], pair("Resume", "Rex isn't running"));
    assert_eq!(menu(&model)[1], pair("Fork", "Rex isn't running"));
    update(&mut model, Message::News(ConnectionNews::Online));

    change_running(&mut model, "mail", |mail| {
        mail.terminal = Some(terminal_of("mail"));
        mail.socket = Some("/tmp/1.sock".into());
    });
    update(&mut model, says([("mail", ProgramActivity::Idle)]));
    let recap = || pair("Recap", "");
    let first = "Put it to sleep first, so it starts in its new folder.";
    let on_worktree = || pair("Own worktree", first);
    let sleep = || pair("Sleep", "");
    let on = [fork(), on_worktree(), sleep(), recap(), archive(), delete()];
    assert_eq!(menu(&model), on);
    let on = "1 shell still running".to_owned();
    update(&mut model, says([("mail", ProgramActivity::Working(on))]));
    let why = "\"Email receipts\" is working: 1 shell still running.";
    assert_eq!(menu(&model)[2..4], [pair("Sleep", why), recap()]);
    update(
        &mut model,
        says([("mail", ProgramActivity::NeedsYou("Which?".into()))]),
    );
    assert_eq!(menu(&model)[3], recap());
    update(&mut model, says([("mail", ProgramActivity::Ended)]));
    let ended = [fork(), on_worktree(), sleep(), archive(), delete()];
    assert_eq!(menu(&model), ended);
    update(&mut model, Message::Select("dev".into()));
    assert_eq!(
        menu(&model),
        [worktree(), archive(), delete()],
        "a terminal doesn't sleep"
    );
}

#[test]
fn a_tip_has_the_status_and_the_gist_or_what_the_agent_is_at() {
    let mut model = sample();
    let (asleep, before) = told(&model, "mail");
    assert_eq!(asleep, Status::Resting);
    let gist = before.strip_prefix("Asleep\n").unwrap().to_owned();
    update(&mut model, says([("mail", ProgramActivity::Idle)]));
    assert_eq!(told(&model, "mail").1, format!("Idle\n{gist}"));
    update(&mut model, says([("mail", ProgramActivity::Starting)]));
    assert_eq!(told(&model, "mail").0, Status::Working);
    assert_eq!(view(&model).working, 0, "it isn't at work yet");
    update(
        &mut model,
        says([("mail", ProgramActivity::Working("Tests".into()))]),
    );
    assert_eq!(told(&model, "mail").1, "Working\nTests");
    assert_eq!(view(&model).working, 1);
}

#[test]
fn a_terminal_shows_the_ports_it_listens_on_until_its_program_ends() {
    use rex_client::ListeningAddress::EveryAddress;
    let mut model = sample();
    let ports = [3000, 5173, 9229].map(|number| port(number, EveryAddress));
    update(&mut model, listens("dev", ports.to_vec()));
    let shown = view(&model);
    let dev = row(&shown, "dev");
    assert_eq!(
        (
            dev.first_listening_port.label.as_str(),
            dev.second_listening_port.label.as_str()
        ),
        (":3000", ":5173")
    );
    assert_eq!(dev.more_listening_ports, 1);
    assert!(dev.first_listening_port.can_open);
    assert!(
        dev.tip.ends_with("\nListening on :3000, :5173 and :9229"),
        "{}",
        dev.tip
    );

    update(&mut model, says([("dev", ProgramActivity::Ended)]));
    let shown = view(&model);
    assert_eq!(row(&shown, "dev").first_listening_port.number, 0);
    update(&mut model, listens("dev", ports.into()));
    update(
        &mut model,
        Message::News(ConnectionNews::Offline("gone".into())),
    );
    assert_eq!(row(&view(&model), "dev").more_listening_ports, 0);
}

#[test]
fn enter_tries_again_after_a_failed_start() {
    let mut model = sample();
    update(&mut model, Message::Open("dev".into()));
    let ended = |model: &Model| match view(model).focus {
        Some(Focus::Terminal { ended, .. }) => ended,
        _ => panic!("a terminal is open"),
    };
    assert!(!ended(&model));
    let (node, reason) = ("dev".to_owned(), "no folder".to_owned());
    update(
        &mut model,
        Message::News(ConnectionNews::Failed { node, reason }),
    );
    assert!(ended(&model));
    update(&mut model, says([("dev", ProgramActivity::Idle)]));
    assert!(!ended(&model), "somebody else has started it");

    // One that only can't be shown is tried again by itself.
    update(&mut model, says([]));
    let (node, reason) = ("dev".to_owned(), "nonsense".to_owned());
    update(&mut model, Message::Unreadable { node, reason });
    assert!(!ended(&model));
}

#[test]
fn without_a_recap_an_agent_says_that_it_sleeps() {
    let mut model = sample();
    let mail = |model: &mut Model| {
        let mut nodes = model.project.nodes.iter_mut();
        nodes.find(|node| node.id == "mail").unwrap().body = String::new();
    };
    mail(&mut model);
    let about = |model: &Model| match view(model).focus {
        Some(Focus::Text { about, .. }) => about,
        Some(Focus::Terminal { start: true, .. }) => "a new start".into(),
        _ => "something else".into(),
    };
    update(&mut model, Message::Open("mail".into()));
    assert_eq!(about(&model), "a new start");
    update(&mut model, says([("mail", ProgramActivity::Idle)]));
    assert_eq!(about(&model), "something else");

    // It goes to sleep, or Rex restarts. Either way it isn't started again.
    change_running(&mut model, "mail", |mail| {
        mail.claude_session = Some("talk".into());
    });
    update(&mut model, Message::Transcripts(["talk".into()].into()));
    update(&mut model, says([]));
    assert_eq!(about(&model), "Asleep.");
    assert_eq!(told(&model, "mail").1, "Asleep");

    update(&mut model, Message::Select("card".into()));
    update(&mut model, Message::Select("mail".into()));
    assert_eq!(about(&model), "a new start");
    update(&mut model, Message::Transcripts([].into()));
    assert_eq!(about(&model), "Can't resume: transcript expired.");
    assert_eq!(menu(&model)[0].1, "transcript expired");
}

#[test]
fn a_recap_stands_alone_unless_its_agent_cannot_resume() {
    let mut model = sample();
    let about = |model: &Model| match view(model).focus {
        Some(Focus::Text { about, .. }) => about,
        _ => panic!("a text is open"),
    };
    update(&mut model, Message::Open("mail".into()));
    assert_eq!(
        about(&model),
        "Can't resume: transcript not on this computer."
    );
    change_running(&mut model, "mail", |mail| {
        mail.claude_session = Some("talk".into());
    });
    update(&mut model, Message::Transcripts(["talk".into()].into()));
    assert_eq!(about(&model), "");
    update(&mut model, Message::Select("sale".into()));
    assert_eq!(about(&model), "", "a note's text needs no words");
}

#[test]
fn of_a_nodes_rows_only_the_clicked_one_is_selected() {
    let mut model = sample();
    update(&mut model, Message::Follow("groups".into()));
    let marked = |model: &Model| {
        let rows = view(model)
            .rows
            .into_iter()
            .filter(|row| row.node.id == "mail");
        rows.map(|row| (row.key.to_string(), row.selected, row.also))
            .collect::<Vec<_>>()
    };
    let keys: Vec<_> = marked(&model).into_iter().map(|(key, ..)| key).collect();
    let [first, second] = &keys[..] else {
        panic!("it's in two groups: {keys:?}");
    };
    let only = |clicked: &String| {
        let rows = keys.iter();
        rows.map(|key| (key.clone(), key == clicked, key != clicked))
            .collect::<Vec<_>>()
    };
    update(&mut model, Message::Select("mail".into()));
    assert_eq!(marked(&model), only(first));

    let (node, row) = ("mail".to_owned(), second.clone());
    let effects = update(&mut model, Message::SelectRow { node, row });
    assert!(matches!(&effects[..], [Effect::Reveal]), "{effects:?}");
    assert_eq!(marked(&model), only(second));
    update(&mut model, Message::Open("mail".into()));
    assert_eq!(marked(&model), only(second), "it's opened from there");
    update(&mut model, Message::GoToMain("mail".into()));
    assert_eq!(marked(&model), only(first));

    // Its row goes, and with it what the user chose.
    model.selected_row = Some("gone".into());
    assert_eq!(marked(&model), only(first));
    update(&mut model, Message::Deselect);
    assert!(
        marked(&model)
            .iter()
            .all(|(_, selected, also)| !selected && !also)
    );
}

#[test]
fn programs_have_a_status_of_their_kind() {
    let doing = Some(&ProgramActivity::Working(String::new()));
    let name = |kind, doing| status_name(kind, status(kind, doing));
    assert_eq!(name(Kind::Agent, doing), "Working");
    assert_eq!(name(Kind::Terminal, doing), "Running");
    assert_eq!(name(Kind::Agent, None), "Asleep");
    assert_eq!(name(Kind::Terminal, Some(&ProgramActivity::Ended)), "Off");
    assert_eq!(name(Kind::Note, None), "");
}

#[test]
fn a_running_agent_shows_its_terminal_instead_of_its_recap() {
    let mut model = sample();
    update(&mut model, Message::Select("mail".into()));
    assert!(view(&model).focus.is_none());
    update(&mut model, Message::Open("mail".into()));
    assert!(matches!(
        view(&model).focus,
        Some(Focus::Text {
            editable: false,
            ..
        })
    ));
    ask(&mut model, &["mail"]);
    assert!(matches!(
        view(&model).focus,
        Some(Focus::Terminal { ended: false, .. })
    ));
}
