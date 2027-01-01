//! The window's commands and the keys that call them.
//!
//! - `commands`: everything a key can make the window do, by name, as in `"search.focus_field"`.
//! - `scopes`: where a key is pressed, as in `"tree_row"`, and which commands run there.
//! - `chord`: a key with its modifiers, as `"ctrl+shift+e"`.
//! - `keybinds`: the layer between them, which only says which command a key calls. The window runs it,
//!   the same way a button for that command does.
//! - `lua_config`: the user's `config.lua` in the XDG config folder, which changes the keys, and says which projects
//!   sync with the user's AT Protocol PDS (`atproto_note_sync_config`).
//!
//! None of it knows Slint, so it can be tested on its own. `cipo` turns Slint's keys into chords.

mod atproto_note_sync_config;
mod chord;
mod commands;
mod default_config;
mod keybinds;
#[cfg(feature = "lua-config")]
mod lua_config;
mod scopes;

pub use atproto_note_sync_config::{AtprotoNoteSyncConfig, DEFAULT_MINUTES_BETWEEN_SYNCS};
pub use chord::{ChordKey, KeyChord, Modifiers, NamedKey, UnknownKey};
pub use commands::WindowCommand;
pub use default_config::default_config_lua;
pub use keybinds::{KeybindMistake, Keybinds};
#[cfg(feature = "lua-config")]
pub use lua_config::{
    SettingsFromConfigFile, config_file_path, keybinds_from_lua, settings_from_config_file,
    settings_from_lua,
};
pub use scopes::KeyScope;
