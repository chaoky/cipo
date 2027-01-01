//! The space on the user's PDS, through the `com.atproto.space` endpoints, with the OAuth session.
//!
//! `sync_project_on_pds` is what the window runs: it signs in first where there's no session for the account that
//! `config.lua` names, or where its refresh token is no good any more.

use crate::{
    NODE_RECORD_COLLECTION, RecordWrite, SpaceAddress, SpaceRepository, SyncReport,
    oauth::{
        DpopNonces, DpopSigningKey, HttpMethod, OAuthSession, RequestParts, SignInSettings,
        XrpcAnswer, new_http_agent, read_session_file, request_with_dpop, save_session_file,
        sign_in_in_browser,
    },
    space_repository::ListedRecord,
    sync_project_with_space,
};
use anyhow::{Context, Result, bail};
use serde_json::json;
use std::path::{Path, PathBuf};

/// How the toast and the titles of copies name the space.
pub const NAME_OF_THE_SPACE_FOR_PEOPLE: &str = "your PDS";

/// At most this many records per page of `listRecords`, which allows 1000.
const RECORDS_PER_PAGE: &str = "1000";

/// What a sync of one project needs to know.
#[derive(Clone, Debug)]
pub struct PdsSyncSettings {
    pub sign_in: SignInSettings,
    /// The project's space, as `config.lua` names it.
    pub space_key: String,
    pub session_file: PathBuf,
}

/// What the window hears while a sync runs, before its end.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum SyncProgress {
    /// The page to sign in is open in the browser.
    WaitingForSignInInBrowser,
}

/// Syncs the project in `project_folder` with its space, signing in first if need be.
pub fn sync_project_on_pds(
    project_folder: &Path,
    settings: &PdsSyncSettings,
    open_in_browser: &dyn Fn(&str) -> Result<()>,
    progress: &dyn Fn(SyncProgress),
) -> Result<SyncReport> {
    let sign_in = || -> Result<OAuthSession> {
        progress(SyncProgress::WaitingForSignInInBrowser);
        let session = sign_in_in_browser(&settings.sign_in, open_in_browser)?;
        save_session_file(&settings.session_file, &session)?;
        Ok(session)
    };
    let kept = read_session_file(&settings.session_file)?;
    let kept =
        kept.filter(|session| session.is_for(&settings.sign_in.pds_url, &settings.sign_in.handle));
    let session = match kept {
        Some(session) => session,
        None => sign_in()?,
    };
    let sync_with = |session: OAuthSession| -> Result<SyncReport> {
        let mut space =
            SpaceOnPds::new(session, settings.session_file.clone(), &settings.space_key)?;
        sync_project_with_space(project_folder, &mut space, NAME_OF_THE_SPACE_FOR_PEOPLE)
    };
    match sync_with(session) {
        // The refresh token has run out or been revoked: only signing in again helps.
        Err(error) if is_about_the_grant(&error) => sync_with(sign_in()?),
        done => done,
    }
}

fn is_about_the_grant(error: &anyhow::Error) -> bool {
    let text = format!("{error:#}");
    text.contains("invalid_grant") || text.contains("no refresh token")
}

pub struct SpaceOnPds {
    space: SpaceAddress,
    session: OAuthSession,
    session_file: PathBuf,
    key: DpopSigningKey,
    nonces: DpopNonces,
    agent: ureq::Agent,
    is_known_to_exist: bool,
}

impl SpaceOnPds {
    pub fn new(session: OAuthSession, session_file: PathBuf, space_key: &str) -> Result<Self> {
        if !crate::is_valid_space_key(space_key) {
            bail!("\"{space_key}\" can't name a space: use letters, digits and .-_:~");
        }
        Ok(Self {
            space: SpaceAddress::for_project(&session.did, space_key),
            key: session.dpop_key()?,
            session,
            session_file,
            nonces: DpopNonces::default(),
            agent: new_http_agent(),
            is_known_to_exist: false,
        })
    }

    fn make_sure_the_token_is_fresh(&mut self) -> Result<()> {
        if self.session.needs_fresh_token(cipo_core::clock::seconds()) {
            self.refresh()?;
        }
        Ok(())
    }

    fn refresh(&mut self) -> Result<()> {
        self.session
            .refresh(&self.agent, &self.key, &mut self.nonces)?;
        save_session_file(&self.session_file, &self.session)
    }

    /// An XRPC call to the PDS. A token that has run out meanwhile is refreshed, and the call goes again.
    fn call(
        &mut self,
        method: HttpMethod,
        nsid: &str,
        query: &[(&str, &str)],
        json: Option<&serde_json::Value>,
    ) -> Result<XrpcAnswer> {
        self.make_sure_the_token_is_fresh()?;
        let url = format!("{}/xrpc/{nsid}", self.session.pds_url);
        let send = |this: &mut Self| {
            let parts = RequestParts {
                query,
                json,
                form: &[],
                access_token: Some(&this.session.access_token),
            };
            request_with_dpop(
                &this.agent,
                &this.key,
                &mut this.nonces,
                method,
                &url,
                parts,
            )
        };
        let answer = send(self)?;
        if answer.status == 401 && is_expired_token(&answer) {
            self.refresh()?;
            return send(self);
        }
        Ok(answer)
    }
}

