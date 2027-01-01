#[cfg(feature = "native")]
use crate::{
    Config, programs, terminal::Pane, terminal::Unreadable, watch::watch, window::terminal_theme,
};
use crate::{
    backend::Rex, backend::Screen, desktop_notifications::DesktopNotifier,
    desktop_notifications::NoDesktopNotifications, editing::Save, keybinds::KeybindsForWindow,
    model::Closing, model::Model, programs::ConnectionNews, programs::ConnectionRequest,
    ui::AppWindow, update::Effect, update::Failed, update::Message, update::update, view::view,
    window::Window,
};
use anyhow::Result;
use cipo_core::{
    Actor, AppliedChange, Command, Edit, LocalRunningState, ProgramStatuses,
    ProjectsOnThisComputer, Refusal, store,
};
#[cfg(feature = "native")]
use notify::RecursiveMode;
use slint::{CloseRequestResponse, ComponentHandle, Timer, TimerMode};
#[cfg(feature = "native")]
use std::any::Any;
#[cfg(feature = "native")]
use std::collections::BTreeSet;
use std::{
    cell::RefCell,
    mem,
    path::{Path, PathBuf},
    rc::{Rc, Weak},
    time::Duration,
};
#[cfg(feature = "native")]
use terminal_renderer::Event;
#[cfg(feature = "native")]
use tokio::sync::mpsc::UnboundedSender;

/// How long a terminal that can't be read is left alone.
#[cfg(feature = "native")]
const RETRY: Duration = Duration::from_secs(1);

/// How long typed text may be only in the window. Each save is written through to the disk, so it isn't
/// done with every key.
const SAVE_AFTER: Duration = Duration::from_secs(2);

/// When to try again after a save has failed.
const SAVE_AGAIN_AFTER: Duration = Duration::from_secs(10);

/// How long the tree marks a new edge.
const SETTLE_AFTER: Duration = Duration::from_millis(2500);

/// How long a mistake in a file has to be there before it's told. Editors can take a moment to save one.
const FILES_SETTLE_AFTER: Duration = Duration::from_secs(1);

/// How long a toast stays.
const HIDE_AFTER: Duration = Duration::from_secs(8);

thread_local! {
    /// Other threads can only reach the app through the event loop, which passes nothing along.
    static CURRENT: RefCell<Weak<App>> = const { RefCell::new(Weak::new()) };
}

/// Runs something with the app, on the window's own thread.
fn post(run: impl FnOnce(&App) + Send + 'static) {
    // Fails only when the window is gone, and the app with it.
    let _ = slint::invoke_from_event_loop(move || with_current(run));
}

fn with_current(run: impl FnOnce(&App)) {
    if let Some(app) = current_app() {
        run(&app);
    }
}

/// The app of this thread's window, while there is one. A stand-in for Rex uses it to tell about changed files.
pub fn current_app() -> Option<Rc<App>> {
    CURRENT.with(|current| current.borrow().upgrade())
}

/// Passes on what Rex's side has to tell, from any thread.
pub fn tell(news: ConnectionNews) {
    post(|app| app.hear(news));
}

/// What the window is connected to: Rex and the terminal in Focus, real or a stand-in.
pub struct Outside {
    pub rex: Box<dyn Rex>,
    pub screen: Rc<dyn Screen>,
    /// The same as `screen`, for what only the real one does.
    #[cfg(feature = "native")]
    pub(crate) pane: Option<Rc<Pane>>,
}

/// Connects the window to Rex and the terminal, for the project in this folder. Opening another project in the
/// window connects it anew.
type Connect = Box<dyn Fn(&AppWindow, &Path) -> Outside>;

pub struct App {
    /// The project open in the window. Another one can take its place.
    project: RefCell<PathBuf>,
    model: RefCell<Model>,
    window: Window,
    connect: Connect,
    rex: RefCell<Box<dyn Rex>>,
    screen: RefCell<Rc<dyn Screen>>,
    #[cfg(feature = "native")]
    pane: RefCell<Option<Rc<Pane>>>,
    /// Where this computer's list of projects is kept, once the window has been told.
    projects_on_this_computer_file: RefCell<Option<PathBuf>>,
    /// The watch on the files of the project that's open, for as long as it is.
    #[cfg(feature = "native")]
    watching: RefCell<Option<Box<dyn Any>>>,
    /// Runs while there's typed text to save.
    save: Timer,
    /// Runs while there's a toast that goes by itself.
    hide: Timer,
    /// Runs while a new edge is marked.
    settle: Timer,
    /// Runs while a file may be only half saved.
    files_settle: Timer,
    /// Once a minute, for automatic sleep.
    minute: Timer,
    /// Shows desktop notifications about this window's nodes. Nothing shows until a real one or a stand-in is
    /// given.
    desktop_notifier: RefCell<Rc<dyn DesktopNotifier>>,
    /// The watch on a map's files, once its first node has made them. See `watch`.
    #[cfg(feature = "native")]
    files_of_the_map_that_started: RefCell<Option<Box<dyn Any>>>,
}

