//! Draws the mock into PNG files, without a display: `cargo run --bin shot -- <out dir>`.
//! Each picture is the window after a few clicks, listed in `STEPS`.
//! The window is 1280 × 800 unless `CIPO_MOCK_SHOT_WINDOW_SIZE` names another size, such as `560x320`.
//! `CIPO_MOCK_SHOT_DEMO_KEYBINDS` changes the keys, as `?demo-keybinds=` does in a page's address.

#[cfg(target_arch = "wasm32")]
fn main() {}

#[cfg(not(target_arch = "wasm32"))]
fn main() {
    shot::main();
}

#[cfg(not(target_arch = "wasm32"))]
mod shot {
    use cipo_core::Verb;
    use cipo_core::hand_placed_cards::HowADroppedCardIsPlaced;
    use cipo_mock::Message;
    use slint::{
        ComponentHandle, EventLoopError, PhysicalSize,
        platform::{
            EventLoopProxy, Key, Platform, WindowAdapter, WindowEvent,
            software_renderer::{MinimalSoftwareWindow, RepaintBufferType, Rgb565Pixel},
        },
    };
    use std::{
        collections::VecDeque,
        fs::File,
        io::BufWriter,
        path::{Path, PathBuf},
        rc::Rc,
        sync::{Arc, Mutex},
        time::Duration,
    };

    /// The window's preferred size in `AppWindow.slint`, where a page's demo frame is wide.
    const DEFAULT_WINDOW_SIZE: (u32, u32) = (1280, 800);

    /// `CIPO_MOCK_SHOT_WINDOW_SIZE=<width>x<height>`, to see how the window fits a smaller frame.
    fn window_size_from_environment() -> (u32, u32) {
        let Ok(size) = std::env::var("CIPO_MOCK_SHOT_WINDOW_SIZE") else {
            return DEFAULT_WINDOW_SIZE;
        };
        let parse_side = |side: &str| side.trim().parse::<u32>().ok();
        size.split_once('x')
            .and_then(|(width, height)| Some((parse_side(width)?, parse_side(height)?)))
            .unwrap_or_else(|| {
                panic!("CIPO_MOCK_SHOT_WINDOW_SIZE should look like 560x320, not {size:?}")
            })
    }

    type Queue = Arc<Mutex<VecDeque<Box<dyn FnOnce() + Send>>>>;

