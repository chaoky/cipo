use anyhow::{Context, Result};
use std::{env, fs, path::PathBuf};

/// Its folder, among the files for this computer.
pub const PLUGIN: &str = "claude-plugin";

#[derive(Clone, Debug)]
pub struct Config {
    pub project: PathBuf,
    pub socket: PathBuf,
    /// This program, which agents start as their MCP server.
    pub teia: PathBuf,
    /// The user's own.
    pub shell: String,
    /// Idle agents, and those that wait for the user, don't count.
    pub max_working_agents: usize,
    /// Runs in place of `claude` and the shell, for tests.
    pub stand_in: Option<Vec<String>>,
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
            max_working_agents: 9,
            stand_in: None,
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
