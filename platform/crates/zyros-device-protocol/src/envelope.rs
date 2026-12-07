// SPDX-License-Identifier: MIT OR Apache-2.0
//! Signed, audience-bound, time-limited semantic envelopes for device communication.

use std::collections::HashMap;
use std::sync::Mutex;

use chrono::{DateTime, Duration, Utc};
use ed25519_dalek::SigningKey;
use serde::{Deserialize, Serialize};
use uuid::Uuid;

use crate::classification::{DataClassification, PlacementPolicy};
use crate::crypto::{canonical_bytes, sha256_hex, sign, verify, ProtocolError};

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct Provenance {
    pub signer_id: String,
    /// Informational key fingerprint. Trust is established using an externally resolved key.
    pub verifying_key: String,
    pub signature: String,
    pub signed_at: String,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct SemanticEnvelope {
    pub protocol_version: u16,
    pub message_id: Uuid,
    pub audience: String,
    pub issued_at: String,
    pub expires_at: String,
    pub intent: String,
    pub capability: String,
    pub origin: String,
    pub context: serde_json::Value,
    pub semantic_profile_version: String,
    pub semantic_profile_digest: String,
    pub policy_version: String,
    /// Opaque payload or reference. Transport must not interpret arbitrary payload content.
    pub payload: serde_json::Value,
    pub data_classification: DataClassification,
    pub placement_policy: PlacementPolicy,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub provenance: Option<Provenance>,
}

impl SemanticEnvelope {
    fn canonical_body(&self) -> Result<Vec<u8>, ProtocolError> {
        #[derive(Serialize)]
        struct Body<'a> {
            protocol_version: u16,
            message_id: &'a Uuid,
            audience: &'a str,
            issued_at: &'a str,
            expires_at: &'a str,
            intent: &'a str,
            capability: &'a str,
            origin: &'a str,
            context: &'a serde_json::Value,
            semantic_profile_version: &'a str,
            semantic_profile_digest: &'a str,
            policy_version: &'a str,
            payload: &'a serde_json::Value,
            data_classification: DataClassification,
            placement_policy: PlacementPolicy,
        }
        canonical_bytes(&Body {
            protocol_version: self.protocol_version,
            message_id: &self.message_id,
            audience: &self.audience,
            issued_at: &self.issued_at,
            expires_at: &self.expires_at,
            intent: &self.intent,
            capability: &self.capability,
            origin: &self.origin,
            context: &self.context,
            semantic_profile_version: &self.semantic_profile_version,
            semantic_profile_digest: &self.semantic_profile_digest,
            policy_version: &self.policy_version,
            payload: &self.payload,
            data_classification: self.data_classification,
            placement_policy: self.placement_policy,
        })
    }

    pub fn content_digest(&self) -> Result<String, ProtocolError> {
        Ok(sha256_hex(&self.canonical_body()?))
    }

    pub fn validate_structure(&self) -> Result<(), ProtocolError> {
        if self.protocol_version != 1 {
            return Err(ProtocolError::InvalidEnvelope(format!(
                "unsupported protocol version: {}",
                self.protocol_version
            )));
        }
        if self.message_id.is_nil() {
            return Err(ProtocolError::InvalidEnvelope(
                "message_id must not be nil".into(),
            ));
        }
        for (name, value) in [
            ("audience", self.audience.as_str()),
            ("intent", self.intent.as_str()),
            ("capability", self.capability.as_str()),
            ("origin", self.origin.as_str()),
            (
                "semantic_profile_version",
                self.semantic_profile_version.as_str(),
            ),
            ("policy_version", self.policy_version.as_str()),
        ] {
            if value.trim().is_empty() {
                return Err(ProtocolError::InvalidEnvelope(format!(
                    "{name} is required"
                )));
            }
        }
        if self.semantic_profile_digest.len() != 64
            || !self
                .semantic_profile_digest
                .chars()
                .all(|c| c.is_ascii_hexdigit())
        {
            return Err(ProtocolError::InvalidEnvelope(
                "semantic_profile_digest must be a 64-character SHA-256 hex digest".into(),
            ));
        }
        Ok(())
    }

    pub fn sign(
        &mut self,
        signer_id: &str,
        signing_key: &SigningKey,
        signed_at: &str,
    ) -> Result<(), ProtocolError> {
        self.validate_structure()?;
        if signer_id.trim().is_empty() {
            return Err(ProtocolError::InvalidEnvelope(
                "signer_id is required".into(),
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

    /// Verify identity, audience, time bounds and signature against an externally trusted key.
    /// This method does not claim the message ID; use `verify_and_claim` before side effects.
    pub fn verify_with_trusted_key(
        &self,
        expected_signer_id: &str,
        trusted_verifying_key_hex: &str,
        expected_audience: &str,
        now: DateTime<Utc>,
        allowed_clock_skew: Duration,
        maximum_ttl: Duration,
    ) -> Result<(), ProtocolError> {
        self.validate_structure()?;
        if self.audience != expected_audience {
            return Err(ProtocolError::WrongAudience);
        }
        let provenance = self
            .provenance
            .as_ref()
            .ok_or(ProtocolError::VerificationFailed)?;
        if provenance.signer_id != expected_signer_id {
            return Err(ProtocolError::TrustMismatch);
        }
        let embedded_key = hex::decode(&provenance.verifying_key)
            .map_err(|error| ProtocolError::InvalidKey(error.to_string()))?;
        let trusted_key = hex::decode(trusted_verifying_key_hex)
            .map_err(|error| ProtocolError::InvalidKey(error.to_string()))?;
        if embedded_key != trusted_key {
            return Err(ProtocolError::TrustMismatch);
        }

        let issued_at = parse_time(&self.issued_at)?;
        let expires_at = parse_time(&self.expires_at)?;
        if expires_at <= issued_at {
            return Err(ProtocolError::InvalidEnvelope(
                "expires_at must be later than issued_at".into(),
            ));
        }
        if expires_at <= now {
            return Err(ProtocolError::Expired);
        }
        if issued_at > now + allowed_clock_skew {
            return Err(ProtocolError::ClockSkew);
        }
        if expires_at - issued_at > maximum_ttl {
            return Err(ProtocolError::InvalidEnvelope(
                "message TTL exceeds receiver policy".into(),
            ));
        }
        let signed_at = parse_time(&provenance.signed_at)?;
        if signed_at < issued_at - allowed_clock_skew
            || signed_at > now + allowed_clock_skew
            || signed_at > expires_at
        {
            return Err(ProtocolError::ClockSkew);
        }

        verify(
            trusted_verifying_key_hex,
            &self.canonical_body()?,
            &provenance.signature,
        )
    }

    /// Verify and atomically claim the message ID before a caller performs side effects.
    pub fn verify_and_claim<G: ReplayGuard>(
        &self,
        expected_signer_id: &str,
        trusted_verifying_key_hex: &str,
        expected_audience: &str,
        now: DateTime<Utc>,
        allowed_clock_skew: Duration,
        maximum_ttl: Duration,
        replay_guard: &G,
    ) -> Result<(), ProtocolError> {
        self.verify_with_trusted_key(
            expected_signer_id,
            trusted_verifying_key_hex,
            expected_audience,
            now,
            allowed_clock_skew,
            maximum_ttl,
        )?;
        let expires_at = parse_time(&self.expires_at)?;
        if !replay_guard.claim_once(expected_signer_id, self.message_id, expires_at, now)? {
            return Err(ProtocolError::ReplayDetected);
        }
        Ok(())
    }

    pub const fn respects_default_privacy(&self) -> bool {
        if !self
            .data_classification
            .allowed_to_untrusted_worker_by_default()
            && self.placement_policy.permits_public_worker()
        {
            return false;
        }
        true
    }
}

fn parse_time(value: &str) -> Result<DateTime<Utc>, ProtocolError> {
    DateTime::parse_from_rfc3339(value)
        .map(|value| value.with_timezone(&Utc))
        .map_err(|error| {
            ProtocolError::InvalidEnvelope(format!("invalid RFC3339 timestamp: {error}"))
        })
}

/// Atomic replay-claim boundary. Production implementations must persist claims and
/// enforce uniqueness transactionally across all receiver instances.
pub trait ReplayGuard: Send + Sync {
    fn claim_once(
        &self,
        signer_id: &str,
        message_id: Uuid,
        expires_at: DateTime<Utc>,
        now: DateTime<Utc>,
    ) -> Result<bool, ProtocolError>;
}

#[derive(Default)]
pub struct InMemoryReplayGuard {
    claims: Mutex<HashMap<(String, Uuid), DateTime<Utc>>>,
}

impl ReplayGuard for InMemoryReplayGuard {
    fn claim_once(
        &self,
        signer_id: &str,
        message_id: Uuid,
        expires_at: DateTime<Utc>,
        now: DateTime<Utc>,
    ) -> Result<bool, ProtocolError> {
        let mut claims = self
            .claims
            .lock()
            .map_err(|_| ProtocolError::ReplayGuard("replay cache lock poisoned".into()))?;
        claims.retain(|_, expiry| *expiry > now);
        let key = (signer_id.to_string(), message_id);
        if claims.contains_key(&key) {
            return Ok(false);
        }
        claims.insert(key, expires_at);
        Ok(true)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::crypto::{generate_signing_key, sha256_hex};
    use serde_json::json;

    fn sample(now: DateTime<Utc>) -> (SemanticEnvelope, SigningKey) {
        let key = generate_signing_key();
        let mut envelope = SemanticEnvelope {
            protocol_version: 1,
            message_id: Uuid::new_v4(),
            audience: "node-b".into(),
            issued_at: now.to_rfc3339(),
            expires_at: (now + Duration::minutes(2)).to_rfc3339(),
            intent: "system.health.read".into(),
            capability: "system.health.read".into(),
            origin: "node-a".into(),
            context: json!({"task":"health-check"}),
            semantic_profile_version: "1.0.0".into(),
            semantic_profile_digest: sha256_hex(b"profile"),
            policy_version: "policy-v1".into(),
            payload: json!({"scope":"local"}),
            data_classification: DataClassification::Public,
            placement_policy: PlacementPolicy::VerifiedNode,
            provenance: None,
        };
        envelope.sign("node-a", &key, &now.to_rfc3339()).unwrap();
        (envelope, key)
    }

    #[test]
    fn envelope_verifies_only_against_trusted_identity() {
        let now = Utc::now();
        let (envelope, key) = sample(now);
        let trusted = hex::encode(key.verifying_key().to_bytes());
        assert!(envelope
            .verify_with_trusted_key(
                "node-a",
                &trusted,
                "node-b",
                now,
                Duration::seconds(5),
                Duration::minutes(5)
            )
            .is_ok());
        assert!(envelope
            .verify_with_trusted_key(
                "attacker",
                &trusted,
                "node-b",
                now,
                Duration::seconds(5),
                Duration::minutes(5)
            )
            .is_err());
        let other_key = generate_signing_key();
        assert!(envelope
            .verify_with_trusted_key(
                "node-a",
                &hex::encode(other_key.verifying_key().to_bytes()),
                "node-b",
                now,
                Duration::seconds(5),
                Duration::minutes(5)
            )
            .is_err());
    }

    #[test]
    fn audience_expiry_and_ttl_are_enforced() {
        let now = Utc::now();
        let (envelope, key) = sample(now);
        let trusted = hex::encode(key.verifying_key().to_bytes());
        assert!(matches!(
            envelope.verify_with_trusted_key(
                "node-a",
                &trusted,
                "node-c",
                now,
                Duration::seconds(5),
                Duration::minutes(5)
            ),
            Err(ProtocolError::WrongAudience)
        ));
        assert!(matches!(
            envelope.verify_with_trusted_key(
                "node-a",
                &trusted,
                "node-b",
                now,
                Duration::seconds(5),
                Duration::seconds(30)
            ),
            Err(ProtocolError::InvalidEnvelope(_))
        ));
        let expired_now = now + Duration::minutes(3);
        assert!(matches!(
            envelope.verify_with_trusted_key(
                "node-a",
                &trusted,
                "node-b",
                expired_now,
                Duration::seconds(5),
                Duration::minutes(5)
            ),
            Err(ProtocolError::Expired)
        ));
    }

    #[test]
    fn replay_claim_is_single_use() {
        let now = Utc::now();
        let (envelope, key) = sample(now);
        let trusted = hex::encode(key.verifying_key().to_bytes());
        let guard = InMemoryReplayGuard::default();
        let verify = || {
            envelope.verify_and_claim(
                "node-a",
                &trusted,
                "node-b",
                now,
                Duration::seconds(5),
                Duration::minutes(5),
                &guard,
            )
        };
        assert!(verify().is_ok());
        assert!(matches!(verify(), Err(ProtocolError::ReplayDetected)));
    }

    #[test]
    fn private_payload_cannot_use_public_worker_placement_by_default() {
        let now = Utc::now();
        let (mut envelope, _) = sample(now);
        envelope.data_classification = DataClassification::HumanPrivate;
        envelope.placement_policy = PlacementPolicy::PublicWorker;
        assert!(!envelope.respects_default_privacy());
    }
}
