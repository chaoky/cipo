use anyhow::{Context, Result};
use claude::summary;
use std::{env, fs, path::PathBuf, time::Duration};

/// Its folder, among the files for this computer.
pub const PLUGIN: &str = "claude-plugin";

/// How long Claude may take to write a summary.
const PATIENCE: Duration = Duration::from_secs(180);
/// How long to try to save a summary before it's put aside. By then it's paid for.
const SAVING: Duration = Duration::from_secs(20);

#[derive(Clone, Debug)]
pub struct Config {
    pub project: PathBuf,
    pub socket: PathBuf,
    /// This program, which agents start as their MCP server.
    pub teia: PathBuf,
    /// The user's own.
    pub shell: String,
    /// Runs in place of `claude` and the shell, for tests.
    pub stand_in: Option<Vec<String>>,
    /// Where Claude Code keeps its transcripts.
    pub claude_folder: PathBuf,
    pub summary_patience: Duration,
    pub saving_patience: Duration,
    /// Runs in place of the `claude` that writes summaries. In a build for tests there's no other way to get
    /// one, because each costs something.
    pub summary_stand_in: Option<PathBuf>,
}

impl Config {
    /// Where the plugin for Claude Code is written.
    pub fn plugin(&self) -> PathBuf {
        self.project.join(".teia/.local").join(PLUGIN)
    }

    pub fn new(folder: PathBuf) -> Result<Self> {
        Ok(Self {
            project: folder
                .canonicalize()
                .with_context(|| format!("{} can't be opened", folder.display()))?,
            socket: env::var_os(claude::SOCKET).map_or_else(rex::socket_path, Into::into),
            teia: this_program()?,
            shell: user_shell(),
            stand_in: None,
            claude_folder: claude::config_folder(),
            summary_patience: PATIENCE,
            saving_patience: SAVING,
            summary_stand_in: env::var_os(summary::STAND_IN)
                .filter(|_| summary::IS_FOR_TESTS)
                .map(Into::into),
        })
    }
}

/// Linux marks the path of a program that was replaced while it runs, as a rebuild does.
fn this_program() -> Result<PathBuf> {
    let path = env::current_exe()?;
    let replaced = path.to_str().and_then(|p| p.strip_suffix(" (deleted)"));
    Ok(replaced.map(PathBuf::from).unwrap_or(path))
}

/// The account's own shell. `SHELL` can be another one, as it is inside `devenv shell`.
fn user_shell() -> String {
    account_shell()
        .or_else(|| env::var("SHELL").ok())
        .unwrap_or_else(|| "/bin/sh".into())
}

fn account_shell() -> Option<String> {
    let accounts = fs::read_to_string("/etc/passwd").ok()?;
    shell_of(&env::var("USER").ok()?, &accounts)
}

/// The last field of the user's line.
fn shell_of(user: &str, accounts: &str) -> Option<String> {
    let line = accounts
        .lines()
        .find(|line| line.split(':').next() == Some(user))?;
    let shell = line.rsplit(':').next()?;
    (!shell.is_empty()).then(|| shell.to_owned())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn finds_the_shell_of_the_account() {
        let accounts = "root:x:0:0::/root:/bin/bash\nana:x:1:1::/home/ana:/bin/fish\nbo:x:2:2::/:";
        assert_eq!(shell_of("ana", accounts).as_deref(), Some("/bin/fish"));
        assert_eq!(shell_of("an", accounts), None);
        assert_eq!(shell_of("bo", accounts), None);
    }
}
