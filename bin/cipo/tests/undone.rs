//! What becomes of the program of a node that's deleted in the window and comes back, on a real Rex server.

use cipo::{App, Config, Message, start_agent, ui::Cipo};
use cipo_core::{
    Actor, Command, LocalRunningState, NodeRunState, ProgramStatus, Project, Verb, store,
};
use i_slint_backend_testing::init_integration_test_with_system_time;
use rex_client::{Client, testing::Server};
use slint::{ComponentHandle, Model};
use std::{fs, path::Path, time::Duration};

async fn sleep(milliseconds: u64) {
    let (done, wait) = tokio::sync::oneshot::channel();
    slint::Timer::single_shot(Duration::from_millis(milliseconds), move || {
        let _ = done.send(());
    });
    let _ = wait.await;
}

async fn until(what: &str, is_true: impl Fn() -> bool) {
    for _ in 0..200 {
        if is_true() {
            return;
        }
        sleep(50).await;
    }
    panic!("waited too long until {what}");
}

fn running(folder: &Path, id: &str) -> NodeRunState {
    LocalRunningState::load(folder).unwrap().nodes[id].clone()
}

fn is_there(folder: &Path, id: &str) -> bool {
    Project::load(folder).unwrap().get(id).is_some()
}

/// Why the selected node can't be deleted, or nothing.
fn refused(app: &App) -> Option<String> {
    let actions = app.window().global::<Cipo>().get_actions();
    let delete = actions.iter().find(|action| action.label == "Delete")?;
    Some(delete.refused.into())
}

/// Selects a node, and waits until the window says this about deleting it.
async fn until_menu(app: &App, node: &str, says: impl Fn(&str) -> bool) {
    app.send(Message::Select(node.into()));
    let what = format!("the menu of {node} is right");
    until(&what, || refused(app).is_some_and(|reason| says(&reason))).await;
}

fn delete(app: &App, node: &str) {
    app.send(Message::Do {
        verb: Verb::Delete,
        node: node.into(),
    });
}

async fn use_the_window(app: &App, folder: &Path) {
    let nothing_closes = || LocalRunningState::load(folder).unwrap().closing.is_empty();

    until_menu(app, "busy", |reason| reason.contains("is working")).await;
    delete(app, "busy");
    assert!(is_there(folder, "busy"), "the rules refuse it too");

    until_menu(app, "slow", str::is_empty).await;
    delete(app, "slow");
    assert!(!is_there(folder, "slow"));
    until("it's closed", nothing_closes).await;
    app.send(Message::Undo);
    assert!(is_there(folder, "slow"));

    // Undone while the terminal is closing, or before.
    until_menu(app, "quick", str::is_empty).await;
    delete(app, "quick");
    app.send(Message::Undo);
    assert!(is_there(folder, "quick"));
    until("that's settled", nothing_closes).await;
    // Nothing has changed since, so this says that the menu is up to date.
    until_menu(app, "slow", str::is_empty).await;
    until_menu(app, "quick", str::is_empty).await;
}

#[test]
fn a_node_that_is_back_has_its_program_or_none_but_never_a_closed_one() {
    init_integration_test_with_system_time();
    let runtime = tokio::runtime::Runtime::new().unwrap();
    let server = runtime.block_on(Server::start()).unwrap();
    let folder = tempfile::tempdir().unwrap();
    let nodes = folder.path().join(".cipo/nodes");
    fs::create_dir_all(&nodes).unwrap();
    let mut config = Config::new(folder.path().into()).unwrap();
    config.socket = server.socket();
    for (id, state) in [
        ("early", "idle"),
        ("slow", "idle"),
        ("quick", "idle"),
        ("busy", "working"),
    ] {
        let script = format!("printf '\\033]7501;state={state}\\007'; exec cat");
        config.stand_in = Some(["/bin/sh", "-c", &script].map(Into::into).into());
        let text = format!("+++\nkind = \"agent\"\ntitle = \"{id}\"\n+++\n");
        fs::write(nodes.join(format!("{id}.md")), text).unwrap();
        runtime.block_on(start_agent(&config, id)).unwrap();
    }
    let started = ["early", "slow", "quick", "busy"].map(|id| running(folder.path(), id));

    // Deleted and undone by programs that didn't get to closing it.
    let (node, seen) = ("early".into(), None);
    let programs = [(started[0].terminal.clone().unwrap(), ProgramStatus::Resting)].into();
    let command = Command::Delete { node, seen };
    let deleted = store::change(folder.path(), command, &Actor::User, &programs);
    let offer = deleted.unwrap().unwrap().loaded.undo[0].clone();
    let undone = store::undo(folder.path(), &offer, &Actor::User);
    undone.unwrap().unwrap();

    let app = App::new(config).unwrap();
    let path = folder.path().to_owned();
    let used = slint::spawn_local({
        let app = app.clone();
        async move {
            use_the_window(&app, &path).await;
            slint::quit_event_loop().unwrap();
        }
    });
    slint::run_event_loop_until_quit().unwrap();
    runtime.block_on(used.unwrap());
    drop(app);

    let left = runtime.block_on(async {
        let (client, _events) = Client::connect(&server.socket()).await.unwrap();
        let session = client.open_session("cipo").await.unwrap();
        client.blocks(&session).await.unwrap()
    });
    let is_left = |running: &NodeRunState| {
        let terminal = running.terminal.as_ref().unwrap();
        left.iter().any(|block| block.id == terminal.block)
    };
    let [early, slow, quick, busy] = &started;
    let now = |id: &str| running(folder.path(), id);
    assert_eq!((&now("early"), &now("busy")), (early, busy));
    assert!(is_left(early) && is_left(busy));
    assert_eq!(now("slow").terminal, None);
    assert!(!is_left(slow));
    // Whoever is first decides, but both agree.
    assert_eq!(now("quick").terminal.is_some(), is_left(quick));
    for (id, before) in [("slow", slow), ("quick", quick)] {
        assert!(before.claude_session.is_some());
        assert_eq!(
            now(id).claude_session,
            before.claude_session,
            "it can resume"
        );
    }
}
