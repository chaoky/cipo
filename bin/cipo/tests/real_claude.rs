//! The real Claude Code writes a recap, with an API that this test makes up, so it costs nothing. Run it after an
//! update of Claude Code, because the message that Cipó sends it isn't documented:
//!
//! `cargo test -p cipo --test real_claude -- --ignored`
//!
//! It runs in a sandbox without a network and with its own `/tmp`, so the user's own sessions are out of reach.
//! `CIPO_TEST_CLAUDE` is the program to use, if the `claude` on the `PATH` only works in the user's home.

mod fake_api;
mod fake_claude;

use cipo::{App, Config, Message, ui::Cipo};
use cipo_core::{Project, Verb};
use fake_api::FakeApi;
use fake_claude::{terminal, write_node};
use i_slint_backend_testing::{ElementHandle, init_integration_test_with_system_time};
use rex_client::{
    Block, Client,
    testing::{Server, text_when},
};
use serde_json::json;
use slint::ComponentHandle;
use std::{
    env, fs,
    path::{Path, PathBuf},
    process::Command,
    rc::Rc,
    time::Duration,
};

const INSIDE: &str = "CIPO_TEST_IS_IN_SANDBOX";
const CLAUDE: &str = "CIPO_TEST_CLAUDE";
const SETTINGS: &str = "/tmp/claude";
const SHOP: &str = "/tmp/shop";
const KEY: &str = "sk-ant-fake";
const PORT: u16 = 18_799;

#[test]
#[ignore = "needs Claude Code and bwrap"]
fn the_real_claude_writes_a_recap() {
    if env::var_os(INSIDE).is_some() {
        return try_it();
    }
    let status = sandbox().status().expect("this test needs `bwrap`");
    assert!(status.success());
}

/// Runs this test again, where only programs and this repository can be read.
fn sandbox() -> Command {
    let repository = Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
    let repository = repository.canonicalize().unwrap();
    let mut bwrap = Command::new("bwrap");
    bwrap
        .args(["--unshare-pid", "--unshare-net", "--unshare-ipc"])
        .args(["--die-with-parent", "--clearenv"])
        .args(["--proc", "/proc", "--dev", "/dev"])
        .args(["--tmpfs", "/tmp", "--tmpfs", "/home"]);
    // Of `/etc` only what programs need. Its startup files for shells would set another PATH.
    let needed = ["/etc/passwd", "/etc/fonts", "/run/current-system"];
    let programs = ["/nix", "/usr", "/bin", "/lib", "/lib64"];
    for path in programs.into_iter().chain(needed) {
        bwrap.args(["--ro-bind-try", path, path]);
    }
    bwrap.arg("--ro-bind").args([&repository, &repository]);
    bwrap.arg("--symlink").arg(claude_program());
    bwrap.arg("/tmp/bin/claude");
    for (name, value) in environment() {
        bwrap.args(["--setenv", name, &value]);
    }
    let test = "the_real_claude_writes_a_recap";
    bwrap.arg(env::current_exe().unwrap());
    bwrap.args(["--exact", "--ignored", "--nocapture", test]);
    bwrap
}

fn claude_program() -> PathBuf {
    let on_path = || {
        let path = env::var_os("PATH").unwrap_or_default();
        env::split_paths(&path)
            .map(|folder| folder.join("claude"))
            .find(|file| file.exists())
    };
    let program = env::var_os(CLAUDE).map(PathBuf::from).or_else(on_path);
    let program = program.expect("this test needs `claude`");
    program.canonicalize().unwrap()
}

