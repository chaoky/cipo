//! `teia summarise` and `teia turn` as processes, with a stand-in for Claude.

mod fake_claude;

use app::{Config, Try, summarise};
use fake_claude::{FakeClaude, NEW, body, owe, running, teia, write_node};
use serde_json::json;
use std::{
    fs,
    io::Write,
    os::unix::fs::PermissionsExt,
    path::Path,
    process::{Output, Stdio},
    thread,
    time::Duration,
};
use teia_core::{Local, Summary};

fn shop() -> (tempfile::TempDir, FakeClaude) {
    let (folder, claude) = (tempfile::tempdir().unwrap(), FakeClaude::new());
    owe(folder.path(), &claude, "a", "Old");
    (folder, claude)
}

fn run(folder: &Path, claude: &FakeClaude, args: &[&str]) {
    let output = teia(folder, claude, args).output().unwrap();
    assert!(output.status.success(), "{output:?}");
}

fn why(folder: &Path) -> String {
    match running(folder, "a").summary {
        Some(Summary::Failed(reason) | Summary::Rejected(reason)) => reason,
        other => format!("{other:?}"),
    }
}

fn hook(folder: &Path, claude: &FakeClaude, command: &str, input: &str) -> Output {
    let mut hook = teia(folder, claude, &[command])
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .unwrap();
    write!(hook.stdin.take().unwrap(), "{input}").unwrap();
    hook.wait_with_output().unwrap()
}

fn until(what: &str, is_true: impl Fn() -> bool) {
    for _ in 0..200 {
        if is_true() {
            return;
        }
        thread::sleep(Duration::from_millis(25));
    }
    panic!("waited too long until {what}");
}

#[test]
fn a_summary_is_asked_for_once_and_saved() {
    let (folder, claude) = shop();
    let folder = folder.path();
    let mut first = teia(folder, &claude, &["summarise", "a", "0"]);
    // As if an agent has started it.
    first
        .env("CLAUDECODE", "1")
        .env("CLAUDE_CODE_SESSION_ID", "x");
    assert!(first.status().unwrap().success());
    assert_eq!(body(folder, "a"), NEW);
    let after = running(folder, "a");
    assert_eq!((after.summarised, after.summary), (Some(5), None));

    run(folder, &claude, &["summarise", "a"]);
    run(folder, &claude, &["summarise", "nobody"]);
    let calls = claude.calls();
    assert_eq!(calls.len(), 1, "nothing is owed any more");
    assert!(calls[0].contains("--resume talk-of-a --fork-session --no-session-persistence"));
    assert!(
        claude
            .read("prompt")
            .ends_with("The previous summary:\nOld\n")
    );
    let env = claude.read("env");
    assert!(env.contains("CLAUDE_CODE_MAX_RETRIES=2"));
    assert!(!env.contains("CLAUDECODE=") && !env.contains("CLAUDE_CODE_SESSION_ID="));
}

#[test]
fn many_processes_ask_once_even_if_that_fails() {
    for is_error in [false, true] {
        let (folder, claude) = shop();
        let folder = folder.path();
        claude.takes(0.3);
        if is_error {
            claude.says(true, "Not logged in · Please run /login");
        }
        let start = |_| {
            teia(folder, &claude, &["summarise", "a", "0"])
                .spawn()
                .unwrap()
        };
        let started: Vec<_> = (0..6).map(start).collect();
        for mut process in started {
            assert!(process.wait().unwrap().success());
        }
        assert_eq!(claude.calls().len(), 1);
        assert_eq!(body(folder, "a") == NEW, !is_error);
    }
}

#[test]
fn a_failure_says_why_and_only_somebody_who_knows_of_it_tries_again() {
    let (folder, claude) = shop();
    let folder = folder.path();
    claude.says(true, "Not logged in · Please run /login");
    run(folder, &claude, &["summarise", "a", "0"]);
    assert_eq!(why(folder), "Not logged in · Please run /login");
    assert_eq!(body(folder, "a"), "Old");
    claude.says(false, "Which files do you mean?");
    run(folder, &claude, &["summarise", "a", "0"]);
    assert_eq!(claude.calls().len(), 1);

    let last = running(folder, "a").tried.unwrap().to_string();
    run(folder, &claude, &["summarise", "a", &last]);
    assert_eq!(why(folder), "Claude's answer wasn't a summary");
    claude.says(false, NEW);
    run(folder, &claude, &["summarise", "a"]);
    assert_eq!((claude.calls().len(), body(folder, "a")), (3, NEW.into()));
}

