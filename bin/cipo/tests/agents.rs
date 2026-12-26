//! Agents that `cipo mcp` starts while the window is open.

use cipo::{
    App, Config, Message, ask_programs, check_message, close_terminal, start_agent, ui::Cipo,
};
use cipo_core::{Actor, Command, LocalRunningState, ProgramStatus, ProgramStatuses, store};
use i_slint_backend_testing::{ElementHandle, init_integration_test_with_system_time};
use mcp_tools_server::Readiness;
use rex_client::testing::Server;
use slint::ComponentHandle;
use std::{fs, time::Duration};

/// Reports a status as Claude Code does, and stays.
fn agent_that_says(status: &str) -> Option<Vec<String>> {
    let script = format!("printf '\\033]7501;{status}\\007'; exec cat");
    Some(vec!["/bin/sh".into(), "-c".into(), script])
}

async fn until(app: &App, what: &str, test: impl Fn() -> bool) {
    for _ in 0..200 {
        // Nothing is drawn here, and that's what would otherwise build newly shown parts.
        let _ = ElementHandle::find_by_accessible_label(app.window(), "").count();
        if test() {
            return;
        }
        let (done, wait) = tokio::sync::oneshot::channel();
        slint::Timer::single_shot(Duration::from_millis(50), move || {
            let _ = done.send(());
        });
        let _ = wait.await;
    }
    let cipo = app.window().global::<Cipo>();
    panic!(
        "never happened: {what}. It says \"{}\" and \"{}\"",
        cipo.get_selected().tip,
        cipo.get_problem()
    );
}

#[test]
fn the_window_follows_an_agent_it_did_not_start() {
    init_integration_test_with_system_time();
    let runtime = tokio::runtime::Runtime::new().unwrap();
    let server = runtime.block_on(Server::start()).unwrap();
    let folder = tempfile::tempdir().unwrap();
    fs::create_dir_all(folder.path().join(".cipo/nodes")).unwrap();
    for (id, kind) in [
        ("dev", "terminal"),
        ("ready", "agent"),
        ("asks", "agent"),
        ("ends", "agent"),
        ("works", "agent"),
    ] {
        let text = format!("+++\nkind = \"{kind}\"\ntitle = \"The {id}\"\n+++\n");
        fs::write(folder.path().join(format!(".cipo/nodes/{id}.md")), text).unwrap();
    }
    let mut config = Config::new(folder.path().into()).unwrap();
    config.socket = server.socket();
    config.stand_in = Some(vec!["/bin/sh".into()]);
    let start = |id: &str, stand_in| {
        let config = Config {
            stand_in,
            ..config.clone()
        };
        runtime.block_on(start_agent(&config, id))
    };

    let app = App::new(config.clone()).unwrap();
    app.window().show().unwrap();
    let ready = start("ready", agent_that_says("state=idle")).unwrap();
    assert_eq!(ready.name, "The ready");
    assert!(matches!(ready.readiness, Readiness::Ready));
    let asks = agent_that_says("state=blocked:kind=question:msg=cGljayBvbmU=");
    let asks = start("asks", asks).unwrap();
    assert!(matches!(asks.readiness, Readiness::NeedsUser(q) if q == "pick one"));
    let exits = Some(["/bin/sh", "-c", "exit"].map(Into::into).into());
    let error = start("ends", exits).err().unwrap().to_string();
    assert!(error.contains("ended as soon as it started"), "{error}");

    start("works", agent_that_says("state=working")).unwrap();
    let message = |to, limit| {
        let settings = format!("max_working_agents = {limit}");
        fs::write(folder.path().join(".cipo/cipo.toml"), settings).unwrap();
        runtime
            .block_on(check_message(&config, to))
            .unwrap()
            .is_ok()
    };
    // One agent is working. The idle one and the one with a question don't count.
    assert!(!message("The ready", 1));
    assert!(message("The works", 1), "it's working already");
    assert!(message("Somebody else's session", 1));
    assert!(message("The ready [4e194b]", 2));
    assert!(
        !message("The asks", 2),
        "the last place was just given away"
    );

    let program = |id: &str| {
        runtime
            .block_on(ask_programs(&config, &[id.into()]))
            .unwrap()
    };
    let terminal = |id: &str| {
        let local = LocalRunningState::load(folder.path()).unwrap();
        local.nodes[id].terminal.clone().unwrap()
    };
    let says = |id: &str, program| ProgramStatuses::from([(terminal(id), program)]);
    assert_eq!(
        program("works"),
        says("works", ProgramStatus::Working(String::new()))
    );
    assert_eq!(program("asks"), says("asks", ProgramStatus::Resting));
    assert_eq!(program("dev"), ProgramStatuses::new(), "it has none");
    let before = LocalRunningState::load(folder.path()).unwrap();
    assert!(before.nodes["works"].terminal.is_some());
    let ends = before.nodes["ends"].terminal.clone().unwrap();
    let close = || runtime.block_on(close_terminal(&config, &ends));
    close().unwrap();
    let kept = says("ends", ProgramStatus::Ended);
    assert_eq!(program("ends"), kept, "its node is there");
    let (node, seen) = ("ends".into(), None);
    let delete = Command::Delete { node, seen };
    let deleted = store::change(folder.path(), delete, &Actor::User, &kept);
    deleted.unwrap().unwrap();
    close().unwrap();
    close().expect("one that's gone counts as closed");
    assert_eq!(program("ends"), ProgramStatuses::new());
    let after = LocalRunningState::load(folder.path()).unwrap();
    assert_eq!(after.nodes["ends"].terminal, None);
    assert!(after.nodes["ends"].claude_session.is_some());

    let local = {
        let folder = folder.path().to_owned();
        move || LocalRunningState::load(&folder).unwrap()
    };
    let started = local().nodes["ready"].clone();
    assert_eq!(started.claude_session.as_ref(), Some(&ready.session));
    let test = {
        let app = app.clone();
        async move {
            let cipo = app.window().global::<Cipo>();
            let tip = || cipo.get_selected().tip.to_string();
            until(&app, "Rex is there", || cipo.get_problem().is_empty()).await;
            app.send(Message::Open("asks".into()));
            until(&app, "its question", || tip().contains("pick one")).await;
            app.send(Message::Open("ready".into()));
            until(&app, "the other agent", || tip().starts_with("Idle")).await;

            // The window's own changes keep what `cipo mcp` wrote, and opening started nothing new.
            app.send(Message::Open("dev".into()));
            until(&app, "a terminal", || local().nodes.contains_key("dev")).await;
            assert_eq!(local().nodes["ready"], started);
            slint::quit_event_loop().unwrap();
        }
    };
    slint::spawn_local(test).unwrap();
    slint::run_event_loop().unwrap();
}
