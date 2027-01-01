//! Signing in and syncing against a PDS made up for the test, on a port of 127.0.0.1. It plays the PDS, its
//! authorization server and the PLC directory, as `@atproto/pds` 0.7.3 and the space lexicons describe them, and
//! checks every DPoP proof: its signature, method, address, nonce and the hash of the access token.

use super::*;
use crate::oauth::{
    DEFAULT_PLC_DIRECTORY_URL, OAuthClientKind, SignInSettings, percent_decoded, percent_encoded,
};
use base64::{Engine, engine::general_purpose::URL_SAFE_NO_PAD};
use ring::{
    digest::{SHA256, digest},
    signature::{ECDSA_P256_SHA256_FIXED, UnparsedPublicKey},
};
use std::{
    collections::BTreeMap,
    io::{BufRead, BufReader, Read, Write},
    net::{TcpListener, TcpStream},
    sync::{Arc, Mutex},
    thread,
};

const DID: &str = "did:plc:leotest";
const HANDLE: &str = "leo.test";
const NONCE: &str = "nonce-1";

#[derive(Default)]
struct MadeUpPds {
    base: String,
    pushed: Option<BTreeMap<String, String>>,
    code_challenge: String,
    tokens_given: u32,
    access_token: String,
    refresh_token: String,
    space_exists: bool,
    records: BTreeMap<String, (String, serde_json::Value)>,
    writes: u32,
    /// Why a request was refused, where the test doesn't expect that.
    mistakes: Vec<String>,
    /// Ask for a new token once, as a PDS does when it has run out.
    expire_next_token: bool,
}

struct Request {
    method: String,
    path: String,
    query: BTreeMap<String, String>,
    headers: BTreeMap<String, String>,
    body: Vec<u8>,
}

impl Request {
    fn read(stream: &mut TcpStream) -> Option<Self> {
        let mut reader = BufReader::new(stream.try_clone().ok()?);
        let mut first = String::new();
        reader.read_line(&mut first).ok()?;
        let mut parts = first.split_whitespace();
        let (method, target) = (parts.next()?.to_owned(), parts.next()?.to_owned());
        let mut headers = BTreeMap::new();
        loop {
            let mut line = String::new();
            reader.read_line(&mut line).ok()?;
            let line = line.trim_end();
            if line.is_empty() {
                break;
            }
            let (name, value) = line.split_once(':')?;
            headers.insert(name.trim().to_ascii_lowercase(), value.trim().to_owned());
        }
        let length = headers
            .get("content-length")
            .and_then(|n| n.parse().ok())
            .unwrap_or(0);
        let mut body = vec![0; length];
        reader.read_exact(&mut body).ok()?;
        let (path, query) = target.split_once('?').unwrap_or((&target, ""));
        Some(Self {
            method,
            path: path.into(),
            query: pairs(query),
            headers,
            body,
        })
    }

    fn form(&self) -> BTreeMap<String, String> {
        pairs(&String::from_utf8_lossy(&self.body))
    }

    fn json(&self) -> serde_json::Value {
        serde_json::from_slice(&self.body).unwrap_or_default()
    }
}

fn pairs(text: &str) -> BTreeMap<String, String> {
    text.split('&')
        .filter_map(|pair| pair.split_once('='))
        .map(|(key, value)| (percent_decoded(key), percent_decoded(value)))
        .collect()
}

struct Answer {
    status: u16,
    body: serde_json::Value,
    headers: Vec<(String, String)>,
}

fn answer(status: u16, body: serde_json::Value) -> Answer {
    Answer {
        status,
        body,
        headers: vec![],
    }
}

