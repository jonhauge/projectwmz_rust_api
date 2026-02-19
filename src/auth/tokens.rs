/// Session token generation and HMAC hashing.
///
/// Session tokens are random 256-bit values, base64url encoded.
/// Only the HMAC hash is stored in the database.
///
/// Also provides PKCE (S256) generation for OIDC flows.

use base64::engine::general_purpose::URL_SAFE_NO_PAD;
use base64::Engine;
use hmac::{Hmac, Mac};
use rand::RngCore;
use sha2::Sha256;

type HmacSha256 = Hmac<Sha256>;

/// Generate a random session token and its HMAC-SHA256 hash.
/// Returns (plaintext_token, hmac_hash).
pub fn generate_session_token(pepper: &[u8]) -> (String, Vec<u8>) {
    let mut bytes = [0u8; 32];
    rand::thread_rng().fill_bytes(&mut bytes);
    let token = URL_SAFE_NO_PAD.encode(bytes);
    let hash = hash_session_token(pepper, &token);
    (token, hash)
}

/// Compute HMAC-SHA256(pepper, token) for session token storage/lookup.
pub fn hash_session_token(pepper: &[u8], token: &str) -> Vec<u8> {
    let mut mac =
        HmacSha256::new_from_slice(pepper).expect("HMAC can take key of any size");
    mac.update(token.as_bytes());
    mac.finalize().into_bytes().to_vec()
}

/// Generate PKCE code_verifier and code_challenge (S256).
/// Returns (code_verifier, code_challenge).
pub fn generate_pkce() -> (String, String) {
    let mut bytes = [0u8; 32];
    rand::thread_rng().fill_bytes(&mut bytes);
    let verifier = URL_SAFE_NO_PAD.encode(bytes);

    use sha2::Digest;
    let hash = Sha256::digest(verifier.as_bytes());
    let challenge = URL_SAFE_NO_PAD.encode(hash);

    (verifier, challenge)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn session_token_roundtrip() {
        let pepper = b"test-pepper";
        let (token, hash) = generate_session_token(pepper);
        assert!(!token.is_empty());
        assert_eq!(hash.len(), 32);

        // Same token + pepper → same hash
        let hash2 = hash_session_token(pepper, &token);
        assert_eq!(hash, hash2);
    }

    #[test]
    fn different_peppers_different_hashes() {
        let token = "test-token";
        let h1 = hash_session_token(b"pepper-a", token);
        let h2 = hash_session_token(b"pepper-b", token);
        assert_ne!(h1, h2);
    }

    #[test]
    fn pkce_s256() {
        let (verifier, challenge) = generate_pkce();
        assert!(!verifier.is_empty());
        assert!(!challenge.is_empty());
        assert_ne!(verifier, challenge);

        // Verify S256: challenge == base64url(sha256(verifier))
        use sha2::Digest;
        let expected = URL_SAFE_NO_PAD.encode(Sha256::digest(verifier.as_bytes()));
        assert_eq!(challenge, expected);
    }

    #[test]
    fn tokens_are_unique() {
        let pepper = b"p";
        let (t1, _) = generate_session_token(pepper);
        let (t2, _) = generate_session_token(pepper);
        assert_ne!(t1, t2);
    }
}
