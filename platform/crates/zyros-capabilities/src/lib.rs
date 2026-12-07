// SPDX-License-Identifier: MIT OR Apache-2.0
#![forbid(unsafe_code)]

//! Versioned capability manifests and agent-action contracts.
//!
//! Adapted from the capability-manifest model used in RHELMA. This crate defines
//! what a service can expose; it does not grant permission and does not execute an
//! action. Authorization belongs to the local ZyrOS policy/execution boundary.

use std::collections::{BTreeMap, BTreeSet};

use serde::{Deserialize, Serialize};
use serde_json::Value;
use thiserror::Error;
use uuid::Uuid;

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct ServiceCapabilityManifest {
    pub service_name: String,
    pub service_version: String,
    pub manifest_version: String,
    pub capabilities: Vec<String>,
    pub actions: Vec<AgentActionDefinition>,
    pub events: Vec<String>,
    pub permissions: Vec<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct AgentActionDefinition {
    /// Stable, canonical action identifier, e.g. `service.restart`.
    pub action_type: String,
    #[serde(default)]
    pub legacy_aliases: Vec<String>,
    pub input_schema: InputSchema,
    pub risk_level: ActionRiskLevel,
    pub requires_confirmation: bool,
    pub required_permissions: Vec<String>,
    #[serde(default)]
    pub dry_run_supported: bool,
    #[serde(default = "default_execute_supported")]
    pub execute_supported: bool,
}

fn default_execute_supported() -> bool {
    true
}

#[derive(Debug, Clone, Copy, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum ActionRiskLevel {
    Low,
    Medium,
    High,
    Critical,
}

impl ActionRiskLevel {
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Low => "low",
            Self::Medium => "medium",
            Self::High => "high",
            Self::Critical => "critical",
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct InputSchema {
    #[serde(default)]
    pub required: Vec<String>,
    #[serde(default)]
    pub any_required: Vec<Vec<String>>,
    #[serde(default)]
    pub properties: BTreeMap<String, SchemaValueType>,
    #[serde(default)]
    pub allow_additional: bool,
}

impl InputSchema {
    pub fn new() -> Self {
        Self {
            required: Vec::new(),
            any_required: Vec::new(),
            properties: BTreeMap::new(),
            allow_additional: false,
        }
    }

    pub fn required(mut self, fields: impl IntoIterator<Item = impl Into<String>>) -> Self {
        self.required = fields.into_iter().map(Into::into).collect();
        self
    }

    pub fn any_required(
        mut self,
        groups: impl IntoIterator<Item = impl IntoIterator<Item = impl Into<String>>>,
    ) -> Self {
        self.any_required = groups
            .into_iter()
            .map(|group| group.into_iter().map(Into::into).collect())
            .collect();
        self
    }

    pub fn property(mut self, name: impl Into<String>, value_type: SchemaValueType) -> Self {
        self.properties.insert(name.into(), value_type);
        self
    }

    pub fn allow_additional(mut self, allow: bool) -> Self {
        self.allow_additional = allow;
        self
    }

    pub fn validate(&self, payload: &Value) -> Result<(), CapabilityError> {
        let object = payload
            .as_object()
            .ok_or_else(|| CapabilityError::InvalidPayloadSchema {
                reason: "payload must be a JSON object".to_string(),
            })?;

        for field in &self.required {
            if object.get(field).map_or(true, Value::is_null) {
                return Err(CapabilityError::InvalidPayloadSchema {
                    reason: format!("missing required field: {field}"),
                });
            }
        }

        for alternatives in &self.any_required {
            if alternatives.is_empty()
                || !alternatives
                    .iter()
                    .any(|field| !object.get(field).map_or(true, Value::is_null))
            {
                return Err(CapabilityError::InvalidPayloadSchema {
                    reason: format!("payload must include one of: {}", alternatives.join(", ")),
                });
            }
        }

        for (field, value) in object {
            let Some(value_type) = self.properties.get(field) else {
                if self.allow_additional {
                    continue;
                }
                return Err(CapabilityError::InvalidPayloadSchema {
                    reason: format!("unknown field: {field}"),
                });
            };
            if !value_type.matches(value) {
                return Err(CapabilityError::InvalidPayloadSchema {
                    reason: format!("field has wrong type: {field}"),
                });
            }
        }

        Ok(())
    }
}

impl Default for InputSchema {
    fn default() -> Self {
        Self::new()
    }
}

#[derive(Debug, Clone, Copy, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum SchemaValueType {
    Any,
    String,
    Uuid,
    Boolean,
    Integer,
    Number,
    Array,
    Object,
}

