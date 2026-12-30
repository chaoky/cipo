//! Draws the mock into PNG files, without a display: `cargo run --bin shot -- <out dir>`.
//! Each picture is the window after a few clicks, listed in `STEPS`.
//! The window is 1280 × 800 unless `CIPO_MOCK_SHOT_WINDOW_SIZE` names another size, such as `560x320`.

#[cfg(target_arch = "wasm32")]
fn main() {}

#[cfg(not(target_arch = "wasm32"))]
fn main() {
    shot::main();
}

#[cfg(not(target_arch = "wasm32"))]
mod shot {
    use cipo_core::Verb;
    use cipo_mock::Message;
    use slint::{
        ComponentHandle, EventLoopError, PhysicalSize,
        platform::{
            EventLoopProxy, Platform, WindowAdapter,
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

    /// A name, and the messages that clicks would send before the picture.
    fn steps() -> Vec<(&'static str, Vec<Message>)> {
        let open = |id: &str| Message::Open(id.into());
        let doing = |verb, id: &str| Message::Do {
            verb,
            node: id.into(),
        };
        vec![
            ("1-map", vec![]),
            ("2-selected", vec![Message::Select("cart".into())]),
            ("3-note", vec![open("paynote")]),
            ("4-agent-asks", vec![open("card")]),
            ("5-terminal", vec![open("dev")]),
            ("6-fresh-agent", vec![open("hours")]),
            ("7-recap", vec![open("cart"), doing(Verb::Recap, "cart")]),
            ("8-asleep", vec![doing(Verb::Sleep, "cart")]),
            (
                "9-collapsed",
                vec![Message::SwitchView, Message::Toggle("pay".into())],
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
        let app = cipo_mock::open(&folder.path().join("bike-shop")).unwrap();
        app.window().show().unwrap();
        settle(&queue, 40);
        for (name, messages) in steps() {
            for message in messages {
                app.send(message);
                settle(&queue, 10);
            }
            settle(&queue, 300);
            let path = out.join(format!("{name}.png"));
            save(&window, window_size, &path);
            println!("{}", path.display());
        }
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
