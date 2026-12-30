//! A browser has no `config.lua`, and can't run Lua. So a page that shows the mock can give it keys in its
//! address, as `#demo-keybinds=everywhere,ctrl%2Bp,search.focus_field;tree_row,alt%2Bk,tree.move_row_up`, or
//! the same after `?`: each keybind is a scope, keys and a command, as `cipo.keymap.set` takes them, and `-` in
//! place of a command takes the keys away, as `cipo.keymap.del` does. `+` is written `%2B`, and a comma key
//! `comma`. A mistake is shown in the bar, as one in `config.lua` is.

use app::KeybindsForWindow;
use cipo_keybinds::Keybinds;
use std::rc::Rc;

/// Read from the address after `#`, which a page's frame always keeps, or after `?`.
#[cfg(target_arch = "wasm32")]
pub(crate) fn keybinds_in_browser_address() -> KeybindsForWindow {
    const READ: &str = "new URLSearchParams(location.hash.slice(1)).get('demo-keybinds') \
        || new URLSearchParams(location.search).get('demo-keybinds') || ''";
    let asked = js_sys::eval(READ)
        .ok()
        .and_then(|value| value.as_string())
        .unwrap_or_default();
    keybinds_from_demo_text(&asked)
}

/// The defaults, changed as the text says. `shot` takes the text from `CIPO_MOCK_SHOT_DEMO_KEYBINDS`.
pub fn keybinds_from_demo_text(text: &str) -> KeybindsForWindow {
    let mut keybinds = Keybinds::default();
    let changes = text
        .split(';')
        .map(str::trim)
        .filter(|change| !change.is_empty());
    let applied = changes.enumerate().try_for_each(|(number, change)| {
        apply_one(&mut keybinds, change)
            .map_err(|mistake| format!("Keybind {} in the page's address: {mistake}", number + 1))
    });
    match applied {
        Ok(()) => KeybindsForWindow {
            keybinds: Rc::new(keybinds),
            config_mistake: None,
        },
        Err(mistake) => KeybindsForWindow {
            keybinds: Rc::default(),
            config_mistake: Some(format!(
                "{mistake}. Until it's fixed, every key is as it is by default."
            )),
        },
    }
}

fn apply_one(keybinds: &mut Keybinds, change: &str) -> Result<(), String> {
    let parts: Vec<_> = change.split(',').map(str::trim).collect();
    let [scope, keys, command] = parts[..] else {
        return Err(format!("\"{change}\" isn't a scope, keys and a command"));
    };
    let result = match command {
        "-" => keybinds.unbind_by_name(scope, keys),
        command => keybinds.bind_by_name(scope, keys, command),
    };
    result.map_err(|mistake| mistake.to_string())
}

#[cfg(test)]
mod tests {
    use super::*;
    use cipo_keybinds::{KeyChord, KeyScope, WindowCommand};

    #[test]
    fn changes_the_defaults_as_a_config_would() {
        let keys =
            keybinds_from_demo_text("everywhere,ctrl+p,search.focus_field; everywhere,ctrl+k,-");
        assert_eq!(keys.config_mistake, None);
        let command = |keys_text| {
            keys.keybinds
                .command_for(KeyScope::Everywhere, KeyChord::parse(keys_text).unwrap())
        };
        assert_eq!(command("ctrl+p"), Some(WindowCommand::FocusSearchField));
        assert_eq!(command("ctrl+k"), None);
    }

    #[test]
    fn a_mistake_leaves_the_defaults_and_says_which() {
        let keys =
            keybinds_from_demo_text("everywhere,ctrl+p,search.focus_field;everywhere,ctrl+p");
        assert_eq!(*keys.keybinds, Keybinds::default());
        let mistake = keys.config_mistake.unwrap();
        assert!(
            mistake.starts_with("Keybind 2 in the page's address: "),
            "{mistake}"
        );
    }
}
