// SPDX-License-Identifier: MIT OR Apache-2.0
//! Signed evidence describing the result of a delegated workload.

use ed25519_dalek::SigningKey;
use serde::{Deserialize, Serialize};

use crate::crypto::{canonical_bytes, sha256_hex, sign, verify, ProtocolError};
use crate::envelope::Provenance;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "SCREAMING_SNAKE_CASE")]
pub enum VerificationResult {
    Success,
    Failed,
    Tampered,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct WorkReceipt {
    pub work_id: String,
    pub requester: String,
    pub provider: String,
    pub capability: String,
    pub input_digest: String,
    pub output_digest: String,
    pub execution_version: String,
    pub created_at: String,
    pub completed_at: String,
    pub policy_version: String,
    pub verification: VerificationResult,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub provenance: Option<Provenance>,
}

impl WorkReceipt {
    fn canonical_body(&self) -> Result<Vec<u8>, ProtocolError> {
        #[derive(Serialize)]
        struct Body<'a> {
            work_id: &'a str,
            requester: &'a str,
            provider: &'a str,
            capability: &'a str,
            input_digest: &'a str,
            output_digest: &'a str,
            execution_version: &'a str,
            created_at: &'a str,
            completed_at: &'a str,
            policy_version: &'a str,
            verification: VerificationResult,
        }
        canonical_bytes(&Body {
            work_id: &self.work_id,
            requester: &self.requester,
            provider: &self.provider,
            capability: &self.capability,
            input_digest: &self.input_digest,
            output_digest: &self.output_digest,
            execution_version: &self.execution_version,
            created_at: &self.created_at,
            completed_at: &self.completed_at,
            policy_version: &self.policy_version,
            verification: self.verification,
        })
    }

    pub fn sign(
        &mut self,
        signer_id: &str,
        signing_key: &SigningKey,
        signed_at: &str,
    ) -> Result<(), ProtocolError> {
        if signer_id.trim().is_empty() || signer_id != self.provider {
            return Err(ProtocolError::InvalidEnvelope(
                "receipt signer must match provider identity".into(),
            ));
        }
        let body = self.canonical_body()?;
        self.provenance = Some(Provenance {
            signer_id: signer_id.to_string(),
            verifying_key: hex::encode(signing_key.verifying_key().to_bytes()),
            signature: sign(signing_key, &body),
            signed_at: signed_at.to_string(),
        });
        Ok(())
    }

    /// Verify against the trusted provider identity and bind the signer to the receipt.
    pub fn verify_for_provider(
        &self,
        expected_provider_id: &str,
        trusted_verifying_key_hex: &str,
    ) -> Result<(), ProtocolError> {
        if self.provider != expected_provider_id {
            return Err(ProtocolError::TrustMismatch);
        }
        let provenance = self
            .provenance
            .as_ref()
            .ok_or(ProtocolError::VerificationFailed)?;
        if provenance.signer_id != expected_provider_id {
            return Err(ProtocolError::TrustMismatch);
        }
        let embedded = hex::decode(&provenance.verifying_key)
            .map_err(|error| ProtocolError::InvalidKey(error.to_string()))?;
        let trusted = hex::decode(trusted_verifying_key_hex)
            .map_err(|error| ProtocolError::InvalidKey(error.to_string()))?;
        if embedded != trusted {
            return Err(ProtocolError::TrustMismatch);
        }
        verify(
            trusted_verifying_key_hex,
            &self.canonical_body()?,
            &provenance.signature,
        )
    }

    pub fn binds_work(
        &self,
        expected_work_id: &str,
        expected_requester: &str,
        expected_capability: &str,
        expected_input: &[u8],
        actual_output: &[u8],
    ) -> Result<(), ProtocolError> {
        if self.work_id != expected_work_id
            || self.requester != expected_requester
            || self.capability != expected_capability
        {
            return Err(ProtocolError::TrustMismatch);
        }
        if self.input_digest != sha256_hex(expected_input)
            || self.output_digest != sha256_hex(actual_output)
        {
            return Err(ProtocolError::VerificationFailed);
        }
        if !self.is_successful() {
            return Err(ProtocolError::VerificationFailed);
        }
        Ok(())
    }

    pub const fn is_successful(&self) -> bool {
        matches!(self.verification, VerificationResult::Success)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::crypto::generate_signing_key;

    fn sample() -> WorkReceipt {
        WorkReceipt {
            work_id: "work-1".into(),
            requester: "user-1".into(),
            provider: "node-1".into(),
            capability: "compute.embedding".into(),
            input_digest: sha256_hex(b"input"),
            output_digest: sha256_hex(b"output"),
            execution_version: "1.0.0".into(),
            created_at: "2026-12-06T00:00:00Z".into(),
            completed_at: "2026-12-06T00:00:01Z".into(),
            policy_version: "policy-v1".into(),
            verification: VerificationResult::Success,
            provenance: None,
        }
    }

    #[test]
    fn receipt_verifies_against_expected_provider_key() {
        let key = generate_signing_key();
        let trusted = hex::encode(key.verifying_key().to_bytes());
        let mut receipt = sample();
        receipt
            .sign("node-1", &key, "2026-12-06T00:00:01Z")
            .unwrap();
        assert!(receipt.verify_for_provider("node-1", &trusted).is_ok());
        assert!(receipt.verify_for_provider("node-2", &trusted).is_err());
    }

    #[test]
    fn receipt_binds_identity_and_input_output_digests() {
        let key = generate_signing_key();
        let trusted = hex::encode(key.verifying_key().to_bytes());
        let mut receipt = sample();
        receipt
            .sign("node-1", &key, "2026-12-06T00:00:01Z")
            .unwrap();
        receipt.verify_for_provider("node-1", &trusted).unwrap();
        assert!(receipt
            .binds_work("work-1", "user-1", "compute.embedding", b"input", b"output")
            .is_ok());
        assert!(receipt
            .binds_work("work-1", "user-2", "compute.embedding", b"input", b"output")
            .is_err());
        assert!(receipt
            .binds_work(
                "work-1",
                "user-1",
                "compute.embedding",
                b"input",
                b"tampered"
            )
            .is_err());
    }

    #[test]
    fn failed_receipt_is_never_successful() {
        let mut receipt = sample();
        receipt.verification = VerificationResult::Failed;
        assert!(!receipt.is_successful());
    }
}
