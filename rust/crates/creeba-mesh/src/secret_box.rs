use chacha20poly1305::aead::{Aead, KeyInit};
use chacha20poly1305::{XChaCha20Poly1305, XNonce};
use rand::RngCore;

use crate::crypto::{bytes_to_hex, hex_to_bytes};

const VERSION: u8 = 1;
const KEY_BYTES: usize = 32;
const NONCE_BYTES: usize = 24;
const TAG_BYTES: usize = 16;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SecretBoxError(pub String);

impl std::fmt::Display for SecretBoxError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "secret box: {}", self.0)
    }
}

impl std::error::Error for SecretBoxError {}

fn cipher(key: &[u8]) -> Result<XChaCha20Poly1305, SecretBoxError> {
    if key.len() != KEY_BYTES {
        return Err(SecretBoxError(format!(
            "key must be {KEY_BYTES} bytes, got {}",
            key.len()
        )));
    }
    XChaCha20Poly1305::new_from_slice(key).map_err(|e| SecretBoxError(e.to_string()))
}

pub fn new_secret_key() -> [u8; KEY_BYTES] {
    let mut key = [0u8; KEY_BYTES];
    rand::thread_rng().fill_bytes(&mut key);
    key
}

/// Hex of `version || nonce || ciphertext+tag`, with a fresh random nonce.
pub fn encrypt_secret(key: &[u8], plaintext: &str) -> Result<String, SecretBoxError> {
    let mut nonce = [0u8; NONCE_BYTES];
    rand::thread_rng().fill_bytes(&mut nonce);
    let sealed = cipher(key)?
        .encrypt(XNonce::from_slice(&nonce), plaintext.as_bytes())
        .map_err(|_| SecretBoxError("encryption failed".into()))?;
    let mut out = Vec::with_capacity(1 + NONCE_BYTES + sealed.len());
    out.push(VERSION);
    out.extend_from_slice(&nonce);
    out.extend_from_slice(&sealed);
    Ok(bytes_to_hex(&out))
}

pub fn decrypt_secret(key: &[u8], sealed: &str) -> Result<String, SecretBoxError> {
    let bytes = hex_to_bytes(sealed).map_err(SecretBoxError)?;
    if bytes.len() < 1 + NONCE_BYTES + TAG_BYTES {
        return Err(SecretBoxError("ciphertext too short".into()));
    }
    if bytes[0] != VERSION {
        return Err(SecretBoxError(format!("unsupported version {}", bytes[0])));
    }
    let plain = cipher(key)?
        .decrypt(
            XNonce::from_slice(&bytes[1..1 + NONCE_BYTES]),
            &bytes[1 + NONCE_BYTES..],
        )
        .map_err(|_| SecretBoxError("the ciphertext does not authenticate".into()))?;
    String::from_utf8(plain).map_err(|e| SecretBoxError(e.to_string()))
}

pub fn is_encrypted_secret(value: &str) -> bool {
    value.len().is_multiple_of(2)
        && value.len() >= (1 + NONCE_BYTES + TAG_BYTES) * 2
        && value.starts_with("01")
        && value.bytes().all(|b| b.is_ascii_hexdigit())
}
