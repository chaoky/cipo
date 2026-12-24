//! Agents that go to sleep and wake up in the window, on a real Rex server.

mod fake_claude;

use app::{App, Config, Message, start_agent, stop, ui::Teia};
use fake_claude::{FakeClaude, NEW, body, owe, running, terminal, write_node};
use i_slint_backend_testing::{ElementHandle, init_integration_test_with_system_time};
use rex::{Client, testing::Server};
use slint::{
    ComponentHandle, Model, SharedString,
    platform::{Key, WindowEvent},
};
use std::{cell::RefCell, path::PathBuf, rc::Rc, time::Duration};
use teia_core::{Actor, Local, Verb};

struct Shop {
    path: PathBuf,
    claude: FakeClaude,
    config: Config,
    app: RefCell<Rc<App>>,
}

async fn sleep(milliseconds: u64) {
    let (done, wait) = tokio::sync::oneshot::channel();
    slint::Timer::single_shot(Duration::from_millis(milliseconds), move || {
        let _ = done.send(());
    });
    let _ = wait.await;
}

impl Shop {
    fn app(&self) -> Rc<App> {
        self.app.borrow().clone()
    }

    async fn until(&self, what: &str, is_true: impl Fn(&Teia) -> bool) {
        let app = self.app();
        let teia = app.window().global::<Teia>();
        for _ in 0..200 {
            // Nothing is drawn here, and that's what would otherwise build newly shown parts.
            let _ = ElementHandle::find_by_accessible_label(app.window(), "").count();
            if is_true(&teia) {
                return;
            }
            sleep(50).await;
        }
        panic!(
            "waited too long until {what}. It says \"{}\" and \"{}\"",
            teia.get_selected().tip,
            teia.get_problem()
        );
    }

    fn send(&self, message: Message) {
        self.app().send(message);
    }

    fn act(&self, verb: Verb, node: &str) {
        self.send(Message::Do {
            verb,
            node: node.into(),
        });
    }

    fn menu(&self) -> Vec<String> {
        let app = self.app();
        let actions = app.window().global::<Teia>().get_actions();
        actions.iter().map(|action| action.label.into()).collect()
    }

    fn is_on(&self, id: &str) -> bool {
        terminal(&self.path, id).is_some()
    }

    /// Whether a shortcut still arrives, wherever the keyboard is: the one for the table of edges.
    fn hears_shortcuts(&self) -> bool {
        let app = self.app();
        let teia = app.window().global::<Teia>();
        let press = || {
            let keys: [SharedString; 3] = [Key::Control.into(), Key::Shift.into(), "e".into()];
            for text in keys.clone() {
                let event = WindowEvent::KeyPressed { text };
                app.window().window().dispatch_event(event);
            }
            for text in keys.into_iter().rev() {
                let event = WindowEvent::KeyReleased { text };
                app.window().window().dispatch_event(event);
            }
        };
        let before = teia.get_table();
        press();
        let is_heard = teia.get_table() != before;
        if is_heard {
            press();
        }
        is_heard
    }
}

/// The window opens again, as if the user had closed it.
fn open(config: &Config) -> Rc<App> {
    let app = App::new(config.clone()).unwrap();
    app.window().show().unwrap();
    app
}

async fn owed_at_opening(shop: &Shop) {
    shop.until("the owed summary is there", |_| {
        body(&shop.path, "late") == NEW
    })
    .await;
    shop.until("the other one was tried", |_| {
        shop.claude.calls().len() == 2
    })
    .await;
    // Whatever happens in the window now, nothing is asked for again.
    shop.claude.says(true, "No network");
    sleep(300).await;
    shop.app().reload();
    assert_eq!(shop.claude.calls().len(), 2);
}

async fn sleep_and_resume_in_focus(shop: &Shop) {
    shop.claude.says(false, NEW);
    shop.send(Message::Open("a".into()));
    shop.until("it's on", |teia| {
        teia.get_terminal() && teia.get_selected().tip.starts_with("Idle")
    })
    .await;
    assert_eq!(shop.menu(), ["Sleep", "Delete"]);
    assert!(shop.hears_shortcuts());
    Local::update(&shop.path, |local| {
        local.nodes.get_mut("a").unwrap().prompted = Some(9);
    })
    .unwrap();

    shop.claude.takes(1.);
    shop.act(Verb::Sleep, "a");
    shop.until("the terminal gives way", |teia| {
        teia.get_focus() && !teia.get_terminal()
    })
    .await;
    let app = shop.app();
    let teia = app.window().global::<Teia>();
    assert_eq!(teia.get_placeholder(), "Writing its summary…");
    assert_eq!(teia.get_selected().tip, "Working\nWriting its summary");
    assert!(!shop.is_on("a"));
    assert!(
        shop.hears_shortcuts(),
        "the keyboard went with the terminal"
    );
    shop.until("the summary shows", |teia| teia.get_text().row_count() > 0)
        .await;
    assert!(!shop.is_on("a"), "it sleeps on while it's shown");
    shop.until("it can resume", |_| shop.menu() == ["Resume", "Delete"])
        .await;
    assert!(shop.hears_shortcuts());

    shop.act(Verb::Resume, "a");
    shop.act(Verb::Resume, "a");
    shop.until("the terminal is back", |teia| teia.get_terminal())
        .await;
    assert!(shop.hears_shortcuts(), "the keyboard went with the text");
}

