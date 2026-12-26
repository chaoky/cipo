//! Agents that sleep, wake up and write a recap in the window, on a real Rex server. Only the click on Recap may
//! say something to one.

mod fake_claude;

use cipo::{App, Config, Message, stop, ui::Cipo};
use cipo_core::{Actor, Command, Edit, LocalRunningState, ProgramStatuses, Project, Verb, store};
use fake_claude::{FakeClaude, terminal, write_agent};
use harness_client::{Harness, RECAP_PROMPT};
use i_slint_backend_testing::{ElementHandle, init_integration_test_with_system_time};
use rex_client::{Client, testing::Server};
use slint::{
    ComponentHandle, Model, SharedString,
    platform::{Key, WindowEvent},
};
use std::{
    fs,
    os::unix::{fs::PermissionsExt, net::UnixListener},
    path::{Path, PathBuf},
    rc::Rc,
    time::{Duration, Instant},
};

struct Shop {
    path: PathBuf,
    claude: FakeClaude,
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

impl Shop {
    async fn until(&self, what: &str, is_true: impl Fn(&Cipo) -> bool) {
        let cipo = self.app.window().global::<Cipo>();
        for _ in 0..200 {
            // Nothing is drawn here, and that's what would otherwise build newly shown parts.
            let _ = ElementHandle::find_by_accessible_label(self.app.window(), "").count();
            if is_true(&cipo) {
                return;
            }
            sleep(50).await;
        }
        panic!(
            "waited too long until {what}. It says \"{}\" and \"{}\"",
            cipo.get_selected().tip,
            cipo.get_problem()
        );
    }

    fn send(&self, message: Message) {
        self.app.send(message);
    }

    fn act(&self, verb: Verb, node: &str) {
        self.send(Message::Do {
            verb,
            node: node.into(),
        });
    }

    /// Without Fork and Own worktree, which these tests aren't about.
    fn menu(&self) -> Vec<String> {
        let actions = self.app.window().global::<Cipo>().get_actions();
        let labels = actions.iter().map(|action| action.label.to_string());
        labels
            .filter(|label| !matches!(&label[..], "Fork" | "Own worktree"))
            .collect()
    }

    fn is_on(&self, id: &str) -> bool {
        terminal(&self.path, id).is_some()
    }

    /// As the user does it, with the menu.
    async fn choose(&self, action: &str) {
        for label in ["Actions", action] {
            self.until(label, |_| self.find(label).is_some()).await;
            self.find(label).unwrap().invoke_accessible_default_action();
        }
    }

    fn find(&self, label: &str) -> Option<ElementHandle> {
        ElementHandle::find_by_accessible_label(self.app.window(), label).next()
    }