#[test]
fn without_a_transcript_nothing_is_asked() {
    let (folder, claude) = shop();
    let folder = folder.path();
    fs::remove_file(claude.folder.path().join("projects/-shop/talk-of-a.jsonl")).unwrap();
    run(folder, &claude, &["summarise", "a"]);
    assert_eq!(why(folder), "transcript expired");
    assert!(claude.calls().is_empty());
}

#[test]
fn a_text_that_changed_meanwhile_is_kept() {
    let (folder, claude) = shop();
    let folder = folder.path();
    claude.takes(0.5);
    let mut writer = teia(folder, &claude, &["summarise", "a"]).spawn().unwrap();
    until("it's asked", || !claude.calls().is_empty());
    write_node(folder, "a", "agent", "By hand");
    assert!(writer.wait().unwrap().success());
    assert_eq!(body(folder, "a"), "By hand");
    assert!(why(folder).contains("has changed"), "{}", why(folder));
    assert!(running(folder, "a").owes_summary());
}

#[test]
fn a_conversation_that_was_cleared_meanwhile_gets_no_summary_of_the_old_one() {
    let (folder, claude) = shop();
    let folder = folder.path();
    claude.takes(0.5);
    let mut writer = teia(folder, &claude, &["summarise", "a"]).spawn().unwrap();
    until("it's asked", || !claude.calls().is_empty());
    let cleared = json!({ "session_id": "new", "source": "clear" });
    hook(folder, &claude, "session", &cleared.to_string());
    assert!(writer.wait().unwrap().success());
    assert_eq!(body(folder, "a"), "Old");
    let after = running(folder, "a");
    assert_eq!((after.owes_summary(), after.summary), (false, None));
}

#[test]
fn a_shell_that_says_something_first_does_no_harm() {
    let (folder, claude) = shop();
    let answer = claude.read("answer");
    claude.write("answer", &format!("Welcome back\n{answer}\nlogout\n"));
    run(folder.path(), &claude, &["summarise", "a"]);
    assert_eq!(body(folder.path(), "a"), NEW);
}

#[test]
fn a_writer_that_is_killed_leaves_a_summary_that_is_owed() {
    let (folder, claude) = shop();
    let folder = folder.path();
    claude.takes(60.);
    let mut writer = teia(folder, &claude, &["summarise", "a", "0"])
        .spawn()
        .unwrap();
    until("it's asked", || claude.folder.path().join("pids").exists());
    thread::sleep(Duration::from_millis(100));
    claude.kill_writer();
    writer.wait().unwrap();
    // Without the wait for a writer that has yet to start.
    Local::update(folder, |local| {
        *local.nodes.get_mut("a").unwrap().tried.as_mut().unwrap() -= 10_000;
    })
    .unwrap();
    assert_eq!(why(folder), "It was interrupted");
    assert!(running(folder, "a").may_try_again());
    claude.takes(0.);
    let last = running(folder, "a").tried.unwrap().to_string();
    run(folder, &claude, &["summarise", "a", &last]);
    assert_eq!((claude.calls().len(), body(folder, "a")), (2, NEW.into()));
}

#[test]
fn a_summary_that_cannot_be_saved_is_kept_and_not_paid_for_again() {
    let (folder, claude) = shop();
    claude.takes(0.5);
    let mut config = Config::new(folder.path().into()).unwrap();
    claude.give_to(&mut config);
    config.saving_patience = Duration::from_millis(200);
    let folder = folder.path();
    let file = folder.join(".teia/nodes/a.md");
    let whole = fs::read_to_string(&file).unwrap();
    thread::scope(|scope| {
        let writer = scope.spawn(|| summarise(&config, "a", Try::Any).unwrap());
        until("it's asked", || !claude.calls().is_empty());
        fs::write(&file, "half a fi").unwrap();
        writer.join().unwrap();
    });
    let reason = why(folder);
    assert!(
        reason.starts_with("It's written, but can't be saved yet"),
        "{reason}"
    );
    assert!(running(folder, "a").may_try_again());
    // Still broken: another one couldn't be saved either.
    summarise(&config, "a", Try::Any).unwrap_err();

    fs::write(&file, whole).unwrap();
    summarise(&config, "a", Try::Any).unwrap();
    assert_eq!((claude.calls().len(), body(folder, "a")), (1, NEW.into()));
    let after = running(folder, "a");
    assert_eq!((after.owes_summary(), after.summary), (false, None));
}

