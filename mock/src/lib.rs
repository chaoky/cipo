//! The cipo window in a browser, with a stand-in for Rex.
//!
//! Everything but Rex and its programs is the app's own code: model, view, rules, undo and files, with
//! the files kept in memory where there is no disk (`cipo_core::memory`). `rex` plays Rex: it starts
//! made-up programs, says what they're doing and notes them in `running.toml`, as the real one does.
//! `screen` draws their terminals, and `search` searches them. `script` is what they say.

mod keybinds_from_page_address;
mod projects_on_this_computer;
mod rex;
mod screen;
mod script;
mod search;

use anyhow::Result;
use app::{App, KeybindsForWindow, Outside};
use slint::ComponentHandle;
use std::{
    cell::RefCell,
    collections::BTreeMap,
    path::{Path, PathBuf},
    rc::Rc,
};

pub use app::Message;
pub use keybinds_from_page_address::keybinds_from_demo_text;

include!(concat!(env!("OUT_DIR"), "/example.rs"));

/// Where the example goes in the browser's files.
pub const PROJECT: &str = "/bike-shop";

#[cfg_attr(target_arch = "wasm32", wasm_bindgen::prelude::wasm_bindgen(start))]
pub fn start() {
    #[cfg(target_arch = "wasm32")]
    {
        cipo_core::clock::set_source(browser_clock);
        // A panic in WebAssembly says nothing by itself. The page shows what reaches the console.
        std::panic::set_hook(Box::new(|info| console::error(&info.to_string())));
        use_software_renderer_when_browser_has_no_webgl2();
    }
    #[cfg(target_arch = "wasm32")]
    let keybinds = keybinds_from_page_address::keybinds_in_browser_address();
    #[cfg(not(target_arch = "wasm32"))]
    let keybinds = KeybindsForWindow::default();
    let app =
        open_with_keybinds(Path::new(PROJECT), keybinds).expect("the example can't be opened");
    #[cfg(target_arch = "wasm32")]
    if let Some(choice) = color_theme_in_address(&address_query()) {
        app.send(Message::ChooseColorTheme(choice));
    }
    #[cfg(target_arch = "wasm32")]
    if let Some(note) = demo_note_in_address(&address_query()) {
        open_demo_note_as_it_looks(&app, Path::new(PROJECT), note)
            .expect("the demo note can't be added");
    }
    app.window().run().expect("the window can't run");
}

/// The part of a demo page's address that asks for a note, such as `?open-demo-note=try-the-editor`.
const DEMO_NOTE_QUERY_KEY: &str = "open-demo-note";
/// The part that picks a colour theme, as settings would, such as `?color-theme=black-and-white`, so that a page
/// can show its demo in the theme it's about.
const COLOR_THEME_QUERY_KEY: &str = "color-theme";

/// The demo note that the address asks for, if there is one by that ID.
pub fn demo_note_in_address(query: &str) -> Option<&'static str> {
    let asked = value_in_address(query, DEMO_NOTE_QUERY_KEY)?;
    DEMO_NOTES.iter().map(|(id, _)| *id).find(|id| *id == asked)
}

/// The colour theme that the address picks, by the name `running.toml` keeps it under.
pub fn color_theme_in_address(query: &str) -> Option<cipo_core::ColorThemeChoice> {
    use cipo_core::ColorThemeChoice;
    match value_in_address(query, COLOR_THEME_QUERY_KEY)? {
        "follow-system" => Some(ColorThemeChoice::FollowSystem),
        "light" => Some(ColorThemeChoice::Light),
        "dark" => Some(ColorThemeChoice::Dark),
        "black-and-white" => Some(ColorThemeChoice::BlackAndWhite),
        _ => None,
    }
}

fn value_in_address<'a>(query: &'a str, key: &str) -> Option<&'a str> {
    query.trim_start_matches('?').split('&').find_map(|pair| {
        let (named, value) = pair.split_once('=')?;
        (named == key).then_some(value)
    })
}

/// Adds a demo note to the example and opens it as it looks, as a page that shows off the editor wants. A
/// double click opens its source.
pub fn open_demo_note_as_it_looks(app: &App, folder: &Path, id: &str) -> Result<()> {
    let Some((_, bytes)) = DEMO_NOTES.iter().find(|(note, _)| *note == id) else {
        return Ok(());
    };
    write_file(&folder.join(".cipo/nodes").join(format!("{id}.md")), bytes)?;
    app.reload();
    app.send(Message::Open(id.into()));
    Ok(())
}

#[cfg(target_arch = "wasm32")]
fn address_query() -> String {
    js_sys::eval("location.search")
        .ok()
        .and_then(|query| query.as_string())
        .unwrap_or_default()
}