fn start() -> Arc<Mutex<MadeUpPds>> {
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let base = format!("http://127.0.0.1:{}", listener.local_addr().unwrap().port());
    let pds = Arc::new(Mutex::new(MadeUpPds {
        base,
        ..MadeUpPds::default()
    }));
    let serving = pds.clone();
    thread::spawn(move || {
        for stream in listener.incoming() {
            let Ok(mut stream) = stream else { continue };
            let Some(request) = Request::read(&mut stream) else {
                continue;
            };
            let answer = serving.lock().unwrap().answer(&request);
            let body = answer.body.to_string();
            let mut head = format!(
                "HTTP/1.1 {} X\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n",
                answer.status,
                body.len()
            );
            for (name, value) in answer.headers {
                head.push_str(&format!("{name}: {value}\r\n"));
            }
            let _ = write!(stream, "{head}\r\n{body}");
        }
    });
    pds
}

impl MadeUpPds {
    fn answer(&mut self, request: &Request) -> Answer {
        let base = self.base.clone();
        match (request.method.as_str(), request.path.as_str()) {
            ("GET", "/xrpc/com.atproto.identity.resolveHandle") => {
                answer(200, json!({ "did": DID }))
            }
            ("GET", path) if path == format!("/plc/{DID}") => answer(
                200,
                json!({
                    "id": DID,
                    "alsoKnownAs": [format!("at://{HANDLE}")],
                    "service": [{ "id": "#atproto_pds", "type": "AtprotoPersonalDataServer", "serviceEndpoint": base }],
                }),
            ),
            ("GET", "/.well-known/oauth-protected-resource") => answer(
                200,
                json!({ "resource": base, "authorization_servers": [base] }),
            ),
            ("GET", "/.well-known/oauth-authorization-server") => answer(
                200,
                json!({
                    "issuer": base,
                    "authorization_endpoint": format!("{base}/oauth/authorize"),
                    "token_endpoint": format!("{base}/oauth/token"),
                    "pushed_authorization_request_endpoint": format!("{base}/oauth/par"),
                }),
            ),
            ("POST", "/oauth/par") => self.with_proof(request, None, Self::push),
            ("POST", "/oauth/token") => self.with_proof(request, None, Self::tokens),
            ("GET" | "POST", path) if path.starts_with("/xrpc/com.atproto.space.") => {
                let token = request
                    .headers
                    .get("authorization")
                    .cloned()
                    .unwrap_or_default();
                let Some(token) = token.strip_prefix("DPoP ").map(str::to_owned) else {
                    return self.refuse(401, "the access token isn't sent as DPoP");
                };
                if self.expire_next_token {
                    self.expire_next_token = false;
                    self.access_token = "expired".into();
                }
                if token != self.access_token {
                    let mut expired = answer(
                        401,
                        json!({ "error": "invalid_token", "message": "expired" }),
                    );
                    expired.headers.push((
                        "WWW-Authenticate".into(),
                        "DPoP error=\"invalid_token\"".into(),
                    ));
                    return expired;
                }
                self.with_proof(request, Some(&token), Self::space_endpoint)
            }
            _ => self.refuse(404, "no such endpoint"),
        }
    }

    fn refuse(&mut self, status: u16, why: &str) -> Answer {
        self.mistakes.push(why.into());
        answer(status, json!({ "error": "InvalidRequest", "message": why }))
    }

