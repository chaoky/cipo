//! The tokens and the key they're bound to, kept between runs in `$XDG_STATE_HOME/cipo/atproto-oauth-session.json`
//! (`~/.local/state` without it), readable only by the user. Signing out is deleting the file.
//!
//! An access token lasts minutes. Before it runs out, the refresh token gets a new pair; a refresh token is used
//! once.

use crate::oauth::{
    DpopNonces, DpopSigningKey, HttpMethod, RequestParts, XrpcAnswer, request_with_dpop,
};
use anyhow::{Context, Result, bail};
use serde::{Deserialize, Serialize};
use std::{
    env, fmt,
    io::ErrorKind,
    path::{Path, PathBuf},
};

/// Refresh when less than this is left of the access token, in seconds.
const REFRESH_BEFORE_IT_RUNS_OUT: u64 = 60;

#[derive(Clone, Serialize, Deserialize)]
pub struct OAuthSession {
    pub did: String,
    pub handle: String,
    pub pds_url: String,
    /// The client ID it was granted to, which a refresh has to name again.
    pub client_id: String,
    pub issuer: String,
    pub token_endpoint: String,
    pub access_token: String,
    pub refresh_token: Option<String>,
    /// In seconds since 1970.
    pub access_token_expires_at: u64,
    pub scope: String,
    pub dpop_key_pkcs8_base64: String,
}

/// Without the tokens and the key, which shouldn't end up in a log.
impl fmt::Debug for OAuthSession {
    fn fmt(&self, f: &mut fmt::Formatter) -> fmt::Result {
        f.debug_struct("OAuthSession")
            .field("did", &self.did)
            .field("handle", &self.handle)
            .field("pds_url", &self.pds_url)
            .field("scope", &self.scope)
            .finish_non_exhaustive()
    }
}

/// What a token endpoint answers, for a code or a refresh token.
#[derive(Deserialize)]
pub(crate) struct TokenAnswer {
    pub access_token: String,
    pub token_type: String,
    pub refresh_token: Option<String>,
    pub expires_in: Option<u64>,
    pub scope: Option<String>,
    /// The DID of the account that signed in.
    pub sub: String,
}

impl TokenAnswer {
    pub(crate) fn read(answer: &XrpcAnswer, expected_did: &str) -> Result<Self> {
        if !answer.is_ok() {
            return Err(answer.failure("The PDS didn't give tokens"));
        }
        let tokens: Self = serde_json::from_value(answer.body.clone())
            .context("the PDS's tokens aren't what OAuth gives")?;
        if !tokens.token_type.eq_ignore_ascii_case("DPoP") {
            bail!("the PDS gave {} tokens, not DPoP ones", tokens.token_type);
        }
        if tokens.sub != expected_did {
            bail!("the PDS signed in {}, not {expected_did}", tokens.sub);
        }
        Ok(tokens)
    }

    pub(crate) fn expires_at(&self, now: u64) -> u64 {
        now + self.expires_in.unwrap_or(300)
    }
}

impl OAuthSession {
    /// Whether it's the account that `config.lua` names now.
    pub fn is_for(&self, pds_url: &str, handle: &str) -> bool {
        self.pds_url.trim_end_matches('/') == pds_url.trim_end_matches('/')
            && self.handle.eq_ignore_ascii_case(handle)
    }

    pub fn dpop_key(&self) -> Result<DpopSigningKey> {
        DpopSigningKey::from_pkcs8_base64(&self.dpop_key_pkcs8_base64)
    }

    pub(crate) fn needs_fresh_token(&self, now: u64) -> bool {
        now + REFRESH_BEFORE_IT_RUNS_OUT >= self.access_token_expires_at
    }

