//! Reads the user's `config.lua`: its `cipo.keymap` calls change the default keys, and `cipo.clipboard` says what
//! programs in a terminal may do with the clipboard.
//!
//! The file runs once, when the window opens. A mistake in it leaves every default as it is, so the window
//! never starts with half a config, and the mistake is shown with its line.

use crate::{Keybinds, ProgramClipboardSettingName, ProgramClipboardSettings};
use mlua::{Function, Lua, Table, Value};
use std::{
    cell::RefCell,
    env, fs,
    io::ErrorKind,
    path::{Path, PathBuf},
    rc::Rc,
};

/// Everything `config.lua` can set.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct SettingsFromLua {
    pub keybinds: Keybinds,
    pub program_clipboard: ProgramClipboardSettings,
}

/// What the config file sets, and what was wrong with it if that's the defaults because of it.
#[derive(Debug)]
pub struct SettingsFromConfigFile {
    pub settings: SettingsFromLua,
    pub mistake: Option<String>,
}

/// `$XDG_CONFIG_HOME/cipo/config.lua`, or `~/.config/cipo/config.lua` where that isn't set.
pub fn config_file_path() -> Option<PathBuf> {
    let xdg = env::var_os("XDG_CONFIG_HOME").map(PathBuf::from);
    // The spec says to ignore one that isn't absolute.
    let folder = xdg
        .filter(|folder| folder.is_absolute())
        .or_else(|| env::var_os("HOME").map(|home| PathBuf::from(home).join(".config")))?;
    Some(folder.join("cipo").join("config.lua"))
}

/// The defaults, as changed by the config file. Without a file, they're the defaults.
pub fn settings_from_config_file(path: Option<&Path>) -> SettingsFromConfigFile {
    let defaults = |mistake: Option<String>| SettingsFromConfigFile {
        settings: SettingsFromLua::default(),
        mistake,
    };
    let with_mistake = |mistake: String| {
        defaults(Some(format!(
            "{mistake}. Until it's fixed, every key and setting is as it is by default."
        )))
    };
    let Some(path) = path else {
        return defaults(None);
    };
    match fs::read_to_string(path) {
        Ok(source) => match settings_from_lua(&source, &path.display().to_string()) {
            Ok(settings) => SettingsFromConfigFile {
                settings,
                mistake: None,
            },
            Err(mistake) => with_mistake(mistake),
        },
        Err(error) if error.kind() == ErrorKind::NotFound => defaults(None),
        Err(error) => with_mistake(format!("{} can't be read: {error}", path.display())),
    }
}

/// Runs a config and gives the keys it leaves.
pub fn keybinds_from_lua(source: &str, file_name: &str) -> Result<Keybinds, String> {
    settings_from_lua(source, file_name).map(|settings| settings.keybinds)
}

/// Runs a config and gives what it leaves set. The mistake starts with the file's name and the line.
pub fn settings_from_lua(source: &str, file_name: &str) -> Result<SettingsFromLua, String> {
    let keybinds = Rc::new(RefCell::new(Keybinds::default()));
    let program_clipboard = Rc::new(RefCell::new(ProgramClipboardSettings::default()));
    let lua = Lua::new();
    let run = || -> mlua::Result<()> {
        let cipo = cipo_table(&lua, &keybinds, &program_clipboard)?;
        lua.globals().set("cipo", cipo)?;
        lua.load(source).set_name(format!("@{file_name}")).exec()
    };
    run().map_err(|error| first_lines_of(&error))?;
    let settings = SettingsFromLua {
        keybinds: keybinds.borrow().clone(),
        program_clipboard: *program_clipboard.borrow(),
    };
    Ok(settings)
}