    /// Checks the DPoP proof, and asks for the nonce where it has none, as servers do.
    fn with_proof(
        &mut self,
        request: &Request,
        token: Option<&str>,
        then: fn(&mut Self, &Request) -> Answer,
    ) -> Answer {
        let Some(proof) = request.headers.get("dpop") else {
            return self.refuse(400, "no DPoP proof");
        };
        let claims = match verified_claims(proof) {
            Ok(claims) => claims,
            Err(why) => return self.refuse(400, &why),
        };
        let url = format!("{}{}", self.base, request.path);
        if claims["htm"] != request.method.as_str() || claims["htu"] != url.as_str() {
            return self.refuse(400, "the proof names another request");
        }
        if let Some(token) = token {
            let hash = URL_SAFE_NO_PAD.encode(digest(&SHA256, token.as_bytes()).as_ref());
            if claims["ath"] != hash.as_str() {
                return self.refuse(401, "the proof doesn't hash this token");
            }
        }
        if claims["nonce"] != NONCE {
            let mut wants = match token {
                Some(_) => {
                    let mut wants = answer(401, json!({ "error": "use_dpop_nonce" }));
                    wants.headers.push((
                        "WWW-Authenticate".into(),
                        "DPoP error=\"use_dpop_nonce\"".into(),
                    ));
                    wants
                }
                None => answer(400, json!({ "error": "use_dpop_nonce" })),
            };
            wants.headers.push(("DPoP-Nonce".into(), NONCE.into()));
            return wants;
        }
        let mut done = then(self, request);
        done.headers.push(("DPoP-Nonce".into(), NONCE.into()));
        done
    }

    fn push(&mut self, request: &Request) -> Answer {
        let form = request.form();
        if form.get("scope").map(String::as_str)
            != Some("atproto space:io.github.chaoky.cipo.notes?manage=create")
        {
            return self.refuse(400, "another scope");
        }
        if form.get("code_challenge_method").map(String::as_str) != Some("S256") {
            return self.refuse(400, "no PKCE");
        }
        self.code_challenge = form["code_challenge"].clone();
        self.pushed = Some(form);
        answer(
            201,
            json!({ "request_uri": "urn:ietf:params:oauth:request_uri:req-1", "expires_in": 299 }),
        )
    }

    fn tokens(&mut self, request: &Request) -> Answer {
        let form = request.form();
        let pushed = self.pushed.clone().unwrap_or_default();
        let is_good = match form.get("grant_type").map(String::as_str) {
            Some("authorization_code") => {
                let verifier = form.get("code_verifier").cloned().unwrap_or_default();
                let challenge =
                    URL_SAFE_NO_PAD.encode(digest(&SHA256, verifier.as_bytes()).as_ref());
                form.get("code").map(String::as_str) == Some("the-code")
                    && challenge == self.code_challenge
                    && form.get("redirect_uri") == pushed.get("redirect_uri")
                    && form.get("client_id") == pushed.get("client_id")
            }
            Some("refresh_token") => form.get("refresh_token") == Some(&self.refresh_token),
            _ => false,
        };
        if !is_good {
            self.mistakes.push("tokens for a wrong grant".into());
            return answer(400, json!({ "error": "invalid_grant" }));
        }
        self.tokens_given += 1;
        self.access_token = format!("access-{}", self.tokens_given);
        self.refresh_token = format!("refresh-{}", self.tokens_given);
        answer(
            200,
            json!({
                "access_token": self.access_token,
                "token_type": "DPoP",
                "refresh_token": self.refresh_token,
                "expires_in": 3600,
                "scope": pushed.get("scope"),
                "sub": DID,
            }),
        )
    }