impl SchemaValueType {
    fn matches(self, value: &Value) -> bool {
        if value.is_null() {
            return true;
        }
        match self {
            Self::Any => true,
            Self::String => value.is_string(),
            Self::Uuid => value
                .as_str()
                .and_then(|raw| Uuid::parse_str(raw).ok())
                .is_some(),
            Self::Boolean => value.is_boolean(),
            Self::Integer => value.as_i64().is_some() || value.as_u64().is_some(),
            Self::Number => value.is_number(),
            Self::Array => value.is_array(),
            Self::Object => value.is_object(),
        }
    }
}

impl ServiceCapabilityManifest {
    pub fn validate(&self) -> Result<(), CapabilityError> {
        validate_identifier("service_name", &self.service_name)?;
        validate_identifier("service_version", &self.service_version)?;
        validate_identifier("manifest_version", &self.manifest_version)?;
        validate_identifiers("capability", &self.capabilities)?;
        validate_identifiers("event", &self.events)?;
        validate_identifiers("permission", &self.permissions)?;

        let permissions: BTreeSet<&str> = self.permissions.iter().map(String::as_str).collect();
        let mut actions = BTreeSet::new();
        let mut aliases = BTreeSet::new();

        for action in &self.actions {
            validate_identifier("action_type", &action.action_type)?;
            if !actions.insert(action.action_type.as_str()) {
                return Err(CapabilityError::InvalidManifest {
                    reason: format!("duplicate action_type: {}", action.action_type),
                });
            }
            validate_identifiers("required_permission", &action.required_permissions)?;
            for permission in &action.required_permissions {
                if !permissions.contains(permission.as_str()) {
                    return Err(CapabilityError::InvalidManifest {
                        reason: format!(
                            "action {} requires undeclared permission {}",
                            action.action_type, permission
                        ),
                    });
                }
            }
            validate_identifiers("legacy_alias", &action.legacy_aliases)?;
            for alias in &action.legacy_aliases {
                if alias == &action.action_type || !aliases.insert(alias.as_str()) {
                    return Err(CapabilityError::InvalidManifest {
                        reason: format!("duplicate or self-referential alias: {alias}"),
                    });
                }
            }
            for field in &action.input_schema.required {
                if !action.input_schema.properties.contains_key(field) {
                    return Err(CapabilityError::InvalidManifest {
                        reason: format!(
                            "required input field {field} has no declared type in {}",
                            action.action_type
                        ),
                    });
                }
            }
        }

        Ok(())
    }
}

fn validate_identifier(kind: &str, value: &str) -> Result<(), CapabilityError> {
    if value.trim().is_empty() || value.chars().any(char::is_whitespace) {
        return Err(CapabilityError::InvalidManifest {
            reason: format!("{kind} must be non-empty and contain no whitespace"),
        });
    }
    Ok(())
}