/// `cipo.keymap.set`, `del` and `clear`, and `cipo.clipboard`. Each Rust function answers with what's wrong, if
/// anything, and `checked` turns that into a Lua error that names the line of the config that called it.
fn cipo_table(
    lua: &Lua,
    keybinds: &Rc<RefCell<Keybinds>>,
    program_clipboard: &Rc<RefCell<ProgramClipboardSettings>>,
) -> mlua::Result<Table> {
    let checked: Function = lua
        .load(
            "return function(rust_function)
                return function(...)
                    local mistake = rust_function(...)
                    if mistake then error(mistake, 2) end
                end
            end",
        )
        .set_name("=cipo")
        .eval()?;
    let keymap = lua.create_table()?;
    let set = {
        let keybinds = keybinds.clone();
        lua.create_function(move |_, (scope, keys, command): (String, Value, String)| {
            let mut keybinds = keybinds.borrow_mut();
            Ok(mistake_in(each_key(&keys).and_then(|keys| {
                keys.iter()
                    .try_for_each(|key| keybinds.bind_by_name(&scope, key, &command))
                    .map_err(|mistake| mistake.to_string())
            })))
        })?
    };
    let del = {
        let keybinds = keybinds.clone();
        lua.create_function(move |_, (scope, keys): (String, Value)| {
            let mut keybinds = keybinds.borrow_mut();
            Ok(mistake_in(each_key(&keys).and_then(|keys| {
                keys.iter()
                    .try_for_each(|key| keybinds.unbind_by_name(&scope, key))
                    .map_err(|mistake| mistake.to_string())
            })))
        })?
    };
    let clear = {
        let keybinds = keybinds.clone();
        lua.create_function(move |_, scope: Option<String>| {
            let mut keybinds = keybinds.borrow_mut();
            let cleared = keybinds.clear_by_name(scope.as_deref());
            Ok(mistake_in(cleared.map_err(|mistake| mistake.to_string())))
        })?
    };
    keymap.set("set", checked.call::<Function>(set)?)?;
    keymap.set("del", checked.call::<Function>(del)?)?;
    keymap.set("clear", checked.call::<Function>(clear)?)?;
    let cipo = lua.create_table()?;
    cipo.set("keymap", keymap)?;
    cipo.set("clipboard", clipboard_table(lua, program_clipboard)?)?;
    Ok(cipo)
}

/// `cipo.clipboard`, whose settings are set like the fields of a table: `cipo.clipboard.programs_can_copy = false`.
/// It holds nothing itself, so every read and write goes through Rust, which refuses a name it doesn't know or a
/// value that isn't true or false, on the line that tried.
fn clipboard_table(
    lua: &Lua,
    program_clipboard: &Rc<RefCell<ProgramClipboardSettings>>,
) -> mlua::Result<Table> {
    let settings_table: Function = lua
        .load(
            "return function(read_setting, write_setting)
                return setmetatable({}, {
                    __index = function(_, name)
                        local value, mistake = read_setting(name)
                        if mistake then error(mistake, 2) end
                        return value
                    end,
                    __newindex = function(_, name, value)
                        local mistake = write_setting(name, value)
                        if mistake then error(mistake, 2) end
                    end,
                })
            end",
        )
        .set_name("=cipo.clipboard")
        .eval()?;
    let read_setting = {
        let program_clipboard = program_clipboard.clone();
        lua.create_function(move |_, name: Value| {
            Ok(match clipboard_setting_named(&name) {
                Ok(setting) => (Some(program_clipboard.borrow().value_of(setting)), None),
                Err(mistake) => (None, Some(mistake)),
            })
        })?
    };
    let write_setting = {
        let program_clipboard = program_clipboard.clone();
        lua.create_function(move |_, (name, value): (Value, Value)| {
            let setting = match clipboard_setting_named(&name) {
                Ok(setting) => setting,
                Err(mistake) => return Ok(Some(mistake)),
            };
            Ok(match value {
                Value::Boolean(value) => {
                    program_clipboard.borrow_mut().set(setting, value);
                    None
                }
                other => Some(format!(
                    "cipo.clipboard.{} is true or false, not {}",
                    setting.config_name(),
                    lua_type_for_people(&other)
                )),
            })
        })?
    };
    settings_table.call((read_setting, write_setting))
}