/// The user has gone on to another node by the time it happens.
async fn the_right_one(shop: &Shop) {
    write_node(&shop.path, "b", "agent", "");
    shop.app().reload();
    shop.act(Verb::Sleep, "a");
    shop.send(Message::Open("b".into()));
    shop.until("b is on", |_| shop.is_on("b")).await;
    shop.until("a is off", |_| !shop.is_on("a")).await;
    shop.act(Verb::Resume, "a");
    shop.send(Message::Select("late".into()));
    shop.until("a is on", |_| shop.is_on("a")).await;
    assert!(shop.is_on("b") && !shop.is_on("late"));
}

/// Somebody else stops the agent that the user looks at.
async fn stopped_by_claude(shop: &Shop, runtime: &tokio::runtime::Handle) {
    shop.send(Message::Open("b".into()));
    shop.until("b shows", |teia| {
        teia.get_selected().tip.starts_with("Idle")
    })
    .await;
    let config = shop.config.clone();
    let by = Actor::Agent("a".into());
    let stopped = runtime.spawn(async move { stop(&config, "b", &by).await });
    stopped.await.unwrap().unwrap();
    shop.until("its terminal is gone", |teia| !teia.get_terminal())
        .await;
    sleep(500).await;
    assert!(!shop.is_on("b"), "it doesn't start again by itself");
    assert!(shop.hears_shortcuts());
    shop.send(Message::Open("b".into()));
    shop.until("it starts when it's opened again", |_| shop.is_on("b"))
        .await;
}

async fn after_rex_restarts(shop: &Shop, server: Server) -> Server {
    let calls = shop.claude.calls().len();
    // The keyboard is in its terminal.
    shop.until("b shows", |teia| {
        teia.get_selected().tip.starts_with("Idle")
    })
    .await;
    Local::update(&shop.path, |local| {
        local.nodes.get_mut("a").unwrap().prompted = Some(20);
    })
    .unwrap();
    let mut server = server;
    let (done, restarted) = tokio::sync::oneshot::channel();
    std::thread::spawn(move || {
        let runtime = tokio::runtime::Runtime::new().unwrap();
        runtime.block_on(server.restart()).unwrap();
        let _ = done.send((server, runtime));
    });
    let (server, runtime) = restarted.await.unwrap();
    // Its process belongs to that one.
    std::mem::forget(runtime);
    shop.until("all agents sleep", |teia| {
        !teia.get_terminal() && !shop.is_on("a") && !shop.is_on("b")
    })
    .await;
    shop.until("the summary is marked", |_| {
        let node = teia_core::Project::load(&shop.path).unwrap();
        node.get("a").unwrap().outdated
    })
    .await;
    sleep(500).await;
    assert!(!shop.is_on("b"), "it was open, but nobody opened it again");
    assert_eq!(
        shop.claude.calls().len(),
        calls,
        "nobody asked for this one"
    );
    assert!(shop.hears_shortcuts());
    server
}

async fn use_the_window(shop: &Shop, server: Server, runtime: &tokio::runtime::Handle) -> Server {
    owed_at_opening(shop).await;
    sleep_and_resume_in_focus(shop).await;
    the_right_one(shop).await;
    stopped_by_claude(shop, runtime).await;
    after_rex_restarts(shop, server).await
}

#[test]
fn agents_sleep_and_wake_up() {
    init_integration_test_with_system_time();
    let runtime = tokio::runtime::Runtime::new().unwrap();
    let server = runtime.block_on(Server::start()).unwrap();
    let (folder, claude) = (tempfile::tempdir().unwrap(), FakeClaude::new());
    let path = folder.path().to_owned();
    for id in ["late", "later"] {
        owe(&path, &claude, id, "Old");
    }
    let mut config = Config::new(path.clone()).unwrap();
    config.socket = server.socket();
    claude.give_to(&mut config);
    let script = "printf '\\033]7501;state=idle\\007'; exec cat";
    config.stand_in = Some(["/bin/sh", "-c", script].map(Into::into).into());
    write_node(&path, "a", "agent", "");
    claude.has_transcript("talk-of-a");
    Local::update(&path, |local| {
        let running = local.nodes.entry("a".into()).or_default();
        running.follow("talk-of-a".into(), false);
    })
    .unwrap();
    // One that's on isn't summarised.
    owe(&path, &claude, "on", "Old");
    runtime.block_on(start_agent(&config, "on")).unwrap();

    let shop = Shop {
        app: RefCell::new(open(&config)),
        path,
        claude,
        config,
    };
    let handle = runtime.handle().clone();
    let used = slint::spawn_local(async move {
        let server = use_the_window(&shop, server, &handle).await;
        slint::quit_event_loop().unwrap();
        (shop, server)
    });
    slint::run_event_loop_until_quit().unwrap();
    let (shop, server) = runtime.block_on(used.unwrap());
    assert_eq!(running(&shop.path, "on").summarised, None);
    let left = runtime.block_on(async {
        let (client, _events) = Client::connect(&server.socket()).await.unwrap();
        let session = client.open_session("teia").await.unwrap();
        client.blocks(&session).await.unwrap()
    });
    assert_eq!(left, [], "every program is closed or known");
}