    /// Gets a new access token and refresh token. If the refresh token is no good any more, the user signs in again.
    pub(crate) fn refresh(
        &mut self,
        agent: &ureq::Agent,
        key: &DpopSigningKey,
        nonces: &mut DpopNonces,
    ) -> Result<()> {
        let refresh_token = self
            .refresh_token
            .clone()
            .context("the session has no refresh token, so sign in again")?;
        let form = [
            ("grant_type", "refresh_token"),
            ("refresh_token", refresh_token.as_str()),
            ("client_id", self.client_id.as_str()),
        ];
        let parts = RequestParts {
            form: &form,
            ..RequestParts::default()
        };
        let answer = request_with_dpop(
            agent,
            key,
            nonces,
            HttpMethod::PostForm,
            &self.token_endpoint,
            parts,
        )?;
        let tokens = TokenAnswer::read(&answer, &self.did)?;
        self.access_token_expires_at = tokens.expires_at(cipo_core::clock::seconds());
        self.access_token = tokens.access_token;
        self.refresh_token = tokens.refresh_token.or(self.refresh_token.take());
        if let Some(scope) = tokens.scope {
            self.scope = scope;
        }
        Ok(())
    }
}

/// `$XDG_STATE_HOME/cipo/atproto-oauth-session.json`, or under `~/.local/state` where that isn't set.
pub fn default_session_file_path() -> Option<PathBuf> {
    let xdg = env::var_os("XDG_STATE_HOME").map(PathBuf::from);
    let folder = xdg
        .filter(|folder| folder.is_absolute())
        .or_else(|| env::var_os("HOME").map(|home| PathBuf::from(home).join(".local/state")))?;
    Some(folder.join("cipo").join("atproto-oauth-session.json"))
}

/// `None` when there's no file: nobody has signed in yet, or they signed out.
pub fn read_session_file(path: &Path) -> Result<Option<OAuthSession>> {
    match std::fs::read_to_string(path) {
        Ok(text) => Ok(Some(serde_json::from_str(&text).with_context(|| {
            format!(
                "{} isn't a session that Cipó wrote. Delete it and sign in again",
                path.display()
            )
        })?)),
        Err(error) if error.kind() == ErrorKind::NotFound => Ok(None),
        Err(error) => Err(error).with_context(|| format!("{} can't be read", path.display())),
    }
}

/// Replaced in one step, and only the user can read it: it holds what lets anyone act as them in the space.
pub fn save_session_file(path: &Path, session: &OAuthSession) -> Result<()> {
    use std::{io::Write, os::unix::fs::OpenOptionsExt};
    let folder = path.parent().context("the session file has no folder")?;
    std::fs::create_dir_all(folder)?;
    let new = folder.join(".atproto-oauth-session.json.new");
    let mut file = std::fs::OpenOptions::new()
        .write(true)
        .create(true)
        .truncate(true)
        .mode(0o600)
        .open(&new)
        .with_context(|| format!("{} can't be written", new.display()))?;
    file.write_all(serde_json::to_string_pretty(session)?.as_bytes())?;
    file.sync_all()?;
    std::fs::rename(&new, path).with_context(|| format!("{} can't be written", path.display()))
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::os::unix::fs::PermissionsExt;

    #[test]
    fn the_session_file_is_only_the_users_and_reads_back() {
        let folder = tempfile::tempdir().unwrap();
        let path = folder.path().join("state/cipo/atproto-oauth-session.json");
        assert!(read_session_file(&path).unwrap().is_none());
        let session = OAuthSession {
            did: "did:plc:leo".into(),
            handle: "leo.test".into(),
            pds_url: "https://pds.test".into(),
            client_id: "http://localhost".into(),
            issuer: "https://pds.test".into(),
            token_endpoint: "https://pds.test/oauth/token".into(),
            access_token: "secret".into(),
            refresh_token: Some("also secret".into()),
            access_token_expires_at: 100,
            scope: "atproto".into(),
            dpop_key_pkcs8_base64: DpopSigningKey::generate().unwrap().pkcs8_base64(),
        };
        save_session_file(&path, &session).unwrap();
        let mode = std::fs::metadata(&path).unwrap().permissions().mode();
        assert_eq!(mode & 0o777, 0o600);
        let read = read_session_file(&path).unwrap().unwrap();
        assert_eq!(read.access_token, "secret");
        assert!(read.is_for("https://pds.test/", "Leo.Test"));
        assert!(!format!("{read:?}").contains("secret"));
        assert!(read.needs_fresh_token(50));
    }
}
