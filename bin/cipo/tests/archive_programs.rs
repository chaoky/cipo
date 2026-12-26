//! What becomes of the programs of archived nodes in the window, on a real Rex server.

use cipo::{App, Config, Message, start_agent, ui::Cipo};
use cipo_core::{LocalRunningState, Project, RexTerminalAddress, Verb};
use i_slint_backend_testing::init_integration_test_with_system_time;
use rex_client::{Client, testing::Server};
use slint::{ComponentHandle, Model};
use std::{
    fs,
    path::{Path, PathBuf},
    rc::Rc,
    time::Duration,
};

async fn sleep(milliseconds: u64) {
    let (done, wait) = tokio::sync::oneshot::channel();
    slint::Timer::single_shot(Duration::from_millis(milliseconds), move || {
        let _ = done.send(());
    });
    let _ = wait.await;
}

struct Shop {
    path: PathBuf,
    config: Config,
    app: Rc<App>,
}

impl Shop {
    async fn until(&self, what: &str, is_true: impl Fn(&Cipo) -> bool) {
        let cipo = self.app.window().global::<Cipo>();
        for _ in 0..200 {
            if is_true(&cipo) {
                return;
            }
            sleep(50).await;
        }
        panic!("waited too long until {what}: {:?}", cipo.get_problem());
    }

    fn act(&self, verb: Verb, node: &str) {
        let node = node.into();
        self.app.send(Message::Do { verb, node });
    }

    fn is_archived(&self, id: &str) -> bool {
        let project = Project::load(&self.path).unwrap();
        project.archived(id).is_some()
    }

    fn terminal(&self, id: &str) -> Option<RexTerminalAddress> {
        let local = LocalRunningState::load(&self.path).unwrap();
        local.nodes.get(id)?.terminal.clone()
    }

    /// Why the selected node can't be archived, or nothing.
    async fn until_refused(&self, id: &str, why: &str) {
        self.app.send(Message::Select(id.into()));
        let is_told = |cipo: &Cipo| {
            let actions = cipo.get_actions();
            let archive = actions
                .iter()
                .find(|action| action.label.starts_with("Archive"));
            archive.is_some_and(|action| match why {
                "" => action.refused.is_empty(),
                _ => action.refused.contains(why),
            })
        };
        self.until(&format!("the menu of {id} says {why:?}"), is_told)
            .await;
    }

    /// Something inside is at work, or somebody has typed in it. Then everything stays.
    async fn nothing_happens(&self) {
        self.until_refused("top-busy", "\"busy\" is working").await;
        self.act(Verb::Archive, "top-busy");
        // That's only looked up now.
        self.until_refused("top-typed", "").await;
        self.act(Verb::Archive, "top-typed");
        self.until("it says why", |cipo| cipo.get_problem().contains("typed"))
            .await;
        for id in ["top-busy", "busy", "top-typed", "typed"] {
            assert!(!self.is_archived(id), "{id}");
        }
        assert!(self.terminal("busy").is_some() && self.terminal("typed").is_some());
    }

    async fn everything_inside_closes(&self) {
        let toast = |cipo: &Cipo| cipo.get_toast().text == "Archived \"top\" with 2 inside";
        let is_closed = |_: &Cipo| {
            LocalRunningState::load(&self.path)
                .unwrap()
                .closing
                .is_empty()
        };
        self.until_refused("top", "").await;
        self.act(Verb::Archive, "top");
        self.until("it's archived", toast).await;
        self.until("they're closed", is_closed).await;
        assert!(self.terminal("one").is_none() && self.terminal("two").is_none());

        // To read it.
        self.app.send(Message::Open("one".into()));
        sleep(500).await;
        assert!(self.terminal("one").is_none(), "it doesn't start");
        let cipo = self.app.window().global::<Cipo>();
        assert!(cipo.get_read_only() && !cipo.get_terminal());

        self.act(Verb::Restore, "top");
        sleep(500).await;
        assert!(!self.is_archived("one") && !self.is_archived("two"));
        assert!(self.terminal("one").is_none() && self.terminal("two").is_none());
        let conversation_state =
            &LocalRunningState::load(&self.path).unwrap().nodes["one"].claude_session;
        assert!(conversation_state.is_some(), "it can resume");
    }

    /// The folder isn't there when the window opens.
    async fn git_adds_the_archive(&self, pulled: &str) {
        self.app.send(Message::ToggleArchive);
        let watching = self.app.watch().unwrap();
        let folder = self.path.join(".cipo/archive");
        fs::remove_dir_all(&folder).unwrap();
        sleep(300).await;
        fs::create_dir(&folder).unwrap();
        fs::write(folder.join("pulled.md"), pulled).unwrap();
        self.until("it shows", |cipo| {
            let rows = cipo.get_loose();
            rows.iter().any(|row| row.node.title == "pulled")
        })
        .await;
        drop(watching);
    }
}

/// Reports a status and shows a prompt as Claude Code does, and stays.
fn agent(state: &str, prompt: &str) -> Vec<String> {
    let line = "──────";
    let script = format!(
        "printf '\\033]7501;state={state}\\007{line}\\r\\n❯\\302\\240{prompt}\\r\\n{line}\\r\\n'; exec cat"
    );
    ["/bin/sh", "-c", &script].map(Into::into).into()
}

fn node(kind: &str, title: &str, inside: &[&str]) -> String {
    let edge = |to: &&str| format!("{{ to = \"{to}\", kind = \"branches\" }}");
    let edges: Vec<_> = inside.iter().map(edge).collect();
    let edges = edges.join(", ");
    format!("+++\nkind = \"{kind}\"\ntitle = \"{title}\"\nedges = [{edges}]\n+++\n")
}

fn write(folder: &Path, id: &str, text: &str) {
    fs::write(folder.join(format!(".cipo/nodes/{id}.md")), text).unwrap();
}

#[test]
fn archiving_closes_all_the_programs_inside_or_none() {
    init_integration_test_with_system_time();
    let runtime = tokio::runtime::Runtime::new().unwrap();
    let server = runtime.block_on(Server::start()).unwrap();
    let folder = tempfile::tempdir().unwrap();
    let path = folder.path().to_owned();
    fs::create_dir_all(path.join(".cipo/nodes")).unwrap();
    let mut config = Config::new(path.clone()).unwrap();
    config.socket = server.socket();
    for (top, inside) in [
        ("top", &["one", "two"][..]),
        ("top-busy", &["busy"]),
        ("top-typed", &["typed"]),
    ] {
        write(&path, top, &node("note", top, inside));
    }
    for (id, state, prompt) in [
        ("one", "idle", ""),
        ("two", "idle", ""),
        ("busy", "working", ""),
        ("typed", "idle", "hello"),
    ] {
        write(&path, id, &node("agent", id, &[]));
        config.stand_in = Some(agent(state, prompt));
        runtime.block_on(start_agent(&config, id)).unwrap();
    }

    let app = App::new(config.clone()).unwrap();
    let shop = Shop { path, config, app };
    let used = slint::spawn_local(async move {
        shop.nothing_happens().await;
        shop.everything_inside_closes().await;
        shop.git_adds_the_archive(&node("note", "pulled", &[]))
            .await;
        slint::quit_event_loop().unwrap();
        shop.config
    });
    slint::run_event_loop_until_quit().unwrap();
    let config = runtime.block_on(used.unwrap());

    let left = runtime.block_on(async {
        let (client, _events) = Client::connect(&config.socket).await.unwrap();
        let session = client.open_session("cipo").await.unwrap();
        client.blocks(&session).await.unwrap()
    });
    assert_eq!(left.len(), 2, "only what works and what was typed in");
}
