//! Saves what terminals have printed, because Rex only has it in memory. Agents don't need it: Claude Code
//! shows the conversation again.

use super::{Doing, Seen, close::forget, from_saved};
use crate::Config;
use anyhow::{Context, Result, anyhow, bail, ensure};
use mcp_client::{Printed, PrintedFrom};
use rex::{Activity, Block, Client, Output, Session};
use std::{
    collections::BTreeMap,
    hash::{DefaultHasher, Hash, Hasher},
    time::{Duration, Instant},
};
use teia_core::{
    Local, Project, Terminal,
    locks::{Held, Task, try_hold},
    output, store,
};

/// Output counts as complete once nothing has come for this long.
const QUIET: Duration = Duration::from_secs(2);
/// At most this often is one terminal saved. Also when to try again.
const PAUSE: Duration = Duration::from_secs(60);
/// The longest that new output waits if it never ends. Rex doesn't say what a command prints out of sight, so
/// that's also how often its terminal is looked at.
const LONGEST: Duration = Duration::from_secs(5 * 60);

/// How long somebody else may take to save the same terminal.
const PATIENCE: Duration = Duration::from_secs(10);

/// Which terminals have something to save, and when. Agents aren't among them.
#[derive(Default)]
pub struct Saves(BTreeMap<Terminal, Save>);

struct Save {
    node: String,
    doing: Doing,
    /// Since when there's something new, or may be.
    since: Option<Instant>,
    /// When the last of it came.
    latest: Instant,
    /// When it was last read.
    last: Option<Instant>,
    /// The last time left something to do, so even an ended one waits a while.
    again: bool,
    /// Of what was saved last.
    hash: Option<u64>,
}

/// One thing to do with a terminal.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Job {
    pub node: String,
    pub terminal: Terminal,
    /// Its program has ended and nobody looks at it, so it can go once it's saved.
    pub close: bool,
    hash: Option<u64>,
}

impl Saves {
    /// Takes in what the terminals are doing now.
    pub fn follow<'a>(&mut self, seen: impl Iterator<Item = (&'a String, &'a Seen)>, now: Instant) {
        let mut before = std::mem::take(&mut self.0);
        for (node, Seen { doing, terminal }) in seen {
            let save = match before.remove(terminal) {
                Some(save) => save.follow(doing, now),
                None => Save::new(node, doing, now),
            };
            self.0.insert(terminal.clone(), save);
        }
    }

    /// It has printed something, on the screen of this window.
    pub fn printed(&mut self, terminal: &Terminal, now: Instant) {
        if let Some(save) = self.0.get_mut(terminal) {
            save.touch(now);
        }
    }

    /// The next thing to do, and when. `shown` is the node on the screen.
    pub fn next(&self, shown: Option<&str>) -> Option<(Instant, Job)> {
        let due = self.0.iter().filter_map(|(terminal, save)| {
            let is_shown = shown == Some(&save.node);
            Some((save.due(is_shown)?, terminal, save, is_shown))
        });
        let (at, terminal, save, is_shown) = due.min_by_key(|(at, ..)| *at)?;
        let close = save.doing == Doing::Ended && !is_shown;
        Some((at, save.job(terminal, close)))
    }

    /// Everything that may have changed since it was saved, first what surely has.
    pub fn all(&self, shown: Option<&str>) -> Vec<Job> {
        let mut saves: Vec<_> = self.0.iter().collect();
        saves.sort_by_key(|(_, save)| (shown != Some(&save.node), save.since.is_none()));
        let jobs = saves.into_iter().map(|(t, save)| save.job(t, false));
        jobs.collect()
    }

    pub fn begin(&mut self, terminal: &Terminal, now: Instant) {
        if let Some(save) = self.0.get_mut(terminal) {
            (save.last, save.since) = (Some(now), None);
        }
    }

    /// `began` is when it was read. What came after that is still to be saved.
    pub fn end(&mut self, job: &Job, how: &Result<Saved>, now: Instant) {
        let Some(save) = self.0.get_mut(&job.terminal) else {
            return;
        };
        let is_done = matches!(how, Ok(Saved::Now(_) | Saved::Nothing));
        // A terminal that should be closed may still be there, if somebody else had it.
        save.again = !is_done || job.close;
        if let Ok(Saved::Now(hash)) = how {
            save.hash = Some(*hash);
        }
        if !is_done {
            save.last = Some(now);
            save.since.get_or_insert(now);
        }
    }

    pub fn has(&self, node: &str) -> bool {
        self.0.values().any(|save| save.node == node)
    }
}

