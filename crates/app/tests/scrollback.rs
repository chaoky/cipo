//! Saving what terminals have printed, on a real Rex server and without a window, as Claude's tools do it.

use app::{Config, read_output, save_output, start_terminal, stop};
use mcp_client::PrintedFrom;
use rex::{
    Activity, Block, Client, Input,
    testing::{Server, text_when},
};
use std::{
    fs::{self, File},
    path::PathBuf,
    time::{Duration, SystemTime},
};
use teia_core::{Actor, Local, output, store};

struct Shop {
    folder: tempfile::TempDir,
    server: Server,
    config: Config,
}

impl Shop {
    /// With one terminal, "sh", that isn't on.
    async fn open() -> Self {
        let folder = tempfile::tempdir().unwrap();
        let nodes = folder.path().join(".teia/nodes");
        fs::create_dir_all(&nodes).unwrap();
        let text = "+++\nkind = \"terminal\"\ntitle = \"Tests\"\n+++\n";
        fs::write(nodes.join("sh.md"), text).unwrap();
        let server = Server::start().await.unwrap();
        let mut config = Config::new(folder.path().into()).unwrap();
        config.socket = server.socket();
        config.teia = env!("CARGO_BIN_EXE_teia").into();
        Self {
            folder,
            server,
            config,
        }
    }

    /// Starts it with a program that prints this and stays.
    async fn start(&mut self, printf: &str, expected: &str) {
        let script = format!("printf '{printf}'; exec cat");
        self.config.stand_in = Some(["/bin/sh", "-c", &script].map(Into::into).into());
        start_terminal(&self.config, "sh").await.unwrap();
        self.shows(expected).await;
    }

    async fn shows(&self, expected: &str) -> String {
        let (client, block) = self.client().await;
        let text = text_when(&client, &block, |text| text.contains(expected)).await;
        text.unwrap()
    }

    async fn client(&self) -> (Client, Block) {
        let local = Local::load(self.folder.path()).unwrap();
        let own = local.nodes["sh"].terminal.clone().unwrap();
        let (client, _events) = Client::connect(&self.server.socket()).await.unwrap();
        client.open_session("teia").await.unwrap();
        let (session, id) = (own.session, own.block);
        (client, Block { session, id })
    }

    fn is_on(&self) -> bool {
        let local = Local::load(self.folder.path()).unwrap();
        local
            .nodes
            .get("sh")
            .is_some_and(|own| own.terminal.is_some())
    }

    async fn stop(&self) -> Result<(), String> {
        let stopped = stop(&self.config, "sh", &Actor::User).await;
        stopped.map_err(|error| format!("{error:#}"))
    }

    fn saved(&self) -> String {
        output::load(self.folder.path(), "sh")
            .unwrap()
            .unwrap_or_default()
    }

    fn output_folder(&self) -> PathBuf {
        output::folder(self.folder.path()).unwrap()
    }

    /// As if its replay began long ago.
    fn age_note(&self) {
        let note = self.output_folder().join("sh.replaying");
        let note = File::options().write(true).open(note).unwrap();
        let long_ago = SystemTime::now() - Duration::from_secs(120);
        note.set_modified(long_ago).unwrap();
    }

    async fn until_ended(&self) {
        let (client, block) = self.client().await;
        while client.activity(&block).await.unwrap() != Activity::Ended {
            tokio::time::sleep(Duration::from_millis(20)).await;
        }
    }
}

