//! Reads the user's `config.lua`, whose `cipo.keymap` calls change the default keys, and whose
//! `cipo.sync.atproto` says which projects sync with their PDS.
//!
//! The file runs once, when the window opens. A mistake in it leaves every default key as it is, so the window
//! never starts with half a config, and the mistake is shown with its line.

use crate::{AtprotoNoteSyncConfig, DEFAULT_MINUTES_BETWEEN_SYNCS, Keybinds};
use mlua::{Function, Lua, Table, Value};
use std::{
    cell::RefCell,
    env, fs,
    io::ErrorKind,
    path::{Path, PathBuf},
    rc::Rc,
};

/// The keys to use, the sync with the user's PDS, and what was wrong with the config if they're the defaults
/// because of it.
#[derive(Debug)]
pub struct SettingsFromConfigFile {
    pub keybinds: Keybinds,
    /// `None` without `cipo.sync.atproto{…}`: nothing syncs.
    pub atproto_note_sync: Option<AtprotoNoteSyncConfig>,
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

/// The defaults, as changed by the config file. Without a file, they're the defaults, and nothing syncs.
pub fn settings_from_config_file(path: Option<&Path>) -> SettingsFromConfigFile {
    let defaults = |mistake: Option<String>| SettingsFromConfigFile {
        keybinds: Keybinds::default(),
        atproto_note_sync: None,
        mistake,
    };
    let with_mistake = |mistake: String| {
        defaults(Some(format!(
            "{mistake}. Until it's fixed, every key is as it is by default, and nothing syncs."
        )))
    };
    let Some(path) = path else {
        return defaults(None);
    };
    match fs::read_to_string(path) {
        Ok(source) => match settings_from_lua(&source, &path.display().to_string()) {
            Ok((keybinds, atproto_note_sync)) => SettingsFromConfigFile {
                keybinds,
                atproto_note_sync,
                mistake: None,
            },
            Err(mistake) => with_mistake(mistake),
        },
        Err(error) if error.kind() == ErrorKind::NotFound => defaults(None),
        Err(error) => with_mistake(format!("{} can't be read: {error}", path.display())),
    }
}

/// Runs a config and gives the keys it leaves. The mistake starts with the file's name and the line.
pub fn keybinds_from_lua(source: &str, file_name: &str) -> Result<Keybinds, String> {
    settings_from_lua(source, file_name).map(|(keybinds, _)| keybinds)
}

/// The same, with what `cipo.sync.atproto` says.
pub fn settings_from_lua(
    source: &str,
    file_name: &str,
) -> Result<(Keybinds, Option<AtprotoNoteSyncConfig>), String> {
    let keybinds = Rc::new(RefCell::new(Keybinds::default()));
    let atproto_note_sync = Rc::new(RefCell::new(None));
    let lua = Lua::new();
    let run = || -> mlua::Result<()> {
        let cipo = cipo_table(&lua, &keybinds, &atproto_note_sync)?;
        lua.globals().set("cipo", cipo)?;
        lua.load(source).set_name(format!("@{file_name}")).exec()
    };
    run().map_err(|error| first_lines_of(&error))?;
    let keybinds = keybinds.borrow().clone();
    let atproto_note_sync = atproto_note_sync.borrow().clone();
    Ok((keybinds, atproto_note_sync))
}

/// `cipo.keymap.set`, `del` and `clear`, and `cipo.sync.atproto`. Each Rust function answers with what's wrong, if
/// anything, and `checked` turns that into a Lua error that names the line of the config that called it.
fn cipo_table(
    lua: &Lua,
    keybinds: &Rc<RefCell<Keybinds>>,
    atproto_note_sync: &Rc<RefCell<Option<AtprotoNoteSyncConfig>>>,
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
    let atproto = {
        let atproto_note_sync = atproto_note_sync.clone();
        lua.create_function(move |_, settings: Value| {
            Ok(mistake_in(atproto_note_sync_from_lua(&settings).map(
                |settings| {
                    *atproto_note_sync.borrow_mut() = Some(settings);
                },
            )))
        })?
    };
    let sync = lua.create_table()?;
    sync.set("atproto", checked.call::<Function>(atproto)?)?;
    let cipo = lua.create_table()?;
    cipo.set("keymap", keymap)?;
    cipo.set("sync", sync)?;
    Ok(cipo)
}

/// `cipo.sync.atproto({ pds = …, handle = …, projects = { ["~/notes"] = "notes" }, minutes_between_syncs = 5 })`.
fn atproto_note_sync_from_lua(settings: &Value) -> Result<AtprotoNoteSyncConfig, String> {
    let Value::Table(settings) = settings else {
        return Err(format!(
            "cipo.sync.atproto takes a table, as in {{ pds = \"https://pds.example.com\", handle = \"you.example.com\" }}, not {}",
            lua_type_for_people(settings)
        ));
    };
    const FIELDS: [&str; 5] = [
        "pds",
        "handle",
        "projects",
        "minutes_between_syncs",
        "oauth_client_metadata_url",
    ];
    for pair in settings.pairs::<Value, Value>() {
        let (key, _) = pair.map_err(|error| error.to_string())?;
        let name = match &key {
            Value::String(name) => name.to_string_lossy(),
            other => lua_type_for_people(other),
        };
        if !FIELDS.contains(&name.as_str()) {
            return Err(format!(
                "cipo.sync.atproto has no field {name}. It has {}",
                FIELDS.join(", ")
            ));
        }
    }
    let text = |name: &str| -> Result<Option<String>, String> {
        match settings
            .get::<Value>(name)
            .map_err(|error| error.to_string())?
        {
            Value::Nil => Ok(None),
            Value::String(text) => Ok(Some(text.to_string_lossy())),
            other => Err(format!(
                "{name} is a text, not {}",
                lua_type_for_people(&other)
            )),
        }
    };
    let required =
        |name: &str| text(name)?.ok_or_else(|| format!("cipo.sync.atproto needs {name}"));
    let pds_url = required("pds")?;
    let handle = required("handle")?;
    if let Some(mistake) = mistake_in_pds_url(&pds_url).or_else(|| mistake_in_handle(&handle)) {
        return Err(mistake);
    }
    let oauth_client_metadata_url = text("oauth_client_metadata_url")?;
    if let Some(url) = &oauth_client_metadata_url
        && !url.starts_with("https://")
    {
        return Err(format!(
            "oauth_client_metadata_url starts with https://, not \"{url}\""
        ));
    }
    Ok(AtprotoNoteSyncConfig {
        pds_url,
        handle,
        space_key_by_project_folder: projects_from_lua(settings)?,
        minutes_between_syncs: minutes_from_lua(settings)?,
        oauth_client_metadata_url,
    })
}

fn projects_from_lua(settings: &Table) -> Result<Vec<(PathBuf, String)>, String> {
    let projects = match settings
        .get::<Value>("projects")
        .map_err(|error| error.to_string())?
    {
        Value::Nil => return Ok(vec![]),
        Value::Table(projects) => projects,
        other => {
            return Err(format!(
                "projects is a table of folders and spaces, as in {{ [\"~/notes\"] = \"notes\" }}, not {}",
                lua_type_for_people(&other)
            ));
        }
    };
    projects
        .pairs::<Value, Value>()
        .map(|pair| {
            let (folder, key) = pair.map_err(|error| error.to_string())?;
            match (folder, key) {
                (Value::String(folder), Value::String(key)) => {
                    let key = key.to_string_lossy();
                    match mistake_in_space_key(&key) {
                        Some(mistake) => Err(mistake),
                        None => Ok((PathBuf::from(folder.to_string_lossy()), key)),
                    }
                }
                _ => Err("projects names each folder with the key of its space, as in [\"~/notes\"] = \"notes\"".into()),
            }
        })
        .collect()
}

fn minutes_from_lua(settings: &Table) -> Result<u32, String> {
    match settings
        .get::<Value>("minutes_between_syncs")
        .map_err(|error| error.to_string())?
    {
        Value::Nil => Ok(DEFAULT_MINUTES_BETWEEN_SYNCS),
        Value::Integer(minutes) if minutes >= 0 => {
            u32::try_from(minutes).map_err(|_| "minutes_between_syncs is too big".into())
        }
        other => Err(format!(
            "minutes_between_syncs is a whole number of minutes, 0 or more, not {}",
            lua_type_for_people(&other)
        )),
    }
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

/// What a value of `cipo.sync.atproto` can't be, for the config's mistake.
pub(crate) fn mistake_in_pds_url(url: &str) -> Option<String> {
    let is_local = url.starts_with("http://127.0.0.1") || url.starts_with("http://localhost");
    (!url.starts_with("https://") && !is_local).then(|| {
        format!("pds is an address that starts with https://, such as \"https://pds.example.com\", not \"{url}\"")
    })
}

pub(crate) fn mistake_in_handle(handle: &str) -> Option<String> {
    let is_domain = handle.contains('.')
        && !handle.starts_with('@')
        && handle
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || c == '.' || c == '-');
    (!is_domain).then(|| {
        format!("handle is a domain such as \"you.example.com\", without @, not \"{handle}\"")
    })
}

/// A space key is a record key: letters, digits and `.-_:~`.
pub(crate) fn mistake_in_space_key(key: &str) -> Option<String> {
    let allowed = |c: char| c.is_ascii_alphanumeric() || ".-_:~".contains(c);
    let is_key =
        (1..=512).contains(&key.len()) && key.chars().all(allowed) && key != "." && key != "..";
    (!is_key).then(|| format!("\"{key}\" can't name a space: use letters, digits and .-_:~"))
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
        fs::write(&path, "cipo.keymap.del(\"everywhere\", \"ctrl+k\")\ncipo.keymap.set(\"x\", \"f2\", \"node.rename\")").unwrap();
        let loaded = settings_from_config_file(Some(&path));
        assert_eq!(loaded.keybinds, Keybinds::default());
        let mistake = loaded.mistake.unwrap();
        assert!(
            mistake.contains("config.lua:2: \"x\" isn't a scope"),
            "{mistake}"
        );
        assert!(
            mistake.ends_with(
                "Until it's fixed, every key is as it is by default, and nothing syncs."
            )
        );
    }

