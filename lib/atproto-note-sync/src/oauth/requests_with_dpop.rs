//! HTTP requests that carry a DPoP proof, to the authorization server and to the PDS. Either can answer that it
//! wants a nonce of its own in the proof: it gives one in `DPoP-Nonce`, and the request goes again with it. The
//! latest nonce of each server is kept for the next request.

use crate::oauth::DpopSigningKey;
use anyhow::{Context, Result};
use std::{collections::BTreeMap, time::Duration};

/// A request's answer, whatever its status: XRPC and OAuth errors are JSON with an `error` field.
#[derive(Debug)]
pub(crate) struct XrpcAnswer {
    pub status: u16,
    pub body: serde_json::Value,
    /// Where the PDS says why a token isn't good, as in `DPoP error="invalid_token"`.
    pub www_authenticate: Option<String>,
}

impl XrpcAnswer {
    pub(crate) fn is_ok(&self) -> bool {
        (200..300).contains(&self.status)
    }

    /// The `error` field, such as `SpaceNotFound` or `invalid_grant`.
    pub(crate) fn error_name(&self) -> Option<&str> {
        self.body.get("error").and_then(|error| error.as_str())
    }

    /// For the user: the name of the error and what the server says about it.
    pub(crate) fn failure(&self, what: &str) -> anyhow::Error {
        let name = self.error_name().unwrap_or("no reason given");
        let message = ["message", "error_description"]
            .iter()
            .find_map(|field| self.body.get(field).and_then(|text| text.as_str()));
        match message {
            Some(message) => anyhow::anyhow!("{what}: {name} ({message}), status {}", self.status),
            None => anyhow::anyhow!("{what}: {name}, status {}", self.status),
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum HttpMethod {
    Get,
    /// With a JSON body.
    PostJson,
    /// With a form, as OAuth's endpoints take it.
    PostForm,
}

impl HttpMethod {
    fn name(self) -> &'static str {
        match self {
            Self::Get => "GET",
            Self::PostJson | Self::PostForm => "POST",
        }
    }
}

/// The latest nonce of each server, by its origin.
#[derive(Debug, Default)]
pub(crate) struct DpopNonces(BTreeMap<String, String>);

impl DpopNonces {
    fn for_url(&self, url: &str) -> Option<&str> {
        self.0.get(origin_of(url)).map(String::as_str)
    }

    fn remember(&mut self, url: &str, nonce: Option<String>) {
        if let Some(nonce) = nonce {
            self.0.insert(origin_of(url).into(), nonce);
        }
    }
}

fn origin_of(url: &str) -> &str {
    let after_scheme = url.find("://").map_or(0, |at| at + 3);
    let end = url[after_scheme..]
        .find('/')
        .map_or(url.len(), |at| after_scheme + at);
    &url[..end]
}

/// Plain HTTP for what needs no proof, too. It goes through the proxy that the environment names, if any.
pub(crate) fn new_http_agent() -> ureq::Agent {
    ureq::Agent::config_builder()
        .http_status_as_error(false)
        .timeout_global(Some(Duration::from_secs(30)))
        .user_agent("cipo (atproto-note-sync)")
        .build()
        .into()
}

/// What goes with a request.
#[derive(Default)]
pub(crate) struct RequestParts<'a> {
    pub query: &'a [(&'a str, &'a str)],
    pub json: Option<&'a serde_json::Value>,
    pub form: &'a [(&'a str, &'a str)],
    /// For the PDS: the access token, sent as `DPoP <token>` and hashed into the proof.
    pub access_token: Option<&'a str>,
}


/// Sends it once, and again with the nonce where the server asks for one.
pub(crate) fn request_with_dpop(
    agent: &ureq::Agent,
    key: &DpopSigningKey,
    nonces: &mut DpopNonces,
    method: HttpMethod,
    url: &str,
    parts: RequestParts,
) -> Result<XrpcAnswer> {
    let mut answer = send_once(agent, key, nonces, method, url, &parts)?;
    if wants_a_nonce(&answer) {
        answer = send_once(agent, key, nonces, method, url, &parts)?;
    }
    Ok(answer)
}

fn send_once(
    agent: &ureq::Agent,
    key: &DpopSigningKey,
    nonces: &mut DpopNonces,
    method: HttpMethod,
    url: &str,
    parts: &RequestParts,
) -> Result<XrpcAnswer> {
    let now = cipo_core::clock::seconds();
    let proof = key.proof(
        method.name(),
        url,
        nonces.for_url(url),
        parts.access_token,
        now,
    )?;
    let authorization = parts.access_token.map(|token| format!("DPoP {token}"));
    let sent = match method {
        HttpMethod::Get => {
            let mut request = agent.get(url).header("DPoP", &proof);
            for (name, value) in parts.query {
                request = request.query(name, value);
            }
            if let Some(authorization) = &authorization {
                request = request.header("Authorization", authorization);
            }
            request.call()
        }
        HttpMethod::PostJson | HttpMethod::PostForm => {
            let mut request = agent.post(url).header("DPoP", &proof);
            if let Some(authorization) = &authorization {
                request = request.header("Authorization", authorization);
            }
            match (method, parts.json) {
                (HttpMethod::PostJson, Some(json)) => request.send_json(json),
                (HttpMethod::PostJson, None) => request.send_json(serde_json::json!({})),
                _ => request.send_form(parts.form.iter().copied()),
            }
        }
    };
    let mut response = sent.with_context(|| format!("{} can't be reached", origin_of(url)))?;
    let header = |name: &str| {
        let value = response.headers().get(name)?;
        value.to_str().ok().map(str::to_owned)
    };
    let (nonce, www_authenticate) = (header("DPoP-Nonce"), header("WWW-Authenticate"));
    nonces.remember(url, nonce);
    let status = response.status().as_u16();
    let text = response.body_mut().read_to_string().unwrap_or_default();
    let body = serde_json::from_str(&text).unwrap_or(serde_json::Value::Null);
    Ok(XrpcAnswer {
        status,
        body,
        www_authenticate,
    })
}

/// An authorization server says so with a 400 and the error `use_dpop_nonce`; a PDS with a 401 and the same
/// error in `WWW-Authenticate`.
fn wants_a_nonce(answer: &XrpcAnswer) -> bool {
    let in_body = answer.error_name() == Some("use_dpop_nonce");
    let in_header = answer
        .www_authenticate
        .as_deref()
        .is_some_and(|header| header.contains("use_dpop_nonce"));
    matches!(answer.status, 400 | 401) && (in_body || in_header)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn nonces_are_kept_by_origin() {
        let mut nonces = DpopNonces::default();
        nonces.remember("https://pds.test:2583/xrpc/a?b=c", Some("n".into()));
        assert_eq!(
            nonces.for_url("https://pds.test:2583/oauth/token"),
            Some("n")
        );
        assert_eq!(nonces.for_url("https://other.test/"), None);
    }
}