    fn space_endpoint(&mut self, request: &Request) -> Answer {
        let space = "at:space/did:plc:leotest/io.github.chaoky.cipo.notes/bike-shop";
        let nsid = request.path.trim_start_matches("/xrpc/");
        let body = request.json();
        let asked_space = request
            .query
            .get("space")
            .cloned()
            .or_else(|| body["space"].as_str().map(str::to_owned));
        if nsid != "com.atproto.space.createSpace" && asked_space.as_deref() != Some(space) {
            return self.refuse(400, "another space");
        }
        match nsid {
            "com.atproto.space.getSpace" if self.space_exists => answer(
                200,
                json!({ "space": space, "policy": { "$type": "com.atproto.personalspace.policy" } }),
            ),
            "com.atproto.space.getSpace" => answer(400, json!({ "error": "SpaceNotFound" })),
            "com.atproto.space.createSpace" => {
                let is_right = body["spaceType"] == "io.github.chaoky.cipo.notes"
                    && body["skey"] == "bike-shop"
                    && body["policy"]["$type"] == "com.atproto.personalspace.policy";
                if !is_right {
                    return self.refuse(400, "another space to make");
                }
                self.space_exists = true;
                answer(200, json!({ "space": space }))
            }
            "com.atproto.space.listRecords" => {
                if request.query.get("repo").map(String::as_str) != Some(DID)
                    || request.query.get("collection").map(String::as_str)
                        != Some("io.github.chaoky.cipo.node")
                {
                    return self.refuse(400, "another repo or collection");
                }
                // Two to a page, to go through the cursor.
                let after = request.query.get("cursor").cloned().unwrap_or_default();
                let page: Vec<_> = self
                    .records
                    .iter()
                    .filter(|(key, _)| **key > after)
                    .take(2)
                    .collect();
                let cursor = (page.len() == 2).then(|| page[1].0.clone());
                let records: Vec<_> = page
                    .iter()
                    .map(|(key, (cid, value))| {
                        json!({ "collection": "io.github.chaoky.cipo.node", "rkey": key, "cid": cid, "value": value })
                    })
                    .collect();
                answer(200, json!({ "records": records, "cursor": cursor }))
            }
            "com.atproto.space.applyWrites" => {
                let writes = body["writes"].as_array().cloned().unwrap_or_default();
                let results: Vec<_> = writes
                    .iter()
                    .map(|write| {
                        let key = write["rkey"].as_str().unwrap_or_default().to_owned();
                        if write["$type"] == "com.atproto.space.applyWrites#delete" {
                            self.records.remove(&key);
                            return json!({ "$type": "com.atproto.space.applyWrites#deleteResult" });
                        }
                        self.writes += 1;
                        let cid = format!("bafyrei{:04}", self.writes);
                        self.records.insert(key.clone(), (cid.clone(), write["value"].clone()));
                        json!({ "uri": format!("{space}/{DID}/io.github.chaoky.cipo.node/{key}"), "cid": cid })
                    })
                    .collect();
                answer(200, json!({ "results": results }))
            }
            _ => self.refuse(400, "a space endpoint this test doesn't know"),
        }
    }
}

/// The claims of a proof whose signature checks out against the key in its own header.
fn verified_claims(proof: &str) -> Result<serde_json::Value, String> {
    let parts: Vec<_> = proof.split('.').collect();
    let decode = |part: &str| {
        URL_SAFE_NO_PAD
            .decode(part)
            .map_err(|_| "not base64url".to_owned())
    };
    let header: serde_json::Value =
        serde_json::from_slice(&decode(parts[0])?).map_err(|e| e.to_string())?;
    if header["typ"] != "dpop+jwt" || header["alg"] != "ES256" {
        return Err("not an ES256 DPoP proof".into());
    }
    let x = decode(header["jwk"]["x"].as_str().unwrap_or_default())?;
    let y = decode(header["jwk"]["y"].as_str().unwrap_or_default())?;
    let point = [&[4u8][..], &x, &y].concat();
    let signed = format!("{}.{}", parts[0], parts[1]);
    UnparsedPublicKey::new(&ECDSA_P256_SHA256_FIXED, point)
        .verify(signed.as_bytes(), &decode(parts[2])?)
        .map_err(|_| "the proof's signature is wrong".to_owned())?;
    serde_json::from_slice(&decode(parts[1])?).map_err(|e| e.to_string())
}

