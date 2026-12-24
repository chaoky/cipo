//! What `start_node` and `stop_node` do, on a real Rex server, also when several things happen at once.

mod fake_claude;

use app::{Config, close_terminal, start_agent, start_terminal, stop};
use fake_claude::{FakeClaude, NEW, body, owe, running, terminal, write_node};
use rex::{Client, testing::Server};
use std::{fs, path::Path, time::Duration};
use teia_core::{Actor, Command, Kind, Local, Program, Refusal, Summary, store};

struct Shop {
    folder: tempfile::TempDir,
    server: Server,
    claude: FakeClaude,
    config: Config,
}

impl Shop {
    /// With one agent, "a", that owes a summary.
    async fn open() -> Self {
        let (folder, claude) = (tempfile::tempdir().unwrap(), FakeClaude::new());
        let server = Server::start().await.unwrap();
        owe(folder.path(), &claude, "a", "Old");
        let mut config = Config::new(folder.path().into()).unwrap();
        config.socket = server.socket();
        claude.give_to(&mut config);
        config.stand_in = agent("idle", "");
        Self {
            folder,
            server,
            claude,
            config,
        }
    }

    fn path(&self) -> &Path {
        self.folder.path()
    }

    async fn blocks(&self) -> Vec<String> {
        let (client, _events) = Client::connect(&self.server.socket()).await.unwrap();
        let session = client.open_session("teia").await.unwrap();
        let blocks = client.blocks(&session).await.unwrap();
        blocks.into_iter().map(|block| block.id).collect()
    }

    /// Every program belongs to a node, and there's one at most.
    async fn check_programs(&self) {
        let local = Local::load(self.path()).unwrap();
        let known: Vec<_> = local.terminals().map(|t| t.block.clone()).collect();
        assert_eq!(self.blocks().await, known);
        assert!(known.len() < 2);
    }

    async fn stop(&self, id: &str) -> Result<(), Refusal> {
        let stopped = stop(&self.config, id, &Actor::Agent("other".into())).await;
        stopped.map_err(|error| error.downcast().unwrap())
    }

    async fn until(&self, what: &str, is_true: impl Fn(&Self) -> bool) {
        for _ in 0..200 {
            if is_true(self) {
                return;
            }
            tokio::time::sleep(Duration::from_millis(25)).await;
        }
        panic!("waited too long until {what}");
    }
}

/// Reports a status and shows a prompt as Claude Code does, and stays.
fn agent(state: &str, prompt: &str) -> Option<Vec<String>> {
    let line = "──────";
    let script = format!(
        "printf '\\033]7501;state={state}\\007{line}\\r\\n❯\\302\\240{prompt}\\r\\n{line}\\r\\n'; exec cat"
    );
    Some(["/bin/sh", "-c", &script].map(Into::into).into())
}

#[tokio::test(flavor = "multi_thread")]
async fn sleep_closes_the_agent_and_its_summary_follows() {
    let shop = Shop::open().await;
    let started = start_agent(&shop.config, "a").await.unwrap();
    assert_eq!(started.session, "talk-of-a", "it goes on");
    let on = running(shop.path(), "a");
    assert_eq!(on.prompted, Some(5), "starting it keeps the rest");
    let again = start_agent(&shop.config, "a").await.unwrap();
    assert_eq!(again.session, "talk-of-a");
    assert_eq!(running(shop.path(), "a"), on, "it was on already");

    shop.claude.takes(0.5);
    shop.stop("a").await.unwrap();
    assert!(shop.blocks().await.is_empty());
    assert_eq!(running(shop.path(), "a").summary, Some(Summary::Writing));
    shop.until("it's written", |shop| body(shop.path(), "a") == NEW)
        .await;
    shop.stop("a").await.unwrap();
    start_agent(&shop.config, "a").await.unwrap();
    shop.stop("a").await.unwrap();
    assert!(!running(shop.path(), "a").owes_summary());
    assert_eq!(shop.claude.calls().len(), 1, "nothing was said since");
}

#[tokio::test(flavor = "multi_thread")]
async fn what_is_working_or_unsent_stays_on() {
    let mut shop = Shop::open().await;
    for (state, prompt) in [
        ("working:msg=MSBzaGVsbCBzdGlsbCBydW5uaW5n", ""),
        ("idle", "hello"),
    ] {
        write_node(shop.path(), "b", "agent", "");
        shop.config.stand_in = agent(state, prompt);
        start_agent(&shop.config, "b").await.unwrap();
        // The status can come before the rest of the screen.
        tokio::time::sleep(Duration::from_millis(300)).await;
        let title = "b".to_owned();
        let refused = match prompt {
            "" => Refusal::Working {
                title,
                kind: Kind::Agent,
                doing: "1 shell still running".into(),
            },
            _ => Refusal::Unsent { title },
        };
        assert_eq!(shop.stop("b").await, Err(refused));
        assert_eq!(shop.blocks().await.len(), 1);
        let own = stop(&shop.config, "b", &Actor::Agent("b".into())).await;
        assert!(own.unwrap_err().to_string().contains("put it to sleep"));

        let on = terminal(shop.path(), "b").unwrap();
        let programs = [(on.clone(), Program::Resting)].into();
        let (node, seen) = ("b".into(), None);
        let delete = Command::Delete { node, seen };
        let deleted = store::change(shop.path(), delete, &Actor::User, &programs);
        deleted.unwrap().unwrap();
        close_terminal(&shop.config, &on).await.unwrap();
        assert!(shop.blocks().await.is_empty());
    }
    assert!(shop.claude.calls().is_empty());
}

