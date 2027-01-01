//! A `config.lua` that sets every key Cipó has by default, to start one's own from: `cipo default-config`
//! prints it. Each scope lists its keys, then the commands that run there with no key.

use crate::{KeyScope, Keybinds, ProgramClipboardSettingName, ProgramClipboardSettings};
use std::fmt::Write;

const HOW_TO: &str = "\
-- Cipó's keys. Saved as $XDG_CONFIG_HOME/cipo/config.lua (usually ~/.config/cipo/config.lua), it's read
-- when Cipó opens. This one sets every key to what it is without a config, so delete what you don't change.
--
-- cipo.keymap.set(scope, keys, command) makes keys call a command in a scope. keys is one key or a list:
--   cipo.keymap.set(\"everywhere\", { \"ctrl+p\", \"ctrl+k\" }, \"search.focus_field\")
-- cipo.keymap.del(scope, keys) makes them do nothing there, so they go to the field or terminal below.
-- cipo.keymap.clear(scope) takes away a scope's keys, and cipo.keymap.clear() every key.
--
-- Keys are written like \"ctrl+shift+e\", \"alt+up\", \"f2\", \"escape\", \"space\" or \"ctrl+,\". A key that types
-- a symbol is written as that symbol: \"ctrl+<\", not \"ctrl+shift+comma\".
--
-- cipo.clipboard's settings are true or false, as in cipo.clipboard.programs_can_copy = false. They're at the end.
";

pub fn default_config_lua() -> String {
    let keybinds = Keybinds::default();
    let mut text = HOW_TO.to_owned();
    for &scope in KeyScope::ALL {
        write_scope(&mut text, &keybinds, scope);
    }
    write_clipboard_settings(&mut text);
    text
}

/// Each with its default value. A program in a terminal that isn't open in Focus never reaches the clipboard.
fn write_clipboard_settings(text: &mut String) {
    let settings = ProgramClipboardSettings::default();
    let _ = writeln!(
        text,
        "\n-- clipboard: what programs in a terminal may do with it. One in a terminal that isn't open never can."
    );
    for &setting in ProgramClipboardSettingName::ALL {
        let _ = writeln!(
            text,
            "cipo.clipboard.{} = {} -- {}",
            setting.config_name(),
            settings.value_of(setting),
            setting.what_it_does()
        );
    }
}

fn write_scope(text: &mut String, keybinds: &Keybinds, scope: KeyScope) {
    let name = scope.config_name();
    let _ = writeln!(text, "\n-- {name}: {}", scope.where_keys_apply());
    let bound: Vec<_> = keybinds.all().filter(|(s, _, _)| *s == scope).collect();
    for (_, chord, command) in &bound {
        let _ = writeln!(
            text,
            "cipo.keymap.set(\"{name}\", \"{}\", \"{}\") -- {}",
            chord.config_text(),
            command.config_name(),
            command.what_it_does()
        );
    }
    let without_key = scope
        .runs()
        .iter()
        .filter(|command| !bound.iter().any(|(_, _, bound)| bound == *command));
    for command in without_key {
        let _ = writeln!(
            text,
            "-- \"{}\" also runs here: {}",
            command.config_name(),
            command.what_it_does()
        );
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn sets_every_default_key_once() {
        let text = default_config_lua();
        let sets = text
            .lines()
            .filter(|line| line.starts_with("cipo.keymap.set("))
            .count();
        assert_eq!(sets, Keybinds::default().all().count());
        assert!(text.contains(
            "cipo.keymap.set(\"everywhere\", \"ctrl+k\", \"search.focus_field\") -- Put the cursor in the search"
        ));
        assert!(text.contains("-- \"node.rename\" also runs here"));
        assert!(text.contains("cipo.clipboard.programs_can_copy = true -- A copy"));
        assert!(text.contains("-- \"clipboard.toggle_copies_from_programs\" also runs here"));
    }
}
