//! Has Claude write the summary of a sleeping agent, in `teia summarise`: a process that writes one and ends. So
//! it goes on when the window or the agent that asked for it is closed.

use crate::Config;
use anyhow::{Context, Result, ensure};
use claude::summary::{
    Failure, IS_FOR_TESTS, OF_THE_AGENT, RETRIES, STAND_IN, command, prompt, read, shell_command,
};
use std::{
    ffi::OsStr,
    io::{Read, Write},
    os::unix::process::CommandExt,
    process::{Child, Command, ExitStatus, Stdio},
    sync::mpsc,
    thread,
    time::{Duration, Instant},
};
use teia_core::{
    Actor, Command as Change, Done, Local, NewSummary, Programs, Refusal, Running, Summary,
    locks::{Task, hold},
    store::{
        self, SummaryJob, Try, begin_summary, drop_kept, end_summary, keep_summary, kept_summary,
    },
};

pub const COMMAND: &str = "summarise";
/// Between looks at whether Claude is done.
const BLINK: Duration = Duration::from_millis(50);

/// Has one written. `then` runs when that's over, however it went.
pub fn start(
    config: &Config,
    id: &str,
    last: Try,
    then: impl FnOnce() + Send + 'static,
) -> Result<()> {
    let mut writer = spawn(config, id, last)?;
    thread::spawn(move || {
        let _ = writer.wait();
        then();
    });
    Ok(())
}

fn spawn(config: &Config, id: &str, last: Try) -> Result<Child> {
    // A test's own program would take the arguments for the names of tests.
    ensure!(
        !IS_FOR_TESTS || config.teia.file_name() == Some(OsStr::new("teia")),
        "this test has no teia to write summaries with"
    );
    let mut writer = Command::new(&config.teia);
    writer
        .args([COMMAND, id])
        .env(claude::PROJECT, &config.project);
    if let Try::After(last) = last {
        writer.arg(last.unwrap_or(0).to_string());
    }
    if let Some(stand_in) = &config.summary_stand_in {
        writer.env(STAND_IN, stand_in);
    }
    use_folder(&mut writer, config);
    let writer = writer
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        // Ctrl+C in the terminal that teia was started from isn't meant for it.
        .process_group(0);
    writer.spawn().context("teia can't start itself")
}

/// Only tests have another one. Claude Code looks for its settings elsewhere once this is set, even to the usual
/// folder.
fn use_folder(program: &mut Command, config: &Config) {
    if config.claude_folder != claude::config_folder() {
        program.env("CLAUDE_CONFIG_DIR", &config.claude_folder);
    }
}

/// Writes the summaries that are still owed, one after the other. Nothing is asked for a node that has changed
/// since it was put on the list: the user has resumed it, or somebody else has tried.
pub fn write_owed(config: &Config, owed: Vec<(String, Running)>, after_each: impl Fn()) {
    for (id, running) in owed {
        let now = Local::load(&config.project).ok();
        let now = now.and_then(|local| local.nodes.get(&id).cloned());
        if !now.is_some_and(|now| is_same(&now, &running)) {
            continue;
        }
        if let Ok(mut writer) = spawn(config, &id, Try::After(running.tried)) {
            let _ = writer.wait();
            after_each();
        }
    }
}

fn is_same(a: &Running, b: &Running) -> bool {
    let without_messages = |running: &Running| Running {
        messaged: None,
        ..running.clone()
    };
    without_messages(a) == without_messages(b)
}

/// What `teia summarise` does. A summary that isn't owed any more, or that somebody else has asked for since
/// `last`, costs nothing.
pub fn summarise(config: &Config, id: &str, last: Try) -> Result<()> {
    let _held = hold(&config.project, id, Task::Summary)?;
    save_kept(config, id)?;
    let Some(job) = begin_summary(&config.project, id, last)? else {
        return Ok(());
    };
    let written = ask(config, &job).and_then(|text| save(config, id, &job, text));
    match written {
        Ok(()) => Ok(()),
        Err(how) => end_summary(&config.project, id, &job, how),
    }
}

/// Saves the one that couldn't be saved the last time. While that still fails, there's no use in asking for
/// another.
fn save_kept(config: &Config, id: &str) -> Result<()> {
    let Some(kept) = kept_summary(&config.project, id)? else {
        return Ok(());
    };
    match change(config, &kept)? {
        // Undo can bring the node back.
        Err(Refusal::NoNode(_)) => Ok(()),
        Ok(_) | Err(_) => drop_kept(&config.project, id),
    }
}

