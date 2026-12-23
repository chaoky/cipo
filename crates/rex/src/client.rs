use anyhow::{Context, Result, anyhow, bail};
use futures_util::{SinkExt, StreamExt};
use serde_json::{Value, json};
use std::{
    collections::HashMap,
    path::{Path, PathBuf},
    sync::{
        Arc, Mutex,
        atomic::{AtomicU64, Ordering},
    },
    time::Duration,
};
use tokio::{
    net::UnixStream,
    sync::{mpsc, oneshot},
};
use tokio_tungstenite::{
    WebSocketStream, client_async,
    tungstenite::{Message, client::IntoClientRequest},
};

/// The revision of Rex's API this was written for, from Rex 1.0.1.
const API_REVISION: u32 = 31;
const TIMEOUT: Duration = Duration::from_secs(10);

/// Where the user's own Rex server listens.
pub fn socket_path() -> PathBuf {
    let run = std::env::var_os("XDG_RUNTIME_DIR").unwrap_or_else(|| "/tmp".into());
    Path::new(&run).join("rex/server.sock")
}

pub(crate) async fn websocket(
    socket: &Path,
    path: &str,
    protocol: &str,
) -> Result<WebSocketStream<UnixStream>> {
    let mut request = format!("ws://rex{path}").into_client_request()?;
    request
        .headers_mut()
        .insert("Sec-WebSocket-Protocol", protocol.parse()?);
    let stream = UnixStream::connect(socket)
        .await
        .context("Rex isn't running. Start it with: rex server start")?;
    Ok(client_async(request, stream).await?.0)
}

/// Rex's events, in order. The channel closes when the connection does.
pub type Events = mpsc::UnboundedReceiver<Value>;

type Waiting = Arc<Mutex<HashMap<String, oneshot::Sender<Result<Value>>>>>;

/// A control connection. Clones share it.
#[derive(Clone)]
pub struct Client {
    requests: mpsc::UnboundedSender<Message>,
    waiting: Waiting,
    next: Arc<AtomicU64>,
    pub(crate) socket: Arc<Path>,
}

impl Client {
    pub async fn connect(socket: &Path) -> Result<(Self, Events)> {
        let mut ws = websocket(socket, "/api/control", "rex.control.v1").await?;
        let hello = json!({
            "type": "hello",
            "client": {
                "kind": "cli",
                "platform": std::env::consts::OS,
                "name": "teia",
                "version": env!("CARGO_PKG_VERSION"),
            },
            "api_revision": API_REVISION,
        });
        ws.send(Message::text(hello.to_string())).await?;
        let answer = tokio::time::timeout(TIMEOUT, ws.next())
            .await?
            .context("Rex closed the connection")??;
        let welcome: Value = serde_json::from_str(answer.to_text()?)?;
        if welcome["type"] != "welcome" {
            bail!("Rex refused the connection: {welcome}");
        }

        let (requests, mut outgoing) = mpsc::unbounded_channel();
        let (events, incoming) = mpsc::unbounded_channel();
        let waiting = Waiting::default();
        let client = Self {
            requests,
            waiting: waiting.clone(),
            next: Arc::default(),
            socket: socket.into(),
        };
        tokio::spawn(async move {
            loop {
                tokio::select! {
                    message = outgoing.recv() => match message {
                        Some(message) => if ws.send(message).await.is_err() { break },
                        // Every clone of the client is gone.
                        None => break,
                    },
                    message = ws.next() => match message {
                        Some(Ok(Message::Text(text))) => {
                            if let Ok(value) = serde_json::from_str::<Value>(&text) {
                                route(value, &waiting, &events);
                            }
                        }
                        Some(Ok(Message::Close(_)) | Err(_)) | None => break,
                        Some(Ok(_)) => {}
                    },
                }
            }
            // Dropping the senders tells everyone who still waits.
            waiting.lock().unwrap().clear();
        });
        Ok((client, incoming))
    }

    pub async fn call(&self, method: &str, payload: Value) -> Result<Value> {
        let id = format!("teia-{}", self.next.fetch_add(1, Ordering::Relaxed));
        let (answer, answered) = oneshot::channel();
        self.waiting.lock().unwrap().insert(id.clone(), answer);
        let request = json!({
            "type": "request", "id": id, "method": method, "payload": payload,
        });
        let sent = self.requests.send(Message::text(request.to_string()));
        let result = match sent {
            Ok(()) => tokio::time::timeout(TIMEOUT, answered).await,
            Err(_) => bail!("the connection to Rex closed"),
        };
        self.waiting.lock().unwrap().remove(&id);
        result
            .with_context(|| format!("Rex didn't answer {method}"))?
            .context("the connection to Rex closed")?
            .with_context(|| method.to_owned())
    }

    /// Whether the connection is gone. Clones notice together.
    pub fn is_closed(&self) -> bool {
        self.requests.is_closed()
    }
}

fn route(value: Value, waiting: &Waiting, events: &mpsc::UnboundedSender<Value>) {
    if value["type"] != "response" {
        let _ = events.send(value);
        return;
    }
    let id = value["id"].as_str().unwrap_or_default();
    let Some(answer) = waiting.lock().unwrap().remove(id) else {
        return;
    };
    let _ = answer.send(match value.get("error") {
        Some(error) if !error.is_null() => Err(anyhow!(
            "{}",
            error["message"]
                .as_str()
                .map(str::to_owned)
                .unwrap_or_else(|| error.to_string())
        )),
        _ => Ok(value["payload"].clone()),
    });
}
