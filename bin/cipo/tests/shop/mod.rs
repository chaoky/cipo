//! A small project in the real window, on Slint's testing backend and without Rex. Used by several tests.
#![allow(dead_code, reason = "each file of tests uses a part of it")]

use cipo::{App, Config, Message, ui::Cipo};
use cipo_core::{Actor, Command, Edit, ProgramStatuses, Project, store};
use i_slint_backend_testing::{ElementHandle, init_no_event_loop, mock_elapsed_time};
use i_slint_core::input::{InternalKeyEvent, KeyEvent, KeyEventType};
use slint::{
    ComponentHandle, LogicalPosition, SharedString,
    platform::{Key, PointerEventButton, WindowEvent},
};
use std::{fs, path::PathBuf, rc::Rc, time::Duration};

pub(crate) const FRAME: Duration = Duration::from_millis(16);
/// Long enough for two clicks not to be a double click.
pub(crate) const PAUSE: Duration = Duration::from_millis(600);
/// Until typed text is saved.
pub(crate) const SAVED: Duration = Duration::from_millis(2100);
/// Until a save that failed is tried again.
pub(crate) const AGAIN: Duration = Duration::from_millis(10_100);

pub(crate) struct Shop {
    pub folder: tempfile::TempDir,
    pub app: Rc<App>,
}

/// "Alpha" leads to "Beta", and "Empty" and "Tasks" are loose.
pub(crate) fn open() -> Shop {
    open_with_keybinds_config(None)
}

/// With this as the user's `config.lua`.
pub(crate) fn open_with_keybinds_config(lua: Option<&str>) -> Shop {
    init_no_event_loop();
    let folder = tempfile::tempdir().unwrap();
    let nodes = folder.path().join(".cipo/nodes");
    fs::create_dir_all(&nodes).unwrap();
    let edge = "edges = [{ to = \"b\", kind = \"branches\" }]\n";
    for (id, title, edges, body) in [
        ("a", "Alpha", edge, "See [Beta](node:b) and more of it"),
        ("b", "Beta", "", "First\n\nSecond"),
        ("e", "Empty", "", ""),
        ("t", "Tasks", "", "- [ ] One\n- [x] Two"),
    ] {
        let text = format!("+++\nkind = \"note\"\ntitle = \"{title}\"\n{edges}+++\n{body}\n");
        fs::write(nodes.join(format!("{id}.md")), text).unwrap();
    }
    let mut config = Config::new(folder.path().into()).unwrap();
    config.socket = folder.path().join("no-rex.sock");
    if let Some(lua) = lua {
        let path = folder.path().join("config.lua");
        fs::write(&path, lua).unwrap();
        config.keybinds_config_file = Some(path);
    }
    let app = App::new(config).unwrap();
    app.window().show().unwrap();
    mock_elapsed_time(FRAME);
    Shop { folder, app }
}

