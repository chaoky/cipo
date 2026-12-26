//! Says what's wrong with a file of the project, in the order that helps the user: the file's name, the line,
//! and the reason. A path comes first nowhere, because in one line it would hide the rest.

use anyhow::{Error, anyhow};
use serde::de::DeserializeOwned;
use std::{fmt, io, path::Path};

/// Something in a file that Cipó can't use.
#[derive(Debug)]
struct TomlError {
    /// Counted from 1. A field that's missing is on none.
    line: Option<usize>,
    /// What can be there instead is on a line of its own.
    reason: String,
}

pub(crate) fn read_toml<T: DeserializeOwned>(text: &str) -> anyhow::Result<T> {
    toml::from_str(text).map_err(|error| or_conflict(text, TomlError::new(text, &error).into()))
}

/// Git's marks explain every other mistake in a file.
pub(crate) fn or_conflict(text: &str, error: Error) -> Error {
    let marked = text.lines().position(|line| line.starts_with("<<<<<<< "));
    marked.map_or(error, |at| {
        let reason = "git left a conflict here".into();
        let line = Some(at + 1);
        TomlError { line, reason }.into()
    })
}

/// Without the system's numbers.
pub(crate) fn unreadable(error: io::Error) -> Error {
    match error.kind() {
        io::ErrorKind::InvalidData => anyhow!("the file isn't text in UTF-8"),
        kind => anyhow!(kind),
    }
}

/// Puts the file's name before what went wrong with it.
pub(crate) fn in_file(path: &Path, error: &Error) -> Error {
    let name = path.file_name().unwrap_or(path.as_os_str()).display();
    match error.downcast_ref::<TomlError>() {
        Some(TomlError { line: Some(_), .. }) => anyhow!("{name}, {error}"),
        _ => anyhow!("{name}: {error:#}"),
    }
}

impl TomlError {
    fn new(text: &str, error: &toml::de::Error) -> Self {
        let span = error.span().unwrap_or_default();
        let before = text.get(..span.start).unwrap_or_default();
        let is_missing = span.is_empty() && error.message().starts_with("missing");
        Self {
            line: (!is_missing).then(|| before.matches('\n').count() + 1),
            reason: reason(error.message(), key_of(before)),
        }
    }
}

/// The name of the value that starts after this text, or nothing for one in a list.
fn key_of(before: &str) -> &str {
    let key = before.trim_end().strip_suffix('=').unwrap_or_default();
    let key = key.trim_end();
    for quote in ['"', '\''] {
        if let Some(quoted) = key.strip_suffix(quote) {
            return quoted.rsplit(quote).next().unwrap_or_default();
        }
    }
    let is_between = |c: char| c.is_whitespace() || ".,{".contains(c);
    key.rsplit(is_between).next().unwrap_or_default()
}

/// The parser's words, where they'd make sense only to a programmer, as a sentence about the file.
fn reason(message: &str, key: &str) -> String {
    unknown_name(message, key)
        .or_else(|| wrong_type(message, key))
        .unwrap_or_else(|| message.into())
}

/// Something has a name that Cipó doesn't know, or a field isn't there.
fn unknown_name(message: &str, key: &str) -> Option<String> {
    let (problem, rest) = message.split_once(" `")?;
    // The name can hold anything, also what the parser puts around it.
    let (name, possible) = rest.rsplit_once("`, expected ").unwrap_or((rest, ""));
    let name = shown(name.strip_suffix('`').unwrap_or(name));
    let reason = match problem {
        "unknown variant" => format!("\"{name}\" isn't {}", kind_of_value(key)),
        "unknown field" => format!("there is no field \"{name}\""),
        "missing field" => format!("the field \"{name}\" is missing"),
        _ => return None,
    };
    let possible: Vec<_> = possible.split('`').skip(1).step_by(2).collect();
    Some(match possible.is_empty() {
        true => reason,
        false => format!("{reason}\nPossible: {}", possible.join(", ")),
    })
}

/// Fits in the one line that the bar has.
fn shown(name: &str) -> String {
    const LONGEST: usize = 40;
    let mut start: String = name.chars().take(LONGEST).collect();
    if start.len() < name.len() {
        start.push('…');
    }
    let escaped = start.chars().map(|c| match c.is_control() {
        true => c.escape_default().to_string(),
        false => c.into(),
    });
    escaped.collect()
}

/// A number where there should be text, for example.
fn wrong_type(message: &str, key: &str) -> Option<String> {
    let is_wrong = ["invalid type: ", "invalid value: ", "wanted "];
    if !is_wrong.iter().any(|start| message.starts_with(start)) {
        return None;
    }
    let wanted = message.rsplit_once(", expected ");
    let wanted = match wanted.map_or(message, |(_, wanted)| wanted) {
        "usize" | "u64" if message.starts_with("invalid value") => "a positive whole number",
        "usize" | "u64" => "a whole number, without quotes",
        "a boolean" => "true or false, without quotes",
        "a sequence" => "a list in [ ]",
        // A name to choose from is read in a way of its own.
        "a string" | "wanted string or table" => "text in quotes",
        fields if fields == "a map" || fields.starts_with("struct ") => "a group of fields",
        _ if message.starts_with("wanted exactly 1 element") => "text in quotes",
        _ => return None,
    };
    let what = if key.is_empty() { "this" } else { key };
    Some(format!("{} must be {wanted}", shown(what)))
}

fn kind_of_value(key: &str) -> &'static str {
    match key {
        "line" => "a line pattern",
        "color" => "the name of a colour",
        "kind" => "a kind of node",
        "color_theme" => "a colour theme",
        _ => "possible here",
    }
}

