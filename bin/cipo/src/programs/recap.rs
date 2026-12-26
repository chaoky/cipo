//! Asks a running agent for a recap, over the socket where its harness takes messages. It costs the user a
//! turn, so only their click on Recap leads here.

use crate::Config;
use anyhow::{Context, Result, ensure};
use harness_client::{NODE_ENV_VAR, PROJECT_ENV_VAR, RECAP_PROMPT};
use std::{
    fs,
    os::unix::fs::{FileTypeExt, MetadataExt},
    path::Path,
    time::Duration,
};
use tokio::{
    io::AsyncWriteExt,
    net::{UnixStream, unix::UCred},
    time::timeout,
};

/// Keys for the terminal wait meanwhile.
const PATIENCE: Duration = Duration::from_secs(1);

/// The harness doesn't answer, so this only says whether the message was handed over.
pub(super) async fn ask(config: &Config, node: &str, socket: &Path) -> Result<()> {
    timeout(PATIENCE, send(config, node, socket)).await?
}

async fn send(config: &Config, node: &str, socket: &Path) -> Result<()> {
    let about = fs::symlink_metadata(socket)?;
    ensure!(about.file_type().is_socket(), "it isn't a socket");
    ensure!(is_own(about.uid()), "it's another user's");
    let mut stream = UnixStream::connect(socket).await?;
    check_listener(config, node, stream.peer_cred()?)?;
    let line = config.harness.message_line(RECAP_PROMPT);
    stream.write_all(line.as_bytes()).await?;
    Ok(stream.shutdown().await?)
}

/// The name of a socket is only a process number, so another session can have it by now.
fn check_listener(config: &Config, node: &str, listener: UCred) -> Result<()> {
    ensure!(is_own(listener.uid()), "another user listens there");
    let pid = listener.pid().context("nobody knows who listens there")?;
    let environment = fs::read(format!("/proc/{pid}/environ"))?;
    let project = config.project.to_string_lossy();
    let is_agent =
        has(&environment, PROJECT_ENV_VAR, &project) && has(&environment, NODE_ENV_VAR, node);
    ensure!(is_agent, "another program listens there");
    Ok(())
}

fn is_own(user: u32) -> bool {
    user == rustix::process::getuid().as_raw()
}

/// Whether a program was started with this variable. Cipó gives each agent its project and node.
fn has(environment: &[u8], name: &str, value: &str) -> bool {
    let wanted = format!("{name}={value}");
    let mut variables = environment.split(|byte| *byte == 0);
    variables.any(|variable| variable == wanted.as_bytes())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_the_whole_variable_counts() {
        let environment = b"CIPO_NODE=7f3a\0OTHER_CIPO_NODE=21bc\0";
        assert!(has(environment, "CIPO_NODE", "7f3a"));
        for other in ["7f3", "7f3ab", "21bc", ""] {
            assert!(!has(environment, "CIPO_NODE", other), "{other}");
        }
    }
}