/// The real Rex, through the thread that talks to it.
#[cfg(feature = "native")]
struct Real {
    ask: UnboundedSender<ConnectionRequest>,
    harness: harness_client::Harness,
    /// Where the harness keeps its transcripts.
    harness_folder: PathBuf,
}

#[cfg(feature = "native")]
impl Rex for Real {
    fn ask(&self, ask: ConnectionRequest) {
        // Fails only once the thread has stopped.
        let _ = self.ask.send(ask);
    }

    fn transcript_ids(&self) -> BTreeSet<String> {
        self.harness.transcript_ids(&self.harness_folder)
    }

    fn worktree(&self, project: &Path, dir: &Path, id: &str) -> Result<String> {
        programs::worktree::make(project, dir, id)
    }
}

impl App {
    /// Builds the window without showing it, connected to Rex.
    #[cfg(feature = "native")]
    pub fn new(config: Config) -> Result<Rc<Self>> {
        let config_file =
            cipo_keybinds::config_from_config_file(config.keybinds_config_file.as_deref());
        let keybinds = KeybindsForWindow::from_config_file(&config_file);
        let keybinds_for_terminal = keybinds.clone();
        let app = Self::with_keybinds(&config.project.clone(), keybinds, move |ui, project| {
            let config = config.for_project(project);
            let keybinds_for_terminal = keybinds_for_terminal.clone();
            let ask = programs::start(config.clone(), terminal_theme(ui), tell);
            let pane = Rc::new(Pane::new(
                ui.as_weak(),
                ask.clone(),
                keybinds_for_terminal,
                |event| {
                    post(|app| app.terminal_event(event));
                },
            ));
            let (harness, harness_folder) = (config.harness, config.harness_folder);
            Outside {
                rex: Box::new(Real {
                    ask,
                    harness,
                    harness_folder,
                }),
                screen: pane.clone(),
                pane: Some(pane),
            }
        })?;
        app.model.borrow_mut().desktop_notifications.settings =
            config_file.config.desktop_notifications;
        Ok(app)
    }

    /// Shows desktop notifications on this computer's desktop, over D-Bus, unless `config.lua` turns them off. Only
    /// the real program does: a test's window has no desktop.
    #[cfg(feature = "native")]
    pub fn show_desktop_notifications_on_this_desktop(&self) {
        let settings = self.model.borrow().desktop_notifications.settings;
        if !settings.show_desktop_notifications {
            return;
        }
        let notifier = crate::desktop_notifications::FreedesktopNotifications::start(|news| {
            post(move |app| app.hear_from_notification_server(news));
        });
        *self.desktop_notifier.borrow_mut() = Rc::new(notifier);
    }

    /// Shows desktop notifications through this, with these settings, as a stand-in for a desktop does.
    pub fn show_desktop_notifications_with(
        &self,
        notifier: Rc<dyn DesktopNotifier>,
        settings: cipo_keybinds::DesktopNotificationSettings,
    ) {
        self.model.borrow_mut().desktop_notifications.settings = settings;
        *self.desktop_notifier.borrow_mut() = notifier;
    }

    #[cfg(feature = "native")]
    fn hear_from_notification_server(
        &self,
        news: crate::desktop_notifications::NewsFromNotificationServer,
    ) {
        use crate::desktop_notifications::NewsFromNotificationServer as News;
        self.send(match news {
            News::Clicked { node } => Message::DesktopNotificationClicked(node),
            News::Closed { node } => Message::DesktopNotificationClosed(node),
            News::CantBeShown { reason } => Message::DesktopNotificationsCantBeShown(reason),
        });
    }

    /// Builds the window without showing it, connected to what `connect` gives, with the default keys.
    pub fn with(
        project: &Path,
        connect: impl Fn(&AppWindow, &Path) -> Outside + 'static,
    ) -> Result<Rc<Self>> {
        Self::with_keybinds(project, KeybindsForWindow::default(), connect)
    }

