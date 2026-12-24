//! What becomes of summaries and failed starts when windows close and open again, on a real Rex server.

mod fake_claude;

use app::{App, Config, Message, start_agent, ui::Teia};
use fake_claude::{FakeClaude, NEW, body, owe, running, teia, terminal, write_node};
use i_slint_backend_testing::{ElementHandle, init_integration_test_with_system_time};
use rex::testing::Server;
use slint::{
    ComponentHandle, SharedString,
    platform::{Key, WindowEvent},
};
use std::{fs, path::PathBuf, rc::Rc, time::Duration};
use teia_core::{Summary, Verb};

struct Shop {
    path: PathBuf,
    claude: FakeClaude,
    config: Config,
}

async fn sleep(milliseconds: u64) {
    let (done, wait) = tokio::sync::oneshot::channel();
    slint::Timer::single_shot(Duration::from_millis(milliseconds), move || {
        let _ = done.send(());
    });
    let _ = wait.await;
}

async fn until(app: &App, what: &str, is_true: impl Fn(&Teia) -> bool) {
    let teia = app.window().global::<Teia>();
    for _ in 0..300 {
        // Nothing is drawn here, and that's what would otherwise build newly shown parts.
        let _ = ElementHandle::find_by_accessible_label(app.window(), "").count();
        if is_true(&teia) {
            return;
        }
        sleep(50).await;
    }
    let (tip, problem) = (teia.get_selected().tip, teia.get_problem());
    panic!("waited too long until {what}. It says {tip:?} and {problem:?}");
}

impl Shop {
    fn open(&self) -> Rc<App> {
        let app = App::new(self.config.clone()).unwrap();
        app.window().show().unwrap();
        app
    }

    fn calls(&self) -> usize {
        self.claude.calls().len()
    }

    fn is_on(&self, id: &str) -> bool {
        terminal(&self.path, id).is_some()
    }
}

/// One failure can be gone the next time, and one was paid for.
async fn failures_at_opening(shop: &Shop) {
    shop.claude.says(true, "No network");
    owe(&shop.path, &shop.claude, "a", "Old");
    let app = shop.open();
    let how = |id: &str| running(&shop.path, id).summary;
    until(&app, "it has failed", |_| {
        how("a") == Some(Summary::Failed("No network".into()))
    })
    .await;
    sleep(300).await;
    assert_eq!(shop.calls(), 1);
    drop(app);

    shop.claude.says(false, NEW);
    let app = shop.open();
    until(&app, "it's written", |_| body(&shop.path, "a") == NEW).await;
    drop(app);
    assert_eq!(shop.calls(), 2);

    shop.claude.says(false, "Which files do you mean?");
    owe(&shop.path, &shop.claude, "b", "Old");
    let app = shop.open();
    until(&app, "it's rejected", |_| {
        matches!(how("b"), Some(Summary::Rejected(_)))
    })
    .await;
    drop(app);
    assert_eq!(shop.calls(), 3);
    let app = shop.open();
    sleep(700).await;
    assert_eq!(shop.calls(), 3, "it isn't paid for at every opening");
    drop(app);
    fs::remove_file(shop.path.join(".teia/nodes/b.md")).unwrap();
}

/// The window closes in the middle of the summary that Sleep asked for.
async fn closed_meanwhile(shop: &Shop, runtime: &tokio::runtime::Handle) {
    shop.claude.says(false, NEW);
    shop.claude.takes(1.);
    owe(&shop.path, &shop.claude, "c", "Old");
    let config = shop.config.clone();
    let started = runtime.spawn(async move { start_agent(&config, "c").await.is_ok() });
    assert!(started.await.unwrap());
    let app = shop.open();
    app.send(Message::Select("c".into()));
    until(&app, "it's on", |teia| {
        teia.get_selected().tip.starts_with("Idle")
    })
    .await;
    let calls = shop.calls();
    let (verb, node) = (Verb::Sleep, "c".into());
    app.send(Message::Do { verb, node });
    until(&app, "it's asked", |_| shop.calls() == calls + 1).await;
    drop(app);
    assert_eq!(body(&shop.path, "c"), "Old");
    for _ in 0..100 {
        if body(&shop.path, "c") == NEW {
            return;
        }
        sleep(50).await;
    }
    panic!("the summary went with the window");
}

/// Nobody tells the window about that.
async fn killed_meanwhile(shop: &Shop) {
    shop.claude.takes(60.);
    owe(&shop.path, &shop.claude, "d", "Old");
    let _ = fs::remove_file(shop.claude.folder.path().join("pids"));
    // Started by somebody else, so the window doesn't hear when it ends.
    let mut writer = teia(&shop.path, &shop.claude, &["summarise", "d"]);
    let mut writer = writer.spawn().unwrap();
    while !shop.claude.folder.path().join("pids").exists() {
        sleep(50).await;
    }
    let app = shop.open();
    app.send(Message::Select("d".into()));
    until(&app, "it's being written", |teia| {
        teia.get_selected().tip.contains("Writing its summary")
    })
    .await;
    // Longer than one look, so that there has to be a second one.
    sleep(4000).await;
    shop.claude.kill_writer();
    writer.wait().unwrap();
    until(&app, "it's no longer being written", |teia| {
        teia.get_selected().tip.contains("It was interrupted")
    })
    .await;
    drop(app);
    let calls = shop.calls();
    shop.claude.takes(0.);
    let app = shop.open();
    until(&app, "it's tried again", |_| body(&shop.path, "d") == NEW).await;
    assert_eq!(shop.calls(), calls + 1);
}

fn press_enter(app: &App) {
    let text = SharedString::from(Key::Return);
    let window = app.window().window();
    window.dispatch_event(WindowEvent::KeyPressed { text: text.clone() });
    window.dispatch_event(WindowEvent::KeyReleased { text });
}

async fn failed_starts(shop: &Shop, runtime: &tokio::runtime::Handle) {
    let app = shop.open();
    for id in ["enter", "claude"] {
        let text = format!("+++\nkind = \"agent\"\ntitle = \"{id}\"\ndir = \"{id}\"\n+++\n");
        fs::write(shop.path.join(format!(".teia/nodes/{id}.md")), text).unwrap();
        app.reload();
        app.send(Message::Open(id.into()));
        until(&app, "it has failed", |teia| {
            teia.get_problem().contains("there is no folder")
        })
        .await;
        fs::create_dir(shop.path.join(id)).unwrap();
        sleep(200).await;
        assert!(!shop.is_on(id));
        if id == "enter" {
            press_enter(&app);
        } else {
            let config = shop.config.clone();
            let started =
                runtime.spawn(async move { start_agent(&config, "claude").await.is_ok() });
            assert!(started.await.unwrap());
        }
        // That's only told once its terminal is on the screen.
        until(&app, "it shows", |teia| {
            shop.is_on(id) && teia.get_terminal() && teia.get_problem().is_empty()
        })
        .await;
        assert!(running(&shop.path, id).unused);
    }
}

#[test]
fn windows_close_and_open_again() {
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
    let shop = Shop {
        path: folder.path().to_owned(),
        claude,
        config,
    };
    let handle = runtime.handle().clone();
    let used = slint::spawn_local(async move {
        failures_at_opening(&shop).await;
        closed_meanwhile(&shop, &handle).await;
        killed_meanwhile(&shop).await;
        failed_starts(&shop, &handle).await;
        slint::quit_event_loop().unwrap();
    });
    slint::run_event_loop_until_quit().unwrap();
    runtime.block_on(used.unwrap());
}
