//! A Rex server for one test, apart from the user's own, and a connection to it that can be cut.

use crate::{Block, Client, ProgramToRun, SpawnRequest};
use anyhow::{Context, Result, bail};
use serde_json::json;
use std::{
    os::unix::fs::DirBuilderExt,
    path::{Path, PathBuf},
    process::Stdio,
    sync::{
        Arc,
        atomic::{AtomicBool, Ordering},
    },
    time::Duration,
};
use tokio::{
    io::{AsyncReadExt, AsyncWriteExt},
    net::{
        UnixListener, UnixStream,
        unix::{OwnedReadHalf, OwnedWriteHalf},
    },
    process::{Child, Command},
    sync::watch,
};

/// How a terminal's snapshot begins.
const SNAPSHOT: &[u8] = b"GHOSTSNP";

pub struct Server {
    folder: tempfile::TempDir,
    process: Child,
}

impl Server {
    /// Needs `rex` on the `PATH`.
    pub async fn start() -> Result<Self> {
        let folder = tempfile::Builder::new().prefix("cipo-rex-").tempdir()?;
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
        let faults = Arc::new(Faults::default());
        let relay = Relay {
            path,
            cut: cut.clone(),
            faults: faults.clone(),
        };
        let server = self.socket();
        tokio::spawn(async move {
            while let Ok((client, _)) = listener.accept().await {
                if faults.refuse.swap(false, Ordering::Relaxed) {
                    let _ = cut.send(());
                    // The others are gone before this one hears of it.
                    tokio::time::sleep(Duration::from_millis(200)).await;
                    continue;
                }
                tokio::spawn(join(client, server.clone(), cuts.clone(), faults.clone()));
            }
        });
        Ok(relay)
    }
}

/// What goes wrong next, once.
#[derive(Default)]
struct Faults {
    refuse: AtomicBool,
    garble: AtomicBool,
}

/// Passes everything between a client and the server, until the next cut.
async fn join(
    client: UnixStream,
    server: PathBuf,
    mut cuts: watch::Receiver<()>,
    faults: Arc<Faults>,
) {
    cuts.mark_unchanged();
    let Ok(server) = UnixStream::connect(server).await else {
        return;
    };
    let (mut from_client, to_client) = client.into_split();
    let (from_server, mut to_server) = server.into_split();
    tokio::select! {
        _ = tokio::io::copy(&mut from_client, &mut to_server) => {}
        _ = answers(from_server, to_client, &faults) => {}
        _ = cuts.changed() => {}
    }
}

/// From the server to the client.
async fn answers(
    mut from: OwnedReadHalf,
    mut to: OwnedWriteHalf,
    faults: &Faults,
) -> std::io::Result<()> {
    let mut buffer = vec![0; 64 * 1024];
    loop {
        let count = from.read(&mut buffer).await?;
        if count == 0 {
            return Ok(());
        }
        let bytes = &mut buffer[..count];
        let mut starts = bytes.windows(SNAPSHOT.len());
        if let Some(at) = starts.position(|start| start == SNAPSHOT)
            && faults.garble.swap(false, Ordering::Relaxed)
        {
            bytes[at..at + SNAPSHOT.len()].fill(b'?');
        }
        to.write_all(bytes).await?;
    }
}

pub struct Relay {
    pub path: PathBuf,
    cut: watch::Sender<()>,
    faults: Arc<Faults>,
}

impl Relay {
    /// Drops every connection. New ones are accepted.
    pub fn cut(&self) {
        let _ = self.cut.send(());
    }

    /// Drops every connection when the next one is made, and that one too.
    pub fn cut_at_next(&self) {
        self.faults.refuse.store(true, Ordering::Relaxed);
    }

    /// Spoils the next terminal's snapshot.
    pub fn garble_next(&self) {
        self.faults.garble.store(true, Ordering::Relaxed);
    }
}

/// A plain shell that behaves the same on every computer.
pub fn plain_shell() -> SpawnRequest {
    SpawnRequest {
        label: "test".into(),
        program: ProgramToRun::Direct(vec!["/bin/sh".into()]),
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
    bail!("the terminal never got there. It shows:\n{text}")
}