    /// The same, with these keys.
    pub fn with_keybinds(
        project: &Path,
        keybinds: KeybindsForWindow,
        connect: impl Fn(&AppWindow, &Path) -> Outside + 'static,
    ) -> Result<Rc<Self>> {
        let mut model = Model::new(store::load(project)?);
        model.problems.keybinds_config = keybinds.config_mistake.clone();
        let window = Window::new(&model.project.name(), &keybinds)?;
        let outside = connect(&window.ui, project);
        let app = Rc::new(Self {
            project: RefCell::new(project.to_owned()),
            model: RefCell::new(model),
            window,
            connect: Box::new(connect),
            rex: RefCell::new(outside.rex),
            screen: RefCell::new(outside.screen),
            #[cfg(feature = "native")]
            pane: RefCell::new(outside.pane),
            projects_on_this_computer_file: RefCell::default(),
            #[cfg(feature = "native")]
            watching: RefCell::default(),
            save: Timer::default(),
            hide: Timer::default(),
            settle: Timer::default(),
            files_settle: Timer::default(),
            #[cfg(feature = "native")]
            files_of_the_map_that_started: RefCell::default(),
            minute: Timer::default(),
            desktop_notifier: RefCell::new(Rc::new(NoDesktopNotifications)),
        });
        app.minute
            .start(TimerMode::Repeated, Duration::from_secs(60), || {
                with_current(|app| app.send(Message::Minute(cipo_core::clock::seconds())));
            });
        CURRENT.with(|current| *current.borrow_mut() = Rc::downgrade(&app));
        app.listen();
        app.show();
        Ok(app)
    }

    pub fn window(&self) -> &AppWindow {
        &self.window.ui
    }

    /// Follows what other programs do to the project's files, for as long as the answer is kept. A map without
    /// its first node has no files yet, so its folder is watched until they appear.
    #[cfg(feature = "native")]
    pub fn watch(&self) -> Result<Box<dyn Any>> {
        if cipo_core::map_has_started(&self.project()) {
            return self.watch_the_map_files();
        }
        let project = self.project();
        let has_started = move |_: &Path| cipo_core::map_has_started(&project);
        let watcher = watch(
            &self.project(),
            RecursiveMode::NonRecursive,
            has_started,
            || post(Self::follow_the_map_that_started),
        )?;
        Ok(Box::new(watcher))
    }

    /// Watches the project's files for as long as the window has it, and the next project's once another one opens
    /// in its place.
    #[cfg(feature = "native")]
    pub fn keep_watching(&self) -> Result<()> {
        let watching = self.watch()?;
        *self.watching.borrow_mut() = Some(watching);
        Ok(())
    }

    /// Its first node has made the map's files, which are followed from now on like any other map's. It's one of
    /// this computer's projects now.
    #[cfg(feature = "native")]
    fn follow_the_map_that_started(&self) {
        let mut watching = self.files_of_the_map_that_started.borrow_mut();
        if watching.is_none() {
            *watching = self.watch_the_map_files().ok();
        }
        drop(watching);
        self.note_project_open_here();
        self.read_projects_on_this_computer();
    }

    /// Keeps this computer's list of projects in this file, and gives every project in it a section of the sidebar.
    /// Without it, the window lists only its own project, and writes nothing outside it.
    pub fn remember_projects_in(&self, file: PathBuf) {
        *self.projects_on_this_computer_file.borrow_mut() = Some(file);
        self.note_project_open_here();
        self.read_projects_on_this_computer();
    }

    /// A project is listed once its map has a node, so that a folder opened by mistake leaves nothing behind.
    fn note_project_open_here(&self) {
        let folder = self.model.borrow().project.folder.clone();
        if cipo_core::folder_has_map(&folder) {
            self.change_projects_on_this_computer(|known| known.with_opened_project(&folder));
        }
    }

    /// Writes the change into the list, if the window keeps one. A list that can't be written is told, and the
    /// window goes on as it was.
    fn change_projects_on_this_computer(
        &self,
        change: impl FnOnce(ProjectsOnThisComputer) -> ProjectsOnThisComputer,
    ) {
        let Some(file) = self.projects_on_this_computer_file.borrow().clone() else {
            return;
        };
        if let Err(error) = cipo_core::update_projects_on_this_computer(&file, change) {
            let why = format!("This computer's list of projects wasn't saved: {error:#}");
            self.send(Message::News(ConnectionNews::Refused(why)));
        }
    }

