//! The key that the tokens are bound to. Each request carries a proof it signed: a short JWT with the method and
//! address, the time, a value used once, the server's nonce where it gave one, and for the PDS the token's hash.

use anyhow::{Result, anyhow};
use base64::{Engine, engine::general_purpose::STANDARD, engine::general_purpose::URL_SAFE_NO_PAD};
use ring::{
    digest::{SHA256, digest},
    rand::{SecureRandom, SystemRandom},
    signature::{ECDSA_P256_SHA256_FIXED_SIGNING, EcdsaKeyPair, KeyPair},
};
use serde_json::json;

pub struct DpopSigningKey {
    pair: EcdsaKeyPair,
    pkcs8: Vec<u8>,
}

impl DpopSigningKey {
    pub fn generate() -> Result<Self> {
        let pkcs8 =
            EcdsaKeyPair::generate_pkcs8(&ECDSA_P256_SHA256_FIXED_SIGNING, &SystemRandom::new())
                .map_err(|_| anyhow!("a key for signing in can't be made"))?;
        Self::from_pkcs8(pkcs8.as_ref().to_vec())
    }

    /// As `pkcs8_base64` wrote it into the session file.
    pub fn from_pkcs8_base64(text: &str) -> Result<Self> {
        let pkcs8 = STANDARD
            .decode(text)
            .map_err(|_| anyhow!("the session file's key isn't base64"))?;
        Self::from_pkcs8(pkcs8)
    }

    fn from_pkcs8(pkcs8: Vec<u8>) -> Result<Self> {
        let pair = EcdsaKeyPair::from_pkcs8(
            &ECDSA_P256_SHA256_FIXED_SIGNING,
            &pkcs8,
            &SystemRandom::new(),
        )
        .map_err(|rejected| anyhow!("the key for signing in can't be used: {rejected}"))?;
        Ok(Self { pair, pkcs8 })
    }

    pub fn pkcs8_base64(&self) -> String {
        STANDARD.encode(&self.pkcs8)
    }

    /// The public half, as a JWK. The point is uncompressed: 0x04, then x and y of 32 bytes each.
    pub fn public_jwk(&self) -> serde_json::Value {
        let point = self.pair.public_key().as_ref();
        json!({
            "kty": "EC",
            "crv": "P-256",
            "x": URL_SAFE_NO_PAD.encode(&point[1..33]),
            "y": URL_SAFE_NO_PAD.encode(&point[33..65]),
        })
    }

    /// A proof for one request. `url` loses its query, as `htu` is compared without it.
    pub fn proof(
        &self,
        method: &str,
        url: &str,
        nonce: Option<&str>,
        access_token: Option<&str>,
        now_seconds: u64,
    ) -> Result<String> {
        let header = json!({ "typ": "dpop+jwt", "alg": "ES256", "jwk": self.public_jwk() });
        let mut claims = json!({
            "jti": random_url_safe_text(16)?,
            "htm": method,
            "htu": without_query(url),
            "iat": now_seconds,
        });
        if let Some(nonce) = nonce {
            claims["nonce"] = nonce.into();
        }
        if let Some(token) = access_token {
            claims["ath"] = sha256_url_safe(token.as_bytes()).into();
        }
        let signed_part = format!(
            "{}.{}",
            URL_SAFE_NO_PAD.encode(header.to_string()),
            URL_SAFE_NO_PAD.encode(claims.to_string())
        );
        let signature = self
            .pair
            .sign(&SystemRandom::new(), signed_part.as_bytes())
            .map_err(|_| anyhow!("a proof for the PDS can't be signed"))?;
        Ok(format!(
            "{signed_part}.{}",
            URL_SAFE_NO_PAD.encode(signature.as_ref())
        ))
    }
}

pub(crate) fn random_url_safe_text(bytes: usize) -> Result<String> {
    let mut random = vec![0u8; bytes];
    SystemRandom::new()
        .fill(&mut random)
        .map_err(|_| anyhow!("the system gives no random numbers"))?;
    Ok(URL_SAFE_NO_PAD.encode(random))
}

pub(crate) fn sha256_url_safe(bytes: &[u8]) -> String {
    URL_SAFE_NO_PAD.encode(digest(&SHA256, bytes).as_ref())
}

fn without_query(url: &str) -> &str {
    url.split(['?', '#']).next().unwrap_or(url)
}

#[cfg(test)]
mod tests {
    use super::*;
    use ring::signature::{ECDSA_P256_SHA256_FIXED, UnparsedPublicKey};

    #[test]
    fn a_proof_is_signed_by_the_key_in_its_header() {
        let key = DpopSigningKey::generate().unwrap();
        let proof = key
            .proof(
                "POST",
                "https://pds.test/xrpc/x?y=1",
                Some("n1"),
                Some("token"),
                1_000,
            )
            .unwrap();
        let parts: Vec<_> = proof.split('.').collect();
        let header: serde_json::Value =
            serde_json::from_slice(&URL_SAFE_NO_PAD.decode(parts[0]).unwrap()).unwrap();
        let claims: serde_json::Value =
            serde_json::from_slice(&URL_SAFE_NO_PAD.decode(parts[1]).unwrap()).unwrap();
        assert_eq!(header["typ"], "dpop+jwt");
        assert_eq!(claims["htu"], "https://pds.test/xrpc/x");
        assert_eq!(claims["nonce"], "n1");
        assert_eq!(claims["ath"], sha256_url_safe(b"token"));
        let x = URL_SAFE_NO_PAD
            .decode(header["jwk"]["x"].as_str().unwrap())
            .unwrap();
        let y = URL_SAFE_NO_PAD
            .decode(header["jwk"]["y"].as_str().unwrap())
            .unwrap();
        let point = [&[4u8][..], &x, &y].concat();
        let signature = URL_SAFE_NO_PAD.decode(parts[2]).unwrap();
        let signed = format!("{}.{}", parts[0], parts[1]);
        UnparsedPublicKey::new(&ECDSA_P256_SHA256_FIXED, point)
            .verify(signed.as_bytes(), &signature)
            .unwrap();
    }

    #[test]
    fn the_key_comes_back_from_the_session_file() {
        let key = DpopSigningKey::generate().unwrap();
        let again = DpopSigningKey::from_pkcs8_base64(&key.pkcs8_base64()).unwrap();
        assert_eq!(key.public_jwk(), again.public_jwk());
    }
}
