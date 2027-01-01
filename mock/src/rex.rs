//! Plays Rex and the programs it runs. Programs are made up: they say what `script` gives them, and an
//! agent answers whatever is typed to it with a line of its own. Their terminals are noted in
//! `running.toml` and the files change through `store`, as with the real Rex, so the rules see the same.

use crate::script::{self, AttentionScriptStep, Line};
use app::{App, ConnectionNews, ConnectionRequest, ObservedActivity, ProgramActivity, tell};
use cipo_core::{
    Actor, Command, Edit, Effect, Kind, LocalRunningState, ProgramStatus, ProgramStatuses,
    RexTerminalAddress, store,
};
use slint::Timer;
use std::{
    cell::RefCell,
    collections::{BTreeMap, BTreeSet},
    path::{Path, PathBuf},
    rc::{Rc, Weak},
    time::Duration,
};

/// How long a program takes to start, and an agent to answer.
const STARTING: Duration = Duration::from_millis(700);
const THINKING: Duration = Duration::from_millis(2500);
/// How long after the window loses the keyboard a program asks for the user, in the demo of desktop notifications.
const ASKS_AFTER_THE_WINDOW_IS_LEFT: Duration = Duration::from_millis(2500);

/// Clones share it.
#[derive(Clone)]
pub struct Rex(Rc<RefCell<State>>);

struct State {
    project: PathBuf,
    programs: BTreeMap<String, Running>,
    /// Claude Code's conversations, one per agent that has started.
    sessions: BTreeSet<String>,
    next: u64,
    app: Weak<App>,
    /// The window shows this project now, so it hears what happens. The programs of another one keep running,
    /// as in Rex.
    connected: bool,
    /// What's running when the mock opens has been started, once.
    has_begun: bool,
    /// The steps of `script::attention_requests` that have played, as the window is left again and again.
    attention_requests_played: usize,
}

struct Running {
    terminal: RexTerminalAddress,
    doing: ProgramActivity,
    lines: Vec<Line>,
    typed: String,
}

impl Rex {
    pub fn new(project: &Path) -> Self {
        Self(Rc::new(RefCell::new(State {
            project: project.into(),
            programs: BTreeMap::new(),
            sessions: BTreeSet::new(),
            next: 1,
            app: Weak::new(),
            connected: false,
            has_begun: false,
            attention_requests_played: 0,
        })))
    }

    /// Connects as soon as the window has taken this project, which happens after it asks for a connection.
    pub fn connect_soon(&self) {
        let rex = self.clone();
        Timer::single_shot(Duration::ZERO, move || rex.connect());
    }

    /// Tells the window what runs. The first time, for the example, it starts what's running when the mock opens.
    fn connect(&self) {
        let Some(app) = app::current_app() else {
            return;
        };
        {
            let mut state = self.0.borrow_mut();
            state.app = Rc::downgrade(&app);
            state.connected = true;
        }
        self.tell(ConnectionNews::Online);
        let has_begun = std::mem::replace(&mut self.0.borrow_mut().has_begun, true);
        if has_begun {
            self.publish();
            return;
        }
        if self.0.borrow().project.file_name() == Path::new(crate::PROJECT).file_name() {
            for (id, doing) in script::running() {
                self.start(id, Some(doing));
            }
        }
    }

    /// The window has gone to another project.
    pub fn disconnect(&self) {
        let mut state = self.0.borrow_mut();
        state.connected = false;
        state.app = Weak::new();
    }

    /// Only the project that the window shows hears what its programs do.
    fn tell(&self, news: ConnectionNews) {
        if self.0.borrow().connected {
            tell(news);
        }
    }

    pub fn is_on(&self, id: &str) -> bool {
        let state = self.0.borrow();
        state
            .programs
            .get(id)
            .is_some_and(|p| p.doing != ProgramActivity::Ended)
    }

    /// What its terminal shows, and what's typed there.
    pub fn screen(&self, id: &str) -> Option<(Vec<Line>, String, ProgramActivity)> {
        let state = self.0.borrow();
        let running = state.programs.get(id)?;
        Some((
            running.lines.clone(),
            running.typed.clone(),
            running.doing.clone(),
        ))
    }

    pub fn typed(&self, id: &str, text: &str) {
        if let Some(running) = self.0.borrow_mut().programs.get_mut(id) {
            for ch in text.chars() {
                match ch {
                    '\u{8}' | '\u{7f}' => drop(running.typed.pop()),
                    ch if !ch.is_control() => running.typed.push(ch),
                    _ => {}
                }
            }
        }
    }