fn clipboard_setting_named(name: &Value) -> Result<ProgramClipboardSettingName, String> {
    let known = || {
        let names = ProgramClipboardSettingName::ALL.iter();
        let names: Vec<_> = names.map(|setting| setting.config_name()).collect();
        names.join(" and ")
    };
    let text = match name {
        Value::String(name) => name.to_string_lossy(),
        other => {
            return Err(format!(
                "cipo.clipboard's settings have names, not {}",
                lua_type_for_people(other)
            ));
        }
    };
    ProgramClipboardSettingName::from_config_name(&text).ok_or_else(|| {
        format!(
            "cipo.clipboard has no setting \"{text}\". It has {}",
            known()
        )
    })
}

/// What `checked` raises as an error, if anything.
fn mistake_in(result: Result<(), String>) -> Option<String> {
    result.err()
}

/// One key, or a list of them. The mistake says what was given instead.
fn each_key(keys: &Value) -> Result<Vec<String>, String> {
    let as_key = |key: &Value| match key {
        Value::String(key) => Ok(key.to_string_lossy()),
        other => Err(format!(
            "keys are a text like \"ctrl+k\" or a list of them, not {}",
            lua_type_for_people(other)
        )),
    };
    match keys {
        Value::Table(list) => list
            .sequence_values::<Value>()
            .map(|key| {
                key.map_err(|error| error.to_string())
                    .and_then(|key| as_key(&key))
            })
            .collect(),
        key => as_key(key).map(|key| vec![key]),
    }
}

fn lua_type_for_people(value: &Value) -> String {
    match value {
        Value::Integer(_) | Value::Number(_) => "a number".into(),
        Value::Boolean(_) => "true or false".into(),
        Value::Nil => "nothing".into(),
        other => format!("a {}", other.type_name()),
    }
}

