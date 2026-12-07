// SPDX-License-Identifier: MIT OR Apache-2.0
#![forbid(unsafe_code)]

//! Policy-aware adaptive model/provider routing.
//!
//! The scoring and EWMA/circuit-breaker approach is generalized from RHELMA's
//! AI orchestrator router. This crate chooses a candidate; it does not call a
//! provider and does not override the receiving Node's local authorization policy.

use std::collections::{BTreeSet, HashMap};
use std::sync::{Mutex, MutexGuard};
use std::time::{Duration, Instant};

use serde::{Deserialize, Serialize};
use thiserror::Error;
use zyros_device_protocol::{DataClassification, PlacementPolicy};

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ProviderDescriptor {
    pub id: String,
    pub enabled: bool,
    pub local: bool,
    pub trusted: bool,
    pub attested: bool,
    pub max_classification: DataClassification,
    pub capabilities: Vec<String>,
    pub supported_models: Vec<String>,
    pub max_context_tokens: Option<u32>,
    pub cost_per_1k_tokens: f64,
    pub baseline_latency_ms: f64,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ResidencyPreference {
    Any,
    PreferLocal,
    RequireLocal,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RoutingRequest {
    pub capability: String,
    pub requested_model: Option<String>,
    pub estimated_total_tokens: u32,
    pub classification: DataClassification,
    pub placement: PlacementPolicy,
    pub residency: ResidencyPreference,
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct RoutingWeights {
    pub cost: f64,
    pub latency: f64,
    pub reliability: f64,
    pub locality: f64,
    pub capability: f64,
}

impl Default for RoutingWeights {
    fn default() -> Self {
        Self {
            cost: 0.25,
            latency: 0.25,
            reliability: 0.25,
            locality: 0.10,
            capability: 0.15,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct CircuitBreakerConfig {
    pub enabled: bool,
    pub failure_threshold: u32,
    pub open_for: Duration,
}

impl Default for CircuitBreakerConfig {
    fn default() -> Self {
        Self {
            enabled: true,
            failure_threshold: 3,
            open_for: Duration::from_secs(30),
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct RouterConfig {
    pub weights: RoutingWeights,
    pub target_latency_ms: f64,
    pub max_attempts: usize,
    pub require_known_context_capacity: bool,
    pub circuit_breaker: CircuitBreakerConfig,
}

impl Default for RouterConfig {
    fn default() -> Self {
        Self {
            weights: RoutingWeights::default(),
            target_latency_ms: 1_000.0,
            max_attempts: 3,
            require_known_context_capacity: true,
            circuit_breaker: CircuitBreakerConfig::default(),
        }
    }
}

#[derive(Debug, Clone, PartialEq)]
pub struct CandidateScore {
    pub provider_id: String,
    pub total: f64,
    pub cost: f64,
    pub latency: f64,
    pub reliability: f64,
    pub locality: f64,
    pub capability: f64,
}

#[derive(Debug, Clone, PartialEq)]
pub struct RoutingDecision {
    pub selected_provider: String,
    pub fallback_chain: Vec<String>,
    pub candidates: Vec<CandidateScore>,
}

#[derive(Debug, Error, PartialEq, Eq)]
pub enum RoutingError {
    #[error("no providers are registered")]
    NoProviders,
    #[error("no provider satisfies the request's security, placement and capacity constraints")]
    NoEligibleProvider,
    #[error("all eligible provider circuits are open")]
    AllCircuitsOpen,
    #[error("invalid routing configuration: {0}")]
    InvalidConfiguration(String),
}

#[derive(Debug, Clone)]
struct ProviderStats {
    ewma_latency_ms: f64,
    successes: u64,
    failures: u64,
    consecutive_failures: u32,
    circuit_open_until: Option<Instant>,
}

impl ProviderStats {
    fn new() -> Self {
        Self {
            ewma_latency_ms: 0.0,
            successes: 0,
            failures: 0,
            consecutive_failures: 0,
            circuit_open_until: None,
        }
    }

    fn reliability(&self) -> f64 {
        (self.successes as f64 + 1.0) / ((self.successes + self.failures) as f64 + 2.0)
    }
}

#[derive(Debug, Default)]
pub struct ProviderStatsStore {
    inner: Mutex<HashMap<String, ProviderStats>>,
}

impl ProviderStatsStore {
    pub fn new() -> Self {
        Self::default()
    }

    fn lock(&self) -> MutexGuard<'_, HashMap<String, ProviderStats>> {
        self.inner
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner())
    }

    pub fn record_success(&self, provider_id: &str, latency: Duration) {
        let mut stats = self.lock();
        let entry = stats
            .entry(provider_id.to_string())
            .or_insert_with(ProviderStats::new);
        entry.successes = entry.successes.saturating_add(1);
        entry.consecutive_failures = 0;
        entry.circuit_open_until = None;
        entry.ewma_latency_ms = ewma(entry.ewma_latency_ms, latency.as_secs_f64() * 1_000.0, 0.2);
    }

    pub fn record_failure(
        &self,
        provider_id: &str,
        latency: Duration,
        config: CircuitBreakerConfig,
    ) {
        let mut stats = self.lock();
        let entry = stats
            .entry(provider_id.to_string())
            .or_insert_with(ProviderStats::new);
        entry.failures = entry.failures.saturating_add(1);
        entry.consecutive_failures = entry.consecutive_failures.saturating_add(1);
        entry.ewma_latency_ms = ewma(entry.ewma_latency_ms, latency.as_secs_f64() * 1_000.0, 0.2);
        if config.enabled && entry.consecutive_failures >= config.failure_threshold.max(1) {
            entry.circuit_open_until =
                Some(Instant::now() + config.open_for.max(Duration::from_millis(1)));
        }
    }

    fn snapshot(&self, provider_id: &str) -> Option<ProviderStats> {
        self.lock().get(provider_id).cloned()
    }

    fn is_circuit_open(
        &self,
        provider_id: &str,
        now: Instant,
        config: CircuitBreakerConfig,
    ) -> bool {
        if !config.enabled {
            return false;
        }
        let mut stats = self.lock();
        let Some(entry) = stats.get_mut(provider_id) else {
            return false;
        };
        match entry.circuit_open_until {
            Some(until) if now < until => true,
            Some(_) => {
                entry.circuit_open_until = None;
                entry.consecutive_failures = 0;
                false
            }
            None => false,
        }
    }
}

/// Select a provider using strict eligibility filters followed by deterministic scoring.
pub fn route(
    providers: &[ProviderDescriptor],
    request: &RoutingRequest,
    config: &RouterConfig,
    stats: &ProviderStatsStore,
) -> Result<RoutingDecision, RoutingError> {
    validate_config(config)?;
    if providers.is_empty() {
        return Err(RoutingError::NoProviders);
    }
    let mut provider_ids = BTreeSet::new();
    for provider in providers {
        if !provider_ids.insert(provider.id.as_str()) {
            return Err(RoutingError::InvalidConfiguration(format!(
                "duplicate provider id: {}",
                provider.id
            )));
        }
    }

    let mut eligible: Vec<&ProviderDescriptor> = providers
        .iter()
        .filter(|provider| {
            provider.enabled
                && !provider.id.trim().is_empty()
                && provider
                    .capabilities
                    .iter()
                    .any(|cap| cap == &request.capability)
                && provider
                    .max_classification
                    .can_handle(request.classification)
                && placement_allows(provider, request.placement, request.classification)
                && match request.residency {
                    ResidencyPreference::RequireLocal => provider.local,
                    _ => true,
                }
                && match request.requested_model.as_deref() {
                    Some(model) => {
                        provider.supported_models.is_empty()
                            || provider
                                .supported_models
                                .iter()
                                .any(|candidate| candidate == model)
                    }
                    None => true,
                }
                && match provider.max_context_tokens {
                    Some(limit) => limit >= request.estimated_total_tokens,
                    None => !config.require_known_context_capacity,
                }
                && provider.cost_per_1k_tokens.is_finite()
                && provider.cost_per_1k_tokens > 0.0
                && provider.baseline_latency_ms.is_finite()
                && provider.baseline_latency_ms > 0.0
        })
        .collect();

    if eligible.is_empty() {
        return Err(RoutingError::NoEligibleProvider);
    }

    eligible.retain(|provider| {
        !stats.is_circuit_open(&provider.id, Instant::now(), config.circuit_breaker)
    });
    if eligible.is_empty() {
        // ZyrOS defaults to fail closed. There is no automatic retry through an open circuit.
        return Err(RoutingError::AllCircuitsOpen);
    }

    let minimum_cost = eligible
        .iter()
        .map(|p| p.cost_per_1k_tokens)
        .fold(f64::INFINITY, f64::min);
    let mut candidates = Vec::with_capacity(eligible.len());
    for provider in eligible {
        let observed = stats.snapshot(&provider.id);
        let latency_ms = observed
            .as_ref()
            .filter(|s| s.ewma_latency_ms > 0.0)
            .map(|s| s.ewma_latency_ms)
            .unwrap_or(provider.baseline_latency_ms);
        let reliability = observed
            .as_ref()
            .map(ProviderStats::reliability)
            .unwrap_or(0.85);
        let cost_score = (minimum_cost / provider.cost_per_1k_tokens).clamp(0.0, 1.0);
        let latency_score = (1.0 / (1.0 + latency_ms / config.target_latency_ms)).clamp(0.0, 1.0);
        let locality_score = match request.residency {
            ResidencyPreference::Any => {
                if provider.local {
                    0.65
                } else {
                    0.60
                }
            }
            ResidencyPreference::PreferLocal => {
                if provider.local {
                    1.0
                } else {
                    0.55
                }
            }
            ResidencyPreference::RequireLocal => 1.0,
        };
        let capability_score = if provider.supported_models.is_empty() {
            0.75
        } else {
            1.0
        };
        let weights = config.weights;
        let total = cost_score * weights.cost
            + latency_score * weights.latency
            + reliability * weights.reliability
            + locality_score * weights.locality
            + capability_score * weights.capability;
        candidates.push(CandidateScore {
            provider_id: provider.id.clone(),
            total,
            cost: cost_score,
            latency: latency_score,
            reliability,
            locality: locality_score,
            capability: capability_score,
        });
    }

    candidates.sort_by(|a, b| {
        b.total
            .partial_cmp(&a.total)
            .unwrap_or(std::cmp::Ordering::Equal)
            .then_with(|| a.provider_id.cmp(&b.provider_id))
    });
    let selected_provider = candidates
        .first()
        .ok_or(RoutingError::NoEligibleProvider)?
        .provider_id
        .clone();
    let fallback_chain = candidates
        .iter()
        .take(config.max_attempts.max(1))
        .map(|c| c.provider_id.clone())
        .collect();
    Ok(RoutingDecision {
        selected_provider,
        fallback_chain,
        candidates,
    })
}

fn placement_allows(
    provider: &ProviderDescriptor,
    placement: PlacementPolicy,
    classification: DataClassification,
) -> bool {
    match placement {
        PlacementPolicy::LocalOnly => provider.local,
        PlacementPolicy::TrustedNodeOnly => provider.trusted,
        PlacementPolicy::VerifiedNode => provider.attested,
        PlacementPolicy::PublicWorker => classification.allowed_to_untrusted_worker_by_default(),
    }
}

fn validate_config(config: &RouterConfig) -> Result<(), RoutingError> {
    let weights = [
        config.weights.cost,
        config.weights.latency,
        config.weights.reliability,
        config.weights.locality,
        config.weights.capability,
    ];
    if weights
        .iter()
        .any(|weight| !weight.is_finite() || *weight < 0.0)
        || weights.iter().sum::<f64>() <= 0.0
    {
        return Err(RoutingError::InvalidConfiguration(
            "weights must be finite, non-negative, and not all zero".into(),
        ));
    }
    if !config.target_latency_ms.is_finite() || config.target_latency_ms <= 0.0 {
        return Err(RoutingError::InvalidConfiguration(
            "target_latency_ms must be positive".into(),
        ));
    }
    if config.max_attempts == 0 {
        return Err(RoutingError::InvalidConfiguration(
            "max_attempts must be at least one".into(),
        ));
    }
    Ok(())
}

fn ewma(previous: f64, next: f64, alpha: f64) -> f64 {
    if previous <= 0.0 {
        next
    } else {
        alpha * next + (1.0 - alpha) * previous
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn provider(
        id: &str,
        local: bool,
        trusted: bool,
        attested: bool,
        cost: f64,
        latency: f64,
        max_classification: DataClassification,
    ) -> ProviderDescriptor {
        ProviderDescriptor {
            id: id.into(),
            enabled: true,
            local,
            trusted,
            attested,
            max_classification,
            capabilities: vec!["inference.chat".into()],
            supported_models: vec!["model-a".into()],
            max_context_tokens: Some(32_000),
            cost_per_1k_tokens: cost,
            baseline_latency_ms: latency,
        }
    }

    fn request(placement: PlacementPolicy, classification: DataClassification) -> RoutingRequest {
        RoutingRequest {
            capability: "inference.chat".into(),
            requested_model: Some("model-a".into()),
            estimated_total_tokens: 4_000,
            classification,
            placement,
            residency: ResidencyPreference::Any,
        }
    }

    #[test]
    fn private_data_never_routes_to_public_worker() {
        let providers = vec![provider(
            "public",
            false,
            false,
            false,
            0.1,
            50.0,
            DataClassification::HighSensitivity,
        )];
        assert_eq!(
            route(
                &providers,
                &request(
                    PlacementPolicy::PublicWorker,
                    DataClassification::HumanPrivate
                ),
                &RouterConfig::default(),
                &ProviderStatsStore::new()
            ),
            Err(RoutingError::NoEligibleProvider)
        );
    }

    #[test]
    fn local_only_requires_local_provider() {
        let providers = vec![provider(
            "remote",
            false,
            true,
            true,
            0.1,
            20.0,
            DataClassification::HighSensitivity,
        )];
        assert_eq!(
            route(
                &providers,
                &request(PlacementPolicy::LocalOnly, DataClassification::Public),
                &RouterConfig::default(),
                &ProviderStatsStore::new()
            ),
            Err(RoutingError::NoEligibleProvider)
        );
    }

    #[test]
    fn trusted_node_only_requires_requester_trust() {
        let providers = vec![provider(
            "untrusted",
            false,
            false,
            true,
            0.1,
            20.0,
            DataClassification::HighSensitivity,
        )];
        assert_eq!(
            route(
                &providers,
                &request(
                    PlacementPolicy::TrustedNodeOnly,
                    DataClassification::HumanPrivate
                ),
                &RouterConfig::default(),
                &ProviderStatsStore::new()
            ),
            Err(RoutingError::NoEligibleProvider)
        );
    }

    #[test]
    fn verified_node_requires_attestation_and_classification_ceiling() {
        let providers = vec![
            provider(
                "unattested",
                false,
                true,
                false,
                0.1,
                20.0,
                DataClassification::HighSensitivity,
            ),
            provider(
                "low-clearance",
                false,
                true,
                true,
                0.2,
                30.0,
                DataClassification::Public,
            ),
        ];
        assert_eq!(
            route(
                &providers,
                &request(
                    PlacementPolicy::VerifiedNode,
                    DataClassification::HumanPrivate
                ),
                &RouterConfig::default(),
                &ProviderStatsStore::new()
            ),
            Err(RoutingError::NoEligibleProvider)
        );
    }

    #[test]
    fn lowest_cost_wins_when_other_weights_are_zero() {
        let providers = vec![
            provider(
                "a",
                false,
                false,
                false,
                1.0,
                50.0,
                DataClassification::Public,
            ),
            provider(
                "b",
                false,
                false,
                false,
                0.1,
                200.0,
                DataClassification::Public,
            ),
        ];
        let config = RouterConfig {
            weights: RoutingWeights {
                cost: 1.0,
                latency: 0.0,
                reliability: 0.0,
                locality: 0.0,
                capability: 0.0,
            },
            ..RouterConfig::default()
        };
        let decision = route(
            &providers,
            &request(PlacementPolicy::PublicWorker, DataClassification::Public),
            &config,
            &ProviderStatsStore::new(),
        )
        .unwrap();
        assert_eq!(decision.selected_provider, "b");
    }

    #[test]
    fn context_capacity_is_enforced() {
        let mut small = provider(
            "small",
            true,
            true,
            true,
            0.1,
            10.0,
            DataClassification::HighSensitivity,
        );
        small.max_context_tokens = Some(1_000);
        let providers = vec![small];
        assert_eq!(
            route(
                &providers,
                &request(PlacementPolicy::LocalOnly, DataClassification::Public),
                &RouterConfig::default(),
                &ProviderStatsStore::new()
            ),
            Err(RoutingError::NoEligibleProvider)
        );
    }

    #[test]
    fn circuit_breaker_fails_closed_when_all_candidates_are_open() {
        let providers = vec![provider(
            "a",
            true,
            true,
            true,
            0.1,
            10.0,
            DataClassification::HighSensitivity,
        )];
        let stats = ProviderStatsStore::new();
        let circuit = CircuitBreakerConfig {
            enabled: true,
            failure_threshold: 1,
            open_for: Duration::from_secs(60),
        };
        stats.record_failure("a", Duration::from_millis(10), circuit);
        let config = RouterConfig {
            circuit_breaker: circuit,
            ..RouterConfig::default()
        };
        assert_eq!(
            route(
                &providers,
                &request(PlacementPolicy::LocalOnly, DataClassification::Public),
                &config,
                &stats
            ),
            Err(RoutingError::AllCircuitsOpen)
        );
    }

    #[test]
    fn duplicate_provider_ids_are_rejected() {
        let providers = vec![
            provider(
                "same",
                true,
                true,
                true,
                0.1,
                10.0,
                DataClassification::HighSensitivity,
            ),
            provider(
                "same",
                true,
                true,
                true,
                0.2,
                20.0,
                DataClassification::HighSensitivity,
            ),
        ];
        assert!(matches!(
            route(
                &providers,
                &request(PlacementPolicy::LocalOnly, DataClassification::Public),
                &RouterConfig::default(),
                &ProviderStatsStore::new()
            ),
            Err(RoutingError::InvalidConfiguration(_))
        ));
    }

    #[test]
    fn equal_scores_have_stable_provider_id_tie_break() {
        let providers = vec![
            provider(
                "z",
                false,
                false,
                false,
                1.0,
                100.0,
                DataClassification::Public,
            ),
            provider(
                "a",
                false,
                false,
                false,
                1.0,
                100.0,
                DataClassification::Public,
            ),
        ];
        let config = RouterConfig {
            weights: RoutingWeights {
                cost: 1.0,
                latency: 0.0,
                reliability: 0.0,
                locality: 0.0,
                capability: 0.0,
            },
            ..RouterConfig::default()
        };
        let decision = route(
            &providers,
            &request(PlacementPolicy::PublicWorker, DataClassification::Public),
            &config,
            &ProviderStatsStore::new(),
        )
        .unwrap();
        assert_eq!(decision.selected_provider, "a");
    }
}
