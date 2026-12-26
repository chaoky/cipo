//! Agents that another program starts while the window is open, on a real Rex server.

mod fake_claude;

use cipo::{App, Config, Message, start_agent, ui::Cipo};
use cipo_core::store::{self, Started};
use fake_claude::{FakeClaude, running, terminal, write_node};
use i_slint_backend_testing::{ElementHandle, init_integration_test_with_system_time};
use rex_client::{Client, ProgramToRun, SpawnRequest, testing::Server};
use slint::{
    ComponentHandle, SharedString,
    platform::{Key, WindowEvent},
};
use std::{fs, path::PathBuf, rc::Rc, time::Duration};

struct Shop {
    path: PathBuf,
    config: Config,
    app: Rc<App>,
}

async fn sleep(milliseconds: u64) {
    let (done, wait) = tokio::sync::oneshot::channel();
    slint::Timer::single_shot(Duration::from_millis(milliseconds), move || {
        let _ = done.send(());
    });
    let _ = wait.await;
}

async fn until(app: &App, what: &str, is_true: impl Fn(&Cipo) -> bool) {
    let cipo = app.window().global::<Cipo>();
    for _ in 0..300 {
        // Nothing is drawn here, and that's what would otherwise build newly shown parts.
        let _ = ElementHandle::find_by_accessible_label(app.window(), "").count();
        if is_true(&cipo) {
            return;
        }
        sleep(50).await;
    }
    let (tip, problem) = (cipo.get_selected().tip, cipo.get_problem());
    panic!("waited too long until {what}. It says {tip:?} and {problem:?}");
}

impl Shop {
    fn is_on(&self, id: &str) -> bool {
        terminal(&self.path, id).is_some()
    }
}

fn press_enter(app: &App) {
    let text = SharedString::from(Key::Return);
    let window = app.window().window();
    window.dispatch_event(WindowEvent::KeyPressed { text: text.clone() });
    window.dispatch_event(WindowEvent::KeyReleased { text });
}

async fn failed_starts(shop: &Shop, runtime: &tokio::runtime::Handle) {
    let app = &shop.app;
    for id in ["enter", "claude"] {
        let text = format!("+++\nkind = \"agent\"\ntitle = \"{id}\"\ndir = \"{id}\"\n+++\n");
        fs::write(shop.path.join(format!(".cipo/nodes/{id}.md")), text).unwrap();
        app.reload();
        app.send(Message::Open(id.into()));
        until(app, "it has failed", |cipo| {
            cipo.get_problem().contains("there is no folder")
        })
        .await;
        fs::create_dir(shop.path.join(id)).unwrap();
        sleep(200).await;
        assert!(!shop.is_on(id));
        if id == "enter" {
            press_enter(app);
        } else {
            let config = shop.config.clone();
            let started =
                runtime.spawn(async move { start_agent(&config, "claude").await.is_ok() });
            assert!(started.await.unwrap());
        }
        // That's only told once its terminal is on the screen.
        until(app, "it shows", |cipo| {
            shop.is_on(id) && cipo.get_terminal() && cipo.get_problem().is_empty()
        })
        .await;
        assert!(running(&shop.path, id).unused);
    }
}

/// Rex tells about its terminal before that's noted anywhere, and then says nothing more.
async fn noted_late(shop: &Shop, runtime: &tokio::runtime::Handle) {
    write_node(&shop.path, "late", "agent", "");
    shop.app.reload();
    until(&shop.app, "Rex is there", |cipo| {
        cipo.get_problem().is_empty()
    })
    .await;
    // On the map, because opening it would start it.
    shop.app.send(Message::Select("late".into()));
    let (socket, command) = (shop.config.socket.clone(), shop.config.stand_in.clone());
    let spawned = runtime.spawn(async move {
        let (client, _events) = Client::connect(&socket).await.unwrap();
        let session = client.open_session("cipo").await.unwrap();
        let spawn = SpawnRequest {
            program: ProgramToRun::Direct(command.unwrap()),
            ..Default::default()
        };
        client.spawn(&session, &spawn).await.unwrap()
    });
    let block = spawned.await.unwrap();
    sleep(600).await;
    let started = Started {
        terminal: (block.session, block.id).into(),
        claude_session: Some("talk".into()),
        is_new: true,
    };
    assert!(store::note_started(&shop.path, "late", started, |_| {}).unwrap());
    until(&shop.app, "it's on", |cipo| {
        cipo.get_selected().tip.starts_with("Idle")
    })
    .await;
}

#[test]
fn the_window_shows_what_another_program_starts() {
    init_integration_test_with_system_time();
    let runtime = tokio::runtime::Runtime::new().unwrap();
    let server = runtime.block_on(Server::start()).unwrap();
    let (folder, claude) = (tempfile::tempdir().unwrap(), FakeClaude::new());
    write_node(folder.path(), "note", "note", "");
    let mut config = Config::new(folder.path().into()).unwrap();
    config.socket = server.socket();
    claude.give_to(&mut config);
    let script = "printf '\\033]7501;state=idle\\007'; exec cat";
    config.stand_in = Some(["/bin/sh", "-c", script].map(Into::into).into());
    let app = App::new(config.clone()).unwrap();
    app.window().show().unwrap();
    let shop = Shop {
        path: folder.path().to_owned(),
        config,
        app,
    };
    let handle = runtime.handle().clone();
    let used = slint::spawn_local(async move {
        let _watching = shop.app.watch().unwrap();
        noted_late(&shop, &handle).await;
        failed_starts(&shop, &handle).await;
        slint::quit_event_loop().unwrap();
    });
    slint::run_event_loop_until_quit().unwrap();
    runtime.block_on(used.unwrap());
}