fn validate_identifiers(kind: &str, values: &[String]) -> Result<(), CapabilityError> {
    let mut seen = BTreeSet::new();
    for value in values {
        validate_identifier(kind, value)?;
        if !seen.insert(value.as_str()) {
            return Err(CapabilityError::InvalidManifest {
                reason: format!("duplicate {kind}: {value}"),
            });
        }
    }
    Ok(())
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ResolvedAgentAction {
    pub manifest: ServiceCapabilityManifest,
    pub definition: AgentActionDefinition,
    pub requested_action_type: String,
    pub canonical_action_type: String,
    pub used_alias: bool,
}

#[derive(Debug, Clone, Default)]
pub struct CapabilityRegistry {
    manifests: BTreeMap<String, ServiceCapabilityManifest>,
    aliases: BTreeMap<String, String>,
    actions: BTreeMap<String, String>,
}

impl CapabilityRegistry {
    pub fn try_new(manifests: Vec<ServiceCapabilityManifest>) -> Result<Self, CapabilityError> {
        let mut registry = Self::default();
        for manifest in manifests {
            manifest.validate()?;
            if registry.manifests.contains_key(&manifest.service_name) {
                return Err(CapabilityError::InvalidManifest {
                    reason: format!("duplicate service manifest: {}", manifest.service_name),
                });
            }
            for action in &manifest.actions {
                if registry.actions.contains_key(&action.action_type)
                    || registry.aliases.contains_key(&action.action_type)
                {
                    return Err(CapabilityError::InvalidManifest {
                        reason: format!(
                            "action identifier is not globally unique: {}",
                            action.action_type
                        ),
                    });
                }
                registry
                    .actions
                    .insert(action.action_type.clone(), manifest.service_name.clone());
                for alias in &action.legacy_aliases {
                    if registry.actions.contains_key(alias) || registry.aliases.contains_key(alias)
                    {
                        return Err(CapabilityError::InvalidManifest {
                            reason: format!(
                                "alias conflicts with another action or alias: {alias}"
                            ),
                        });
                    }
                    registry
                        .aliases
                        .insert(alias.clone(), action.action_type.clone());
                }
            }
            registry
                .manifests
                .insert(manifest.service_name.clone(), manifest);
        }
        Ok(registry)
    }

    /// Initial system manifest set. Product-specific services are registered by their
    /// own packages; this default contains only generic operating-system actions.
    pub fn system() -> Self {
        Self::try_new(vec![system_manifest()])
            .expect("the built-in ZyrOS system capability manifest must be valid")
    }

    pub fn manifests(&self) -> impl Iterator<Item = &ServiceCapabilityManifest> {
        self.manifests.values()
    }

    pub fn resolve_action(
        &self,
        action_type: &str,
    ) -> Result<ResolvedAgentAction, CapabilityError> {
        let canonical = self
            .aliases
            .get(action_type)
            .map(String::as_str)
            .unwrap_or(action_type);
        let service_name =
            self.actions
                .get(canonical)
                .ok_or_else(|| CapabilityError::UnknownAction {
                    action_type: action_type.to_string(),
                })?;
        let manifest =
            self.manifests
                .get(service_name)
                .ok_or_else(|| CapabilityError::UnknownAction {
                    action_type: action_type.to_string(),
                })?;
        let definition = manifest
            .actions
            .iter()
            .find(|item| item.action_type == canonical)
            .cloned()
            .ok_or_else(|| CapabilityError::UnknownAction {
                action_type: action_type.to_string(),
            })?;
        Ok(ResolvedAgentAction {
            manifest: manifest.clone(),
            definition,
            requested_action_type: action_type.to_string(),
            canonical_action_type: canonical.to_string(),
            used_alias: canonical != action_type,
        })
    }
}

#[derive(Debug, Error, Clone, PartialEq, Eq)]
pub enum CapabilityError {
    #[error("unknown action: {action_type}")]
    UnknownAction { action_type: String },
    #[error("invalid payload schema: {reason}")]
    InvalidPayloadSchema { reason: String },
    #[error("invalid capability manifest: {reason}")]
    InvalidManifest { reason: String },
}

#[derive(Debug, Clone, Copy, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum DryRunMode {
    Static,
    Remote,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct DryRunRequest {
    pub principal_id: String,
    pub service_name: String,
    pub action_type: String,
    pub payload: Value,
    pub request_id: Uuid,
    pub correlation_id: String,
    pub mode: DryRunMode,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct DryRunResponse {
    pub allowed: bool,
    pub would_execute: bool,
    pub risk_level: ActionRiskLevel,
    pub requires_confirmation: bool,
    pub validation_errors: Vec<String>,
    pub policy_notes: Vec<String>,
    pub estimated_side_effects: Vec<String>,
    pub preview: Value,
    pub correlation_id: String,
}

impl DryRunResponse {
    pub fn rejected(
        request: &DryRunRequest,
        risk_level: ActionRiskLevel,
        requires_confirmation: bool,
        reason: impl Into<String>,
    ) -> Self {
        Self {
            allowed: false,
            would_execute: false,
            risk_level,
            requires_confirmation,
            validation_errors: vec![reason.into()],
            policy_notes: Vec::new(),
            estimated_side_effects: Vec::new(),
            preview: Value::Null,
            correlation_id: request.correlation_id.clone(),
        }
    }
}

/// The first native system capability manifest. These declarations are contracts only;
/// actual execution is supplied later by ZyrOS System Services and guarded by policy.
pub fn system_manifest() -> ServiceCapabilityManifest {
    let actions = vec![
        action(
            "system.health.read",
            ActionRiskLevel::Low,
            false,
            vec!["system.health.read"],
            InputSchema::new(),
        ),
        action(
            "service.status.read",
            ActionRiskLevel::Low,
            false,
            vec!["service.status.read"],
            InputSchema::new()
                .required(["service_name"])
                .property("service_name", SchemaValueType::String),
        ),
        action(
            "service.restart",
            ActionRiskLevel::High,
            true,
            vec!["service.restart"],
            InputSchema::new()
                .required(["service_name"])
                .property("service_name", SchemaValueType::String),
        ),
        action(
            "process.list",
            ActionRiskLevel::Low,
            false,
            vec!["process.list"],
            InputSchema::new(),
        ),
        action(
            "process.terminate",
            ActionRiskLevel::Critical,
            true,
            vec!["process.terminate"],
            InputSchema::new()
                .required(["pid"])
                .property("pid", SchemaValueType::Integer),
        ),
        action(
            "storage.health.read",
            ActionRiskLevel::Low,
            false,
            vec!["storage.health.read"],
            InputSchema::new().property("device_id", SchemaValueType::String),
        ),
        action(
            "network.status.read",
            ActionRiskLevel::Low,
            false,
            vec!["network.status.read"],
            InputSchema::new(),
        ),
    ];
    ServiceCapabilityManifest {
        service_name: "system".into(),
        service_version: "0.1.0".into(),
        manifest_version: "v1".into(),
        capabilities: vec![
            "system.health".into(),
            "service.lifecycle".into(),
            "process.inspect".into(),
            "storage.inspect".into(),
            "network.inspect".into(),
        ],
        actions,
        events: vec![
            "system.health.changed.v1".into(),
            "service.state.changed.v1".into(),
        ],
        permissions: vec![
            "system.health.read".into(),
            "service.status.read".into(),
            "service.restart".into(),
            "process.list".into(),
            "process.terminate".into(),
            "storage.health.read".into(),
            "network.status.read".into(),
        ],
    }
}

fn action(
    action_type: &str,
    risk_level: ActionRiskLevel,
    requires_confirmation: bool,
    permissions: Vec<&str>,
    input_schema: InputSchema,
) -> AgentActionDefinition {
    AgentActionDefinition {
        action_type: action_type.into(),
        legacy_aliases: Vec::new(),
        input_schema,
        risk_level,
        requires_confirmation,
        required_permissions: permissions.into_iter().map(str::to_owned).collect(),
        dry_run_supported: false,
        execute_supported: false,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn system_manifest_is_valid_and_resolves_actions() {
        let registry = CapabilityRegistry::system();
        let action = registry.resolve_action("service.restart").unwrap();
        assert_eq!(action.manifest.service_name, "system");
        assert_eq!(action.definition.risk_level, ActionRiskLevel::High);
        assert!(action.definition.requires_confirmation);
        assert!(!action.definition.execute_supported);
        assert!(!action.definition.dry_run_supported);
    }

    #[test]
    fn unknown_action_fails_closed() {
        assert!(matches!(
            CapabilityRegistry::system().resolve_action("kernel.write_memory"),
            Err(CapabilityError::UnknownAction { .. })
        ));
    }

    #[test]
    fn required_fields_and_types_are_checked() {
        let registry = CapabilityRegistry::system();
        let action = registry.resolve_action("process.terminate").unwrap();
        assert!(action
            .definition
            .input_schema
            .validate(&json!({"pid": 42}))
            .is_ok());
        assert!(action
            .definition
            .input_schema
            .validate(&json!({"pid": "42"}))
            .is_err());
        assert!(action.definition.input_schema.validate(&json!({})).is_err());
    }

    #[test]
    fn undeclared_fields_are_rejected_by_default() {
        let schema = InputSchema::new().property("name", SchemaValueType::String);
        assert!(schema.validate(&json!({"name":"ok"})).is_ok());
        assert!(schema
            .validate(&json!({"name":"ok", "admin":true}))
            .is_err());
    }

    #[test]
    fn action_permission_must_be_declared_by_service() {
        let mut manifest = system_manifest();
        manifest.actions[0].required_permissions = vec!["undeclared.permission".into()];
        assert!(manifest.validate().is_err());
    }

    #[test]
    fn duplicate_action_ids_across_services_are_rejected() {
        let first = system_manifest();
        let mut second = system_manifest();
        second.service_name = "another".into();
        assert!(CapabilityRegistry::try_new(vec![first, second]).is_err());
    }

    #[test]
    fn dry_run_contract_round_trips() {
        let request = DryRunRequest {
            principal_id: "user-1".into(),
            service_name: "system".into(),
            action_type: "service.restart".into(),
            payload: json!({"service_name":"networkd"}),
            request_id: Uuid::new_v4(),
            correlation_id: "corr-1".into(),
            mode: DryRunMode::Static,
        };
        let encoded = serde_json::to_vec(&request).unwrap();
        let decoded: DryRunRequest = serde_json::from_slice(&encoded).unwrap();
        assert_eq!(decoded, request);
    }
}
