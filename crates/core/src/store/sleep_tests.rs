//! Putting an agent to sleep, and what becomes of its summary.

use super::*;
use crate::{NewSummary, Program, Running, Summary, project::tests::sample};
use std::fs;

/// "a" is an agent with a summary, and leads to "b".
fn shop() -> tempfile::TempDir {
    let folder = sample(&[("a", "b needs"), ("b", "")]);
    let text = read(folder.path());
    let text = text.replace("\"note\"", "\"agent\" # mine") + "Old\n";
    fs::write(file(folder.path()), text).unwrap();
    Local::update(folder.path(), |local| {
        let running = local.nodes.entry("a".into()).or_default();
        running.follow("talk".into(), false);
        running.terminal = Some(terminal());
        running.prompted = Some(5);
    })
    .unwrap();
    folder
}

fn terminal() -> Terminal {
    ("s".to_owned(), "of a".to_owned()).into()
}

fn file(folder: &Path) -> PathBuf {
    folder.join(".teia/nodes/a.md")
}

fn read(folder: &Path) -> String {
    fs::read_to_string(file(folder)).unwrap()
}

fn running(folder: &Path) -> Running {
    Local::load(folder).unwrap().nodes["a"].clone()
}

fn by_user(folder: &Path, command: Command) -> Result<Done, Refusal> {
    let programs = [(terminal(), Program::Resting)].into();
    change(folder, command, &Actor::User, &programs).unwrap()
}

fn sleep(folder: &Path) -> Done {
    by_user(folder, Command::Sleep { node: "a".into() }).unwrap()
}

/// Asks for the summary that putting it to sleep has announced.
fn begin(folder: &Path) -> Option<SummaryJob> {
    begin_summary(folder, "a", Try::After(running(folder).tried)).unwrap()
}

fn save(folder: &Path, job: &SummaryJob, text: &str) -> Result<Done, Refusal> {
    let summary = NewSummary {
        node: "a".into(),
        session: job.session.clone(),
        covers: job.covers,
        over: job.previous.clone(),
        text: text.into(),
    };
    by_user(folder, Command::Summarise(summary))
}

fn change_running(folder: &Path, change: impl FnOnce(&mut Running)) {
    Local::update(folder, |local| change(local.nodes.get_mut("a").unwrap())).unwrap();
}

#[test]
fn sleep_takes_the_terminal_and_then_the_summary_is_written() {
    let folder = shop();
    let folder = folder.path();
    let done = sleep(folder);
    assert_eq!(done.effects, [Effect::Close(terminal())]);
    let asleep = running(folder);
    assert_eq!((&asleep.terminal, asleep.owes_summary()), (&None, true));
    assert_eq!(asleep.summary, Some(Summary::Writing));
    assert!(read(folder).contains("outdated = true"));
    assert_eq!(
        done.loaded.local.to_close(&done.loaded.project),
        [terminal()]
    );
    assert!(start_closing(folder, &terminal()).unwrap().is_some());

    let job = begin(folder).unwrap();
    assert_eq!((&job.session[..], &job.previous[..]), ("talk", "Old"));
    save(folder, &job, "New\n").unwrap();
    let written = running(folder);
    assert_eq!((written.summarised, &written.summary), (Some(5), &None));
    let text = read(folder);
    assert!(text.ends_with("+++\nNew\n") && text.contains("# mine"));
    assert!(!text.contains("outdated"), "{text}");
    assert!(begin(folder).is_none(), "nothing is owed now");
}

#[test]
fn without_new_turns_sleep_only_closes() {
    let folder = shop();
    let folder = folder.path();
    let before = read(folder);
    for prompted in [Some(5), None] {
        change_running(folder, |running| {
            running.terminal = Some(terminal());
            (running.prompted, running.summarised) = (prompted, prompted);
        });
        let done = sleep(folder);
        assert_eq!(done.effects, [Effect::Close(terminal())]);
        assert_eq!(
            (running(folder).summary, begin(folder).is_none()),
            (None, true)
        );
        assert_eq!(read(folder), before);
    }
    // Asleep already.
    assert_eq!(sleep(folder).effects, []);
}

