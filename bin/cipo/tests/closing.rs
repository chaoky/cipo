//! Terminals that a deleted node left behind, on a real Rex server.

use cipo::{App, Config, start_agent};
use cipo_core::{Actor, Command, LocalRunningState, ProgramStatus, RexTerminalAddress, store};
use i_slint_backend_testing::init_integration_test_with_system_time;
use rex_client::{Client, testing::Server};
use std::{fs, path::Path, time::Duration};

async fn sleep(milliseconds: u64) {
    let (done, wait) = tokio::sync::oneshot::channel();
    slint::Timer::single_shot(Duration::from_millis(milliseconds), move || {
        let _ = done.send(());
    });
    let _ = wait.await;
}

fn terminal(folder: &Path, id: &str) -> RexTerminalAddress {
    let local = LocalRunningState::load(folder).unwrap();
    local.nodes[id].terminal.clone().unwrap()
}

/// As `cipo mcp` does it, but stopped before it can close the terminal.
fn delete(folder: &Path, id: &str) -> RexTerminalAddress {
    let terminal = terminal(folder, id);
    let command = Command::Delete {
        node: id.into(),
        seen: None,
    };
    let programs = [(terminal.clone(), ProgramStatus::Resting)].into();
    let done = store::change(folder, command, &Actor::User, &programs);
    let closing = done.unwrap().unwrap().loaded.local.closing;
    assert!(closing.contains(&terminal));
    terminal
}

async fn until_nothing_is_left(folder: &Path) {
    for _ in 0..200 {
        if LocalRunningState::load(folder).unwrap().closing.is_empty() {
            return;
        }
        sleep(50).await;
    }
    panic!(
        "still there: {:?}",
        LocalRunningState::load(folder).unwrap().closing
    );
}

#[test]
fn only_the_terminals_of_deleted_nodes_are_closed() {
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
    for id in ["deleted", "missing", "restored", "later"] {
        let text = format!("+++\nkind = \"agent\"\ntitle = \"{id}\"\n+++\n");
        fs::write(nodes.join(format!("{id}.md")), text).unwrap();
        runtime.block_on(start_agent(&config, id)).unwrap();
    }

    let deleted = delete(folder.path(), "deleted");
    let restored = delete(folder.path(), "restored");
    let kept = store::trash_file(folder.path(), "restored");
    fs::copy(kept, nodes.join("restored.md")).unwrap();
    // Switching to another git branch can take a file away too.
    let missing = terminal(folder.path(), "missing");
    fs::remove_file(nodes.join("missing.md")).unwrap();

    let app = App::new(config).unwrap();
    let path = folder.path().to_owned();
    let later = slint::spawn_local({
        let app = app.clone();
        async move {
            until_nothing_is_left(&path).await;
            // Now the window is open and connected.
            let later = delete(&path, "later");
            app.reload();
            until_nothing_is_left(&path).await;
            slint::quit_event_loop().unwrap();
            later
        }
    });
    slint::run_event_loop_until_quit().unwrap();
    let later = runtime.block_on(later.unwrap());
    drop(app);

    let local = LocalRunningState::load(folder.path()).unwrap();
    assert_eq!(local.nodes["deleted"].terminal, None);
    assert!(local.nodes["deleted"].claude_session.is_some());
    assert_eq!(terminal(folder.path(), "missing"), missing);
    assert_eq!(terminal(folder.path(), "restored"), restored);
    let left = runtime.block_on(async {
        let (client, _events) = Client::connect(&server.socket()).await.unwrap();
        let session = client.open_session("cipo").await.unwrap();
        client.blocks(&session).await.unwrap()
    });
    let left: Vec<_> = left.into_iter().map(|block| block.id).collect();
    let is_left = |terminal: &RexTerminalAddress| left.contains(&terminal.block);
    assert!(is_left(&missing) && is_left(&restored));
    assert!(!is_left(&deleted) && !is_left(&later));
}
