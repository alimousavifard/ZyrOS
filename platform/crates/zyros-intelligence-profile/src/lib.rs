// SPDX-License-Identifier: MIT OR Apache-2.0
#![forbid(unsafe_code)]

//! Signed, digest-addressed per-Node intelligence configuration.
//!
//! Adapted from RHELMA Native Intelligence profile contracts. This crate describes
//! the intelligence configuration a Node is authorized to expose. It does not host
//! models, execute tools, persist profile history, or grant runtime permissions.

use std::collections::{BTreeMap, BTreeSet};

use ed25519_dalek::SigningKey;
use serde::{Deserialize, Serialize};
use zyros_device_protocol::crypto::{canonical_bytes, sha256_hex, sign, verify, ProtocolError};

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ComponentRef {
    pub id: String,
    pub version: String,
    pub digest: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct KnowledgeRef {
    pub id: String,
    pub version: String,
    pub digest: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ToolCapability {
    pub capability: String,
    pub tool_schema_id: String,
    pub accepted_risk: AcceptedRisk,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "SCREAMING_SNAKE_CASE")]
pub enum AcceptedRisk {
    None,
    Low,
    Medium,
    High,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "SCREAMING_SNAKE_CASE", tag = "kind")]
pub enum ModelProvider {
    Local,
    External {
        endpoint: String,
    },
    Specialized {
        model_id: String,
    },
    Hybrid {
        primary: Box<ModelProvider>,
        fallback: Box<ModelProvider>,
    },
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ModelAdapterConfig {
    pub provider: ModelProvider,
    pub model_id: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub config_fingerprint: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ProfileProvenance {
    pub authority_id: String,
    /// Informational key fingerprint; verification uses an external trust anchor.
    pub verifying_key: String,
    pub signed_at: String,
    pub signature: String,
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct ProfileLineage {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub previous_version: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub rollback_target: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct NativeIntelligenceProfile {
    /// Stable device identity; independent of model provider and profile version.
    pub node_id: String,
    pub profile_id: String,
    pub profile_version: String,
    pub semantic_profile_digest: String,
    pub lexicon: ComponentRef,
    pub knowledge: Vec<KnowledgeRef>,
    /// Map key is the canonical capability identifier.
    pub tool_capabilities: BTreeMap<String, ToolCapability>,
    pub policy_vocabulary: ComponentRef,
    pub model_adapter: ModelAdapterConfig,
    pub created_at: String,
    pub updated_at: String,
    pub lineage: ProfileLineage,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub provenance: Option<ProfileProvenance>,
}

#[derive(Debug, thiserror::Error, PartialEq, Eq)]
pub enum ProfileError {
    #[error("malformed profile: {0}")]
    Malformed(String),
    #[error("capability exceeds Node admission: {0}")]
    ExceedsAdmission(String),
    #[error("profile signature or authority verification failed")]
    UntrustedProfile,
    #[error("semantic envelope does not bind to this profile digest/version")]
    EnvelopeBindMismatch,
}

impl NativeIntelligenceProfile {
    fn canonical_body(&self) -> Result<Vec<u8>, ProtocolError> {
        #[derive(Serialize)]
        struct Body<'a> {
            node_id: &'a str,
            profile_id: &'a str,
            profile_version: &'a str,
            semantic_profile_digest: &'a str,
            lexicon: &'a ComponentRef,
            knowledge: &'a Vec<KnowledgeRef>,
            tool_capabilities: &'a BTreeMap<String, ToolCapability>,
            policy_vocabulary: &'a ComponentRef,
            model_adapter: &'a ModelAdapterConfig,
            created_at: &'a str,
            updated_at: &'a str,
            lineage: &'a ProfileLineage,
        }
        canonical_bytes(&Body {
            node_id: &self.node_id,
            profile_id: &self.profile_id,
            profile_version: &self.profile_version,
            semantic_profile_digest: &self.semantic_profile_digest,
            lexicon: &self.lexicon,
            knowledge: &self.knowledge,
            tool_capabilities: &self.tool_capabilities,
            policy_vocabulary: &self.policy_vocabulary,
            model_adapter: &self.model_adapter,
            created_at: &self.created_at,
            updated_at: &self.updated_at,
            lineage: &self.lineage,
        })
    }

    pub fn content_digest(&self) -> Result<String, ProtocolError> {
        Ok(sha256_hex(&self.canonical_body()?))
    }

    pub fn validate_structure(&self) -> Result<(), ProfileError> {
        for (field, value) in [
            ("node_id", self.node_id.as_str()),
            ("profile_id", self.profile_id.as_str()),
            ("profile_version", self.profile_version.as_str()),
            ("created_at", self.created_at.as_str()),
            ("updated_at", self.updated_at.as_str()),
            ("model_id", self.model_adapter.model_id.as_str()),
        ] {
            if value.trim().is_empty() {
                return Err(ProfileError::Malformed(format!("{field} is required")));
            }
        }
        validate_digest("semantic_profile_digest", &self.semantic_profile_digest)?;
        validate_component("lexicon", &self.lexicon)?;
        validate_component("policy_vocabulary", &self.policy_vocabulary)?;
        for reference in &self.knowledge {
            validate_identifier("knowledge.id", &reference.id)?;
            validate_identifier("knowledge.version", &reference.version)?;
            validate_digest("knowledge.digest", &reference.digest)?;
        }
        for (key, tool) in &self.tool_capabilities {
            validate_identifier("tool capability key", key)?;
            validate_identifier("tool capability", &tool.capability)?;
            validate_identifier("tool schema id", &tool.tool_schema_id)?;
            if key != &tool.capability {
                return Err(ProfileError::Malformed(format!(
                    "tool capability map key does not match capability: {key}"
                )));
            }
        }
        validate_model_provider(&self.model_adapter.provider)?;
        Ok(())
    }

    /// A profile may expose only capabilities already admitted to this Node.
    pub fn validate_against_admission(
        &self,
        admitted_capabilities: &BTreeSet<String>,
    ) -> Result<(), ProfileError> {
        for capability in self.tool_capabilities.keys() {
            if !admitted_capabilities.contains(capability) {
                return Err(ProfileError::ExceedsAdmission(capability.clone()));
            }
        }
        Ok(())
    }

    pub fn sign(
        &mut self,
        authority_id: &str,
        authority_key: &SigningKey,
        signed_at: &str,
    ) -> Result<(), ProtocolError> {
        self.validate_structure()
            .map_err(|error| ProtocolError::InvalidEnvelope(error.to_string()))?;
        if authority_id.trim().is_empty() {
            return Err(ProtocolError::InvalidEnvelope(
                "authority_id is required".into(),
            ));
        }
        let body = self.canonical_body()?;
        self.provenance = Some(ProfileProvenance {
            authority_id: authority_id.to_string(),
            verifying_key: hex::encode(authority_key.verifying_key().to_bytes()),
            signed_at: signed_at.to_string(),
            signature: sign(authority_key, &body),
        });
        Ok(())
    }

    /// Verify the profile against an externally trusted authority identity and key.
    pub fn verify_with_authority(
        &self,
        expected_authority_id: &str,
        trusted_authority_key_hex: &str,
    ) -> Result<(), ProfileError> {
        self.validate_structure()?;
        let provenance = self
            .provenance
            .as_ref()
            .ok_or(ProfileError::UntrustedProfile)?;
        if provenance.authority_id != expected_authority_id {
            return Err(ProfileError::UntrustedProfile);
        }
        let embedded =
            hex::decode(&provenance.verifying_key).map_err(|_| ProfileError::UntrustedProfile)?;
        let trusted =
            hex::decode(trusted_authority_key_hex).map_err(|_| ProfileError::UntrustedProfile)?;
        if embedded != trusted {
            return Err(ProfileError::UntrustedProfile);
        }
        verify(
            trusted_authority_key_hex,
            &self
                .canonical_body()
                .map_err(|_| ProfileError::UntrustedProfile)?,
            &provenance.signature,
        )
        .map_err(|_| ProfileError::UntrustedProfile)
    }

    pub fn binds_envelope(
        &self,
        envelope_profile_digest: &str,
        envelope_profile_version: &str,
    ) -> Result<(), ProfileError> {
        let expected = self
            .content_digest()
            .map_err(|_| ProfileError::UntrustedProfile)?;
        if expected != envelope_profile_digest || self.profile_version != envelope_profile_version {
            return Err(ProfileError::EnvelopeBindMismatch);
        }
        Ok(())
    }
}

fn validate_component(name: &str, reference: &ComponentRef) -> Result<(), ProfileError> {
    validate_identifier(&format!("{name}.id"), &reference.id)?;
    validate_identifier(&format!("{name}.version"), &reference.version)?;
    validate_digest(&format!("{name}.digest"), &reference.digest)
}

fn validate_identifier(name: &str, value: &str) -> Result<(), ProfileError> {
    if value.trim().is_empty() || value.chars().any(char::is_whitespace) {
        return Err(ProfileError::Malformed(format!(
            "{name} must be non-empty and contain no whitespace"
        )));
    }
    Ok(())
}

fn validate_digest(name: &str, value: &str) -> Result<(), ProfileError> {
    if value.len() != 64 || !value.chars().all(|character| character.is_ascii_hexdigit()) {
        return Err(ProfileError::Malformed(format!(
            "{name} must be a 64-character SHA-256 hex digest"
        )));
    }
    Ok(())
}

fn validate_model_provider(provider: &ModelProvider) -> Result<(), ProfileError> {
    match provider {
        ModelProvider::Local => Ok(()),
        ModelProvider::External { endpoint } => {
            if endpoint.starts_with("https://") {
                Ok(())
            } else {
                Err(ProfileError::Malformed(
                    "external model endpoint must use HTTPS".into(),
                ))
            }
        }
        ModelProvider::Specialized { model_id } => {
            validate_identifier("specialized model_id", model_id)
        }
        ModelProvider::Hybrid { primary, fallback } => {
            if matches!(primary.as_ref(), ModelProvider::Hybrid { .. })
                || matches!(fallback.as_ref(), ModelProvider::Hybrid { .. })
            {
                return Err(ProfileError::Malformed(
                    "nested hybrid model providers are not supported".into(),
                ));
            }
            validate_model_provider(primary)?;
            validate_model_provider(fallback)
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use chrono::Utc;
    use zyros_device_protocol::crypto::generate_signing_key;

    fn sample_profile() -> NativeIntelligenceProfile {
        let mut tools = BTreeMap::new();
        tools.insert(
            "system.health.read".into(),
            ToolCapability {
                capability: "system.health.read".into(),
                tool_schema_id: "system.health.read.v1".into(),
                accepted_risk: AcceptedRisk::Low,
            },
        );
        let now = Utc::now().to_rfc3339();
        NativeIntelligenceProfile {
            node_id: "node-01".into(),
            profile_id: "profile-node-01".into(),
            profile_version: "1.0.0".into(),
            semantic_profile_digest: sha256_hex(b"semantic-profile-v1"),
            lexicon: ComponentRef {
                id: "lexicon-core".into(),
                version: "1".into(),
                digest: sha256_hex(b"lexicon"),
            },
            knowledge: vec![KnowledgeRef {
                id: "base-knowledge".into(),
                version: "1".into(),
                digest: sha256_hex(b"knowledge"),
            }],
            tool_capabilities: tools,
            policy_vocabulary: ComponentRef {
                id: "policy-core".into(),
                version: "1".into(),
                digest: sha256_hex(b"policy"),
            },
            model_adapter: ModelAdapterConfig {
                provider: ModelProvider::Local,
                model_id: "local-model".into(),
                config_fingerprint: None,
            },
            created_at: now.clone(),
            updated_at: now,
            lineage: ProfileLineage::default(),
            provenance: None,
        }
    }

    #[test]
    fn profile_requires_external_trust_anchor() {
        let key = generate_signing_key();
        let trusted = hex::encode(key.verifying_key().to_bytes());
        let mut profile = sample_profile();
        profile
            .sign("zyros-profile-authority", &key, &Utc::now().to_rfc3339())
            .unwrap();
        assert!(profile
            .verify_with_authority("zyros-profile-authority", &trusted)
            .is_ok());
        assert!(profile.verify_with_authority("attacker", &trusted).is_err());
        let other = generate_signing_key();
        assert!(profile
            .verify_with_authority(
                "zyros-profile-authority",
                &hex::encode(other.verifying_key().to_bytes())
            )
            .is_err());
    }

    #[test]
    fn profile_cannot_exceed_admitted_capabilities() {
        let profile = sample_profile();
        let admitted = BTreeSet::from(["system.health.read".to_string()]);
        assert!(profile.validate_against_admission(&admitted).is_ok());
        let empty = BTreeSet::new();
        assert!(matches!(
            profile.validate_against_admission(&empty),
            Err(ProfileError::ExceedsAdmission(_))
        ));
    }

    #[test]
    fn profile_digest_changes_when_configuration_changes() {
        let mut profile = sample_profile();
        let first = profile.content_digest().unwrap();
        profile.model_adapter.model_id = "another-model".into();
        assert_ne!(first, profile.content_digest().unwrap());
        assert_eq!(profile.node_id, "node-01");
    }

    #[test]
    fn external_provider_requires_https() {
        let mut profile = sample_profile();
        profile.model_adapter.provider = ModelProvider::External {
            endpoint: "http://model.internal".into(),
        };
        assert!(matches!(
            profile.validate_structure(),
            Err(ProfileError::Malformed(_))
        ));
    }

    #[test]
    fn profile_tampering_invalidates_signature() {
        let key = generate_signing_key();
        let trusted = hex::encode(key.verifying_key().to_bytes());
        let mut profile = sample_profile();
        profile
            .sign("zyros-profile-authority", &key, &Utc::now().to_rfc3339())
            .unwrap();
        profile.policy_vocabulary.digest = sha256_hex(b"tampered");
        assert!(profile
            .verify_with_authority("zyros-profile-authority", &trusted)
            .is_err());
    }
}