fn environment() -> [(&'static str, String); 9] {
    let path = env::var("PATH").unwrap_or_default();
    [
        (INSIDE, "1".into()),
        ("PATH", format!("/tmp/bin:{path}")),
        ("HOME", "/tmp".into()),
        ("LANG", "C.UTF-8".into()),
        ("CLAUDE_CONFIG_DIR", SETTINGS.into()),
        ("ANTHROPIC_API_KEY", KEY.into()),
        ("ANTHROPIC_BASE_URL", format!("http://127.0.0.1:{PORT}")),
        ("CLAUDE_CODE_DISABLE_NONESSENTIAL_TRAFFIC", "1".into()),
        ("DISABLE_AUTOUPDATER", "1".into()),
    ]
}

/// What Claude Code asks at its first start.
fn write_settings() {
    fs::create_dir_all(SETTINGS).unwrap();
    let write = |name: &str, content: serde_json::Value| {
        fs::write(Path::new(SETTINGS).join(name), content.to_string()).unwrap();
    };
    write(
        ".claude.json",
        json!({
            "hasCompletedOnboarding": true,
            "customApiKeyResponses": { "approved": [KEY], "rejected": [] },
            "projects": { SHOP: { "hasTrustDialogAccepted": true } },
        }),
    );
    let settings = json!({ "permissions": { "allow": ["mcp__cipo"] } });
    write("settings.json", settings);
}

fn try_it() {
    write_settings();
    let api = FakeApi::start(PORT);
    init_integration_test_with_system_time();
    let runtime = tokio::runtime::Runtime::new().unwrap();
    let server = runtime.block_on(Server::start()).unwrap();
    write_node(Path::new(SHOP), "a", "agent", "");
    let mut config = Config::new(SHOP.into()).unwrap();
    config.socket = server.socket();
    config.cipo = env!("CARGO_BIN_EXE_cipo").into();
    let app = App::new(config).unwrap();
    app.window().show().unwrap();
    let handle = runtime.handle().clone();
    let used = slint::spawn_local(async move {
        let _watching = app.watch().unwrap();
        use_the_window(&app, &api, &server, &handle).await;
        slint::quit_event_loop().unwrap();
        server
    });
    slint::run_event_loop_until_quit().unwrap();
    drop(runtime.block_on(used.unwrap()));
}

async fn use_the_window(
    app: &Rc<App>,
    api: &FakeApi,
    server: &Server,
    runtime: &tokio::runtime::Handle,
) {
    let is_idle = |cipo: &Cipo| cipo.get_selected().tip.starts_with("Idle");
    let act = |verb| {
        let node = "a".into();
        app.send(Message::Do { verb, node });
    };
    // The map comes first, as for a user.
    until(app, "the map", |_| true).await;
    sleep(200).await;
    app.send(Message::Open("a".into()));
    until(app, "Claude Code is there", is_idle).await;
    sleep(1000).await;
    assert_eq!(api.requests(), 0, "nobody has asked for anything");

    act(Verb::Recap);
    until(app, "the toast", |cipo| !cipo.get_toast().text.is_empty()).await;
    let body = || {
        Project::load(Path::new(SHOP))
            .unwrap()
            .get("a")
            .unwrap()
            .body
            .clone()
    };
    assert_eq!(body(), fake_api::RECAP);
    let shown = shown(server, runtime).await;
    assert!(shown.contains("Message from @cipo"), "{shown}");
    until(app, "it's done", is_idle).await;
    // Claude Code can still have a request of its own to make about that turn.
    sleep(2000).await;

    let before = api.requests();
    act(Verb::Sleep);
    until(app, "it sleeps", |cipo| {
        cipo.get_focus() && !cipo.get_terminal()
    })
    .await;
    act(Verb::Resume);
    until(app, "it's back", is_idle).await;
    app.window().hide().unwrap();
    sleep(2000).await;
    assert_eq!(api.requests(), before, "only Recap may cost something");
}

/// What's in the agent's terminal.
async fn shown(server: &Server, runtime: &tokio::runtime::Handle) -> String {
    let terminal = terminal(Path::new(SHOP), "a").unwrap();
    let socket = server.socket();
    let text = runtime.spawn(async move {
        let (client, _events) = Client::connect(&socket).await.unwrap();
        client.open_session("cipo").await.unwrap();
        let block = Block {
            session: terminal.session,
            id: terminal.block,
        };
        text_when(&client, &block, |text| text.contains("@cipo")).await
    });
    text.await.unwrap().unwrap()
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
    for _ in 0..600 {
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
