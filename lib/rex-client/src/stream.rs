use crate::{Block, Client, client::websocket};
use anyhow::{Context, Result};
use base64::{Engine, engine::general_purpose::URL_SAFE_NO_PAD};
use futures_util::{SinkExt, StreamExt};
use serde_json::json;
use tokio::net::UnixStream;
use tokio_tungstenite::{WebSocketStream, tungstenite::Message};

const PROTOCOL: &str = "rex.data.terminal.v1";
const HELLO: u8 = 0x01;
const WELCOME: u8 = 0x81;

/// A terminal's output: a snapshot of its screen and history, then what the program prints.
pub struct TerminalOutputStream {
    ws: WebSocketStream<UnixStream>,
    /// Marks Rex's own messages within the output.
    pub nonce: u64,
}

impl TerminalOutputStream {
    pub async fn open(client: &Client, block: &Block) -> Result<Self> {
        let ticket = ticket(client, block).await?;
        let mut ws = websocket(&client.socket, "/api/data", PROTOCOL).await?;
        ws.send(Message::binary([vec![HELLO], ticket].concat()))
            .await?;
        let welcome = ws
            .next()
            .await
            .context("Rex closed the connection")??
            .into_data();
        let nonce = nonce(&welcome).context("Rex didn't accept the terminal connection")?;
        Ok(Self { ws, nonce })
    }

    /// The next bytes, or `None` once the stream has ended.
    pub async fn next(&mut self) -> Option<Vec<u8>> {
        loop {
            match self.ws.next().await? {
                Ok(Message::Binary(bytes)) => return Some(bytes.to_vec()),
                Ok(Message::Close(_)) | Err(_) => return None,
                Ok(_) => {}
            }
        }
    }
}

/// The control connection vouches for the new one.
async fn ticket(client: &Client, block: &Block) -> Result<Vec<u8>> {
    let request = json!({
        "session_id": block.session,
        "block_id": block.id,
        "data_ref_id": "terminal",
        "subprotocol": PROTOCOL,
    });
    let answer = client.call("data.connect", request).await?;
    let ticket = answer["ticket"].as_str().context("Rex sent no ticket")?;
    Ok(URL_SAFE_NO_PAD.decode(ticket)?)
}

/// At the end of Rex's welcome.
fn nonce(welcome: &[u8]) -> Option<u64> {
    match (welcome.first(), welcome.last_chunk()) {
        (Some(&WELCOME), Some(nonce)) => Some(u64::from_le_bytes(*nonce)),
        _ => None,
    }
}