#[tokio::test(flavor = "multi_thread")]
async fn what_cannot_go_on_does_not_start_anew() {
    let shop = Shop::open().await;
    let why = async |id: &str| {
        let error = start_agent(&shop.config, id).await.err().unwrap();
        format!("{error:#}")
    };
    write_node(shop.path(), "git", "agent", "From another computer");
    assert_eq!(why("git").await, "transcript not on this computer");
    let transcripts = shop.claude.folder.path().join("projects");
    fs::rename(&transcripts, transcripts.with_extension("away")).unwrap();
    assert_eq!(why("a").await, "transcript expired");
    fs::rename(transcripts.with_extension("away"), &transcripts).unwrap();
    let file = shop.path().join(".teia/nodes/a.md");
    let text = fs::read_to_string(&file).unwrap();
    let moved = text.replace("title", "dir = \"~/no-such-bike-shop\"\ntitle");
    fs::write(&file, moved).unwrap();
    assert_eq!(why("a").await, "there is no folder ~/no-such-bike-shop");
    assert!(shop.blocks().await.is_empty());
    assert_eq!(
        running(shop.path(), "a").claude_session.unwrap(),
        "talk-of-a"
    );
}

#[tokio::test(flavor = "multi_thread")]
async fn a_terminal_starts_and_stops_too() {
    let mut shop = Shop::open().await;
    shop.config.stand_in = Some(vec!["/bin/sh".into()]);
    write_node(shop.path(), "dev", "terminal", "");
    start_terminal(&shop.config, "dev").await.unwrap();
    start_terminal(&shop.config, "dev").await.unwrap();
    assert_eq!(shop.blocks().await.len(), 1);
    tokio::time::sleep(Duration::from_millis(300)).await;
    shop.stop("dev").await.unwrap();
    assert!(shop.blocks().await.is_empty());
    assert!(shop.claude.calls().is_empty());
}

#[tokio::test(flavor = "multi_thread")]
async fn many_starts_at_once_make_one_program() {
    let shop = Shop::open().await;
    let start = || start_agent(&shop.config, "a");
    let started = tokio::join!(start(), start(), start(), start());
    for started in [started.0, started.1, started.2, started.3] {
        assert_eq!(started.unwrap().session, "talk-of-a");
    }
    shop.check_programs().await;
    assert_eq!(shop.blocks().await.len(), 1);
}

#[tokio::test(flavor = "multi_thread")]
async fn starts_and_stops_that_overlap_leave_no_program_behind() {
    let shop = Shop::open().await;
    for _ in 0..4 {
        let (config, by) = (&shop.config, Actor::User);
        let start = async || drop(start_agent(config, "a").await);
        let stop = async || drop(stop(config, "a", &by).await);
        tokio::join!(start(), stop(), start(), stop(), start());
        shop.check_programs().await;
    }
    shop.until("the summary is there", |shop| {
        body(shop.path(), "a") == NEW && !running(shop.path(), "a").owes_summary()
    })
    .await;
    assert_eq!(shop.claude.calls().len(), 1);
}

#[tokio::test(flavor = "multi_thread")]
async fn a_node_deleted_while_it_starts_leaves_no_program_behind() {
    let shop = Shop::open().await;
    for wait in [0, 5, 20, 60] {
        let delete = async {
            tokio::time::sleep(Duration::from_millis(wait)).await;
            let programs = terminal(shop.path(), "a").map(|on| (on, Program::Resting));
            let programs = programs.into_iter().collect();
            let (node, seen) = ("a".into(), None);
            let delete = Command::Delete { node, seen };
            let deleted = store::change(shop.path(), delete, &Actor::User, &programs);
            // It can have got its program a moment ago. Then nobody knows what that's doing.
            deleted.unwrap().ok()
        };
        let (started, deleted) = tokio::join!(start_agent(&shop.config, "a"), delete);
        let Some(deleted) = deleted else {
            assert!(started.is_ok());
            shop.stop("a").await.unwrap();
            continue;
        };
        for closing in Local::load(shop.path()).unwrap().closing {
            close_terminal(&shop.config, &closing).await.unwrap();
        }
        assert!(shop.blocks().await.is_empty());
        let offer = deleted.loaded.undo[0].clone();
        store::undo(shop.path(), &offer, &Actor::User)
            .unwrap()
            .unwrap();
        assert_eq!(terminal(shop.path(), "a"), None);
    }
}
