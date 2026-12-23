//! A Rex server for one test, apart from the user's own, and a connection to it that can be cut.

use crate::{Block, Client, Spawn, TERMINAL};
use anyhow::{Context, Result, bail};
use serde_json::json;
use std::{
    os::unix::fs::DirBuilderExt,
    path::{Path, PathBuf},
    process::Stdio,
    time::Duration,
};
use tokio::{
    net::{UnixListener, UnixStream},
    process::{Child, Command},
    sync::watch,
};

pub struct Server {
    folder: tempfile::TempDir,
    process: Child,
}

impl Server {
    /// Needs `rex` on the `PATH`.
    pub async fn start() -> Result<Self> {
        let folder = tempfile::Builder::new().prefix("teia-rex-").tempdir()?;
        let at = |name: &str| folder.path().join(name);
        for name in ["run", "state", "home"] {
            // Rex passes over a runtime folder that others can read, and would use the real one.
            std::fs::DirBuilder::new().mode(0o700).create(at(name))?;
        }
        std::fs::write(at("empty.lua"), "")?;
        let process = Self::command(folder.path())?;
        let mut server = Self { folder, process };
        server.ready().await?;
        Ok(server)
    }

    fn command(folder: &Path) -> Result<Child> {
        Command::new("rex")
            .args(["server", "run", "--state-dir"])
            .arg(folder.join("state"))
            .arg("--config")
            .arg(folder.join("empty.lua"))
            .arg("--listen")
            .arg(format!("unix://{}", folder.join("rex.sock").display()))
            // Nothing of the user's: not their shell's startup files, nor their server.
            .env("HOME", folder.join("home"))
            .env("SHELL", "/bin/sh")
            .env("XDG_RUNTIME_DIR", folder.join("run"))
            .env("XDG_STATE_HOME", folder.join("state"))
            .env("XDG_CONFIG_HOME", folder.join("home"))
            .env("XDG_DATA_HOME", folder.join("home"))
            .env("XDG_CACHE_HOME", folder.join("home"))
            .env_remove("REX_SERVER")
            .env_remove("REX_SESSION")
            .env_remove("REX_BLOCK")
            .env_remove("REX_CONFIG")
            .env_remove("REX")
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .kill_on_drop(true)
            .spawn()
            .context("these tests need `rex` on the PATH")
    }

    async fn ready(&mut self) -> Result<()> {
        for _ in 0..200 {
            if Client::connect(&self.socket()).await.is_ok() {
                return Ok(());
            }
            if let Some(status) = self.process.try_wait()? {
                bail!("the Rex server stopped: {status}");
            }
            tokio::time::sleep(Duration::from_millis(50)).await;
        }
        bail!("the Rex server didn't start")
    }

    pub async fn restart(&mut self) -> Result<()> {
        // Politely, so that it saves its sessions as it would on a reboot.
        let pid = self.process.id().context("already stopped")?;
        Command::new("kill").arg(pid.to_string()).status().await?;
        self.process.wait().await?;
        self.process = Self::command(self.folder.path())?;
        self.ready().await
    }

    pub fn socket(&self) -> PathBuf {
        self.folder.path().join("rex.sock")
    }

    /// A second way in, which can be cut.
    pub fn relay(&self) -> Result<Relay> {
        let path = self.folder.path().join("relay.sock");
        let listener = UnixListener::bind(&path)?;
        let (cut, cuts) = watch::channel(());
        let server = self.socket();
        tokio::spawn(async move {
            while let Ok((mut client, _)) = listener.accept().await {
                let (server, mut cuts) = (server.clone(), cuts.clone());
                cuts.mark_unchanged();
                tokio::spawn(async move {
                    if let Ok(mut server) = UnixStream::connect(server).await {
                        tokio::select! {
                            _ = tokio::io::copy_bidirectional(&mut client, &mut server) => {}
                            _ = cuts.changed() => {}
                        }
                    }
                });
            }
        });
        Ok(Relay { path, cut })
    }
}

pub struct Relay {
    pub path: PathBuf,
    cut: watch::Sender<()>,
}

impl Relay {
    /// Drops every connection. New ones are accepted.
    pub fn cut(&self) {
        let _ = self.cut.send(());
    }
}

/// A plain shell that behaves the same on every computer.
pub fn plain_shell() -> Spawn {
    Spawn {
        label: "test".into(),
        command: vec!["/bin/sh".into()],
        shell: Some("none".into()),
        env: vec![("PS1".into(), "$ ".into()), ("ENV".into(), String::new())],
        ..Default::default()
    }
}

/// Waits until the terminal's text passes the test, and returns it.
pub async fn text_when(
    client: &Client,
    block: &Block,
    test: impl Fn(&str) -> bool,
) -> Result<String> {
    let mut text = String::new();
    for _ in 0..100 {
        let answer = client
            .method(block, "format", json!({ "format": "text" }))
            .await?;
        text = answer["content"].as_str().unwrap_or_default().to_owned();
        if test(&text) {
            return Ok(text);
        }
        tokio::time::sleep(Duration::from_millis(50)).await;
    }
    bail!("the {TERMINAL} never got there. It shows:\n{text}")
}
