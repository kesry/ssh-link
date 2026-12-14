//! AES-256-GCM encryption used to keep the hosts data file off-plaintext.

use aes_gcm::aead::{Aead, KeyInit};
use aes_gcm::{Aes256Gcm, Nonce};
use ring::pbkdf2;
use ring::rand::{SecureRandom, SystemRandom};
use std::num::NonZeroU32;

const NONCE_LEN: usize = 12;
/// PBKDF2 iterations for password-derived keys.
const PBKDF2_ITERS: u32 = 120_000;
/// Fixed plaintext used to verify a password without touching hosts data.
pub const PASSWORD_CHECK_PLAINTEXT: &[u8] = b"ssh-link-password-check";

/// Generate `n` cryptographically random bytes.
pub fn random_bytes(n: usize) -> Result<Vec<u8>, String> {
    let rng = SystemRandom::new();
    let mut buf = vec![0u8; n];
    rng.fill(&mut buf)
        .map_err(|_| "random generator failed".to_string())?;
    Ok(buf)
}

/// Derive a 256-bit key from a password + salt (PBKDF2-HMAC-SHA256).
pub fn derive_key(password: &str, salt: &[u8]) -> Result<[u8; 32], String> {
    let iters = NonZeroU32::new(PBKDF2_ITERS).ok_or("invalid iterations")?;
    let mut key = [0u8; 32];
    let algorithm = pbkdf2::PBKDF2_HMAC_SHA256;
    pbkdf2::derive(algorithm, iters, salt, password.as_bytes(), &mut key);
    Ok(key)
}

/// Generate a fresh random 256-bit key.
pub fn generate_key() -> Result<[u8; 32], String> {
    let rng = SystemRandom::new();
    let mut key = [0u8; 32];
    rng.fill(&mut key)
        .map_err(|_| "random generator failed".to_string())?;
    Ok(key)
}

fn random_nonce() -> Result<[u8; NONCE_LEN], String> {
    let rng = SystemRandom::new();
    let mut nonce = [0u8; NONCE_LEN];
    rng.fill(&mut nonce)
        .map_err(|_| "random generator failed".to_string())?;
    Ok(nonce)
}

/// Encrypt `plaintext`, returning `nonce || ciphertext`.
pub fn encrypt(key: &[u8; 32], plaintext: &[u8]) -> Result<Vec<u8>, String> {
    let cipher = Aes256Gcm::new_from_slice(key).map_err(|e| e.to_string())?;
    let nonce_bytes = random_nonce()?;
    let nonce = Nonce::from_slice(&nonce_bytes);
    let ciphertext = cipher
        .encrypt(nonce, plaintext)
        .map_err(|_| "encrypt failed".to_string())?;
    let mut out = Vec::with_capacity(NONCE_LEN + ciphertext.len());
    out.extend_from_slice(&nonce_bytes);
    out.extend_from_slice(&ciphertext);
    Ok(out)
}

/// Decrypt data produced by [`encrypt`].
pub fn decrypt(key: &[u8; 32], data: &[u8]) -> Result<Vec<u8>, String> {
    if data.len() < NONCE_LEN {
        return Err("ciphertext too short".to_string());
    }
    let (nonce_bytes, ciphertext) = data.split_at(NONCE_LEN);
    let cipher = Aes256Gcm::new_from_slice(key).map_err(|e| e.to_string())?;
    let nonce = Nonce::from_slice(nonce_bytes);
    cipher
        .decrypt(nonce, ciphertext)
        .map_err(|_| "decrypt failed (wrong key?)".to_string())
}

/// Generate a random, URL-safe access token (32 bytes of entropy).
pub fn generate_token() -> Result<String, String> {
    use base64::Engine;
    let bytes = random_bytes(32)?;
    Ok(base64::engine::general_purpose::URL_SAFE_NO_PAD.encode(bytes))
}

/// Hex-encoded SHA-256 of a token. Only the hash is ever persisted.
pub fn token_hash(token: &str) -> String {
    use ring::digest::{digest, SHA256};
    digest(&SHA256, token.as_bytes())
        .as_ref()
        .iter()
        .map(|b| format!("{b:02x}"))
        .collect()
}

#[cfg(test)]
mod token_tests {
    use super::*;

    #[test]
    fn tokens_are_unique_and_hash_is_stable() {
        let a = generate_token().unwrap();
        let b = generate_token().unwrap();
        assert_ne!(a, b);
        assert_eq!(token_hash(&a), token_hash(&a));
        assert_eq!(token_hash(&a).len(), 64);
    }
}