impl Shop {
    pub(crate) fn cipo(&self) -> Cipo<'_> {
        self.app.window().global()
    }

    pub(crate) fn file(&self, id: &str) -> PathBuf {
        self.folder.path().join(format!(".cipo/nodes/{id}.md"))
    }

    pub(crate) fn body(&self, id: &str) -> String {
        self.project().get(id).unwrap().body.clone()
    }

    pub(crate) fn title(&self, id: &str) -> String {
        self.project().get(id).unwrap().title.clone()
    }

    pub(crate) fn project(&self) -> Project {
        Project::load(self.folder.path()).unwrap()
    }

    /// As an editor or git does it. The window hears of it later.
    pub(crate) fn replace(&self, id: &str, old: &str, new: &str) {
        let text = fs::read_to_string(self.file(id)).unwrap();
        assert!(text.contains(old), "{text}");
        fs::write(self.file(id), text.replace(old, new)).unwrap();
    }

    pub(crate) fn reload(&self) {
        self.app.reload();
        mock_elapsed_time(FRAME);
    }

    pub(crate) fn has(&self, id: &str) -> bool {
        self.project().get(id).is_some()
    }

    /// As `cipo mcp` does it for the agent with the title "Alpha".
    pub(crate) fn claude_deletes(&self, id: &str) {
        let (node, seen) = (id.into(), None);
        let command = Command::Delete { node, seen };
        let (claude, nothing) = (Actor::Agent("a".into()), ProgramStatuses::new());
        let done = store::change(self.folder.path(), command, &claude, &nothing);
        done.unwrap().unwrap();
    }

    /// As `cipo mcp` does it, in a process of its own.
    pub(crate) fn claude_edits(&self, id: &str, title: Option<&str>, text: Option<&str>) {
        let edit = Edit {
            node: id.into(),
            seen: self.project().get(id).unwrap().version(),
            title: title.map(Into::into),
            text: text.map(Into::into),
            dir: None,
        };
        let (claude, nothing) = (Actor::Agent("x".into()), ProgramStatuses::new());
        let done = store::change(self.folder.path(), Command::Edit(edit), &claude, &nothing);
        done.unwrap().unwrap();
    }

    pub(crate) fn send(&self, event: WindowEvent) {
        self.app.window().window().dispatch_event(event);
    }

    pub(crate) fn click(&self, position: LogicalPosition) {
        let button = PointerEventButton::Left;
        self.send(WindowEvent::PointerMoved { position });
        self.send(WindowEvent::PointerPressed { position, button });
        mock_elapsed_time(Duration::from_millis(50));
        self.send(WindowEvent::PointerReleased { position, button });
        mock_elapsed_time(FRAME);
    }

    pub(crate) fn click_on(&self, label: &str) {
        self.click(centre(&self.find(label).expect(label)));
    }

    pub(crate) fn double_click_on(&self, label: &str) {
        self.click_on(label);
        self.click_on(label);
    }

    pub(crate) fn find(&self, label: &str) -> Option<ElementHandle> {
        ElementHandle::find_by_accessible_label(self.app.window(), label).next()
    }

    /// Holds the first keys down while the last one is typed.
    pub(crate) fn keys(&self, keys: &[Key]) {
        let text = |key: &Key| SharedString::from(*key);
        for key in keys {
            self.send(WindowEvent::KeyPressed { text: text(key) });
        }
        for key in keys.iter().rev() {
            self.send(WindowEvent::KeyReleased { text: text(key) });
        }
        mock_elapsed_time(FRAME);
    }

    /// An input method shows letters that it's still putting together. They aren't typed yet.
    pub(crate) fn compose_with_input_method(&self, letters: &str) {
        self.send(WindowEvent::internal(InternalKeyEvent {
            event_type: KeyEventType::UpdateComposition,
            preedit_text: letters.into(),
            ..Default::default()
        }));
        mock_elapsed_time(FRAME);
    }

    /// The input method types what it put together, in place of the letters it showed.
    pub(crate) fn commit_from_input_method(&self, text: &str) {
        let mut key_event = KeyEvent::default();
        key_event.text = text.into();
        self.send(WindowEvent::internal(InternalKeyEvent {
            event_type: KeyEventType::CommitComposition,
            key_event,
            ..Default::default()
        }));
        mock_elapsed_time(FRAME);
    }

    pub(crate) fn write(&self, text: &str) {
        for letter in text.chars() {
            let text = SharedString::from(letter);
            self.send(WindowEvent::KeyPressed { text: text.clone() });
            self.send(WindowEvent::KeyReleased { text });
        }
        mock_elapsed_time(FRAME);
    }

    /// Opens a note in Focus, and its text at the end.
    pub(crate) fn edit(&self, id: &str) {
        self.app.send(Message::Open(id.into()));
        self.app.send(Message::EditText(None));
        mock_elapsed_time(FRAME);
        assert!(self.cipo().get_writing());
    }

    pub(crate) fn undo_keys(&self) {
        self.send(WindowEvent::KeyPressed {
            text: Key::Control.into(),
        });
        self.write("z");
        self.send(WindowEvent::KeyReleased {
            text: Key::Control.into(),
        });
        mock_elapsed_time(FRAME);
    }

    pub(crate) fn switch_view(&self) {
        self.send(WindowEvent::KeyPressed {
            text: Key::Control.into(),
        });
        self.send(WindowEvent::KeyPressed {
            text: Key::Shift.into(),
        });
        self.write(" ");
        self.send(WindowEvent::KeyReleased {
            text: Key::Shift.into(),
        });
        self.send(WindowEvent::KeyReleased {
            text: Key::Control.into(),
        });
        mock_elapsed_time(FRAME);
    }

    /// Whether the window is still there after the user has closed it.
    pub(crate) fn stays_open(&self) -> bool {
        self.send(WindowEvent::CloseRequested);
        self.app.window().window().is_visible()
    }

    pub(crate) fn conflict(&self) -> String {
        self.cipo().get_conflict().text.into()
    }
}

pub(crate) fn centre(element: &ElementHandle) -> LogicalPosition {
    let (at, size) = (element.absolute_position(), element.size());
    LogicalPosition::new(at.x + size.width / 2., at.y + size.height / 2.)
}