    /// Whether a shortcut still arrives, wherever the keyboard is: the one for the table of edges.
    fn hears_shortcuts(&self) -> bool {
        let cipo = self.app.window().global::<Cipo>();
        let press = || {
            let keys: [SharedString; 3] = [Key::Control.into(), Key::Shift.into(), "e".into()];
            for text in keys.clone() {
                let event = WindowEvent::KeyPressed { text };
                self.app.window().window().dispatch_event(event);
            }
            for text in keys.into_iter().rev() {
                let event = WindowEvent::KeyReleased { text };
                self.app.window().window().dispatch_event(event);
            }
        };
        let before = cipo.get_table();
        press();
        let is_heard = cipo.get_table() != before;
        if is_heard {
            press();
        }
        is_heard
    }
}

const LATE: &str = "+++\nkind = \"agent\"\ntitle = \"late\"\noutdated = true\n+++\nOld\n";

/// Its last summary failed, as older versions noted it. They would have asked for another one now.
fn write_late(project: &Path, claude: &FakeClaude) {
    write_agent(project, claude, "late", "Old");
    fs::write(project.join(".cipo/nodes/late.md"), LATE).unwrap();
    let local = project.join(".cipo/.local/running.toml");
    let text = fs::read_to_string(&local).unwrap();
    let old = "[nodes.late]\nprompted = 5\ntried = 4\nsummary = { failed = \"No network\" }";
    assert!(text.contains("[nodes.late]"), "{text}");
    fs::write(&local, text.replace("[nodes.late]", old)).unwrap();
}

async fn nothing_happens_at_opening(shop: &Shop) {
    shop.send(Message::Open("late".into()));
    shop.until("it can resume", |_| {
        shop.menu() == ["Resume", "Archive", "Delete"]
    })
    .await;
    sleep(500).await;
    assert_eq!(shop.claude.starts(), [""; 0]);
    let cipo = shop.app.window().global::<Cipo>();
    assert_eq!(
        (cipo.get_problem(), cipo.get_about_text()),
        Default::default()
    );
    assert_eq!(cipo.get_text().row_count(), 1, "only the recap shows");
}

async fn sleep_and_resume_in_focus(shop: &Shop) {
    let is_idle = |cipo: &Cipo| cipo.get_terminal() && cipo.get_selected().tip.starts_with("Idle");
    shop.send(Message::Open("a".into()));
    shop.until("it's on", is_idle).await;
    assert_eq!(shop.menu(), ["Sleep", "Recap", "Archive", "Delete"]);
    assert!(shop.hears_shortcuts());

    shop.act(Verb::Sleep, "a");
    shop.until("the terminal gives way", |cipo| {
        cipo.get_focus() && !cipo.get_terminal()
    })
    .await;
    let cipo = shop.app.window().global::<Cipo>();
    assert_eq!(cipo.get_about_text(), "Asleep.");
    assert_eq!(cipo.get_selected().tip, "Asleep");
    assert!(!shop.is_on("a"));
    assert!(
        shop.hears_shortcuts(),
        "the keyboard went with the terminal"
    );
    shop.until("it can resume", |_| {
        shop.menu() == ["Resume", "Archive", "Delete"]
    })
    .await;

    shop.act(Verb::Resume, "a");
    shop.act(Verb::Resume, "a");
    shop.until("the terminal is back", is_idle).await;
    assert!(shop.hears_shortcuts(), "the keyboard went with the text");
    assert_eq!(shop.claude.starts(), ["a", "a"]);
    assert_eq!(shop.claude.messages("a"), [""; 0], "nobody asked for one");
}

/// As its `cipo mcp` does it.
fn save_recap(shop: &Shop) {
    let project = Project::load(&shop.path).unwrap();
    let edit = Edit {
        node: "a".into(),
        seen: project.get("a").unwrap().version(),
        title: None,
        text: Some("## What's next\n- [ ] Sell bikes".into()),
        dir: None,
    };
    let by = Actor::Agent("a".into());
    let saved = store::change(
        &shop.path,
        Command::Edit(edit),
        &by,
        &ProgramStatuses::new(),
    );
    saved.unwrap().unwrap();
}

async fn a_recap_is_asked_for_once(shop: &Shop) {
    shop.choose("Recap").await;
    shop.until("it's asked", |_| !shop.claude.messages("a").is_empty())
        .await;
    assert_eq!(
        shop.claude.messages("a"),
        [Harness::ClaudeCode.message_line(RECAP_PROMPT)]
    );
    let cipo = shop.app.window().global::<Cipo>();
    assert_eq!(
        (cipo.get_problem(), cipo.get_toast().text),
        Default::default()
    );

    save_recap(shop);
    shop.until("the toast", |cipo| !cipo.get_toast().text.is_empty())
        .await;
    assert_eq!(cipo.get_toast().text, "\"a\" changed itself");
    assert!(cipo.get_selected().tip.ends_with("\nSell bikes"));
    shop.send(Message::Undo);
    let project = Project::load(&shop.path).unwrap();
    assert_eq!(project.get("a").unwrap().body, "");
}

/// Its hook tells where it takes messages, and that can come late.
async fn starts_before_it_listens(shop: &Shop) {
    let late = shop.claude.hold_hook("b");
    shop.send(Message::Open("b".into()));
    shop.until("b is on", |cipo| {
        cipo.get_selected().tip.starts_with("Idle")
    })
    .await;
    sleep(300).await;
    assert_eq!(shop.menu(), ["Sleep", "Archive", "Delete"]);
    fs::remove_file(late).unwrap();
    shop.until("b listens", |_| {
        shop.menu() == ["Sleep", "Recap", "Archive", "Delete"]
    })
    .await;
}

/// Whatever the noted socket is by now, only the node's own agent gets a message.
async fn nobody_else_is_asked(shop: &Shop) {
    write_agent(&shop.path, &shop.claude, "b", "");
    shop.app.reload();
    starts_before_it_listens(shop).await;
    shop.send(Message::Open("a".into()));

    let folder = tempfile::tempdir().unwrap();
    let at = |name: &str| folder.path().join(name);
    let another = UnixListener::bind(at("another")).unwrap();
    another.set_nonblocking(true).unwrap();
    drop(UnixListener::bind(at("dead")).unwrap());
    fs::write(at("file"), "").unwrap();
    std::os::unix::fs::symlink(shop.claude.socket("a"), at("link")).unwrap();
    let wrong = ["another", "dead", "file", "link", "missing"].map(|name| Some(at(name)));
    for socket in wrong.into_iter().chain([Some(shop.claude.socket("b"))]) {
        LocalRunningState::update(&shop.path, |local| {
            local.nodes.get_mut("a").unwrap().socket = socket.clone();
        })
        .unwrap();
        // It takes away what went wrong before.
        shop.send(Message::Select("a".into()));
        let since = Instant::now();
        shop.act(Verb::Recap, "a");
        shop.until("the bar says so", |cipo| {
            cipo.get_problem().starts_with("\"a\" can't take messages.")
        })
        .await;
        assert!(since.elapsed() < Duration::from_secs(2), "{socket:?}");
    }
    assert_eq!(fs::read_to_string(at("file")).unwrap(), "");
    let (mut sender, _) = another.accept().unwrap();
    let mut text = String::new();
    std::io::Read::read_to_string(&mut sender, &mut text).unwrap();
    assert_eq!(text, "", "it was looked at, and told nothing");
    // The last one was looked at too.
    shop.until("b was asked nothing", |_| {
        !shop.claude.messages("b").is_empty()
    })
    .await;
    assert_eq!(shop.claude.messages("b"), [""]);
    assert_eq!(shop.claude.messages("a").len(), 1);

    // As the bar says.
    shop.act(Verb::Sleep, "a");
    shop.until("a is off", |_| !shop.is_on("a")).await;
    shop.act(Verb::Sleep, "b");
    shop.until("b is off", |_| !shop.is_on("b")).await;
    shop.until("it can resume", |_| {
        shop.menu() == ["Resume", "Archive", "Delete"]
    })
    .await;
    shop.act(Verb::Resume, "a");
    shop.until("it listens", |_| shop.menu().contains(&"Recap".into()))
        .await;
    shop.act(Verb::Recap, "a");
    shop.until("it's asked", |_| shop.claude.messages("a").len() == 2)
        .await;
}

/// The user has gone on to another node by the time it happens.
async fn the_right_one(shop: &Shop) {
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
    shop.until("b shows", |cipo| {
        cipo.get_selected().tip.starts_with("Idle")
    })
    .await;
    let config = shop.config.clone();
    let by = Actor::Agent("a".into());
    let stopped = runtime.spawn(async move { stop(&config, "b", &by).await });
    stopped.await.unwrap().unwrap();
    shop.until("its terminal is gone", |cipo| !cipo.get_terminal())
        .await;
    sleep(500).await;
    assert!(!shop.is_on("b"), "it doesn't start again by itself");
    assert!(shop.hears_shortcuts());
    shop.send(Message::Open("b".into()));
    shop.until("it starts when it's opened again", |_| shop.is_on("b"))
        .await;
}

async fn after_rex_restarts(shop: &Shop, mut server: Server) -> Server {
    // The keyboard is in its terminal.
    shop.until("b shows", |cipo| {
        cipo.get_selected().tip.starts_with("Idle")
    })
    .await;
    let (done, restarted) = tokio::sync::oneshot::channel();
    std::thread::spawn(move || {
        let runtime = tokio::runtime::Runtime::new().unwrap();
        runtime.block_on(server.restart()).unwrap();
        let _ = done.send((server, runtime));
    });
    let (server, runtime) = restarted.await.unwrap();
    // Its process belongs to that one.
    std::mem::forget(runtime);
    shop.until("all agents sleep", |cipo| {
        !cipo.get_terminal() && !shop.is_on("a") && !shop.is_on("b")
    })
    .await;
    sleep(500).await;
    assert!(!shop.is_on("b"), "it was open, but nobody opened it again");
    assert!(shop.hears_shortcuts());
    server
}

async fn use_the_window(shop: &Shop, server: Server, runtime: &tokio::runtime::Handle) -> Server {
    nothing_happens_at_opening(shop).await;
    sleep_and_resume_in_focus(shop).await;
    a_recap_is_asked_for_once(shop).await;
    nobody_else_is_asked(shop).await;
    let before = [shop.claude.messages("a"), shop.claude.messages("b")];
    the_right_one(shop).await;
    stopped_by_claude(shop, runtime).await;
    let server = after_rex_restarts(shop, server).await;
    shop.app.window().hide().unwrap();
    sleep(500).await;
    let after = [shop.claude.messages("a"), shop.claude.messages("b")];
    assert_eq!(after, before, "only Recap may say something");
    server
}

/// Notes what Cipó would have a shell do. Agents don't need it here, because they have a stand-in.
fn write_shell(folder: &Path) -> (PathBuf, PathBuf) {
    let (shell, used) = (folder.join("shell"), folder.join("shell-was-used"));
    fs::write(
        &shell,
        format!("#!/bin/sh\necho \"$@\" >>'{}'\n", used.display()),
    )
    .unwrap();
    fs::set_permissions(&shell, fs::Permissions::from_mode(0o755)).unwrap();
    (shell, used)
}

#[test]
fn agents_sleep_and_wake_up_and_only_recap_talks_to_them() {
    init_integration_test_with_system_time();
    let runtime = tokio::runtime::Runtime::new().unwrap();
    let server = runtime.block_on(Server::start()).unwrap();
    let (folder, claude) = (tempfile::tempdir().unwrap(), FakeClaude::new());
    let path = folder.path().to_owned();
    write_agent(&path, &claude, "a", "");
    let mut config = Config::new(path.clone()).unwrap();
    config.socket = server.socket();
    claude.give_to(&mut config);
    write_late(&path, &claude);
    let (shell, shell_was_used) = write_shell(&path);
    config.shell = shell.to_string_lossy().into_owned();
    let app = App::new(config.clone()).unwrap();
    app.window().show().unwrap();
    let shop = Shop {
        app,
        path,
        claude,
        config,
    };
    let handle = runtime.handle().clone();
    let used = slint::spawn_local(async move {
        let _watching = shop.app.watch().unwrap();
        let server = use_the_window(&shop, server, &handle).await;
        slint::quit_event_loop().unwrap();
        server
    });
    slint::run_event_loop_until_quit().unwrap();
    let server = runtime.block_on(used.unwrap());
    assert!(!shell_was_used.exists());
    let left = runtime.block_on(async {
        let (client, _events) = Client::connect(&server.socket()).await.unwrap();
        let session = client.open_session("cipo").await.unwrap();
        client.blocks(&session).await.unwrap()
    });
    assert_eq!(left, [], "every program is closed or known");
}