    /// What happens before a picture: a message that a click would send, or keys pressed.
    enum Act {
        Send(Box<Message>),
        /// Each character pressed and let go, holding the keys before it.
        Press(Vec<Key>, &'static str),
        /// Adds a note from `mock/demo-notes` and opens it as it looks.
        OpenDemoNote(&'static str),
        /// Changes the line of a note's text that starts so, as typing in it and leaving would.
        ReplaceLineInNoteText {
            node: &'static str,
            line_starting_with: &'static str,
            new_line: &'static str,
        },
    }

    /// "Dev server" held this far from where the map shows it, in the map's own pixels, lined up with cards nearby.
    fn dragging_dev_server(dx: f32, dy: f32) -> Act {
        Act::Send(Box::new(Message::CardDragged {
            node: "dev".into(),
            dx,
            dy,
            how: HowADroppedCardIsPlaced::LinedUpWithNearbyCards,
        }))
    }

    /// A name, and what happens before the picture. `root` holds the example and the other projects of the made-up
    /// computer.
    fn steps(root: &Path) -> Vec<(&'static str, Vec<Act>)> {
        let recipe_site = root.join("code/recipe-site");
        let open = |id: &str| Act::Send(Box::new(Message::Open(id.into())));
        let search = Act::Press(vec![Key::Control, Key::Shift], "F");
        let typed = |text| Act::Press(vec![], text);
        let enter = Act::Press(vec![], "\n");
        let doing = |verb, id: &str| {
            Act::Send(Box::new(Message::Do {
                verb,
                node: id.into(),
            }))
        };
        vec![
            ("1-map", vec![]),
            (
                "2-selected",
                vec![Act::Send(Box::new(Message::Select("cart".into())))],
            ),
            ("3-note", vec![open("paynote")]),
            ("4-agent-asks", vec![open("card")]),
            ("5-terminal", vec![open("dev")]),
            ("6-fresh-agent", vec![open("hours")]),
            ("7-recap", vec![open("cart"), doing(Verb::Recap, "cart")]),
            ("8-asleep", vec![doing(Verb::Sleep, "cart")]),
            (
                "9-collapsed",
                vec![
                    Act::Send(Box::new(Message::SwitchView)),
                    Act::Send(Box::new(Message::Toggle("pay".into()))),
                ],
            ),
            (
                "10-search-marks-every-match",
                vec![
                    Act::Send(Box::new(Message::SwitchView)),
                    open("pay"),
                    search,
                    typed("the"),
                ],
            ),
            ("11-search-older-match", vec![enter]),
            ("12-search-kept-in-another-terminal", vec![open("card")]),
            // Through the keybind layer: the settings' key, then Escape while a dialog is open.
            (
                "13-settings-by-their-key",
                vec![Act::Press(vec![Key::Control], ",")],
            ),
            (
                "14-settings-closed-by-escape",
                vec![Act::Press(vec![], "\u{1b}")],
            ),
            (
                "15-search-by-its-key",
                vec![Act::Press(vec![Key::Control], "k")],
            ),
            (
                "16-note-blocks-that-drag-by-their-dots",
                vec![Act::OpenDemoNote("try-the-editor")],
            ),
            (
                "17-note-source-after-a-double-click",
                vec![Act::Send(Box::new(Message::EditText(None)))],
            ),
            (
                "18-section-of-another-project-open",
                vec![
                    Act::Send(Box::new(Message::SwitchView)),
                    Act::Send(Box::new(Message::ToggleProjectSection(
                        root.join("bike-shop"),
                    ))),
                    Act::Send(Box::new(Message::ToggleProjectSection(recipe_site.clone()))),
                ],
            ),
            (
                "19-another-project-opened-in-this-window",
                vec![Act::Send(Box::new(Message::OpenOtherProject {
                    folder: recipe_site,
                    node: Some("launch".into()),
                }))],
            ),
            (
                "20-settings-with-the-folder-scanned-for-maps",
                vec![Act::Press(vec![Key::Control], ",")],
            ),
            // Back in the bike shop, dragging "Dev server" on the map: held where it lines up, held over another card, let
            // go, then back in the layout.
            (
                "21-card-dragged-lines-up-with-checkout",
                vec![
                    Act::Press(vec![], "\u{1b}"),
                    Act::Send(Box::new(Message::OpenOtherProject {
                        folder: root.join("bike-shop"),
                        node: Some("dev".into()),
                    })),
                    dragging_dev_server(-310., -268.),
                ],
            ),
            (
                "22-card-dragged-over-photo-gallery",
                vec![dragging_dev_server(330., 194.)],
            ),
            (
                "23-card-let-go-beside-photo-gallery",
                vec![Act::Send(Box::new(Message::PlaceCard {
                    node: "dev".into(),
                    dx: 330.,
                    dy: 194.,
                    how: HowADroppedCardIsPlaced::LinedUpWithNearbyCards,
                }))],
            ),
            (
                "24-card-back-in-layout",
                vec![Act::Send(Box::new(Message::PutCardBackInLayout(
                    "dev".into(),
                )))],
            ),
            // What the first sync with the made-up PDS brought from the laptop, when the mock opened.
            ("25-checklist-ticked-on-the-laptop", vec![open("plan")]),
            ("26-note-written-on-the-laptop", vec![open("fair")]),
            // The sync's key, after the laptop changed another line.
            (
                "27-synced-again-by-its-key",
                vec![
                    open("plan"),
                    Act::Press(vec![Key::Control, Key::Shift], "S"),
                ],
            ),
            // The same line changed here too before the next sync: both versions are kept.
            (
                "28-same-line-changed-here-and-on-the-laptop",
                vec![
                    Act::ReplaceLineInNoteText {
                        node: "plan",
                        line_starting_with: "- [ ] Repairs prices",
                        new_line: "- [x] Repairs prices confirmed with the workshop by phone",
                    },
                    Act::Press(vec![Key::Control, Key::Shift], "S"),
                ],
            ),
        ]
    }

    struct Headless {
        window: Rc<MinimalSoftwareWindow>,
        queue: Queue,
    }

    struct Proxy(Queue);

    impl EventLoopProxy for Proxy {
        fn quit_event_loop(&self) -> Result<(), EventLoopError> {
            Ok(())
        }

        fn invoke_from_event_loop(
            &self,
            run: Box<dyn FnOnce() + Send>,
        ) -> Result<(), EventLoopError> {
            self.0.lock().unwrap().push_back(run);
            Ok(())
        }
    }

    impl Platform for Headless {
        fn create_window_adapter(&self) -> Result<Rc<dyn WindowAdapter>, slint::PlatformError> {
            Ok(self.window.clone())
        }

        fn new_event_loop_proxy(&self) -> Option<Box<dyn EventLoopProxy>> {
            Some(Box::new(Proxy(self.queue.clone())))
        }
    }

    pub fn main() {
        let out = PathBuf::from(std::env::args().nth(1).unwrap_or("shots".into()));
        std::fs::create_dir_all(&out).unwrap();
        let window = MinimalSoftwareWindow::new(RepaintBufferType::NewBuffer);
        let window_size = window_size_from_environment();
        window.set_size(PhysicalSize::new(window_size.0, window_size.1));
        let queue = Queue::default();
        let platform = Headless {
            window: window.clone(),
            queue: queue.clone(),
        };
        slint::platform::set_platform(Box::new(platform)).unwrap();
        let folder = tempfile::tempdir().unwrap();
        let root = folder.path().canonicalize().unwrap();
        // Keys as a page's address gives them, to see what a config would change.
        let demo_keybinds = std::env::var("CIPO_MOCK_SHOT_DEMO_KEYBINDS").unwrap_or_default();
        let keybinds = cipo_mock::keybinds_from_demo_text(&demo_keybinds);
        let project = root.join("bike-shop");
        let app = cipo_mock::open_with_keybinds(&project, keybinds).unwrap();
        app.window().show().unwrap();
        settle(&queue, 40);
        for (name, acts) in steps(&root) {
            for act in acts {
                match act {
                    Act::Send(message) => app.send(*message),
                    Act::Press(held, text) => press(&window, &held, text),
                    Act::OpenDemoNote(id) => {
                        cipo_mock::open_demo_note_as_it_looks(&app, &project, id).unwrap()
                    }
                    Act::ReplaceLineInNoteText {
                        node,
                        line_starting_with,
                        new_line,
                    } => {
                        replace_line_in_note_text(&project, node, line_starting_with, new_line);
                        app.reload();
                    }
                }
                settle(&queue, 10);
            }
            settle(&queue, 300);
            let path = out.join(format!("{name}.png"));
            save(&window, window_size, &path);
            println!("{}", path.display());
        }
    }

    fn replace_line_in_note_text(project: &Path, node: &str, starting_with: &str, new_line: &str) {
        use cipo_core::{Actor, Command, Edit, ProgramStatuses, store};
        let before = store::load(project)
            .unwrap()
            .project
            .node(node)
            .unwrap()
            .clone();
        let lines = before.body.lines();
        let lines = lines.map(|line| {
            if line.starts_with(starting_with) {
                new_line
            } else {
                line
            }
        });
        let text = lines.collect::<Vec<_>>().join("\n");
        let edit = Command::Edit(Edit {
            node: node.into(),
            seen: before.version(),
            title: None,
            text: Some(text),
            dir: None,
        });
        store::change(project, edit, &Actor::User, &ProgramStatuses::new())
            .unwrap()
            .unwrap();
    }

    fn press(window: &MinimalSoftwareWindow, held: &[Key], text: &str) {
        let event = |pressed, text: slint::SharedString| match pressed {
            true => WindowEvent::KeyPressed { text },
            false => WindowEvent::KeyReleased { text },
        };
        held.iter()
            .for_each(|key| window.dispatch_event(event(true, (*key).into())));
        for c in text.chars() {
            window.dispatch_event(event(true, c.to_string().into()));
            window.dispatch_event(event(false, c.to_string().into()));
        }
        held.iter()
            .rev()
            .for_each(|key| window.dispatch_event(event(false, (*key).into())));
    }

    /// Runs what was posted, timers and animations, for a while.
    fn settle(queue: &Queue, rounds: u32) {
        for _ in 0..rounds {
            slint::platform::update_timers_and_animations();
            let posted: Vec<_> = queue.lock().unwrap().drain(..).collect();
            posted.into_iter().for_each(|run| run());
            std::thread::sleep(Duration::from_millis(10));
        }
    }

    fn save(window: &MinimalSoftwareWindow, (w, h): (u32, u32), path: &Path) {
        let mut pixels = vec![Rgb565Pixel::default(); (w * h) as usize];
        window.request_redraw();
        window.draw_if_needed(|renderer| {
            renderer.render(&mut pixels, w as usize);
        });
        let rgb: Vec<u8> = pixels
            .iter()
            .flat_map(|p| {
                let v = p.0;
                let (r, g, b) = ((v >> 11) & 31, (v >> 5) & 63, v & 31);
                [
                    (r << 3 | r >> 2) as u8,
                    (g << 2 | g >> 4) as u8,
                    (b << 3 | b >> 2) as u8,
                ]
            })
            .collect();
        let mut encoder = png::Encoder::new(BufWriter::new(File::create(path).unwrap()), w, h);
        encoder.set_color(png::ColorType::Rgb);
        encoder.set_depth(png::BitDepth::Eight);
        encoder
            .write_header()
            .unwrap()
            .write_image_data(&rgb)
            .unwrap();
    }
}
