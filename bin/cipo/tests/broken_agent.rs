//! A running agent whose file breaks, on a real Rex server.

use cipo::{App, Config, Message, start_agent, ui::Cipo};
use cipo_core::{LocalRunningState, RexTerminalAddress, Verb};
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

fn terminal(folder: &Path, id: &str) -> Option<RexTerminalAddress> {
    let local = LocalRunningState::load(folder).unwrap();
    local.nodes.get(id)?.terminal.clone()
}

fn tip(app: &App) -> String {
    app.window().global::<Cipo>().get_selected().tip.into()
}

fn problems(app: &App) -> String {
    app.window().global::<Cipo>().get_problems().into()
}

/// The window opens while "pay" is broken, and connects.
async fn use_the_window(app: &App, folder: &Path, good: &str) {
    let cipo = app.window().global::<Cipo>();
    let pay = terminal(folder, "pay");
    app.send(Message::Select("other".into()));
    until("it's connected", || tip(app).starts_with("Idle")).await;
    assert_eq!(cipo.get_loose().row_count(), 1);
    app.send(Message::Do {
        verb: Verb::Delete,
        node: "other".into(),
    });
    until("the other one is closed", || {
        terminal(folder, "other").is_none()
    })
    .await;
    assert_eq!(terminal(folder, "pay"), pay);

    // Once it's fixed, the same program is there, and it stays there when the file breaks again.
    let file = folder.join(".cipo/nodes/pay.md");
    fs::write(&file, good).unwrap();
    app.reload();
    app.send(Message::Open("pay".into()));
    until("it's idle", || tip(app).starts_with("Idle")).await;
    fs::write(&file, "?").unwrap();
    app.reload();
    app.send(Message::SwitchView);
    app.send(Message::SwitchView);
    until("the mistake is told", || problems(app).contains("pay.md")).await;
    assert!(cipo.get_terminal() && tip(app).starts_with("Idle"));
    assert!(
        !problems(app).contains("can't be shown"),
        "{}",
        problems(app)
    );
    assert!(!problems(app).contains("didn't start"), "{}", problems(app));
    assert_eq!(terminal(folder, "pay"), pay);
}

#[test]
fn a_running_agent_outlives_a_mistake_in_its_file() {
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
    let text = |id: &str| format!("+++\nkind = \"agent\"\ntitle = \"{id}\"\n+++\n");
    for id in ["pay", "other"] {
        fs::write(nodes.join(format!("{id}.md")), text(id)).unwrap();
        runtime.block_on(start_agent(&config, id)).unwrap();
    }
    let started = terminal(folder.path(), "pay").unwrap();
    fs::write(nodes.join("pay.md"), "?").unwrap();
    let refused = runtime.block_on(start_agent(&config, "pay"));
    let reason = refused.err().unwrap().to_string();
    assert_eq!(reason, "pay.md: the file must start with a `+++` line");

    let app = App::new(config).unwrap();
    let path = folder.path().to_owned();
    let used = slint::spawn_local({
        let app = app.clone();
        async move {
            use_the_window(&app, &path, &text("pay")).await;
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
    let left: Vec<_> = left.into_iter().map(|block| block.id).collect();
    assert_eq!(left, [started.block]);
}