    /// Reads the list again, looks through the scanned folder for maps, and reads each project whose section is open,
    /// so that the sidebar shows what the files say now.
    fn read_projects_on_this_computer(&self) {
        let Some(file) = self.projects_on_this_computer_file.borrow().clone() else {
            return;
        };
        let known = cipo_core::read_projects_on_this_computer(&file).unwrap_or_else(|error| {
            let why = format!("This computer's list of projects can't be read: {error:#}");
            self.send(Message::News(ConnectionNews::Refused(why)));
            ProjectsOnThisComputer::default()
        });
        let maps_in_scanned_folder = match &known.folder_scanned_for_maps {
            Some(folder) => {
                cipo_core::find_maps_inside(folder).map_err(|error| format!("{error:#}"))
            }
            None => Ok(vec![]),
        };
        self.send(Message::ProjectsOnThisComputerRead {
            known,
            maps_in_scanned_folder,
        });
        let open_sections = self
            .model
            .borrow()
            .projects_in_sidebar
            .folders_of_open_sections();
        open_sections
            .into_iter()
            .for_each(|folder| self.read_other_project(folder));
    }

    fn read_other_project(&self, folder: PathBuf) {
        let read = store::load(&folder).map_err(|error| format!("{error:#}"));
        self.send(Message::OtherProjectRead { folder, read });
    }

    /// Opens another project in this window, in place of the one that's open. Its programs and those of the one
    /// left behind keep running in Rex, as when a window closes. Only the window's own state goes: what's selected,
    /// what's collapsed and the search.
    fn switch_to_project(&self, folder: &Path, node: Option<String>) {
        let loaded = match store::load(folder) {
            Ok(loaded) => loaded,
            Err(error) => {
                let why = format!("{} can't be opened: {error:#}", folder.display());
                self.send(Message::News(ConnectionNews::Refused(why)));
                return;
            }
        };
        [&self.save, &self.hide, &self.settle, &self.files_settle]
            .into_iter()
            .for_each(Timer::stop);
        self.screen.borrow().follow(None);
        let next = loaded.project.folder.clone();
        let carried = mem::take(&mut self.model.borrow_mut().projects_in_sidebar);
        // Those of the project left behind would open nothing when clicked.
        self.desktop_notifier.borrow().withdraw_all();
        let desktop_notifications = self
            .model
            .borrow()
            .desktop_notifications
            .carried_to_next_project();
        let mut model = Model::new(loaded);
        model.projects_in_sidebar = carried.carried_to_next_project(&next);
        model.desktop_notifications = desktop_notifications;
        let name = model.project.name();
        *self.model.borrow_mut() = model;
        *self.project.borrow_mut() = next.clone();
        self.connect_to(&next);
        self.window.name_after_project(&name);
        self.note_project_open_here();
        self.read_projects_on_this_computer();
        self.reload_local();
        match node {
            Some(node) => {
                self.send(Message::Select(node));
                self.run(Effect::HandToRestored);
            }
            None => self.show(),
        }
        // The section of the project open now, which can be far below the one that was clicked.
        self.window.reveal_row_of_project_open_here();
    }

    /// The connection for the project left behind ends as it's dropped. That closes no program.
    fn connect_to(&self, project: &Path) {
        let outside = (self.connect)(&self.window.ui, project);
        *self.rex.borrow_mut() = outside.rex;
        *self.screen.borrow_mut() = outside.screen;
        #[cfg(feature = "native")]
        {
            *self.pane.borrow_mut() = outside.pane;
            *self.files_of_the_map_that_started.borrow_mut() = None;
            if self.watching.borrow().is_some() {
                let watching = self.watch().ok();
                *self.watching.borrow_mut() = watching;
            }
        }
    }

    /// The folder for maps, as typed in the settings. `~` is the home folder, and nothing is no folder.
    fn save_folder_scanned_for_maps(&self, typed: &str) {
        let folder = (!typed.is_empty()).then(|| folder_from_typed(typed));
        self.change_projects_on_this_computer(|known| known.with_folder_scanned_for_maps(folder));
        self.read_projects_on_this_computer();
    }

