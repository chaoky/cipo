//! Signing in, as AT Protocol's OAuth asks of an app on the user's own computer:
//!
//! 1. Find the account, its PDS and the authorization server (`discovery`).
//! 2. Listen on a free port of 127.0.0.1, where the browser comes back.
//! 3. Push the request to the server (PAR), with a PKCE challenge and a proof of a new DPoP key.
//! 4. Open the server's page in the browser. The user signs in there and allows Cipó into the space.
//! 5. Take the code from the redirect, check that it's the answer to this request, and trade it for tokens.
//!
//! Without a client metadata document published somewhere, Cipó signs in as a development client, whose ID is
//! `http://localhost` with its redirect and scope in the query. Servers may give such clients shorter sessions.
//! `config.lua` can name a published document instead.

use crate::{
    NOTES_SPACE_TYPE,
    oauth::{
        DpopNonces, DpopSigningKey, HttpMethod, OAuthSession, RequestParts,
        discovery::{authorization_server_of, find_account},
        dpop_signing_key::{random_url_safe_text, sha256_url_safe},
        new_http_agent, request_with_dpop,
        session_file::TokenAnswer,
    },
};
use anyhow::{Context, Result, bail};
use std::{
    io::{BufRead, BufReader, Write},
    net::{TcpListener, TcpStream},
    time::{Duration, Instant},
};

/// How long the browser has, from opening the page to coming back.
const TIME_TO_SIGN_IN: Duration = Duration::from_secs(300);

