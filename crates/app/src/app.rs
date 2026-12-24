use crate::{
    Config,
    model::{Closing, Model},
    programs::{self, Ask, News},
    terminal::{Pane, Unreadable},
    typing::Save,
    ui::AppWindow,
    update::{Effect, Failed, Message, update},
    view::view,
    window::Window,
};
use anyhow::Result;
use slint::{CloseRequestResponse, ComponentHandle, Timer, TimerMode};
use std::{
    cell::{Cell, RefCell},
    rc::{Rc, Weak},
    sync::mpsc,
    thread,
    time::Duration,
};
use teia_core::{Actor, Command, Done, Local, Refusal, store};
use term::Event;
use tokio::sync::mpsc::UnboundedSender;

/// How long a terminal that can't be read is left alone.
const RETRY: Duration = Duration::from_secs(1);

/// How long typed text may be only in the window. Each save is written through to the disk, so it isn't
/// done with every key.
const SAVE_AFTER: Duration = Duration::from_secs(2);

/// When to try again after a save has failed.
const SAVE_AGAIN_AFTER: Duration = Duration::from_secs(10);

/// How long the tree marks a new edge.
const SETTLE_AFTER: Duration = Duration::from_millis(2500);

/// How often to look whether a summary is still being written. Its writer can be stopped without a word.
const LOOK_AGAIN_AFTER: Duration = Duration::from_secs(3);

/// How long a closed window waits for the output of terminals to be saved.
const LAST_SAVE: Duration = Duration::from_millis(3500);

/// How long a toast stays.
const HIDE_AFTER: Duration = Duration::from_secs(8);

thread_local! {
    /// Other threads can only reach the app through the event loop, which passes nothing along.
    static CURRENT: RefCell<Weak<App>> = const { RefCell::new(Weak::new()) };
}

/// Runs something with the app, on the window's own thread.
pub fn post(run: impl FnOnce(&App) + Send + 'static) {
    // Fails only when the window is gone, and the app with it.
    let _ = slint::invoke_from_event_loop(move || with_current(run));
}

fn with_current(run: impl FnOnce(&App)) {
    if let Some(app) = CURRENT.with(|current| current.borrow().upgrade()) {
        run(&app);
    }
}

pub struct App {
    config: Config,
    model: RefCell<Model>,
    window: Window,
    pane: Pane,
    /// For the thread that talks to Rex.
    ask: UnboundedSender<Ask>,
    /// Whether the summaries that were owed when the window opened are taken care of.
    has_caught_up: Cell<bool>,
    /// Runs while there's typed text to save.
    save: Timer,
    /// Runs while there's a toast that goes by itself.
    hide: Timer,
    /// Runs while a new edge is marked.
    settle: Timer,
    /// Runs while a summary is being written.
    look: Timer,
}

impl App {
    /// Builds the window without showing it.
    pub fn new(config: Config) -> Result<Rc<Self>> {
        let model = Model::new(store::load(&config.project)?);
        let window = Window::new(&model.project.name())?;
        let ask = programs::start(config.clone(), window.terminal_theme(), |news: News| {
            post(|app| app.hear(news));
        });
        let project = config.project.clone();
        thread::spawn(move || {
            if let Err(error) = store::tidy_outputs(&project) {
                let problem =
                    format!("The output of deleted terminals can't be removed: {error:#}");
                post(|app| app.hear(News::Refused(problem)));
            }
        });
        let pane = Pane::new(&window, ask.clone(), config.project.clone(), |event| {
            post(|app| app.terminal_event(event));
        });
        let app = Rc::new(Self {
            config,
            model: RefCell::new(model),
            window,
            pane,
            ask,
            has_caught_up: Cell::new(false),
            save: Timer::default(),
            hide: Timer::default(),
            settle: Timer::default(),
            look: Timer::default(),
        });
        CURRENT.with(|current| *current.borrow_mut() = Rc::downgrade(&app));
        app.listen();
        app.show();
        Ok(app)
    }