    /// Enter: an agent answers what's typed, and an ended program starts again.
    pub fn enter(&self, id: &str) {
        if !self.is_on(id) {
            self.start(id, None);
            return;
        }
        let Some(kind) = self.kind(id) else { return };
        let mut state = self.0.borrow_mut();
        let Some(running) = state.programs.get_mut(id) else {
            return;
        };
        let typed = std::mem::take(&mut running.typed);
        if kind != Kind::Agent || typed.trim().is_empty() {
            return;
        }
        running.lines.push(script::said(&typed));
        running.doing = ProgramActivity::Working("Thinking".into());
        let project = state.project.clone();
        drop(state);
        // Claude Code saves the conversation from its first prompt on.
        let _ = LocalRunningState::update(&project, |local| {
            if let Some(running) = local.nodes.get_mut(id) {
                running.unused = false;
            }
        });
        self.publish();
        let rex = self.clone();
        let id = id.to_owned();
        Timer::single_shot(THINKING, move || {
            rex.change(&id, |running| {
                running.lines.extend(script::answer(&typed));
                running.doing = ProgramActivity::Idle;
            });
        });
    }

    /// Starts a program. Without `doing`, it starts as a fresh one would, and an agent then waits.
    fn start(&self, id: &str, doing: Option<ProgramActivity>) {
        let Some(kind) = self.kind(id) else { return };
        let mut state = self.0.borrow_mut();
        let terminal = RexTerminalAddress {
            session: "mock".into(),
            block: format!("block-{}", state.next),
        };
        state.next += 1;
        let session = (kind == Kind::Agent).then(|| format!("mock-{id}"));
        state.sessions.extend(session.clone());
        let started = store::Started {
            terminal: terminal.clone(),
            claude_session: session,
            is_new: true,
        };
        let noted = store::note_started(&state.project, id, started, |local| {
            local.rex_server_id = "mock".into();
        });
        if noted.is_err() {
            return;
        }
        if kind == Kind::Agent {
            // Its Claude Code takes messages, and one running when the mock opens has said something.
            let socket = PathBuf::from(format!("/mock/{id}.sock"));
            let has_talked = doing.is_some();
            let _ = LocalRunningState::update(&state.project, |local| {
                if let Some(running) = local.nodes.get_mut(id) {
                    running.socket = Some(socket);
                    running.unused &= !has_talked;
                }
            });
        }
        let ended = doing == Some(ProgramActivity::Ended);
        let running = Running {
            terminal,
            doing: doing.clone().unwrap_or(ProgramActivity::Starting),
            lines: script::screen(id, kind, ended),
            typed: String::new(),
        };
        state.programs.insert(id.into(), running);
        drop(state);
        self.publish();
        if doing.is_none() {
            let rex = self.clone();
            let id = id.to_owned();
            Timer::single_shot(STARTING, move || {
                rex.change(&id, |running| {
                    running.doing = match kind {
                        Kind::Agent => ProgramActivity::Idle,
                        _ => ProgramActivity::Working(String::new()),
                    };
                });
            });
        }
    }

    fn kind(&self, id: &str) -> Option<Kind> {
        let project = cipo_core::Project::load(&self.0.borrow().project).ok()?;
        project.node(id).map(|node| node.kind)
    }

    /// The page lost the keyboard to another window, or another tab. A moment later, the next program in
    /// `script::attention_requests` asks for the user, as Claude Code does when it waits, so that the window has
    /// something to show a desktop notification for.
    pub fn window_left(&self) {
        let rex = self.clone();
        Timer::single_shot(ASKS_AFTER_THE_WINDOW_IS_LEFT, move || {
            rex.play_next_attention_request();
        });
    }

    fn play_next_attention_request(&self) {
        let next = {
            let mut state = self.0.borrow_mut();
            let next = script::attention_requests()
                .into_iter()
                .nth(state.attention_requests_played);
            state.attention_requests_played += usize::from(next.is_some());
            next
        };
        let Some(AttentionScriptStep {
            node,
            screen_lines,
            doing,
            request,
        }) = next
        else {
            return;
        };
        if !self.is_on(node) {
            return;
        }
        self.change(node, |running| {
            running.lines.extend(screen_lines);
            if let Some(doing) = doing {
                running.doing = doing;
            }
        });
        self.tell(ConnectionNews::ProgramAskedForAttention {
            node: node.into(),
            request,
        });
    }

    /// Changes a running program, and tells.
    fn change(&self, id: &str, change: impl FnOnce(&mut Running)) {
        let mut state = self.0.borrow_mut();
        let Some(running) = state.programs.get_mut(id) else {
            return;
        };
        change(running);
        drop(state);
        self.publish();
    }