#[test]
fn of_two_who_want_the_same_summary_only_one_asks() {
    let folder = shop();
    let folder = folder.path();
    sleep(folder);
    let last = Try::After(running(folder).tried);
    let jobs: Vec<_> = std::thread::scope(|scope| {
        let ask = || scope.spawn(|| begin_summary(folder, "a", last).unwrap());
        let asking: Vec<_> = (0..8).map(|_| ask()).collect();
        asking
            .into_iter()
            .filter_map(|job| job.join().unwrap())
            .collect()
    });
    assert_eq!(jobs.len(), 1);
    end_summary(folder, "a", &jobs[0], Summary::Failed("No network".into())).unwrap();
    let failed = Some(Summary::Failed("No network".into()));
    assert_eq!(running(folder).summary, failed);
    assert!(begin_summary(folder, "a", last).unwrap().is_none());
    assert!(begin(folder).is_some(), "the next one knows about that try");
    // An older try has nothing more to say.
    end_summary(folder, "a", &jobs[0], Summary::Failed("Late".into())).unwrap();
    assert_eq!(running(folder).summary, Some(Summary::Writing));
}

#[test]
fn a_summary_is_not_saved_over_a_new_text_or_for_another_conversation() {
    let folder = shop();
    let folder = folder.path();
    sleep(folder);
    let job = begin(folder).unwrap();
    let title = || "a".to_owned();

    let old = read(folder);
    fs::write(file(folder), old.replace("Old", "By hand")).unwrap();
    let refused = save(folder, &job, "New").unwrap_err();
    assert_eq!(refused, Refusal::Changed { title: title() });
    assert!(running(folder).owes_summary());

    // Another name is no other text.
    fs::write(file(folder), old.replace("title = \"a\"", "title = \"b\"")).unwrap();
    save(folder, &job, "New").unwrap();
    assert!(read(folder).contains("title = \"b\""));

    change_running(folder, |running| {
        running.follow("another".into(), false);
        running.prompted = Some(9);
    });
    let late = save(folder, &job, "Late").unwrap_err();
    assert!(matches!(late, Refusal::MovedOn { .. }));
    end_summary(folder, "a", &job, Summary::Failed("Late".into())).unwrap();
    assert_eq!(running(folder).summary, None);
    assert!(running(folder).owes_summary() && !read(folder).contains("Late"));
}

#[test]
fn a_second_sleep_during_a_summary_needs_no_other_one() {
    for asks_first in [false, true] {
        let folder = shop();
        let folder = folder.path();
        sleep(folder);
        let job = begin(folder).unwrap();
        // It's resumed and put to sleep again, without a word.
        change_running(folder, |running| running.terminal = Some(terminal()));
        sleep(folder);
        let second = Try::After(running(folder).tried);
        assert_eq!(running(folder).summary, Some(Summary::Writing));
        if asks_first {
            save(folder, &job, "New").unwrap();
        } else {
            // As if the first had only noted what it covers.
            change_running(folder, |running| running.summarised = running.prompted);
        }
        assert!(begin_summary(folder, "a", second).unwrap().is_none());
        assert_eq!(running(folder).summary, None, "nobody is writing one");
    }
}

#[test]
fn a_rejected_summary_waits_for_a_new_turn_unless_there_was_one_already() {
    for has_gone_on in [false, true] {
        let folder = shop();
        let folder = folder.path();
        sleep(folder);
        let job = begin(folder).unwrap();
        if has_gone_on {
            change_running(folder, |running| running.prompted = Some(6));
        }
        end_summary(folder, "a", &job, Summary::Rejected("No summary".into())).unwrap();
        assert_eq!(running(folder).may_try_again(), has_gone_on);
    }
}

#[test]
fn a_summary_is_kept_until_it_can_be_saved() {
    let folder = shop();
    let folder = folder.path();
    assert_eq!(kept_summary(folder, "a").unwrap(), None);
    let summary = NewSummary {
        node: "a".into(),
        session: "talk".into(),
        covers: crate::Covered { turn: 5, tried: 1 },
        over: "Old".into(),
        text: "New".into(),
    };
    keep_summary(folder, &summary).unwrap();
    assert_eq!(kept_summary(folder, "a").unwrap(), Some(summary));
    drop_kept(folder, "a").unwrap();
    assert_eq!(kept_summary(folder, "a").unwrap(), None);
}