    pub fn window(&self) -> &AppWindow {
        &self.window.ui
    }

    /// Once the window is closed: saves what the terminals have printed, as far as there's time.
    pub fn save_output(&self) {
        let (done, wait) = mpsc::channel();
        let _ = self.ask.send(Ask::SaveAll(done));
        let _ = wait.recv_timeout(LAST_SAVE);
    }

    /// The one way to change something.
    pub fn send(&self, message: Message) {
        if message.ends_typing() && self.model.borrow().typing.is_active() {
            self.take(Message::StopTyping);
        }
        if message.needs_transcripts() {
            self.look_for_transcripts();
        }
        self.take(message);
    }

    fn look_for_transcripts(&self) {
        let transcripts = claude::transcripts(&self.config.claude_folder);
        self.take(Message::Transcripts(transcripts));
    }

    /// What Rex tells often goes with a change to `.local/`, which can be noticed later.
    fn hear(&self, news: News) {
        let is_doing = matches!(news, News::Doing(_));
        if is_doing {
            self.reload_local();
        }
        self.send(Message::News(news));
        if is_doing && !self.has_caught_up.replace(true) {
            self.catch_up();
        }
    }

    /// Has the summaries written that are still owed. Only once, because each costs something and can fail
    /// again.
    fn catch_up(&self) {
        let owed = self.model.borrow().owed();
        if owed.is_empty() {
            return;
        }
        let config = self.config.clone();
        let after_each = || {
            post(|app| {
                app.reload();
                app.look_later();
            })
        };
        thread::spawn(move || programs::write_owed(&config, owed, after_each));
        self.look_later();
    }

    fn take(&self, message: Message) {
        let effects = update(&mut self.model.borrow_mut(), message);
        self.show();
        effects.into_iter().for_each(|effect| self.run(effect));
    }

    fn run(&self, effect: Effect) {
        match effect {
            Effect::Reveal => self.window.reveal_selected(),
            Effect::RevealRow => self.window.reveal_row(),
            Effect::HandToRestored => self.window.teia().invoke_hand_to_restored(),
            Effect::Apply(command) => {
                let applied = self.apply(command);
                self.send(Message::Applied(applied));
            }
            Effect::Undo(change) => {
                let undone = self.finish(store::undo(&self.config.project, &change, &Actor::User));
                self.send(Message::Undone(change, undone));
            }
            Effect::HideNoticeSoon => {
                self.hide.start(TimerMode::SingleShot, HIDE_AFTER, || {
                    with_current(|app| app.send(Message::HideNotice));
                });
            }
            Effect::SettleSoon => {
                self.settle.start(TimerMode::SingleShot, SETTLE_AFTER, || {
                    with_current(|app| app.send(Message::Settled));
                });
            }
            Effect::ShowMatch(node) => self.window.show_match(&node),
            Effect::GoBack => self.window.go_back(),
            Effect::StayAt(node) => self.window.stay_at(node.as_deref()),
            Effect::FocusField(field) => self.window.focus_field(field),
            Effect::FocusKind(row) => self.window.focus_kind(&row),
            Effect::ShowRow(row) => self.window.show_row(&row),
            Effect::ShowEdge(row) => self.window.show_edge(&row),
            Effect::GoOn { gone, next } => self.window.go_on(&gone, next.as_deref()),
            Effect::Save(save) => {
                let saved = self.apply(match &save {
                    Save::Edit(edit) => Command::Edit(edit.clone()),
                    Save::New { note, .. } => Command::Create(note.clone()),
                    Save::Kind(name) => Command::EditKind {
                        kind: name.link.kind.clone(),
                        name: Some(name.name.clone()),
                        line: None,
                    },
                });
                self.send(Message::Saved(save, saved));
            }
            Effect::SaveSoon => {
                if self.save.interval() != SAVE_AFTER {
                    self.save.stop();
                }
                self.save_in(SAVE_AFTER);
            }
            Effect::SaveLater => self.save_in(SAVE_AGAIN_AFTER),
            Effect::Close(terminal) => {
                // Fails only once the thread has stopped. The terminal is noted in `running.toml`, so
                // the next one closes it.
                let _ = self.ask.send(Ask::Close(terminal));
            }
            Effect::Start(node) => drop(self.ask.send(Ask::Start(node))),
            Effect::Sleep(node) => drop(self.ask.send(Ask::Sleep(node))),
            Effect::SaveFirst(node) => drop(self.ask.send(Ask::SaveFirst(node))),
        }
    }