/// The message alone. Lua's own words for the kind of error, and where it passed through on the lines after,
/// say nothing to the user.
fn first_lines_of(error: &mlua::Error) -> String {
    let text = match error {
        mlua::Error::RuntimeError(message) => message.clone(),
        mlua::Error::SyntaxError { message, .. } => message.clone(),
        mlua::Error::CallbackError { cause, .. } => return first_lines_of(cause),
        other => other.to_string(),
    };
    let message = text.split("\nstack traceback:").next().unwrap_or(&text);
    message.trim().to_owned()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{KeyChord, KeyScope, WindowCommand};

    fn chord(text: &str) -> KeyChord {
        KeyChord::parse(text).unwrap()
    }

    #[test]
    fn sets_deletes_and_clears_keys() {
        let keybinds = keybinds_from_lua(
            r#"
            cipo.keymap.set("everywhere", "ctrl+p", "search.focus_field")
            cipo.keymap.set("tree_row", { "alt+k", "alt+j" }, "tree.move_row_up")
            cipo.keymap.del("everywhere", "ctrl+k")
            cipo.keymap.clear("terminal")
            "#,
            "config.lua",
        )
        .unwrap();
        let command = |scope, keys| keybinds.command_for(scope, chord(keys));
        assert_eq!(
            command(KeyScope::Everywhere, "ctrl+p"),
            Some(WindowCommand::FocusSearchField)
        );
        assert_eq!(command(KeyScope::Everywhere, "ctrl+k"), None);
        assert_eq!(
            command(KeyScope::TreeRow, "alt+j"),
            Some(WindowCommand::MoveTreeRowUp)
        );
        assert_eq!(command(KeyScope::Terminal, "ctrl+shift+c"), None);
        assert_eq!(
            command(KeyScope::OutsideFields, "f2"),
            Some(WindowCommand::RenameNode)
        );
    }

    #[test]
    fn the_config_is_lua_with_everything_lua_has() {
        let keybinds = keybinds_from_lua(
            r#"
            local leader = "alt+"
            for _, key in ipairs({ "up", "down" }) do
                cipo.keymap.del("tree_row", leader .. key)
            end
            "#,
            "config.lua",
        )
        .unwrap();
        assert_eq!(
            keybinds.command_for(KeyScope::TreeRow, chord("alt+up")),
            None
        );
    }

    #[test]
    fn a_mistake_names_its_line() {
        let source = "cipo.keymap.set(\"everywhere\", \"ctrl+p\", \"search.focus_field\")\n\
                      cipo.keymap.set(\"everywhere\", \"ctrl+p\", \"search.focus\")\n";
        let mistake = keybinds_from_lua(source, "/home/leo/.config/cipo/config.lua").unwrap_err();
        assert_eq!(
            mistake,
            "/home/leo/.config/cipo/config.lua:2: \"search.focus\" isn't a command. \
             `cipo default-config` lists them all"
        );
    }

    #[test]
    fn a_syntax_error_names_its_line_too() {
        let mistake =
            keybinds_from_lua("cipo.keymap.set(\n\"everywhere\",,)", "config.lua").unwrap_err();
        assert!(mistake.contains("config.lua:2:"), "{mistake}");
    }

    #[test]
    fn keys_must_be_text() {
        let mistake = keybinds_from_lua(
            "cipo.keymap.set(\"everywhere\", 3, \"settings.toggle\")",
            "config.lua",
        )
        .unwrap_err();
        assert!(mistake.contains("not a number"), "{mistake}");
    }

    #[test]
    fn a_mistake_leaves_every_default_key() {
        let folder = tempfile::tempdir().unwrap();
        let path = folder.path().join("config.lua");
        fs::write(&path, "cipo.keymap.del(\"everywhere\", \"ctrl+k\")\ncipo.clipboard.programs_can_copy = false\ncipo.keymap.set(\"x\", \"f2\", \"node.rename\")").unwrap();
        let loaded = settings_from_config_file(Some(&path));
        assert_eq!(loaded.settings, SettingsFromLua::default());
        let mistake = loaded.mistake.unwrap();
        assert!(
            mistake.contains("config.lua:3: \"x\" isn't a scope"),
            "{mistake}"
        );
        assert!(
            mistake.ends_with("Until it's fixed, every key and setting is as it is by default.")
        );
    }

    #[test]
    fn no_file_is_the_defaults_with_nothing_wrong() {
        let folder = tempfile::tempdir().unwrap();
        let loaded = settings_from_config_file(Some(&folder.path().join("config.lua")));
        assert_eq!(loaded.settings, SettingsFromLua::default());
        assert_eq!(loaded.mistake, None);
    }

    #[test]
    fn the_clipboard_settings_are_set_like_fields() {
        let settings = settings_from_lua(
            "cipo.clipboard.programs_can_copy = false\n\
             cipo.clipboard.show_when_a_program_copies = not cipo.clipboard.programs_can_copy",
            "config.lua",
        )
        .unwrap();
        let expected = ProgramClipboardSettings {
            programs_can_copy_to_clipboard: false,
            show_confirmation_when_a_program_copies: true,
        };
        assert_eq!(settings.program_clipboard, expected);
        assert_eq!(settings.keybinds, Keybinds::default());
    }

    #[test]
    fn a_clipboard_setting_is_true_or_false() {
        let mistake =
            settings_from_lua("\ncipo.clipboard.programs_can_copy = \"no\"", "config.lua")
                .unwrap_err();
        assert_eq!(
            mistake,
            "config.lua:2: cipo.clipboard.programs_can_copy is true or false, not a string"
        );
    }

    #[test]
    fn a_misspelt_clipboard_setting_names_the_real_ones() {
        let mistake =
            settings_from_lua("cipo.clipboard.program_can_copy = false", "config.lua").unwrap_err();
        assert_eq!(
            mistake,
            "config.lua:1: cipo.clipboard has no setting \"program_can_copy\". \
             It has programs_can_copy and show_when_a_program_copies"
        );
        let read = settings_from_lua("local x = cipo.clipboard.on", "config.lua").unwrap_err();
        assert!(
            read.starts_with("config.lua:1: cipo.clipboard has no setting \"on\""),
            "{read}"
        );
    }

    #[test]
    fn the_default_config_changes_nothing() {
        let settings = settings_from_lua(&crate::default_config_lua(), "config.lua").unwrap();
        assert_eq!(settings, SettingsFromLua::default());
    }
}
