use anyhow::{Context, Result};
use harness_client::Harness;
use std::{
    env, fs,
    path::{Path, PathBuf},
};

#[derive(Clone, Debug)]
pub struct Config {
    pub project: PathBuf,
    pub socket: PathBuf,
    /// This program, which agents start as their MCP server.
    pub cipo: PathBuf,
    /// The user's own.
    pub shell: String,
    /// Runs in place of the harness and the shell, for tests.
    pub stand_in: Option<Vec<String>>,
    /// The program that agents run in.
    pub harness: Harness,
    /// Where the harness keeps its transcripts.
    pub harness_folder: PathBuf,
    /// The user's `config.lua`, which changes the keys and says which projects sync with their PDS. None for the
    /// defaults, as in tests: `run` sets it.
    pub keybinds_config_file: Option<PathBuf>,
    /// Where the sign-in to the user's PDS is kept. None, as in tests, never signs in.
    pub note_sync_session_file: Option<PathBuf>,
}

impl Config {
    /// Where the files that the harness reads as it starts are written.
    pub fn setup(&self) -> PathBuf {
        self.project
            .join(".cipo/.local")
            .join(self.harness.setup_folder())
    }

    /// The same, for another project that the window opens in its place.
    pub fn for_project(&self, project: &Path) -> Self {
        Self {
            project: project.to_owned(),
            ..self.clone()
        }
    }

    pub fn new(folder: PathBuf) -> Result<Self> {
        let harness = Harness::default();
        Ok(Self {
            project: folder
                .canonicalize()
                .with_context(|| format!("{} can't be opened", folder.display()))?,
            socket: env::var_os(harness_client::REX_SOCKET_ENV_VAR)
                .map_or_else(rex_client::socket_path, Into::into),
            cipo: this_program()?,
            shell: user_shell(),
            stand_in: None,
            harness,
            harness_folder: harness.data_folder(),
            keybinds_config_file: None,
            note_sync_session_file: None,
        })
    }
}

/// This computer's list of projects, in Cipó's folder of the user's config folder: `$XDG_CONFIG_HOME/cipo`, or
/// `~/.config/cipo` when that isn't set.
pub(crate) fn projects_on_this_computer_file() -> Option<PathBuf> {
    let config = env::var_os("XDG_CONFIG_HOME")
        .map(PathBuf::from)
        .filter(|folder| folder.is_absolute())
        .or_else(|| env::var_os("HOME").map(|home| PathBuf::from(home).join(".config")))?;
    Some(
        config
            .join("cipo")
            .join(cipo_core::PROJECTS_ON_THIS_COMPUTER_FILE_NAME),
    )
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