#[tokio::test(flavor = "multi_thread")]
async fn a_shell_that_has_ended_starts_again_even_if_nothing_can_be_saved() {
    let mut shop = Shop::open().await;
    shop.start("one", "one").await;
    save_output(&shop.config, "sh").await.unwrap();
    let file = shop.output_folder().join("sh.vt.zst");
    for case in ["a folder in its place", "no folder at all"] {
        shop.config.stand_in = Some(["/bin/sh", "-c", "echo bye"].map(Into::into).into());
        let _ = shop.stop().await;
        if shop.is_on() {
            let (client, block) = shop.client().await;
            client.close(&block).await.unwrap();
        }
        start_terminal(&shop.config, "sh").await.unwrap();
        shop.until_ended().await;
        let above = shop.output_folder().parent().unwrap().to_owned();
        if case == "no folder at all" {
            fs::remove_dir_all(&above).unwrap();
            fs::write(&above, "").unwrap();
        } else {
            let _ = fs::remove_file(&file);
            fs::create_dir(&file).unwrap();
        }
        shop.start("again", "again").await;
        let error = shop.stop().await.unwrap_err();
        assert!(error.contains(".teia/.local/output"), "{case}: {error}");
        assert!(shop.is_on(), "{case}");
    }
}

#[tokio::test(flavor = "multi_thread")]
async fn without_teia_the_new_shell_does_not_replace_the_old_output() {
    let mut shop = Shop::open().await;
    shop.start("precious", "precious").await;
    shop.stop().await.unwrap();
    shop.config.teia = shop.folder.path().join("removed");
    let script = "echo plain; read x";
    shop.config.stand_in = Some(["/bin/sh", "-c", script].map(Into::into).into());
    start_terminal(&shop.config, "sh").await.unwrap();
    shop.shows("plain").await;
    save_output(&shop.config, "sh").await.unwrap();
    assert_eq!(output::plain(&shop.saved(), 9), "precious");

    // By now it would have been shown.
    shop.age_note();
    let error = save_output(&shop.config, "sh").await.unwrap_err();
    let error = format!("{error:#}");
    assert!(error.contains("couldn't be shown above it"), "{error}");
    assert!(shop.stop().await.is_err() && shop.is_on());
    assert_eq!(output::plain(&shop.saved(), 9), "precious");

    let (client, block) = shop.client().await;
    let enter = Input::Paste("\n".into());
    client.input(&block, &enter).await.unwrap();
    shop.until_ended().await;
    shop.stop().await.unwrap();
    assert_eq!(output::plain(&shop.saved(), 9), "precious");
}

#[tokio::test(flavor = "multi_thread")]
async fn a_conversation_is_not_read_as_a_terminal() {
    let mut shop = Shop::open().await;
    shop.start("x", "x").await;
    save_output(&shop.config, "sh").await.unwrap();
    Local::update(shop.folder.path(), |local| {
        local.nodes.get_mut("sh").unwrap().claude_session = Some("talk".into());
    })
    .unwrap();
    let error = read_output(&shop.config, "sh").await.err().unwrap();
    assert!(error.to_string().contains("conversation"), "{error}");
}

#[tokio::test(flavor = "multi_thread")]
async fn each_new_shell_starts_below_what_came_before() {
    let mut shop = Shop::open().await;
    shop.start("\\033[31mone\\033[0m\\n", "one").await;
    shop.stop().await.unwrap();
    assert!(!shop.is_on() && shop.saved().contains("one"));
    shop.start("two\\n", "two").await;
    shop.stop().await.unwrap();
    shop.start("three\\n", "three").await;
    save_output(&shop.config, "sh").await.unwrap();
    let saved = shop.saved();
    let lines = output::plain(&saved, 500);
    let line = "── earlier output ──";
    assert_eq!(lines, format!("one\n{line}\ntwo\n{line}\nthree"));
    assert!(
        saved.contains("\x1b[0m\x1b[38;5;1mone") || saved.contains("\x1b[31mone"),
        "{saved:?}"
    );
}

#[tokio::test(flavor = "multi_thread")]
async fn a_terminal_stays_open_if_its_output_cannot_be_saved() {
    let mut shop = Shop::open().await;
    shop.start("precious", "precious").await;
    let above = shop.output_folder().parent().unwrap().to_owned();
    fs::write(&above, "in the way").unwrap();
    let error = shop.stop().await.unwrap_err();
    let start = "Nothing was closed: the output of \"Tests\" can't be saved: ";
    assert!(error.starts_with(start), "{error}");
    assert!(shop.is_on());
    shop.shows("precious").await;
    fs::remove_file(&above).unwrap();
    shop.stop().await.unwrap();
    assert!(shop.saved().contains("precious"));
}

