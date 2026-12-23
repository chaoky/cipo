use crate::Size;
use serde_json::{Map, Value, json};
use std::path::PathBuf;

/// What to run in a new terminal.
#[derive(Clone, Debug, Default)]
pub struct Spawn {
    pub label: String,
    pub program: Program,
    pub cwd: PathBuf,
    pub env: Vec<(String, String)>,
    /// Typed in once the program is ready.
    pub typed: String,
    pub size: Option<Size>,
    pub theme: Option<Theme>,
}

#[derive(Clone, Debug)]
pub enum Program {
    /// Run by the user's own shell, so that it's found as it would be in a terminal.
    InShell(Vec<String>),
    Direct(Vec<String>),
}

impl Default for Program {
    /// Just the shell.
    fn default() -> Self {
        Self::InShell(vec![])
    }
}

pub type Rgb = [u8; 3];

/// The colours a program sees when it asks for the terminal's own.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Theme {
    pub foreground: Rgb,
    pub background: Rgb,
    pub cursor: Rgb,
}

impl Spawn {
    /// Rex's options, without those that keep their default.
    pub(crate) fn options(&self) -> Value {
        let always = json!({
            "cwd": self.cwd,
            "env": self.env.iter().cloned().collect::<std::collections::HashMap<_, _>>(),
            // Keeps the last output on screen when the program ends.
            "exit": { "on_completion": false },
        });
        let typed = (!self.typed.is_empty()).then(|| json!({ "initial_input": self.typed }));
        let size = self.size.map(|size| json!({ "size": size.json() }));
        let theme = self.theme.map(|theme| json!({ "theme": theme.json() }));
        merge([Some(always), Some(self.program.json()), typed, size, theme])
    }
}

impl Program {
    fn json(&self) -> Value {
        match self {
            Self::InShell(command) if command.is_empty() => json!({}),
            Self::InShell(command) => json!({ "command": command }),
            // Without a shell there is nothing to log in with, and some programs fail to start.
            Self::Direct(command) => json!({ "command": command, "shell": "none", "login": false }),
        }
    }
}

impl Theme {
    fn json(self) -> Value {
        json!({
            "foreground": hex(self.foreground),
            "background": hex(self.background),
            "cursor": hex(self.cursor),
            "scheme": "dark",
        })
    }
}

fn hex([r, g, b]: Rgb) -> String {
    format!("#{r:02x}{g:02x}{b:02x}")
}

fn merge(objects: impl IntoIterator<Item = Option<Value>>) -> Value {
    let fields = objects
        .into_iter()
        .flatten()
        .filter_map(|object| match object {
            Value::Object(fields) => Some(fields),
            _ => None,
        });
    Value::Object(fields.flatten().collect::<Map<_, _>>())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn leaves_out_what_keeps_its_default() {
        let options = Spawn::default().options();
        for name in [
            "command",
            "shell",
            "login",
            "initial_input",
            "size",
            "theme",
        ] {
            assert!(options.get(name).is_none(), "{name}");
        }
    }

    #[test]
    fn a_direct_program_needs_no_login() {
        let spawn = Spawn {
            program: Program::Direct(vec!["top".into()]),
            theme: Some(Theme {
                foreground: [255, 227, 233],
                background: [33, 6, 18],
                cursor: [255, 216, 74],
            }),
            ..Default::default()
        };
        let options = spawn.options();
        assert_eq!(options["shell"], "none");
        assert_eq!(options["login"], false);
        assert_eq!(options["theme"]["background"], "#210612");
    }
}