#[test]
fn the_end_of_a_turn_told_after_sleep_costs_nothing() {
    let (folder, claude) = shop();
    let folder = folder.path();
    claude.takes(0.5);
    let mut writer = teia(folder, &claude, &["summarise", "a"]).spawn().unwrap();
    until("it's asked", || !claude.calls().is_empty());
    let stop = json!({ "session_id": "talk-of-a", "hook_event_name": "Stop" });
    hook(folder, &claude, "turn", &stop.to_string());
    writer.wait().unwrap();
    hook(folder, &claude, "turn", &stop.to_string());
    assert_eq!(body(folder, "a"), NEW);
    run(folder, &claude, &["summarise", "a"]);
    assert_eq!(claude.calls().len(), 1);
}

#[test]
fn what_takes_too_long_is_stopped_with_all_it_started() {
    let (folder, claude) = shop();
    claude.takes(60.);
    let mut config = Config::new(folder.path().into()).unwrap();
    claude.give_to(&mut config);
    config.summary_patience = Duration::from_millis(500);
    summarise(&config, "a", Try::Any).unwrap();
    assert!(why(folder.path()).starts_with("It took longer"));
    assert!(!running(folder.path(), "a").may_try_again());
    let pids = claude.read("pids");
    let is_gone = |pid: &str| {
        let status = fs::read_to_string(format!("/proc/{pid}/stat")).unwrap_or_default();
        status.is_empty() || status.contains(") Z ")
    };
    until("both have ended", || pids.split_whitespace().all(is_gone));
}

#[test]
fn a_teia_built_for_tests_never_starts_the_real_claude() {
    let (folder, claude) = shop();
    // Even the `claude` that a shell would find is one that counts.
    let bin = tempfile::tempdir().unwrap();
    let on_path = bin.path().join("claude");
    fs::copy(FakeClaude::program(), &on_path).unwrap();
    fs::set_permissions(&on_path, fs::Permissions::from_mode(0o755)).unwrap();
    let mut writer = teia(folder.path(), &claude, &["summarise", "a"]);
    writer.env_remove(claude::summary::STAND_IN);
    writer.env("PATH", bin.path());
    assert!(writer.status().unwrap().success());
    assert!(why(folder.path()).contains("built for tests"));
    assert!(claude.calls().is_empty());
}

#[test]
fn turns_are_noted_and_nothing_is_said_about_it() {
    let (folder, claude) = shop();
    let folder = folder.path();
    let turn = |event: &str, session: &str| {
        let input = json!({ "session_id": session, "hook_event_name": event });
        let output = hook(folder, &claude, "turn", &input.to_string());
        assert!(output.status.success() && output.stdout.is_empty());
        running(folder, "a")
    };
    let on = ("s".to_owned(), "b".to_owned()).into();
    Local::update(folder, |local| {
        local.nodes.get_mut("a").unwrap().terminal = Some(on);
    })
    .unwrap();
    let first = turn("UserPromptSubmit", "talk-of-a").prompted.unwrap();
    assert!(first > 5);
    let second = turn("Stop", "talk-of-a").prompted.unwrap();
    assert!(second > first);
    assert!(turn("StopFailure", "talk-of-a").prompted.unwrap() > second);
    let other = turn("UserPromptSubmit", "another");
    assert_eq!(other.claude_session.as_deref(), Some("another"));
    assert_eq!(turn("Stop", "talk-of-a"), other, "that one is over");

    // Claude Code would take an error for a reason to stop the prompt.
    for nonsense in ["", "{}", "?"] {
        let output = hook(folder, &claude, "turn", nonsense);
        assert!(output.status.success() && output.stdout.is_empty());
    }
    fs::write(folder.join(".teia/.local/running.toml"), "?").unwrap();
    let input = json!({ "session_id": "x", "hook_event_name": "Stop" });
    let output = hook(folder, &claude, "turn", &input.to_string());
    assert!(output.status.success() && output.stdout.is_empty());
}