    /// Tells the window what every program is doing, as Rex does after each change.
    fn publish(&self) {
        let state = self.0.borrow();
        let seen = state.programs.iter().map(|(id, running)| {
            let seen = ObservedActivity {
                doing: running.doing.clone(),
                terminal: running.terminal.clone(),
            };
            (id.clone(), seen)
        });
        self.tell(ConnectionNews::Doing(seen.collect()));
    }

    fn programs(&self, ids: &[String]) -> ProgramStatuses {
        let state = self.0.borrow();
        let running = ids.iter().filter_map(|id| state.programs.get(id));
        running
            .map(|running| {
                (
                    running.terminal.clone(),
                    ProgramStatus::from(&running.doing),
                )
            })
            .collect()
    }

    /// Ends a program, and forgets its terminal.
    fn close(&self, terminal: &RexTerminalAddress) {
        let mut state = self.0.borrow_mut();
        state
            .programs
            .retain(|_, running| running.terminal != *terminal);
        let project = state.project.clone();
        drop(state);
        let _ = LocalRunningState::update(&project, |local| {
            local.closing.retain(|closing| closing != terminal);
            let nodes = local.nodes.values_mut();
            let had = nodes.filter(|running| running.terminal.as_ref() == Some(terminal));
            had.for_each(|running| running.lose_program());
        });
        self.publish();
    }

    /// `tell` says whether a refusal is told, which it isn't for automatic sleep.
    fn sleep(&self, id: &str, tell: bool) {
        let programs = self.programs(&[id.into()]);
        let command = Command::Sleep { node: id.into() };
        self.carry_out(command, &Actor::User, &programs, tell);
    }

    /// An agent writes its recap a moment later.
    fn recap(&self, id: &str) {
        self.change(id, |running| {
            running
                .lines
                .push(script::said("Write a recap of where you are."));
            running.doing = ProgramActivity::Working("Writing a recap".into());
        });
        let rex = self.clone();
        let id = id.to_owned();
        Timer::single_shot(THINKING, move || {
            let project = cipo_core::Project::load(&rex.0.borrow().project);
            let Some(node) = project.ok().and_then(|p| p.node(&id).cloned()) else {
                return;
            };
            let edit = Edit {
                node: id.clone(),
                seen: node.version(),
                title: None,
                text: Some(script::recap(&node.title)),
                dir: None,
            };
            let programs = rex.programs(std::slice::from_ref(&id));
            rex.carry_out(
                Command::Edit(edit),
                &Actor::Agent(id.clone()),
                &programs,
                true,
            );
            rex.change(&id, |running| {
                running.lines.push(script::recapped());
                running.doing = ProgramActivity::Idle;
            });
        });
    }

    /// Changes the files, closes what the change says, and has the window read them again.
    fn carry_out(
        &self,
        command: Command,
        actor: &Actor,
        programs: &ProgramStatuses,
        refusals: bool,
    ) {
        let project = self.0.borrow().project.clone();
        match store::change(&project, command, actor, programs) {
            Ok(Ok(done)) => {
                for Effect::Close(terminal) in &done.effects {
                    self.close(terminal);
                }
            }
            Ok(Err(refusal)) if refusals => self.tell(ConnectionNews::Refused(refusal.to_string())),
            Ok(Err(_)) => {}
            Err(error) => self.tell(ConnectionNews::Refused(format!("{error:#}"))),
        }
        let app = self.0.borrow().app.upgrade();
        if let Some(app) = app {
            app.reload();
        }
    }
}

impl app::Rex for Rex {
    fn ask(&self, ask: ConnectionRequest) {
        match ask {
            ConnectionRequest::Start(id) => self.start(&id, None),
            ConnectionRequest::Sleep(id) => self.sleep(&id, true),
            ConnectionRequest::Doze(id) => self.sleep(&id, false),
            ConnectionRequest::Close(terminal) => self.close(&terminal),
            ConnectionRequest::LookFirst { command, nodes } => {
                let programs = self.programs(&nodes);
                self.tell(ConnectionNews::Looked { command, programs });
            }
            ConnectionRequest::Recap(id) => self.recap(&id),
            ConnectionRequest::Leave
            | ConnectionRequest::Resize(_)
            | ConnectionRequest::Input(_)
            | ConnectionRequest::LookAtNew => {}
        }
    }

    fn transcript_ids(&self) -> BTreeSet<String> {
        self.0.borrow().sessions.clone()
    }

    /// Only the folder: there's no git in the browser.
    fn worktree(&self, project: &Path, _dir: &Path, id: &str) -> anyhow::Result<String> {
        let relative = format!(".cipo/.local/worktrees/{id}");
        #[cfg(not(unix))]
        cipo_core::memory::create_dir_all(project.join(&relative))?;
        #[cfg(unix)]
        std::fs::create_dir_all(project.join(&relative))?;
        Ok(relative)
    }
}
