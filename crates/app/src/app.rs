use crate::{
    Config,
    model::Model,
    programs::{self, News},
    terminal::{Pane, Unreadable},
    ui::AppWindow,
    update::{Effect, Message, update},
    view::view,
    window::Window,
};
use anyhow::Result;
use slint::{ComponentHandle, Timer};
use std::{
    cell::RefCell,
    rc::{Rc, Weak},
    time::Duration,
};
use teia_core::{NewNode, Project};
use term::Event;

/// How long a terminal that can't be read is left alone.
const RETRY: Duration = Duration::from_secs(1);

thread_local! {
    /// Other threads can only reach the app through the event loop, which passes nothing along.
    static CURRENT: RefCell<Weak<App>> = const { RefCell::new(Weak::new()) };
}

/// Runs something with the app, on the window's own thread.
pub fn post(run: impl FnOnce(&App) + Send + 'static) {
    // Fails only when the window is gone, and the app with it.
    let _ = slint::invoke_from_event_loop(move || {
        if let Some(app) = CURRENT.with(|current| current.borrow().upgrade()) {
            run(&app);
        }
    });
}

pub struct App {
    config: Config,
    model: RefCell<Model>,
    window: Window,
    pane: Pane,
}

impl App {
    /// Builds the window without showing it.
    pub fn new(config: Config) -> Result<Rc<Self>> {
        let model = Model::new(Project::load(&config.project)?);
        let window = Window::new(&model.project.name())?;
        let ask = programs::start(config.clone(), window.terminal_theme(), |news: News| {
            post(|app| app.send(Message::News(news)));
        });
        let pane = Pane::new(window.ui.as_weak(), ask, |event| {
            post(|app| app.terminal_event(event));
        });
        let app = Rc::new(Self {
            config,
            model: RefCell::new(model),
            window,
            pane,
        });
        CURRENT.with(|current| *current.borrow_mut() = Rc::downgrade(&app));
        app.listen();
        app.show();
        Ok(app)
    }

    pub fn window(&self) -> &AppWindow {
        &self.window.ui
    }

    /// The one way to change something.
    pub fn send(&self, message: Message) {
        let effect = update(&mut self.model.borrow_mut(), message);
        self.show();
        match effect {
            Some(Effect::Reveal) => self.window.reveal_selected(),
            Some(Effect::Create(node)) => self.create(node),
            None => {}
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

    /// Reads the project's files again.
    pub fn reload(&self) {
        self.send(Message::Loaded(self.load()));
    }

    fn show(&self) {
        let shown = view(&self.model.borrow());
        self.pane.follow(shown.focus.as_ref());
        self.window.show(shown);
    }

    fn load(&self) -> Result<Project, String> {
        Project::load(&self.config.project).map_err(|error| format!("{error:#}"))
    }

    fn create(&self, node: NewNode) {
        let created = Project::create(&self.config.project, node)
            .map_err(|error| format!("{error:#}"))
            .and_then(|id| Ok((id, self.load()?)));
        self.send(Message::Created(created));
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
        self.window.on_terminal(move |run| {
            if let Some(app) = app.upgrade() {
                run(&app.pane);
            }
        });
    }
}
