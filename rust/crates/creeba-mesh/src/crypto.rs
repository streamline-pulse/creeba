use ed25519_dalek::{Signature, Signer, SigningKey, Verifier, VerifyingKey};
use rand::RngCore;

/// A node is its ed25519 key pair; its id is the lowercase hex public key,
/// the same id iroh derives from the same secret key.
pub trait NodeCrypto: Send + Sync {
    fn generate_secret_key(&self) -> [u8; 32];
    fn public_key_of(&self, secret_key: &[u8; 32]) -> String;
    fn sign(&self, secret_key: &[u8; 32], message: &[u8]) -> [u8; 64];
    fn verify(&self, public_key: &str, message: &[u8], signature: &[u8]) -> bool;
}

#[derive(Debug, Clone, Copy, Default)]
pub struct Ed25519;

impl NodeCrypto for Ed25519 {
    fn generate_secret_key(&self) -> [u8; 32] {
        let mut key = [0u8; 32];
        rand::thread_rng().fill_bytes(&mut key);
        key
    }

    fn public_key_of(&self, secret_key: &[u8; 32]) -> String {
        bytes_to_hex(
            SigningKey::from_bytes(secret_key)
                .verifying_key()
                .as_bytes(),
        )
    }

    fn sign(&self, secret_key: &[u8; 32], message: &[u8]) -> [u8; 64] {
        SigningKey::from_bytes(secret_key).sign(message).to_bytes()
    }

    fn verify(&self, public_key: &str, message: &[u8], signature: &[u8]) -> bool {
        let Some(key) = hex_to_bytes(public_key)
            .ok()
            .and_then(|b| <[u8; 32]>::try_from(b.as_slice()).ok())
            .and_then(|b| VerifyingKey::from_bytes(&b).ok())
        else {
            return false;
        };
        let Ok(signature) = <[u8; 64]>::try_from(signature) else {
            return false;
        };
        key.verify(message, &Signature::from_bytes(&signature))
            .is_ok()
    }
}

pub fn bytes_to_hex(bytes: &[u8]) -> String {
    bytes.iter().map(|b| format!("{b:02x}")).collect()
}

pub fn hex_to_bytes(hex: &str) -> Result<Vec<u8>, String> {
    if !hex.len().is_multiple_of(2) || hex.is_empty() || !hex.bytes().all(|b| b.is_ascii_hexdigit())
    {
        return Err("invalid hex".into());
    }
    (0..hex.len())
        .step_by(2)
        .map(|i| u8::from_str_radix(&hex[i..i + 2], 16).map_err(|e| e.to_string()))
        .collect()
}

pub fn random_hex(bytes: usize) -> String {
    let mut buf = vec![0u8; bytes];
    rand::thread_rng().fill_bytes(&mut buf);
    bytes_to_hex(&buf)
}