/// Writes the example into `folder` and opens it, with the stand-ins and the default keys. The folder that holds
/// it gets the other projects of the made-up computer, which have sections in the sidebar.
pub fn open(folder: &Path) -> Result<Rc<App>> {
    open_with_keybinds(folder, KeybindsForWindow::default())
}

/// The same, with these keys.
pub fn open_with_keybinds(folder: &Path, keybinds: KeybindsForWindow) -> Result<Rc<App>> {
    write_example(folder)?;
    let root = folder.parent().unwrap_or(folder);
    projects_on_this_computer::write_projects_on_this_computer(root, folder)?;
    // One stand-in for each project, kept while the window shows another, as Rex keeps its programs running.
    let stand_ins: RefCell<BTreeMap<PathBuf, rex::Rex>> = RefCell::default();
    let app = App::with_keybinds(folder, keybinds, move |ui, project| {
        let mut stand_ins = stand_ins.borrow_mut();
        stand_ins.values().for_each(rex::Rex::disconnect);
        let rex = stand_ins
            .entry(project.to_owned())
            .or_insert_with(|| rex::Rex::new(project))
            .clone();
        rex.connect_soon();
        Outside {
            rex: Box::new(rex.clone()),
            screen: Rc::new(screen::Screen::new(ui.as_weak(), rex)),
        }
    })?;
    app.remember_projects_in(projects_on_this_computer::projects_on_this_computer_file(
        root,
    ));
    Ok(app)
}

#[cfg(target_arch = "wasm32")]
mod console {
    use wasm_bindgen::prelude::wasm_bindgen;

    #[wasm_bindgen]
    extern "C" {
        #[wasm_bindgen(js_namespace = console)]
        pub fn error(message: &str);
        #[wasm_bindgen(js_namespace = console)]
        pub fn warn(message: &str);
    }
}

/// Slint draws with WebGL 2 in a browser. Without it, as in headless browsers and some virtual
/// machines, the window can't open, so Slint's software renderer draws into the canvas instead:
/// slower, but everything works.
#[cfg(target_arch = "wasm32")]
fn use_software_renderer_when_browser_has_no_webgl2() {
    let browser_has_webgl2 =
        js_sys::eval("!!document.createElement('canvas').getContext('webgl2')")
            .ok()
            .and_then(|answer| answer.as_bool())
            .unwrap_or(true);
    if browser_has_webgl2 {
        return;
    }
    console::warn("No WebGL 2 in this browser: the mock draws with Slint's software renderer.");
    if let Err(error) = slint::BackendSelector::new()
        .backend_name("winit".into())
        .renderer_name("software".into())
        .select()
    {
        console::error(&format!(
            "The software renderer couldn't be selected: {error}"
        ));
    }
}

/// Since 1970, and always later than the time before.
#[cfg(target_arch = "wasm32")]
fn browser_clock() -> std::time::Duration {
    use std::cell::Cell;
    thread_local! {
        static LAST: Cell<u64> = const { Cell::new(0) };
    }
    let now = (js_sys::Date::now() * 1e6) as u64;
    let now = LAST.with(|last| {
        let now = now.max(last.get() + 1);
        last.set(now);
        now
    });
    std::time::Duration::from_nanos(now)
}

fn write_example(folder: &Path) -> Result<()> {
    for (name, bytes) in EXAMPLE {
        write_file(&folder.join(name), bytes)?;
    }
    Ok(())
}

fn write_file(path: &Path, bytes: &[u8]) -> Result<()> {
    let parent = path.parent().unwrap_or(path);
    #[cfg(unix)]
    {
        std::fs::create_dir_all(parent)?;
        std::fs::write(path, bytes)?;
    }
    #[cfg(not(unix))]
    {
        cipo_core::memory::create_dir_all(parent)?;
        cipo_core::memory::write(path, bytes)?;
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_demo_note_is_found_from_the_address() {
        assert_eq!(
            demo_note_in_address("?open-demo-note=try-the-editor"),
            Some("try-the-editor")
        );
        assert_eq!(
            demo_note_in_address("?x=1&open-demo-note=try-the-editor"),
            Some("try-the-editor")
        );
        assert_eq!(demo_note_in_address("?open-demo-note=missing"), None);
        assert_eq!(demo_note_in_address(""), None);
    }

    #[test]
    fn a_colour_theme_is_found_from_the_address() {
        use cipo_core::ColorThemeChoice;
        assert_eq!(
            color_theme_in_address("?color-theme=black-and-white"),
            Some(ColorThemeChoice::BlackAndWhite)
        );
        assert_eq!(
            color_theme_in_address("?open-demo-note=try-the-editor&color-theme=light"),
            Some(ColorThemeChoice::Light)
        );
        assert_eq!(color_theme_in_address("?color-theme=sepia"), None);
        assert_eq!(color_theme_in_address(""), None);
    }
}