    #[test]
    fn no_file_is_the_defaults_with_nothing_wrong() {
        let folder = tempfile::tempdir().unwrap();
        let loaded = settings_from_config_file(Some(&folder.path().join("config.lua")));
        assert_eq!(loaded.keybinds, Keybinds::default());
        assert_eq!(loaded.mistake, None);
    }

    #[test]
    fn the_default_config_changes_nothing() {
        let keybinds = keybinds_from_lua(&crate::default_config_lua(), "config.lua").unwrap();
        assert_eq!(keybinds, Keybinds::default());
    }

    #[test]
    fn the_sync_section_names_the_pds_the_handle_and_each_projects_space() {
        let (_, sync) = settings_from_lua(
            r#"
            cipo.sync.atproto({
                pds = "https://pds.example.com",
                handle = "you.example.com",
                projects = { ["~/notes"] = "notes", ["/srv/shop"] = "bike-shop" },
                minutes_between_syncs = 0,
            })
            "#,
            "config.lua",
        )
        .unwrap();
        let sync = sync.unwrap();
        assert_eq!(sync.pds_url, "https://pds.example.com");
        assert_eq!(sync.handle, "you.example.com");
        assert_eq!(sync.minutes_between_syncs, 0);
        let mut projects = sync.space_key_by_project_folder.clone();
        projects.sort();
        assert_eq!(
            projects,
            [
                (PathBuf::from("/srv/shop"), "bike-shop".to_owned()),
                (PathBuf::from("~/notes"), "notes".to_owned())
            ]
        );
        let (_, none) = settings_from_lua("", "config.lua").unwrap();
        assert_eq!(none, None);
    }