fn is_expired_token(answer: &XrpcAnswer) -> bool {
    let header = answer.www_authenticate.as_deref().unwrap_or_default();
    answer.error_name() == Some("invalid_token") || header.contains("invalid_token")
}

impl SpaceRepository for SpaceOnPds {
    fn space(&self) -> &SpaceAddress {
        &self.space
    }

    fn make_sure_space_exists(&mut self) -> Result<()> {
        if self.is_known_to_exist {
            return Ok(());
        }
        let space = self.space.to_string();
        let got = self.call(
            HttpMethod::Get,
            "com.atproto.space.getSpace",
            &[("space", &space)],
            None,
        )?;
        if !got.is_ok() && got.error_name() != Some("SpaceNotFound") {
            return Err(got.failure("Your PDS can't say whether the project's space is there"));
        }
        if !got.is_ok() {
            let made = self.call(
                HttpMethod::PostJson,
                "com.atproto.space.createSpace",
                &[],
                Some(&json!({
                    "spaceType": self.space.space_type,
                    "skey": self.space.space_key,
                    "policy": { "$type": "com.atproto.personalspace.policy" },
                })),
            )?;
            if !made.is_ok() && made.error_name() != Some("SpaceAlreadyExists") {
                return Err(made.failure("Your PDS didn't make the project's space"));
            }
        }
        self.is_known_to_exist = true;
        Ok(())
    }

    fn list_node_records(&mut self) -> Result<Vec<ListedRecord>> {
        let (space, did) = (self.space.to_string(), self.session.did.clone());
        let mut records = vec![];
        let mut cursor: Option<String> = None;
        loop {
            let mut query = vec![
                ("space", space.as_str()),
                ("repo", did.as_str()),
                ("collection", NODE_RECORD_COLLECTION),
                ("limit", RECORDS_PER_PAGE),
            ];
            if let Some(cursor) = &cursor {
                query.push(("cursor", cursor));
            }
            let page = self.call(
                HttpMethod::Get,
                "com.atproto.space.listRecords",
                &query,
                None,
            )?;
            if !page.is_ok() {
                return Err(page.failure("Your PDS didn't list the project's records"));
            }
            let listed = page.body["records"]
                .as_array()
                .context("listRecords gave no records")?;
            for record in listed {
                records.push(ListedRecord {
                    record_key: text_field(record, "rkey")?,
                    cid: text_field(record, "cid")?,
                    value: record["value"].clone(),
                });
            }
            cursor = page.body["cursor"].as_str().map(str::to_owned);
            if cursor.is_none() || listed.is_empty() {
                return Ok(records);
            }
        }
    }

    fn apply_writes(&mut self, writes: &[RecordWrite]) -> Result<Vec<Option<String>>> {
        let body = json!({
            "space": self.space.to_string(),
            "repo": self.session.did,
            "writes": writes.iter().map(write_for_the_lexicon).collect::<Vec<_>>(),
        });
        let answer = self.call(
            HttpMethod::PostJson,
            "com.atproto.space.applyWrites",
            &[],
            Some(&body),
        )?;
        if !answer.is_ok() {
            return Err(answer.failure("Your PDS didn't take the changes"));
        }
        let results = answer.body["results"]
            .as_array()
            .cloned()
            .unwrap_or_default();
        Ok(writes
            .iter()
            .enumerate()
            .map(|(at, write)| match write {
                RecordWrite::Delete { .. } => None,
                _ => results
                    .get(at)
                    .and_then(|result| result["cid"].as_str())
                    .map(str::to_owned),
            })
            .collect())
    }
}

/// `com.atproto.space.applyWrites#create`, `#update` or `#delete`.
fn write_for_the_lexicon(write: &RecordWrite) -> serde_json::Value {
    match write {
        RecordWrite::Create { record_key, value } => json!({
            "$type": "com.atproto.space.applyWrites#create",
            "collection": NODE_RECORD_COLLECTION,
            "rkey": record_key,
            "value": value,
        }),
        RecordWrite::Update { record_key, value } => json!({
            "$type": "com.atproto.space.applyWrites#update",
            "collection": NODE_RECORD_COLLECTION,
            "rkey": record_key,
            "value": value,
        }),
        RecordWrite::Delete { record_key } => json!({
            "$type": "com.atproto.space.applyWrites#delete",
            "collection": NODE_RECORD_COLLECTION,
            "rkey": record_key,
        }),
    }
}

fn text_field(record: &serde_json::Value, name: &str) -> Result<String> {
    record[name]
        .as_str()
        .map(str::to_owned)
        .with_context(|| format!("a listed record has no {name}"))
}

#[cfg(test)]
mod tests;
