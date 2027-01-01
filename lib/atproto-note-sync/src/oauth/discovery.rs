//! From the handle in `config.lua` to everything signing in needs, each part checked against the others, as AT
//! Protocol's OAuth asks of a client:
//!
//! 1. The handle's DID, as the configured PDS resolves it.
//! 2. The DID's document, from the PLC directory or, for `did:web`, its own host. It has to name the same handle
//!    and the same PDS, so that a PDS can't speak for an account that isn't on it.
//! 3. The PDS's authorization server, from its protected resource metadata, and that server's endpoints.

use anyhow::{Context, Result, bail};
use serde::Deserialize;

pub const DEFAULT_PLC_DIRECTORY_URL: &str = "https://plc.directory";

/// The account, as its DID document has it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct AccountOnPds {
    pub did: String,
    pub handle: String,
    /// Without a `/` at the end.
    pub pds_url: String,
}

#[derive(Clone, Debug, PartialEq, Eq, Deserialize)]
pub struct AuthorizationServer {
    pub issuer: String,
    pub authorization_endpoint: String,
    pub token_endpoint: String,
    pub pushed_authorization_request_endpoint: String,
}

pub(crate) fn find_account(
    agent: &ureq::Agent,
    configured_pds_url: &str,
    handle: &str,
    plc_directory_url: &str,
) -> Result<AccountOnPds> {
    let pds_url = without_slash_at_end(configured_pds_url);
    let resolved: ResolvedHandle = get_json(
        agent,
        &format!("{pds_url}/xrpc/com.atproto.identity.resolveHandle"),
        &[("handle", handle)],
    )
    .with_context(|| format!("{pds_url} can't say who {handle} is"))?;
    let document: DidDocument = get_json(
        agent,
        &did_document_url(&resolved.did, plc_directory_url)?,
        &[],
    )
    .with_context(|| format!("the DID document of {} can't be read", resolved.did))?;
    let names_handle = document
        .also_known_as
        .iter()
        .any(|name| name.eq_ignore_ascii_case(&format!("at://{handle}")));
    if !names_handle {
        bail!(
            "{}'s DID document doesn't name the handle {handle}",
            resolved.did
        );
    }
    let pds_in_document = document
        .pds_endpoint()
        .with_context(|| format!("{}'s DID document names no PDS", resolved.did))?;
    if without_slash_at_end(&pds_in_document) != pds_url {
        bail!(
            "{handle}'s PDS is {pds_in_document} by its DID document, but config.lua says {pds_url}"
        );
    }
    Ok(AccountOnPds {
        did: resolved.did,
        handle: handle.into(),
        pds_url: pds_url.into(),
    })
}

pub(crate) fn authorization_server_of(
    agent: &ureq::Agent,
    pds_url: &str,
) -> Result<AuthorizationServer> {
    let resource: ProtectedResource = get_json(
        agent,
        &format!("{pds_url}/.well-known/oauth-protected-resource"),
        &[],
    )
    .with_context(|| format!("{pds_url} doesn't say where to sign in"))?;
    let issuer = resource
        .authorization_servers
        .first()
        .with_context(|| format!("{pds_url} names no authorization server"))?;
    let issuer = without_slash_at_end(issuer);
    let server: AuthorizationServer = get_json(
        agent,
        &format!("{issuer}/.well-known/oauth-authorization-server"),
        &[],
    )
    .with_context(|| format!("{issuer} doesn't describe its sign-in"))?;
    if without_slash_at_end(&server.issuer) != issuer {
        bail!("{issuer} calls itself {}", server.issuer);
    }
    Ok(server)
}

fn did_document_url(did: &str, plc_directory_url: &str) -> Result<String> {
    if did.starts_with("did:plc:") {
        return Ok(format!("{}/{did}", without_slash_at_end(plc_directory_url)));
    }
    if let Some(host) = did.strip_prefix("did:web:") {
        // A port is written %3A in a did:web; paths aren't allowed for atproto.
        return Ok(format!(
            "https://{}/.well-known/did.json",
            host.replace("%3A", ":")
        ));
    }
    bail!("{did} is no DID that AT Protocol uses")
}

fn get_json<T: serde::de::DeserializeOwned>(
    agent: &ureq::Agent,
    url: &str,
    query: &[(&str, &str)],
) -> Result<T> {
    let mut request = agent.get(url);
    for (name, value) in query {
        request = request.query(name, value);
    }
    let mut response = request.call()?;
    let status = response.status().as_u16();
    let text = response.body_mut().read_to_string()?;
    if !(200..300).contains(&status) {
        bail!(
            "status {status}: {}",
            text.chars().take(200).collect::<String>()
        );
    }
    Ok(serde_json::from_str(&text)?)
}

pub(crate) fn without_slash_at_end(url: &str) -> &str {
    url.trim_end_matches('/')
}

#[derive(Deserialize)]
struct ResolvedHandle {
    did: String,
}

#[derive(Deserialize)]
struct DidDocument {
    #[serde(default, rename = "alsoKnownAs")]
    also_known_as: Vec<String>,
    #[serde(default)]
    service: Vec<DidService>,
}

#[derive(Deserialize)]
struct DidService {
    id: String,
    #[serde(rename = "type")]
    service_type: String,
    #[serde(rename = "serviceEndpoint")]
    service_endpoint: serde_json::Value,
}

impl DidDocument {
    fn pds_endpoint(&self) -> Option<String> {
        let pds = self.service.iter().find(|service| {
            service.id.ends_with("#atproto_pds")
                && service.service_type == "AtprotoPersonalDataServer"
        })?;
        pds.service_endpoint.as_str().map(str::to_owned)
    }
}

#[derive(Deserialize)]
struct ProtectedResource {
    authorization_servers: Vec<String>,
}