#[test]
fn a_turn_meanwhile_is_owed_still() {
    let folder = shop();
    let folder = folder.path();
    sleep(folder);
    let job = begin(folder).unwrap();
    change_running(folder, |running| running.prompted = Some(6));
    save(folder, &job, "New").unwrap();
    let after = running(folder);
    assert_eq!((after.owes_summary(), after.summary), (true, None));
    assert!(read(folder).contains("outdated = true") && read(folder).ends_with("New\n"));
}

#[test]
fn a_deleted_node_gets_no_summary_and_owes_it_when_it_is_back() {
    let folder = shop();
    let folder = folder.path();
    sleep(folder);
    let job = begin(folder).unwrap();
    let delete = Command::Delete {
        node: "a".into(),
        seen: None,
    };
    let offer = by_user(folder, delete).unwrap().loaded.undo.unwrap();
    assert!(matches!(save(folder, &job, "New"), Err(Refusal::NoNode(_))));
    assert!(begin(folder).is_none());
    undo(folder, &offer, &Actor::User).unwrap().unwrap();
    assert!(read(folder).ends_with("Old\n"));
    assert!(begin(folder).is_some());
}

#[test]
fn a_summary_leaves_the_offer_to_undo_and_stays_after_it() {
    let folder = shop();
    let folder = folder.path();
    let delete = Command::Delete {
        node: "b".into(),
        seen: None,
    };
    let offer = by_user(folder, delete).unwrap().loaded.undo;
    assert!(offer.is_some() && !read(folder).contains("needs"));
    // Both change the node that has lost its edge.
    assert_eq!(sleep(folder).loaded.undo, offer);
    let job = begin(folder).unwrap();
    assert_eq!(save(folder, &job, "New").unwrap().loaded.undo, offer);

    undo(folder, &offer.unwrap(), &Actor::User)
        .unwrap()
        .unwrap();
    let project = load(folder).unwrap().project;
    let a = project.get("a").unwrap();
    assert_eq!((a.edges.len(), &a.body[..], a.outdated), (1, "New", false));
    assert!(project.get("b").is_some());
    assert!(read(folder).contains("# mine"));
    assert_eq!(running(folder).summarised, Some(5));
}

#[test]
fn a_change_missing_from_the_log_stays_missing_after_a_summary() {
    let folder = shop();
    let folder = folder.path();
    let delete = Command::Delete {
        node: "b".into(),
        seen: None,
    };
    by_user(folder, delete).unwrap();
    log::fall_behind(folder).unwrap();
    assert_eq!(sleep(folder).loaded.undo, None);
}

#[test]
fn an_interrupted_sleep_or_summary_is_finished_by_whoever_comes_next() {
    for steps in 0..5 {
        let folder = shop();
        let folder = folder.path();
        let programs = [(terminal(), Program::Resting)].into();
        let interrupt = |command| {
            let plan = plan(folder, command, &Actor::User, &programs);
            let entry = plan.unwrap().unwrap().entry;
            write_down(folder, &entry).unwrap();
            for step in super::steps(&entry).take(steps) {
                step.take(folder).unwrap();
            }
        };
        interrupt(Command::Sleep { node: "a".into() });
        let loaded = load(folder).unwrap();
        assert_eq!(loaded.local.to_close(&loaded.project), [terminal()]);
        assert!(loaded.local.nodes["a"].owes_summary());

        let job = begin(folder).unwrap();
        interrupt(Command::Summarise(NewSummary {
            node: "a".into(),
            session: job.session,
            covers: job.covers,
            over: job.previous,
            text: "New".into(),
        }));
        let loaded = load(folder).unwrap();
        assert_eq!(loaded.project.get("a").unwrap().body, "New");
        assert!(!loaded.local.nodes["a"].owes_summary());
    }
}

#[test]
fn a_crash_leaves_only_a_mark_and_only_on_a_summary() {
    let folder = shop();
    let folder = folder.path();
    let mark = || by_user(folder, Command::MarkOutdated { node: "a".into() }).unwrap();
    mark();
    let marked = read(folder);
    assert!(marked.contains("outdated = true"));
    assert_eq!(running(folder).terminal, Some(terminal()));
    mark();
    assert_eq!(read(folder), marked);
}