    #[cfg(feature = "native")]
    fn watch_the_map_files(&self) -> Result<Box<dyn Any>> {
        let local = LocalRunningState::folder(&self.project())?;
        // With what's in it: git can add the folder of the archive, or make one anew.
        let shared = local.parent().unwrap_or(&local).to_owned();
        let is_shared = {
            let local = local.clone();
            move |file: &Path| !file.starts_with(&local)
        };
        let is_running = |file: &Path| file.ends_with(LocalRunningState::FILE);
        let (all, only) = (RecursiveMode::Recursive, RecursiveMode::NonRecursive);
        Ok(Box::new((
            watch(&shared, all, is_shared, || post(Self::reload))?,
            watch(&local, only, is_running, || post(Self::follow_local))?,
        )))
    }

    /// An agent that another program has started is only noted there after Rex has told about it.
    #[cfg(feature = "native")]
    fn follow_local(&self) {
        self.reload_local();
        self.rex.borrow().ask(ConnectionRequest::LookAtNew);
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
        let transcripts = self.rex.borrow().transcript_ids();
        self.take(Message::Transcripts(transcripts));
    }

    /// What Rex tells often goes with a change to `.local/`, which can be noticed later.
    fn hear(&self, news: ConnectionNews) {
        if matches!(news, ConnectionNews::Doing(_)) {
            self.reload_local();
        }
        self.send(Message::News(news));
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
            Effect::HandToRestored => self.window.cipo().invoke_hand_to_restored(),
            Effect::Apply(command) => {
                let applied = self.apply(command);
                self.send(Message::Applied(applied));
            }
            Effect::SavePlaces => {
                let places = self.model.borrow().local.places.clone();
                let saved =
                    LocalRunningState::update(&self.project(), |local| local.places = places);
                if let Ok(local) = saved {
                    self.send(Message::Local(local));
                }
            }
            Effect::SaveColorTheme => {
                let color_theme = self.model.borrow().local.color_theme;
                if let Ok(local) = LocalRunningState::update(&self.project(), |local| {
                    local.color_theme = color_theme
                }) {
                    self.send(Message::Local(local));
                }
            }
            Effect::SavePins => {
                let pins = self.model.borrow().local.pins.clone();
                if let Ok(local) =
                    LocalRunningState::update(&self.project(), |local| local.pins = pins)
                {
                    self.send(Message::Local(local));
                }
            }
            Effect::SaveSettings(chosen) => match store::save_settings(&self.project(), chosen) {
                Ok(()) => self.reload(),
                Err(error) => {
                    let why = format!("The settings weren't saved: {error:#}");
                    self.send(Message::News(ConnectionNews::Refused(why)));
                }
            },
            Effect::ReadOtherProject(folder) => self.read_other_project(folder),
            Effect::SwitchToProject { folder, node } => self.switch_to_project(&folder, node),
            Effect::RemoveProjectFromSidebar(folder) => {
                self.change_projects_on_this_computer(|known| {
                    known.without_project_in_sidebar(&folder)
                });
                self.read_projects_on_this_computer();
            }
            Effect::SaveFolderScannedForMaps(typed) => self.save_folder_scanned_for_maps(&typed),
            Effect::Worktree(node) => {
                let applied = self.worktree(&node);
                self.send(Message::Applied(applied));
            }
            Effect::Fork { command, from } => {
                let applied = self.apply(command).and_then(|done| {
                    self.note_fork(&done.node, from)
                        .map_err(|error| Failed::Broken(format!("{error:#}")))?;
                    Ok(done)
                });
                self.send(Message::Applied(applied));
            }
            Effect::ApplyKnowing(command, programs) => {
                let applied = self.apply_knowing(command, &programs);
                self.send(Message::Applied(applied));
            }
            Effect::LookFirst { command, nodes } => {
                self.rex
                    .borrow()
                    .ask(ConnectionRequest::LookFirst { command, nodes });
            }
            Effect::Undo(change) => {
                let undone = self.finish(store::undo(&self.project(), &change, &Actor::User));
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
            Effect::FilesSettleSoon => {
                self.files_settle
                    .start(TimerMode::SingleShot, FILES_SETTLE_AFTER, || {
                        with_current(|app| app.send(Message::FilesSettled));
                    });
            }
            Effect::ShowMatch(node) => self.window.show_match(&node),
            Effect::GoBack => self.window.go_back(),
            Effect::StayAt(node) => self.window.stay_at(node.as_deref()),
            Effect::FocusField(field) => self.window.focus_field(field),
            Effect::FocusKind(row) => self.window.focus_kind(&row),
            Effect::FocusOther(row) => self.window.focus_other(&row),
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
                        color: None,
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
            // If the thread has stopped, the terminal is noted in `running.toml`, so the next one closes it.
            Effect::Close(terminal) => self.rex.borrow().ask(ConnectionRequest::Close(terminal)),
            Effect::Start(node) => self.rex.borrow().ask(ConnectionRequest::Start(node)),
            Effect::Sleep(node) => self.rex.borrow().ask(ConnectionRequest::Sleep(node)),
            Effect::Doze(node) => self.rex.borrow().ask(ConnectionRequest::Doze(node)),
            Effect::Recap(node) => self.rex.borrow().ask(ConnectionRequest::Recap(node)),
            Effect::ShowDesktopNotification(notification) => {
                self.desktop_notifier.borrow().show(&notification);
            }
            Effect::WithdrawDesktopNotification(node) => {
                self.desktop_notifier.borrow().withdraw(&node);
            }
            Effect::BringWindowToFront => self.window.bring_to_front(),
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

    #[cfg(feature = "native")]
    fn terminal_event(&self, event: Event) {
        let pane = self.pane.borrow().clone();
        let Some(pane) = pane else { return };
        let Some(unreadable) = pane.event(event) else {
            return;
        };
        let Unreadable {
            node,
            reason,
            number,
        } = unreadable;
        self.send(Message::Unreadable { node, reason });
        Timer::single_shot(RETRY, move || {
            post(move |app| app.pane.borrow().iter().for_each(|pane| pane.retry(number)));
        });
    }

    fn project(&self) -> PathBuf {
        self.project.borrow().clone()
    }

    /// Reads again what only this computer knows.
    pub fn reload_local(&self) {
        if let Ok(local) = LocalRunningState::load(&self.project()) {
            self.look_for_transcripts();
            self.send(Message::Local(local));
        }
    }

    /// Reads the project's files again.
    pub fn reload(&self) {
        self.look_for_transcripts();
        let loaded = store::load(&self.project());
        self.send(Message::Loaded(
            loaded.map_err(|error| format!("{error:#}")),
        ));
    }

    fn show(&self) {
        let shown = view(&self.model.borrow());
        self.screen.borrow().follow(shown.focus.as_ref());
        self.window.show(shown);
    }

    /// Makes it, and then moves the node there.
    fn worktree(&self, id: &str) -> Result<AppliedChange, Failed> {
        let broken = |error: anyhow::Error| Failed::Broken(format!("No worktree: {error:#}"));
        let model = self.model.borrow();
        let node = model
            .project
            .get(id)
            .ok_or_else(|| Failed::Refused(Refusal::NoNode(id.into())))?;
        let (dir, seen) = (model.project.dir_of(node), node.version());
        drop(model);
        let new = self
            .rex
            .borrow()
            .worktree(&self.project(), &dir, id)
            .map_err(broken)?;
        let edit = Edit {
            node: id.into(),
            seen,
            title: None,
            text: None,
            dir: Some(new),
        };
        self.apply(Command::Edit(edit))
    }

    /// Before anybody can open the fork.
    fn note_fork(&self, node: &str, from: String) -> Result<()> {
        LocalRunningState::update(&self.project(), |local| {
            local.nodes.entry(node.into()).or_default().fork_of = Some(from);
        })
        .map(drop)
    }

    fn apply(&self, command: Command) -> Result<AppliedChange, Failed> {
        let programs = self.model.borrow().known_programs();
        self.apply_knowing(command, &programs)
    }

    fn apply_knowing(
        &self,
        command: Command,
        programs: &ProgramStatuses,
    ) -> Result<AppliedChange, Failed> {
        self.finish(store::change(
            &self.project(),
            command,
            &Actor::User,
            programs,
        ))
    }

    fn finish(
        &self,
        done: Result<Result<AppliedChange, Refusal>>,
    ) -> Result<AppliedChange, Failed> {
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
                run(&**app.screen.borrow());
            }
        });
    }
}

/// `~` and `~/code` are in the home folder, where there is one. Anything else is as typed.
fn folder_from_typed(typed: &str) -> PathBuf {
    let home = std::env::var_os("HOME").map(PathBuf::from);
    match (typed.strip_prefix('~'), home) {
        (Some(rest), Some(home)) if rest.is_empty() || rest.starts_with('/') => {
            home.join(rest.trim_start_matches('/'))
        }
        _ => PathBuf::from(typed),
    }
}
