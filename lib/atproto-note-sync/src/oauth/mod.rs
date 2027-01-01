//! Signing in to the user's PDS with AT Protocol's OAuth, which is what spaces accept: an app password's session
//! can't write to them (`@atproto/pds` asks for full access, `com.atproto.access`, on every space endpoint).
//!
//! The user signs in on their PDS's own page, in their browser. Cipó never sees their password. It gets tokens
//! bound to a key of its own (DPoP), which only work with proofs that key signs, and keeps both in the session
//! file, readable only by the user.
//!
//! - `dpop_signing_key`: the P-256 key and the proofs it signs.
//! - `requests_with_dpop`: HTTP with those proofs, and the nonces that servers hand out.
//! - `discovery`: from the handle to the user's DID, PDS and authorization server, each checked against the others.
//! - `sign_in_in_browser`: PAR, the browser, the redirect to a port on this computer, and the tokens.
//! - `session_file`: where the tokens and the key are kept, and refreshing them.

mod discovery;
mod dpop_signing_key;
mod requests_with_dpop;
mod session_file;
mod sign_in_in_browser;

pub use discovery::{AccountOnPds, AuthorizationServer, DEFAULT_PLC_DIRECTORY_URL};
pub use dpop_signing_key::DpopSigningKey;
pub(crate) use requests_with_dpop::{
    DpopNonces, HttpMethod, RequestParts, XrpcAnswer, new_http_agent, request_with_dpop,
};
pub use session_file::{
    OAuthSession, default_session_file_path, read_session_file, save_session_file,
};
pub use sign_in_in_browser::{OAuthClientKind, SignInSettings, oauth_scope, sign_in_in_browser};
#[cfg(test)]
pub(crate) use sign_in_in_browser::{percent_decoded, percent_encoded};