impl Save {
    /// What it printed before is unknown, so that's saved too.
    fn new(node: &str, doing: &Doing, now: Instant) -> Self {
        Self {
            node: node.into(),
            doing: doing.clone(),
            since: Some(now),
            latest: now,
            last: None,
            again: false,
            hash: None,
        }
    }

    fn follow(mut self, doing: &Doing, now: Instant) -> Self {
        if self.doing != *doing {
            self.doing = doing.clone();
            self.touch(now);
        }
        self
    }

    fn touch(&mut self, now: Instant) {
        self.since.get_or_insert(now);
        self.latest = now;
    }

    fn due(&self, is_shown: bool) -> Option<Instant> {
        let after_pause = self.last.map(|last| last + PAUSE);
        if self.doing == Doing::Ended {
            // Nothing more will come, so there's nothing to wait for.
            let is_left = self.since.is_some() || !is_shown;
            let pause = after_pause.filter(|_| self.again);
            return is_left.then(|| pause.unwrap_or(self.latest));
        }
        let printed = self
            .since
            .map(|since| (self.latest + QUIET).min(since + LONGEST));
        let is_hidden = !is_shown && matches!(self.doing, Doing::Working(_));
        let hidden = self.last.filter(|_| is_hidden).map(|last| last + LONGEST);
        let due = [printed, hidden].into_iter().flatten().min()?;
        Some(after_pause.map_or(due, |pause| due.max(pause)))
    }

    fn job(&self, terminal: &Terminal, close: bool) -> Job {
        Job {
            node: self.node.clone(),
            terminal: terminal.clone(),
            close,
            hash: self.hash,
        }
    }
}

/// What came of it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Saved {
    /// With the hash of everything that's in the file now.
    Now(u64),
    /// What was saved before is better, or nobody needs this any more.
    Nothing,
    /// The terminal is still printing what was saved before.
    NotYet,
    /// A full-screen program is gone, but its screen still hides everything before it.
    Hidden,
}

/// Does a job of [`Saves`].
pub async fn work(config: &Config, client: &Client, session: &Session, job: &Job) -> Result<Saved> {
    if job.close {
        retire(config, client, session, job).await
    } else {
        save(config, client, session, job).await
    }
}

/// Before a terminal is closed or its node deleted. If it can't be saved, neither may happen.
pub async fn save_first(
    config: &Config,
    client: &Client,
    session: &Session,
    node: &str,
) -> Result<()> {
    let local = Local::load(&config.project)?;
    let Some(running) = local.nodes.get(node) else {
        return Ok(());
    };
    let Some(terminal) = running.terminal.clone() else {
        return Ok(());
    };
    if running.claude_session.is_some() {
        return Ok(());
    }
    let job = Job {
        node: node.into(),
        terminal,
        close: false,
        hash: None,
    };
    let saved = save(config, client, session, &job).await;
    saved.map(drop).map_err(|error| {
        let unsaved = unsaved(config, node, &error);
        anyhow!(
            "Nothing was closed: {}{}",
            unsaved[..1].to_lowercase(),
            &unsaved[1..]
        )
    })
}

/// What the user should know of it.
pub fn problem(config: &Config, node: &str, how: &Result<Saved>) -> Option<String> {
    match how {
        Ok(Saved::Hidden) => Some(unsaved(config, node, &anyhow!(HIDDEN))),
        Ok(_) => None,
        Err(error) => Some(unsaved(config, node, error)),
    }
}

const HIDDEN: &str = "a full-screen program has ended without closing its screen. Type reset, or start the \
                      terminal again";
const STUCK: &str =
    "what it printed before couldn't be shown above it. Exit the shell and start it again";

fn unsaved(config: &Config, node: &str, error: &anyhow::Error) -> String {
    let project = Project::load(&config.project).ok();
    let node_there = project.as_ref().and_then(|project| project.get(node));
    let title = node_there.map_or(node, |node| &node.title);
    format!("The output of \"{title}\" can't be saved: {error:#}")
}