    /// Leaves a save that's planned already as it is.
    fn save_in(&self, time: Duration) {
        if !self.save.running() {
            self.save.start(TimerMode::SingleShot, time, || {
                with_current(|app| app.send(Message::Save));
            });
        }
    }

    fn terminal_event(&self, event: Event) {
        let Some(unreadable) = self.pane.event(event) else {
            return;
        };
        let Unreadable {
            node,
            reason,
            number,
        } = unreadable;
        self.send(Message::Unreadable { node, reason });
        Timer::single_shot(RETRY, move || post(move |app| app.pane.retry(number)));
    }

    /// Reads again what only this computer knows.
    pub fn reload_local(&self) {
        if let Ok(local) = Local::load(&self.config.project) {
            self.look_for_transcripts();
            self.send(Message::Local(local));
        }
    }

    /// Reads the project's files again.
    pub fn reload(&self) {
        self.look_for_transcripts();
        let loaded = store::load(&self.config.project);
        self.send(Message::Loaded(
            loaded.map_err(|error| format!("{error:#}")),
        ));
    }

    fn show(&self) {
        let shown = view(&self.model.borrow());
        self.pane.follow(shown.focus.as_ref());
        self.window.show(shown);
        self.look_again();
    }

    fn look_again(&self) {
        if self.model.borrow().is_any_summarised() {
            self.look_later();
        }
    }

    /// A writer notes by itself that it has begun, so the window has to look for that too.
    fn look_later(&self) {
        if !self.look.running() {
            self.look
                .start(TimerMode::SingleShot, LOOK_AGAIN_AFTER, || {
                    with_current(Self::reload);
                });
        }
    }

    fn apply(&self, command: Command) -> Result<Done, Failed> {
        let programs = self.model.borrow().known_programs();
        let project = &self.config.project;
        self.finish(store::change(project, command, &Actor::User, &programs))
    }

    fn finish(&self, done: Result<Result<Done, Refusal>>) -> Result<Done, Failed> {
        if let Ok(Err(_)) = done {
            // The rules saw newer files than the user does.
            self.reload();
        }
        done.map_err(|error| Failed::Broken(format!("{error:#}")))?
            .map_err(Failed::Refused)
    }

    /// Not while something typed would be lost without the user knowing.
    fn close(&self) -> CloseRequestResponse {
        self.send(Message::Closing);
        match self.model.borrow().closing {
            Closing::Yes => CloseRequestResponse::HideWindow,
            _ => CloseRequestResponse::KeepWindowShown,
        }
    }

    /// The window belongs to the app, so its callbacks hold the app weakly.
    fn listen(self: &Rc<Self>) {
        let app = Rc::downgrade(self);
        self.window.on_message(move |message| {
            if let Some(app) = app.upgrade() {
                app.send(message);
            }
        });
        let app = Rc::downgrade(self);
        self.window().window().on_close_requested(move || {
            let app = app.upgrade();
            app.map_or(CloseRequestResponse::HideWindow, |app| app.close())
        });
        let app = Rc::downgrade(self);
        self.window.on_terminal(move |run| {
            if let Some(app) = app.upgrade() {
                run(&app.pane);
            }
        });
    }
}
