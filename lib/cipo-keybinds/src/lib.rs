//! The window's commands and the keys that call them.
//!
//! - `commands`: everything a key can make the window do, by name, as in `"search.focus_field"`.
//! - `scopes`: where a key is pressed, as in `"tree_row"`, and which commands run there.
//! - `chord`: a key with its modifiers, as `"ctrl+shift+e"`.
//! - `keybinds`: the layer between them, which only says which command a key calls. The window runs it,
//!   the same way a button for that command does.
//! - `command_palette`: the commands that the palette lists, found by typing part of their names.
//! - `lua_config`: the user's `config.lua` in the XDG config folder, which changes the keys.
//!
//! None of it knows Slint, so it can be tested on its own. `cipo` turns Slint's keys into chords.

mod chord;
mod command_palette;
mod commands;
mod default_config;
mod keybinds;
#[cfg(feature = "lua-config")]
mod lua_config;
mod scopes;

pub use chord::{ChordKey, KeyChord, Modifiers, NamedKey, UnknownKey};
pub use command_palette::{
    COMMANDS_IN_PALETTE, CommandInPalette, CommandPaletteRow, command_palette_rows,
};
pub use commands::WindowCommand;
pub use default_config::default_config_lua;
pub use keybinds::{KeybindMistake, Keybinds};
#[cfg(feature = "lua-config")]
pub use lua_config::{
    KeybindsFromConfigFile, config_file_path, keybinds_from_config_file, keybinds_from_lua,
};
pub use scopes::KeyScope;
