//! A `config.lua` that sets every key Cipó has by default, to start one's own from: `cipo default-config`
//! prints it. Each scope lists its keys, then the commands that run there with no key.

use crate::{KeyScope, Keybinds};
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
-- cipo.sync.atproto{…} syncs projects with a space each on your own AT Protocol PDS. Only the projects it names
-- sync. You sign in on your PDS's page in the browser the first time; no password goes in this file.
--   cipo.sync.atproto({
--     pds = \"https://pds.example.com\",
--     handle = \"you.example.com\",
--     projects = { [\"~/notes\"] = \"notes\" }, -- a project's folder, and the key of its space
--     minutes_between_syncs = 5, -- 0 syncs only when sync.sync_notes_with_pds_now runs
--   })
";

pub fn default_config_lua() -> String {
    let keybinds = Keybinds::default();
    let mut text = HOW_TO.to_owned();
    for &scope in KeyScope::ALL {
        write_scope(&mut text, &keybinds, scope);
    }
    text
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
    }
}