async fn save(config: &Config, client: &Client, session: &Session, job: &Job) -> Result<Saved> {
    let Job { node, terminal, .. } = job;
    // From before it's read until it's in its place, so that nothing older can follow something newer.
    let _held = hold_output(config, node).await?;
    let block = from_saved(terminal);
    if output::is_replaying(&config.project, node) {
        // A shell that goes on would lose what it prints. One that has ended was only printing the old.
        let is_stuck = output::is_replay_stuck(&config.project, node);
        ensure!(!is_stuck || has_ended(client, &block).await, STUCK);
        return Ok(Saved::NotYet);
    }
    let text = match client.output(&block, output::MOST).await {
        Ok(Output::Text(text)) => text,
        // It hides everything before it.
        Ok(Output::FullScreen) => {
            let is_open = client.activity(&block).await? == Activity::Busy;
            return Ok(if is_open {
                Saved::Nothing
            } else {
                Saved::Hidden
            });
        }
        Err(error) if client.blocks(session).await?.contains(&block) => return Err(error),
        Err(_) => return Ok(Saved::Nothing),
    };
    let (project, server) = (config.project.clone(), session.server.clone());
    let (node, terminal, before) = (node.clone(), terminal.clone(), job.hash);
    let written = move || {
        let hash = hash(&text);
        if before == Some(hash) && output::exists(&project, &node) {
            return Ok(Saved::Now(hash));
        }
        let is_saved = store::save_output(&project, &node, &server, &terminal, &text)?;
        Ok(if is_saved {
            Saved::Now(hash)
        } else {
            Saved::Nothing
        })
    };
    tokio::task::spawn_blocking(written).await?
}

/// Also if it's gone.
async fn has_ended(client: &Client, block: &Block) -> bool {
    let activity = client.activity(block).await;
    activity.map_or(true, |activity| activity == Activity::Ended)
}

async fn hold_output(config: &Config, node: &str) -> Result<Held> {
    let since = Instant::now();
    loop {
        if let Some(held) = try_hold(&config.project, node, Task::Output)? {
            return Ok(held);
        }
        if since.elapsed() >= PATIENCE {
            bail!("another teia is still saving it");
        }
        tokio::time::sleep(Duration::from_millis(20)).await;
    }
}

fn hash(text: &str) -> u64 {
    let mut hasher = DefaultHasher::new();
    text.hash(&mut hasher);
    hasher.finish()
}

/// Closes a terminal whose program has ended, once it's saved. Not if somebody is starting the node or closing
/// it already, or has done so: then they take care of it.
async fn retire(config: &Config, client: &Client, session: &Session, job: &Job) -> Result<Saved> {
    let Job { node, terminal, .. } = job;
    let Some(_held) = try_hold(&config.project, node, Task::Program)? else {
        return Ok(Saved::Nothing);
    };
    let local = Local::load(&config.project)?;
    let own = local.nodes.get(node).and_then(|own| own.terminal.as_ref());
    if local.rex != session.server || own != Some(terminal) {
        return Ok(Saved::Nothing);
    }
    let activity = client.activity(&from_saved(terminal)).await?;
    if activity != Activity::Ended {
        return Ok(Saved::Nothing);
    }
    let saved = save(config, client, session, job).await?;
    // It stays until the user has seen why there's nothing to save.
    if saved == Saved::Hidden {
        return Ok(saved);
    }
    forget(config, client, session, terminal)
        .await
        .context("it's saved, but its terminal is still open")?;
    Ok(saved)
}

/// More than the most lines that Claude can ask for, unless they're very long.
const ENOUGH: usize = 512 * 1024;

/// For a tool of Claude's. Asks Rex if the node has a terminal there, and otherwise reads what was saved.
pub async fn read_output(config: &Config, node: &str) -> Result<Printed> {
    let local = Local::load(&config.project)?;
    let running = local.nodes.get(node);
    let is_agent = running.is_some_and(|running| running.claude_session.is_some());
    ensure!(!is_agent, "it's a conversation, and not a terminal");
    let terminal = running.and_then(|running| running.terminal.as_ref());
    // Until that's done, the file has more.
    let is_complete = !output::is_replaying(&config.project, node);
    let from = match terminal.filter(|_| is_complete) {
        None => PrintedFrom::Saved,
        Some(terminal) => match ask(config, &local, terminal).await {
            Ok(Some(Output::Text(text))) => {
                let (text, from) = (Some(text), PrintedFrom::Now);
                return Ok(Printed { text, from });
            }
            Ok(None) => PrintedFrom::Saved,
            Ok(Some(Output::FullScreen)) => PrintedFrom::BeforeFullScreen,
            Err(_) => PrintedFrom::WithoutRex,
        },
    };
    let text = output::load(&config.project, node)?;
    Ok(Printed { text, from })
}