fn save(config: &Config, id: &str, job: &SummaryJob, text: String) -> Result<(), Summary> {
    let summary = NewSummary {
        node: id.into(),
        session: job.session.clone(),
        covers: job.covers,
        over: job.previous.clone(),
        text,
    };
    let since = Instant::now();
    loop {
        match change(config, &summary) {
            Ok(Ok(_)) => return Ok(()),
            Ok(Err(refusal)) => return Err(Summary::Failed(refusal.to_string())),
            Err(error) if since.elapsed() >= config.saving_patience => {
                let kept = keep_summary(&config.project, &summary);
                let error = kept.err().unwrap_or(error);
                let reason = format!("It's written, but can't be saved yet: {error:#}");
                return Err(Summary::Failed(reason));
            }
            // Somebody may be in the middle of editing a file.
            Err(_) => thread::sleep(BLINK),
        }
    }
}

fn change(config: &Config, summary: &NewSummary) -> Result<Result<Done, Refusal>> {
    let by = Actor::Agent(summary.node.clone());
    let change = Change::Summarise(summary.clone());
    store::change(&config.project, change, &by, &Programs::new())
}

/// The summary, or how it went instead.
fn ask(config: &Config, job: &SummaryJob) -> Result<String, Summary> {
    if !claude::transcripts(&config.claude_folder).contains(&job.session) {
        return Err(Summary::Failed("transcript expired".into()));
    }
    let mut claude = start_claude(config, job).map_err(Summary::Failed)?;
    let (output, errors) = (collect(claude.stdout.take()), collect(claude.stderr.take()));
    if let Some(mut input) = claude.stdin.take() {
        let prompt = prompt(&job.previous);
        thread::spawn(move || input.write_all(prompt.as_bytes()));
    }
    let Some(status) = wait(&mut claude, config.summary_patience) else {
        let minutes = config.summary_patience.as_secs() / 60;
        let reason = format!("It took longer than {minutes} minutes");
        return Err(Summary::Rejected(reason));
    };
    read(&output(), &errors(), status.success()).map_err(|failure| match failure {
        Failure::Failed(reason) => Summary::Failed(reason),
        Failure::Rejected(reason) => Summary::Rejected(reason),
    })
}

fn start_claude(config: &Config, job: &SummaryJob) -> Result<Child, String> {
    let mut claude = program(config, &job.session)?;
    use_folder(&mut claude, config);
    for name in OF_THE_AGENT {
        claude.env_remove(name);
    }
    let dir = Some(&job.dir).filter(|dir| dir.is_dir());
    claude
        .env(RETRIES.0, RETRIES.1)
        .current_dir(dir.unwrap_or(&config.project))
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        // With all that it starts, so that all of it can be stopped.
        .process_group(0);
    let claude = claude.spawn();
    claude.map_err(|error| format!("Claude Code can't be started: {error}"))
}

fn program(config: &Config, session: &str) -> Result<Command, String> {
    if let Some(stand_in) = &config.summary_stand_in {
        let mut program = Command::new(stand_in);
        program.args(&command(session)[1..]);
        return Ok(program);
    }
    if IS_FOR_TESTS {
        return Err("This teia was built for tests. Build it again to write summaries.".into());
    }
    let mut shell = Command::new(&config.shell);
    shell.args(["-l", "-c", &shell_command(session)]);
    Ok(shell)
}

/// Reads everything meanwhile, or the program would wait for that. What it left running can keep this open, so
/// that isn't waited for.
fn collect(from: Option<impl Read + Send + 'static>) -> impl FnOnce() -> String {
    let (send, all) = mpsc::channel();
    thread::spawn(move || {
        let mut bytes = vec![];
        if let Some(mut from) = from {
            let _ = from.read_to_end(&mut bytes);
        }
        let _ = send.send(String::from_utf8_lossy(&bytes).into_owned());
    });
    move || all.recv_timeout(Duration::from_secs(2)).unwrap_or_default()
}

/// Until it ends. `None` if that takes too long: then it's stopped.
fn wait(program: &mut Child, patience: Duration) -> Option<ExitStatus> {
    let since = Instant::now();
    while since.elapsed() < patience {
        if let Ok(Some(status)) = program.try_wait() {
            return Some(status);
        }
        thread::sleep(BLINK);
    }
    let group = i32::try_from(program.id()).ok();
    if let Some(group) = group.and_then(rustix::process::Pid::from_raw) {
        let _ = rustix::process::kill_process_group(group, rustix::process::Signal::KILL);
    }
    let _ = program.wait();
    None
}
