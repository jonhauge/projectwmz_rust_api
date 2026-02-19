/// Device key generation and HMAC hashing.
///
/// Device keys use HMAC_SHA256 with a server-side pepper.
/// Only the hash is stored in the database.
/// Spec: device_key_hash = HMAC_SHA256(DEVICE_PEPPER, device_key)

use base64::engine::general_purpose::URL_SAFE_NO_PAD;
use base64::Engine;
use hmac::{Hmac, Mac};
use rand::RngCore;
use sha2::Sha256;

type HmacSha256 = Hmac<Sha256>;

/// Generate a random device key and its HMAC-SHA256 hash.
/// Returns (plaintext_key, hmac_hash).
pub fn generate_device_key(pepper: &[u8]) -> (String, Vec<u8>) {
    let mut bytes = [0u8; 32];
    rand::thread_rng().fill_bytes(&mut bytes);
    let key = URL_SAFE_NO_PAD.encode(bytes);
    let hash = hash_device_key(pepper, &key);
    (key, hash)
}

/// Compute HMAC-SHA256(pepper, device_key).
pub fn hash_device_key(pepper: &[u8], key: &str) -> Vec<u8> {
    let mut mac =
        HmacSha256::new_from_slice(pepper).expect("HMAC can take key of any size");
    mac.update(key.as_bytes());
    mac.finalize().into_bytes().to_vec()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn device_key_roundtrip() {
        let pepper = b"device-pepper";
        let (key, hash) = generate_device_key(pepper);
        assert!(!key.is_empty());
        assert_eq!(hash.len(), 32);

        let hash2 = hash_device_key(pepper, &key);
        assert_eq!(hash, hash2);
    }

    #[test]
    fn keys_are_unique() {
        let pepper = b"p";
        let (k1, _) = generate_device_key(pepper);
        let (k2, _) = generate_device_key(pepper);
        assert_ne!(k1, k2);
    }
}