    #[test]
    fn a_mistake_in_the_sync_section_names_its_line_and_what_is_wrong() {
        let mistake = |source: &str| settings_from_lua(source, "config.lua").unwrap_err();
        assert_eq!(
            mistake(
                "cipo.sync.atproto({ pds = \"pds.example.com\", handle = \"you.example.com\" })"
            ),
            "config.lua:1: pds is an address that starts with https://, such as \"https://pds.example.com\", not \"pds.example.com\""
        );
        assert!(
            mistake("\ncipo.sync.atproto({ handle = \"you.example.com\" })")
                .starts_with("config.lua:2: cipo.sync.atproto needs pds")
        );
        assert!(mistake("cipo.sync.atproto({ pds = \"https://p.example\", handle = \"h.example\", password = \"x\" })").contains("has no field password"));
        assert!(mistake("cipo.sync.atproto({ pds = \"https://p.example\", handle = \"h.example\", projects = { [\"~/n\"] = \"my notes\" } })").contains("can't name a space"));
    }

    #[test]
    fn mistakes_say_what_a_value_should_be() {
        assert!(mistake_in_pds_url("pds.example.com").is_some());
        assert!(mistake_in_pds_url("https://pds.example.com").is_none());
        assert!(mistake_in_handle("@you.example.com").is_some());
        assert!(mistake_in_handle("you.example.com").is_none());
        assert!(mistake_in_space_key("my notes").is_some());
    }
}