/// `None` if the terminal is gone.
async fn ask(config: &Config, local: &Local, terminal: &Terminal) -> Result<Option<Output>> {
    let (client, _events) = Client::connect(&config.socket).await?;
    let session = client.open_session(super::SESSION).await?;
    let block = from_saved(terminal);
    if local.rex != session.server || !client.blocks(&session).await?.contains(&block) {
        return Ok(None);
    }
    client.output(&block, ENOUGH).await.map(Some)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn terminal(node: &str) -> Terminal {
        ("s".to_owned(), node.to_owned()).into()
    }

    fn job(node: &str, close: bool) -> Job {
        let (node, terminal, hash) = (node.into(), terminal(node), None);
        Job {
            node,
            terminal,
            close,
            hash,
        }
    }

    /// Each node with a terminal that's called the same.
    struct Shop {
        saves: Saves,
        start: Instant,
    }

    const RUNNING: Doing = Doing::Working(String::new());

    impl Shop {
        /// At second 0, everything was just saved.
        fn new(doing: &[(&str, Doing)]) -> Self {
            let mut shop = Self {
                saves: Saves::default(),
                start: Instant::now(),
            };
            shop.are(0, doing);
            for (node, _) in doing {
                shop.save(0, node);
            }
            shop
        }

        fn at(&self, second: u64) -> Instant {
            self.start + Duration::from_secs(second)
        }

        fn are(&mut self, second: u64, doing: &[(&str, Doing)]) {
            let seen: BTreeMap<_, _> = doing
                .iter()
                .map(|(node, doing)| {
                    let (doing, terminal) = (doing.clone(), terminal(node));
                    (node.to_string(), Seen { doing, terminal })
                })
                .collect();
            let now = self.at(second);
            self.saves.follow(seen.iter(), now);
        }

        fn prints(&mut self, seconds: impl IntoIterator<Item = u64>, node: &str) {
            for second in seconds {
                self.saves.printed(&terminal(node), self.at(second));
            }
        }

        fn save(&mut self, second: u64, node: &str) {
            self.end(second, node, false, &Ok(Saved::Now(1)));
        }

        fn fail(&mut self, second: u64, node: &str) {
            self.end(second, node, false, &Err(anyhow!("full")));
        }

        fn end(&mut self, second: u64, node: &str, close: bool, how: &Result<Saved>) {
            let (now, job) = (self.at(second), job(node, close));
            self.saves.begin(&job.terminal, now);
            self.saves.end(&job, how, now);
        }

        /// The second, the node, and whether it's to be closed.
        fn next(&self, shown: Option<&str>) -> Option<(u64, String, bool)> {
            let (at, job) = self.saves.next(shown)?;
            let second = at.duration_since(self.start).as_secs();
            Some((second, job.node, job.close))
        }
    }

    fn due(second: u64, node: &str) -> Option<(u64, String, bool)> {
        Some((second, node.into(), false))
    }

    #[test]
    fn a_new_terminal_is_saved_once_it_is_quiet() {
        let mut shop = Shop::new(&[]);
        assert_eq!(shop.next(None), None);
        shop.are(10, &[("a", Doing::Idle)]);
        assert_eq!(shop.next(None), due(12, "a"));
        shop.prints([11, 12, 13], "a");
        assert_eq!(shop.next(Some("a")), due(15, "a"));
        shop.save(15, "a");
        assert_eq!(shop.next(Some("a")), None);
    }

    #[test]
    fn output_waits_for_quiet_and_for_a_minute_since_the_last_save() {
        let mut shop = Shop::new(&[("a", Doing::Idle)]);
        shop.prints([10], "a");
        assert_eq!(shop.next(Some("a")), due(60, "a"));
        shop.prints([70], "a");
        assert_eq!(shop.next(Some("a")), due(72, "a"));
        // It goes on for ever.
        shop.save(72, "a");
        shop.prints(80..600, "a");
        assert_eq!(shop.next(Some("a")), due(380, "a"));
        // What comes while it's saved is still to be saved.
        shop.saves.begin(&terminal("a"), shop.at(600));
        shop.prints([601], "a");
        let now = shop.at(602);
        shop.saves.end(&job("a", false), &Ok(Saved::Now(2)), now);
        assert_eq!(shop.next(Some("a")), due(660, "a"));
    }

    #[test]
    fn a_command_is_saved_when_it_ends_and_now_and_then_out_of_sight() {
        let mut shop = Shop::new(&[("a", Doing::Idle)]);
        shop.are(100, &[("a", RUNNING)]);
        shop.save(102, "a");
        assert_eq!(shop.next(Some("a")), None, "its output would be seen");
        assert_eq!(shop.next(None), due(402, "a"));
        shop.save(402, "a");
        assert_eq!(shop.next(None), due(702, "a"));
        shop.are(500, &[("a", Doing::Idle)]);
        assert_eq!(shop.next(None), due(502, "a"));
        shop.save(502, "a");
        assert_eq!(shop.next(None), None);
        shop.are(600, &[("a", Doing::Idle)]);
        assert_eq!(shop.next(None), None, "no news");
    }

    #[test]
    fn an_ended_terminal_is_saved_at_once_and_closed_when_nobody_looks() {
        let mut shop = Shop::new(&[("a", Doing::Idle)]);
        shop.are(5, &[("a", Doing::Ended)]);
        assert_eq!(shop.next(Some("a")), due(5, "a"));
        assert_eq!(shop.next(None), Some((5, "a".into(), true)));
        shop.save(5, "a");
        assert_eq!(shop.next(Some("a")), None);
        assert_eq!(shop.next(Some("b")), Some((5, "a".into(), true)));
        // Somebody else is starting it.
        shop.end(6, "a", true, &Ok(Saved::Nothing));
        assert_eq!(shop.next(None), Some((66, "a".into(), true)));
        shop.are(7, &[]);
        assert_eq!(shop.next(None), None);
    }

    #[test]
    fn half_a_replay_is_looked_at_again_later() {
        let mut shop = Shop::new(&[("a", Doing::Idle)]);
        shop.are(5, &[("a", Doing::Ended)]);
        shop.end(5, "a", false, &Ok(Saved::NotYet));
        assert_eq!(shop.next(Some("a")), due(65, "a"));
    }

    #[test]
    fn a_screen_that_was_left_open_is_looked_at_again_later() {
        let mut shop = Shop::new(&[("a", Doing::Idle)]);
        shop.end(5, "a", false, &Ok(Saved::Hidden));
        assert_eq!(shop.next(Some("a")), due(65, "a"));
        shop.are(70, &[("a", Doing::Ended)]);
        shop.end(70, "a", true, &Ok(Saved::Hidden));
        assert_eq!(shop.next(None), Some((130, "a".into(), true)));
    }

    #[test]
    fn a_failure_is_tried_again_after_a_minute() {
        let mut shop = Shop::new(&[("a", Doing::Idle), ("b", Doing::Idle)]);
        shop.are(5, &[("a", Doing::Ended), ("b", Doing::Idle)]);
        shop.fail(6, "a");
        assert_eq!(shop.next(Some("a")), due(66, "a"));
        assert_eq!(shop.next(None), Some((66, "a".into(), true)));
        shop.prints([100], "b");
        shop.fail(102, "b");
        shop.save(103, "a");
        assert_eq!(shop.next(Some("a")), due(162, "b"));
        shop.save(162, "b");
        assert_eq!(shop.next(Some("a")), None);
    }

    #[test]
    fn a_new_terminal_of_the_same_node_starts_afresh() {
        let mut shop = Shop::new(&[("a", Doing::Idle)]);
        let newer = Seen {
            doing: Doing::Idle,
            terminal: terminal("newer"),
        };
        let now = shop.at(9);
        shop.saves
            .follow([(&"a".to_owned(), &newer)].into_iter(), now);
        let (_, job) = shop.saves.next(None).unwrap();
        assert_eq!((job.terminal, job.hash), (terminal("newer"), None));
        assert_eq!(shop.saves.0.len(), 1);
    }

    #[test]
    fn at_the_end_everything_is_saved_and_the_new_things_first() {
        let mut shop = Shop::new(&[("a", Doing::Idle), ("b", Doing::Idle), ("c", RUNNING)]);
        shop.prints([5], "c");
        let nodes = |shown| -> Vec<_> {
            let jobs = shop.saves.all(shown).into_iter();
            jobs.map(|job| job.node).collect()
        };
        assert_eq!(nodes(None), ["c", "a", "b"]);
        assert_eq!(nodes(Some("b")), ["b", "c", "a"]);
    }
}