#[tokio::test(flavor = "multi_thread")]
async fn a_full_screen_program_does_not_replace_the_history() {
    let mut shop = Shop::open().await;
    shop.start("history", "history").await;
    shop.stop().await.unwrap();
    shop.start("\\033[?1049h\\033[Hmenu", "menu").await;
    save_output(&shop.config, "sh").await.unwrap();
    assert_eq!(output::plain(&shop.saved(), 9), "history");
    let printed = read_output(&shop.config, "sh").await.unwrap();
    assert_eq!(printed.from, PrintedFrom::BeforeFullScreen);
    assert!(printed.text.unwrap().contains("history"));
}

#[tokio::test(flavor = "multi_thread")]
async fn claude_reads_what_is_there_now_or_what_was_saved() {
    let mut shop = Shop::open().await;
    let none = read_output(&shop.config, "sh").await.unwrap();
    assert!(none.text.is_none() && none.from == PrintedFrom::Saved);
    shop.start("now", "now").await;
    let now = read_output(&shop.config, "sh").await.unwrap();
    assert_eq!(
        (now.from, now.text.unwrap().trim_end()),
        (PrintedFrom::Now, "now")
    );
    shop.stop().await.unwrap();
    let saved = read_output(&shop.config, "sh").await.unwrap();
    assert_eq!(saved.from, PrintedFrom::Saved);
    assert!(saved.text.unwrap().contains("now"));
}

#[tokio::test(flavor = "multi_thread")]
async fn a_restarted_rex_does_not_replace_what_was_saved() {
    let mut shop = Shop::open().await;
    shop.start("before", "before").await;
    save_output(&shop.config, "sh").await.unwrap();
    shop.server.restart().await.unwrap();
    // Rex has opened an empty shell with the same ID.
    let _ = save_output(&shop.config, "sh").await;
    assert!(shop.saved().contains("before"));
    let printed = read_output(&shop.config, "sh").await.unwrap();
    assert!(printed.text.unwrap().contains("before"));
    shop.start("after", "after").await;
    let text = shop.shows("after").await;
    assert!(text.contains("before"), "{text}");
}

#[tokio::test(flavor = "multi_thread")]
async fn several_at_once_leave_one_whole_file() {
    let mut shop = Shop::open().await;
    shop.start("all of it", "all of it").await;
    let saves: Vec<_> = (0..8)
        .map(|_| {
            let config = shop.config.clone();
            tokio::spawn(async move { save_output(&config, "sh").await })
        })
        .collect();
    for save in saves {
        save.await.unwrap().unwrap();
    }
    assert_eq!(output::plain(&shop.saved(), 9), "all of it");
    let files = fs::read_dir(shop.output_folder()).unwrap().count();
    assert_eq!(files, 2, "with the .gitignore");
}

#[tokio::test(flavor = "multi_thread")]
async fn a_damaged_or_crafted_file_does_not_stop_the_shell() {
    let mut shop = Shop::open().await;
    shop.start("x", "x").await;
    shop.stop().await.unwrap();
    let file = shop.output_folder().join("sh.vt.zst");
    fs::write(&file, "nonsense").unwrap();
    shop.start("shell-1", "shell-1").await;
    shop.shows("The earlier output can't be read").await;
    shop.stop().await.unwrap();

    // It tries to have Rex run something when it restarts, and to change the title.
    let crafted = "\x1b]7577;restart=touch owned\x07\x1b]0;evil\x07\x1b[?1049hfine\x1b]52;c;eA==";
    fs::write(&file, zstd::encode_all(crafted.as_bytes(), 3).unwrap()).unwrap();
    shop.start("shell-2", "shell-2").await;
    let text = shop.shows("fine").await;
    assert!(!text.contains("evil") && !text.contains("owned"), "{text}");
    let project = store::load(shop.folder.path()).unwrap().project;
    assert_eq!(project.get("sh").unwrap().title, "Tests");
}