/// What the user does in the browser: signs in and allows Cipó, so the server sends the browser back.
fn approve_in_the_browser(pds: Arc<Mutex<MadeUpPds>>) -> impl Fn(&str) -> Result<()> {
    move |page: &str| {
        let pds = pds.lock().unwrap();
        let pushed = pds
            .pushed
            .clone()
            .expect("the request was pushed before the page opened");
        assert!(page.starts_with(&format!("{}/oauth/authorize?client_id=", pds.base)));
        assert!(page.contains(&percent_encoded("urn:ietf:params:oauth:request_uri:req-1")));
        let redirect = &pushed["redirect_uri"];
        let back = format!(
            "{redirect}?code=the-code&state={}&iss={}",
            percent_encoded(&pushed["state"]),
            percent_encoded(&pds.base)
        );
        let address = redirect
            .trim_start_matches("http://")
            .split('/')
            .next()
            .unwrap()
            .to_owned();
        let target = back
            .trim_start_matches("http://")
            .trim_start_matches(&address)
            .to_owned();
        drop(pds);
        thread::spawn(move || {
            let mut stream = TcpStream::connect(address).unwrap();
            write!(stream, "GET {target} HTTP/1.1\r\nHost: 127.0.0.1\r\n\r\n").unwrap();
            let mut page = String::new();
            let _ = stream.read_to_string(&mut page);
            assert!(page.contains("Signed in"), "{page}");
        });
        Ok(())
    }
}

fn settings(pds: &Arc<Mutex<MadeUpPds>>, state: &Path) -> PdsSyncSettings {
    let base = pds.lock().unwrap().base.clone();
    PdsSyncSettings {
        sign_in: SignInSettings {
            pds_url: base.clone(),
            handle: HANDLE.into(),
            client: OAuthClientKind::LoopbackForDevelopment,
            plc_directory_url: format!("{base}/plc"),
        },
        space_key: "bike-shop".into(),
        session_file: state.join("cipo/atproto-oauth-session.json"),
    }
}

fn project_with(files: &[(&str, &str)]) -> tempfile::TempDir {
    let folder = tempfile::tempdir().unwrap();
    std::fs::create_dir_all(folder.path().join(".cipo/nodes")).unwrap();
    for (id, title) in files {
        let file = format!("+++\nkind = \"note\"\ntitle = \"{title}\"\n+++\nabout {title}\n");
        std::fs::write(folder.path().join(format!(".cipo/nodes/{id}.md")), file).unwrap();
    }
    folder
}

#[test]
fn signs_in_in_the_browser_makes_the_space_and_syncs_two_computers() {
    let pds = start();
    let state = tempfile::tempdir().unwrap();
    let settings = settings(&pds, state.path());
    let desk = project_with(&[
        ("plan", "Plan"),
        ("ship", "Shipping"),
        ("mail", "Email receipts"),
    ]);
    let waited = Mutex::new(vec![]);
    let report = sync_project_on_pds(
        desk.path(),
        &settings,
        &approve_in_the_browser(pds.clone()),
        &|progress| waited.lock().unwrap().push(progress),
    )
    .unwrap();
    assert_eq!(report.nodes_sent, 3);
    assert_eq!(
        *waited.lock().unwrap(),
        [SyncProgress::WaitingForSignInInBrowser]
    );
    assert!(pds.lock().unwrap().space_exists);
    assert_eq!(pds.lock().unwrap().records.len(), 3);

    // The laptop has the session already, and its token runs out on the way.
    pds.lock().unwrap().expire_next_token = true;
    let laptop = project_with(&[]);
    let nobody_signs_in = |_: &str| -> Result<()> { panic!("the session should be kept") };
    let report = sync_project_on_pds(laptop.path(), &settings, &nobody_signs_in, &|_| {}).unwrap();
    assert_eq!(report.nodes_taken_in, 3);
    let laptop_project = cipo_core::store::load(laptop.path()).unwrap().project;
    assert_eq!(laptop_project.node("ship").unwrap().body, "about Shipping");
    let pds = pds.lock().unwrap();
    assert_eq!(pds.tokens_given, 2, "signed in once, then refreshed once");
    assert!(pds.mistakes.is_empty(), "{:?}", pds.mistakes);
}

#[test]
fn the_default_directory_is_plc() {
    assert_eq!(DEFAULT_PLC_DIRECTORY_URL, "https://plc.directory");
}
