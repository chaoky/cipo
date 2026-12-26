//! Terminals that somebody else closes or replaces while a window is open, on a real Rex server.

use cipo::{App, Config, Message, start_agent, ui::Cipo};
use cipo_core::{Actor, Command, LocalRunningState, ProgramStatus, RexTerminalAddress, store};
use i_slint_backend_testing::init_integration_test_with_system_time;
use rex_client::{Block, Client, testing::Server};
use slint::ComponentHandle;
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

fn terminal(folder: &Path, id: &str) -> Option<RexTerminalAddress> {
    LocalRunningState::load(folder).unwrap().nodes[id]
        .terminal
        .clone()
}

fn tip(app: &App) -> String {
    app.window().global::<Cipo>().get_selected().tip.into()
}

/// Another window deletes a node and closes its terminal, and the node comes back. Rex's news of the
/// closing takes longer than the files, so the terminal itself is left to the caller.
fn delete_and_undo(folder: &Path, id: &str) -> RexTerminalAddress {
    let own = terminal(folder, id).unwrap();
    let (node, seen) = (id.into(), None);
    let programs = [(own.clone(), ProgramStatus::Resting)].into();
    let command = Command::Delete { node, seen };
    let deleted = store::change(folder, command, &Actor::User, &programs);
    let offer = deleted.unwrap().unwrap().loaded.undo[0].clone();
    let closing = store::start_closing(folder, &own).unwrap().unwrap();
    closing.end(folder, true).unwrap();
    let undone = store::undo(folder, &offer, &Actor::User);
    undone.unwrap().unwrap();
    own
}

#[test]
fn a_terminal_that_closes_is_forgotten_and_a_newer_one_is_not() {
    init_integration_test_with_system_time();
    let runtime = tokio::runtime::Runtime::new().unwrap();
    let server = runtime.block_on(Server::start()).unwrap();
    let folder = tempfile::tempdir().unwrap();
    let nodes = folder.path().join(".cipo/nodes");
    fs::create_dir_all(&nodes).unwrap();
    let mut config = Config::new(folder.path().into()).unwrap();
    config.socket = server.socket();
    let script = "printf '\\033]7501;state=idle\\007'; exec cat";
    config.stand_in = Some(["/bin/sh", "-c", script].map(Into::into).into());
    for id in ["renewed", "back", "other"] {
        let text = format!("+++\nkind = \"agent\"\ntitle = \"{id}\"\n+++\n");
        fs::write(nodes.join(format!("{id}.md")), text).unwrap();
    }
    for id in ["renewed", "back"] {
        runtime.block_on(start_agent(&config, id)).unwrap();
    }

    let app = App::new(config.clone()).unwrap();
    let (path, handle) = (folder.path().to_owned(), runtime.handle().clone());
    let socket = server.socket();
    let close = move |terminal: RexTerminalAddress| {
        let socket = socket.clone();
        handle.spawn(async move {
            let (client, _events) = Client::connect(&socket).await.unwrap();
            client.open_session("cipo").await.unwrap();
            let (session, id) = (terminal.session, terminal.block);
            client.close(&Block { session, id }).await.unwrap();
        })
    };
    let handle = runtime.handle().clone();
    let test = {
        let app = app.clone();
        async move {
            app.send(Message::Select("back".into()));
            until("the window knows it", || tip(&app).starts_with("Idle")).await;

            // The window doesn't hear that the node has got another terminal.
            let old = terminal(&path, "renewed").unwrap();
            let new = RexTerminalAddress::from((old.session.clone(), "newer".to_owned()));
            LocalRunningState::update(&path, |local| {
                local.nodes.get_mut("renewed").unwrap().terminal = Some(new.clone());
            })
            .unwrap();
            close(old).await.unwrap();
            sleep(300).await;
            assert_eq!(terminal(&path, "renewed"), Some(new));

            // The window reads that this one has none before it hears that it was closed. Rex's news of
            // another agent makes it read the file.
            let old = delete_and_undo(&path, "back");
            app.reload();
            handle
                .spawn(async move { start_agent(&config, "other").await.map(drop) })
                .await
                .unwrap()
                .unwrap();
            sleep(300).await;
            close(old).await.unwrap();
            until("it sleeps", || tip(&app).starts_with("Asleep")).await;
            slint::quit_event_loop().unwrap();
        }
    };
    let test = slint::spawn_local(test).unwrap();
    slint::run_event_loop_until_quit().unwrap();
    runtime.block_on(test);
}