/// The space endpoints check the OAuth scope `space:<type>`; `manage=create` lets Cipó make a project's space.
pub fn oauth_scope() -> String {
    format!("atproto space:{NOTES_SPACE_TYPE}?manage=create")
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum OAuthClientKind {
    /// `http://localhost?redirect_uri=…&scope=…`: needs nothing published.
    LoopbackForDevelopment,
    /// The address of a client metadata document that lists `http://127.0.0.1/callback` as a redirect.
    Published { client_id: String },
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SignInSettings {
    pub pds_url: String,
    pub handle: String,
    pub client: OAuthClientKind,
    pub plc_directory_url: String,
}

/// `open_in_browser` opens the server's page, where the user signs in. This returns once they have, or when it
/// can't go on.
pub fn sign_in_in_browser(
    settings: &SignInSettings,
    open_in_browser: &dyn Fn(&str) -> Result<()>,
) -> Result<OAuthSession> {
    let agent = new_http_agent();
    let account = find_account(
        &agent,
        &settings.pds_url,
        &settings.handle,
        &settings.plc_directory_url,
    )?;
    let server = authorization_server_of(&agent, &account.pds_url)?;
    let listener =
        TcpListener::bind("127.0.0.1:0").context("no port on 127.0.0.1 is free for signing in")?;
    let redirect_uri = format!(
        "http://127.0.0.1:{}/callback",
        listener.local_addr()?.port()
    );
    let client_id = client_id(&settings.client, &redirect_uri);
    let scope = oauth_scope();
    let key = DpopSigningKey::generate()?;
    let mut nonces = DpopNonces::default();
    let code_verifier = random_url_safe_text(32)?;
    let state = random_url_safe_text(16)?;
    let pushed = {
        let challenge = sha256_url_safe(code_verifier.as_bytes());
        let form = [
            ("client_id", client_id.as_str()),
            ("response_type", "code"),
            ("code_challenge", challenge.as_str()),
            ("code_challenge_method", "S256"),
            ("state", state.as_str()),
            ("redirect_uri", redirect_uri.as_str()),
            ("scope", scope.as_str()),
            ("login_hint", account.handle.as_str()),
        ];
        let parts = RequestParts {
            form: &form,
            ..RequestParts::default()
        };
        let url = &server.pushed_authorization_request_endpoint;
        request_with_dpop(&agent, &key, &mut nonces, HttpMethod::PostForm, url, parts)?
    };
    if !pushed.is_ok() {
        return Err(pushed.failure("The PDS didn't take the request to sign in"));
    }
    let request_uri = pushed.body["request_uri"]
        .as_str()
        .context("the PDS gave no request_uri")?;
    let page = format!(
        "{}?client_id={}&request_uri={}",
        server.authorization_endpoint,
        percent_encoded(&client_id),
        percent_encoded(request_uri)
    );
    open_in_browser(&page)?;
    let code = wait_for_the_browser(&listener, &state, &server.issuer)?;
    let tokens = {
        let form = [
            ("grant_type", "authorization_code"),
            ("code", code.as_str()),
            ("redirect_uri", redirect_uri.as_str()),
            ("client_id", client_id.as_str()),
            ("code_verifier", code_verifier.as_str()),
        ];
        let parts = RequestParts {
            form: &form,
            ..RequestParts::default()
        };
        let answer = request_with_dpop(
            &agent,
            &key,
            &mut nonces,
            HttpMethod::PostForm,
            &server.token_endpoint,
            parts,
        )?;
        TokenAnswer::read(&answer, &account.did)?
    };
    Ok(OAuthSession {
        did: account.did,
        handle: account.handle,
        pds_url: account.pds_url,
        client_id,
        issuer: server.issuer,
        token_endpoint: server.token_endpoint,
        access_token_expires_at: tokens.expires_at(cipo_core::clock::seconds()),
        access_token: tokens.access_token,
        refresh_token: tokens.refresh_token,
        scope: tokens.scope.unwrap_or(scope),
        dpop_key_pkcs8_base64: key.pkcs8_base64(),
    })
}

fn client_id(client: &OAuthClientKind, redirect_uri: &str) -> String {
    match client {
        OAuthClientKind::LoopbackForDevelopment => format!(
            "http://localhost?redirect_uri={}&scope={}",
            percent_encoded(redirect_uri),
            percent_encoded(&oauth_scope())
        ),
        OAuthClientKind::Published { client_id } => client_id.clone(),
    }
}

/// The code from the browser's redirect, once its state says it answers this request and its issuer is the server
/// that was asked.
fn wait_for_the_browser(listener: &TcpListener, state: &str, issuer: &str) -> Result<String> {
    listener.set_nonblocking(true)?;
    let deadline = Instant::now() + TIME_TO_SIGN_IN;
    loop {
        match listener.accept() {
            Ok((stream, _)) => {
                if let Some(answer) = read_redirect(stream, state, issuer)? {
                    return answer;
                }
            }
            Err(error) if error.kind() == std::io::ErrorKind::WouldBlock => {
                if Instant::now() > deadline {
                    bail!("Nobody signed in within five minutes");
                }
                std::thread::sleep(Duration::from_millis(100));
            }
            Err(error) => return Err(error.into()),
        }
    }
}

/// `None` for a request that isn't the redirect, such as the browser asking for an icon.
fn read_redirect(
    mut stream: TcpStream,
    state: &str,
    issuer: &str,
) -> Result<Option<Result<String>>> {
    stream.set_nonblocking(false)?;
    stream.set_read_timeout(Some(Duration::from_secs(5)))?;
    let mut first_line = String::new();
    BufReader::new(&stream).read_line(&mut first_line)?;
    let Some(query) = first_line
        .split_whitespace()
        .nth(1)
        .and_then(|target| target.strip_prefix("/callback?"))
    else {
        write!(
            stream,
            "HTTP/1.1 404 Not Found\r\nContent-Length: 0\r\nConnection: close\r\n\r\n"
        )?;
        return Ok(None);
    };
    let value = |name: &str| {
        query.split('&').find_map(|pair| {
            let (key, value) = pair.split_once('=')?;
            (key == name).then(|| percent_decoded(value))
        })
    };
    let answer = match (value("error"), value("state"), value("code")) {
        (Some(error), _, _) => {
            let description = value("error_description").unwrap_or_default();
            Err(anyhow::anyhow!(
                "Signing in didn't go through: {error} {description}"
            ))
        }
        (None, Some(given), Some(code)) if given == state => match value("iss") {
            Some(given) if given.trim_end_matches('/') != issuer.trim_end_matches('/') => Err(
                anyhow::anyhow!("The sign-in came back from {given}, not {issuer}"),
            ),
            _ => Ok(code),
        },
        _ => Err(anyhow::anyhow!(
            "The browser came back with an answer to another sign-in"
        )),
    };
    let page = match &answer {
        Ok(_) => "Signed in. You can close this tab and go back to Cipó.",
        Err(_) => "Cipó couldn't sign in. Cipó's window says why.",
    };
    let body = format!("<!doctype html><meta charset=utf-8><title>Cipó</title><p>{page}</p>");
    write!(
        stream,
        "HTTP/1.1 200 OK\r\nContent-Type: text/html; charset=utf-8\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",
        body.len()
    )?;
    Ok(Some(answer))
}

/// For a value in a URL's query: everything but letters, digits and `-._~`.
pub(crate) fn percent_encoded(text: &str) -> String {
    text.bytes()
        .map(|byte| match byte {
            b'A'..=b'Z' | b'a'..=b'z' | b'0'..=b'9' | b'-' | b'.' | b'_' | b'~' => {
                (byte as char).to_string()
            }
            _ => format!("%{byte:02X}"),
        })
        .collect()
}

pub(crate) fn percent_decoded(text: &str) -> String {
    let bytes = text.as_bytes();
    let mut decoded = Vec::with_capacity(bytes.len());
    let mut at = 0;
    while at < bytes.len() {
        match bytes[at] {
            b'%' if at + 2 < bytes.len() => {
                let hex = std::str::from_utf8(&bytes[at + 1..at + 3]).unwrap_or("");
                match u8::from_str_radix(hex, 16) {
                    Ok(byte) => {
                        decoded.push(byte);
                        at += 3;
                        continue;
                    }
                    Err(_) => decoded.push(b'%'),
                }
            }
            b'+' => decoded.push(b' '),
            byte => decoded.push(byte),
        }
        at += 1;
    }
    String::from_utf8_lossy(&decoded).into_owned()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_development_client_names_its_redirect_and_scope() {
        let id = client_id(
            &OAuthClientKind::LoopbackForDevelopment,
            "http://127.0.0.1:4242/callback",
        );
        assert_eq!(
            id,
            "http://localhost?redirect_uri=http%3A%2F%2F127.0.0.1%3A4242%2Fcallback&scope=atproto%20space%3Aio.github.chaoky.cipo.notes%3Fmanage%3Dcreate"
        );
        assert_eq!(percent_decoded("a%20b%3Fc+d"), "a b?c d");
        assert_eq!(percent_decoded("100%"), "100%");
    }
}
