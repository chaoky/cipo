use crate::Event;
use anyhow::{Context, Result, anyhow, bail, ensure};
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

/// What happens in Rex, in order. The channel closes when the connection does.
pub type Events = mpsc::UnboundedReceiver<Event>;

type Socket = WebSocketStream<UnixStream>;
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
        shake_hands(&mut ws).await?;

        let (requests, outgoing) = mpsc::unbounded_channel();
        let (events, incoming) = mpsc::unbounded_channel();
        let waiting = Waiting::default();
        tokio::spawn(carry(ws, outgoing, waiting.clone(), events));
        let client = Self {
            requests,
            waiting,
            next: Arc::default(),
            socket: socket.into(),
        };
        Ok((client, incoming))
    }

    pub(crate) async fn call(&self, method: &str, payload: Value) -> Result<Value> {
        let id = format!("cipo-{}", self.next.fetch_add(1, Ordering::Relaxed));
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

async fn shake_hands(ws: &mut Socket) -> Result<()> {
    let hello = json!({
        "type": "hello",
        "client": {
            "kind": "cli",
            "platform": std::env::consts::OS,
            "name": "cipo",
            "version": env!("CARGO_PKG_VERSION"),
        },
        "api_revision": API_REVISION,
    });
    ws.send(Message::text(hello.to_string())).await?;
    let answer = tokio::time::timeout(TIMEOUT, ws.next())
        .await?
        .context("Rex closed the connection")??;
    let welcome: Value = serde_json::from_str(answer.to_text()?)?;
    ensure!(
        welcome["type"] == "welcome",
        "Rex refused the connection: {welcome}"
    );
    Ok(())
}

/// Carries messages both ways until either side is gone.
async fn carry(
    mut ws: Socket,
    mut outgoing: mpsc::UnboundedReceiver<Message>,
    waiting: Waiting,
    events: mpsc::UnboundedSender<Event>,
) {
    loop {
        tokio::select! {
            // No more requests means that every clone of the client is gone.
            request = outgoing.recv() => match request {
                Some(request) => if ws.send(request).await.is_err() { break },
                None => break,
            },
            message = ws.next() => match message {
                Some(Ok(Message::Text(text))) => deliver(&text, &waiting, &events),
                Some(Ok(Message::Close(_)) | Err(_)) | None => break,
                Some(Ok(_)) => {}
            },
        }
    }
    // The client counts as closed before anyone who still waits hears of it. Dropping their senders
    // is what tells them.
    drop(outgoing);
    waiting.lock().unwrap().clear();
}

/// Gives an answer to whoever asked, and an event to whoever listens.
fn deliver(text: &str, waiting: &Waiting, events: &mpsc::UnboundedSender<Event>) {
    let Ok(message) = serde_json::from_str::<Value>(text) else {
        return;
    };
    if message["type"] == "response" {
        let id = message["id"].as_str().unwrap_or_default();
        if let Some(asker) = waiting.lock().unwrap().remove(id) {
            let _ = asker.send(answer(&message));
        }
    } else if let Some(event) = Event::read(&message) {
        let _ = events.send(event);
    }
}

fn answer(response: &Value) -> Result<Value> {
    let error = &response["error"];
    if error.is_null() {
        return Ok(response["payload"].clone());
    }
    let reason = error["message"].as_str().map(str::to_owned);
    Err(anyhow!(reason.unwrap_or_else(|| error.to_string())))
}