impl fmt::Display for TomlError {
    fn fmt(&self, f: &mut fmt::Formatter) -> fmt::Result {
        match self.line {
            Some(line) => write!(f, "line {line}: {}", self.reason),
            None => f.write_str(&self.reason),
        }
    }
}

impl std::error::Error for TomlError {}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{Node, Settings};

    fn settings(text: &str) -> String {
        let error = Settings::parse(text).unwrap_err();
        in_file(Path::new("/a/long/way/cipo.toml"), &error).to_string()
    }

    fn node(text: &str) -> String {
        let error = Node::parse("pay", text).unwrap_err();
        in_file(Path::new("/a/long/way/pay.md"), &error).to_string()
    }

    fn first_line(text: &str) -> &str {
        text.lines().next().unwrap()
    }

    #[test]
    fn the_name_the_line_and_the_reason_come_first() {
        let wavy = settings("# mine\n[edges.needs]\nline = \"wavy\"\n");
        assert_eq!(
            wavy,
            "cipo.toml, line 3: \"wavy\" isn't a line pattern\nPossible: solid, dashes, dash-dot, \
             short-dashes, long-dashes, dense-dots, dash-two-dots, dots"
        );
        for (text, says) in [
            (
                "[edges.x]\ncolor = \"#fff\"",
                "cipo.toml, line 2: \"#fff\" isn't the name of a colour",
            ),
            ("max = 3", "cipo.toml, line 1: there is no field \"max\""),
            (
                "max_working_agents = 0",
                "cipo.toml: max_working_agents is at least 1",
            ),
        ] {
            assert_eq!(first_line(&settings(text)), says);
        }
    }

    #[test]
    fn a_wrong_type_is_told_without_a_programmers_words() {
        for (text, says) in [
            (
                "max_working_agents = \"3\"",
                "max_working_agents must be a whole number, without quotes",
            ),
            (
                "max_working_agents = 3.5",
                "max_working_agents must be a whole number, without quotes",
            ),
            (
                "max_working_agents = -1",
                "max_working_agents must be a positive whole number",
            ),
            ("edges = 3", "edges must be a group of fields"),
            ("edges.needs = 3", "needs must be a group of fields"),
            (
                "edges.\"depends on\" = 3",
                "depends on must be a group of fields",
            ),
            ("edges.x.line = 3", "line must be text in quotes"),
            ("edges.x.line = {}", "line must be text in quotes"),
            ("edges.x.line = [\"dots\"]", "line must be text in quotes"),
            (
                "[max_working_agents]",
                "this must be a whole number, without quotes",
            ),
        ] {
            assert_eq!(settings(text), format!("cipo.toml, line 1: {says}"));
        }
        for (field, says) in [
            ("dir = 3", "dir must be text in quotes"),
            (
                "version = \"a\"",
                "version must be a whole number, without quotes",
            ),
            ("edges = 3", "edges must be a list in [ ]"),
            ("edges = [3]", "this must be a group of fields"),
        ] {
            let text = format!("+++\nkind = \"note\"\ntitle = \"A\"\n{field}\n+++\n");
            assert_eq!(node(&text), format!("pay.md, line 4: {says}"));
        }
    }

    #[test]
    fn a_strange_name_is_quoted_whole_and_on_one_line() {
        let long = "w".repeat(200);
        let cut = format!("{}…", "w".repeat(40));
        for (name, shown) in [
            ("a`b", "a`b"),
            ("a`, `b", "a`, `b"),
            ("a`, expected `b", "a`, expected `b"),
            ("a\\nb\\u0007", "a\\nb\\u{7}"),
            ("", ""),
            (&long, &cut),
        ] {
            let error = settings(&format!("edges.x.line = \"{name}\""));
            let (first, possible) = error.split_once('\n').unwrap();
            assert_eq!(
                first,
                format!("cipo.toml, line 1: \"{shown}\" isn't a line pattern")
            );
            assert!(possible.starts_with("Possible: solid, dashes, "), "{error}");
            let error = settings(&format!("\"{name}\" = 1"));
            assert_eq!(
                error,
                format!(
                    "cipo.toml, line 1: there is no field \"{shown}\"\n\
                     Possible: max_working_agents, sleep_after_minutes, edges, color_theme"
                )
            );
        }
    }

    #[test]
    fn a_value_is_named_however_its_key_is_written() {
        for (text, says) in [
            ("edges.x = {line=\"wavy\"}", "\"wavy\" isn't a line pattern"),
            (
                "edges.x = { line = \"dots\",color=\"wavy\" }",
                "\"wavy\" isn't the name of a colour",
            ),
            (
                "edges.x.color=\"pinkish\"",
                "\"pinkish\" isn't the name of a colour",
            ),
            (
                "edges.x.\"line\" = \"wavy\"",
                "\"wavy\" isn't a line pattern",
            ),
            ("edges.x.'line' = \"wavy\"", "\"wavy\" isn't a line pattern"),
        ] {
            assert_eq!(
                first_line(&settings(text)),
                format!("cipo.toml, line 1: {says}")
            );
        }
    }

    #[test]
    fn a_node_counts_the_lines_of_its_file() {
        for (text, says) in [
            (
                "+++\nkind = \"agnet\"\ntitle = \"A\"\n+++\n",
                "pay.md, line 2: \"agnet\" isn't a kind of node",
            ),
            (
                "+++\nkind = \"note\"\n+++\n",
                "pay.md: the field \"title\" is missing",
            ),
            (
                "+++\nkind = \"note\"\ntitle = \"A\n+++\n",
                "pay.md, line 3: invalid basic string, expected `\"`",
            ),
            (
                "kind = \"note\"",
                "pay.md: the file must start with a `+++` line",
            ),
        ] {
            assert_eq!(first_line(&node(text)), says);
        }
    }
}
