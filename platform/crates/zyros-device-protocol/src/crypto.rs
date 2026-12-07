// SPDX-License-Identifier: MIT OR Apache-2.0
//! Deterministic message encoding, hashing and Ed25519 primitives.

use ed25519_dalek::{Signature, Signer, SigningKey, Verifier, VerifyingKey};
use rand::rngs::OsRng;
use sha2::{Digest, Sha256};

#[derive(Debug, thiserror::Error, PartialEq, Eq)]
pub enum ProtocolError {
    #[error("encoding error: {0}")]
    Encode(String),
    #[error("signature verification failed")]
    VerificationFailed,
    #[error("invalid key or signature: {0}")]
    InvalidKey(String),
    #[error("trusted identity does not match message provenance")]
    TrustMismatch,
    #[error("message audience mismatch")]
    WrongAudience,
    #[error("message has expired")]
    Expired,
    #[error("message issue time is outside the allowed clock skew")]
    ClockSkew,
    #[error("invalid message envelope: {0}")]
    InvalidEnvelope(String),
    #[error("replayed message")]
    ReplayDetected,
    #[error("replay guard failure: {0}")]
    ReplayGuard(String),
}

/// Deterministically encode a serializable value. Protocol structs use ordered maps.
pub fn canonical_bytes<T: serde::Serialize>(value: &T) -> Result<Vec<u8>, ProtocolError> {
    serde_json::to_vec(value).map_err(|error| ProtocolError::Encode(error.to_string()))
}

pub fn sha256_hex(bytes: &[u8]) -> String {
    hex::encode(Sha256::digest(bytes))
}

pub fn generate_signing_key() -> SigningKey {
    SigningKey::generate(&mut OsRng)
}

pub fn sign(key: &SigningKey, canonical: &[u8]) -> String {
    hex::encode(key.sign(canonical).to_bytes())
}

pub fn verify(
    trusted_verifying_key_hex: &str,
    canonical: &[u8],
    signature_hex: &str,
) -> Result<(), ProtocolError> {
    let key_bytes: [u8; 32] = hex::decode(trusted_verifying_key_hex)
        .map_err(|error| ProtocolError::InvalidKey(error.to_string()))?
        .try_into()
        .map_err(|_| ProtocolError::InvalidKey("Ed25519 public key must be 32 bytes".into()))?;
    let key = VerifyingKey::from_bytes(&key_bytes)
        .map_err(|error| ProtocolError::InvalidKey(error.to_string()))?;
    let signature_bytes = hex::decode(signature_hex)
        .map_err(|error| ProtocolError::InvalidKey(error.to_string()))?;
    let signature = Signature::from_slice(&signature_bytes)
        .map_err(|error| ProtocolError::InvalidKey(error.to_string()))?;
    key.verify(canonical, &signature)
        .map_err(|_| ProtocolError::VerificationFailed)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn trusted_key_sign_and_verify_round_trip() {
        let key = generate_signing_key();
        let public = hex::encode(key.verifying_key().to_bytes());
        let message = b"zyros-protocol-message";
        let signature = sign(&key, message);
        assert!(verify(&public, message, &signature).is_ok());
        assert!(verify(&public, b"tampered", &signature).is_err());
    }

    #[test]
    fn digest_is_deterministic() {
        assert_eq!(sha256_hex(b"abc"), sha256_hex(b"abc"));
        assert_ne!(sha256_hex(b"abc"), sha256_hex(b"abd"));
    }
}
