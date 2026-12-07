// SPDX-License-Identifier: MIT OR Apache-2.0
//! Canonical data sensitivity and placement vocabulary for device-fabric work.

use serde::{Deserialize, Serialize};

/// Sensitivity of information handled by a Node or workload.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(rename_all = "SCREAMING_SNAKE_CASE")]
pub enum DataClassification {
    Public,
    Network,
    WorkstationPrivate,
    HumanPrivate,
    HighSensitivity,
}

impl DataClassification {
    /// Whether this data may be sent to an arbitrary public worker by default.
    pub const fn allowed_to_untrusted_worker_by_default(self) -> bool {
        matches!(self, Self::Public | Self::Network)
    }

    /// Whether a provider's maximum admitted classification covers this request.
    pub const fn can_handle(self, required: Self) -> bool {
        self as u8 >= required as u8
    }
}

/// Where a workload or its data is permitted to execute.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "SCREAMING_SNAKE_CASE")]
pub enum PlacementPolicy {
    LocalOnly,
    TrustedNodeOnly,
    VerifiedNode,
    PublicWorker,
}

impl PlacementPolicy {
    pub const fn permits_public_worker(self) -> bool {
        matches!(self, Self::PublicWorker)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn sensitive_data_is_not_public_worker_eligible_by_default() {
        assert!(DataClassification::Public.allowed_to_untrusted_worker_by_default());
        assert!(DataClassification::Network.allowed_to_untrusted_worker_by_default());
        assert!(!DataClassification::HumanPrivate.allowed_to_untrusted_worker_by_default());
        assert!(!DataClassification::HighSensitivity.allowed_to_untrusted_worker_by_default());
    }

    #[test]
    fn classification_ceiling_is_monotonic() {
        assert!(DataClassification::HighSensitivity.can_handle(DataClassification::Public));
        assert!(!DataClassification::Public.can_handle(DataClassification::HumanPrivate));
    }

    #[test]
    fn placement_wire_names_are_stable() {
        let encoded = serde_json::to_string(&PlacementPolicy::LocalOnly).unwrap();
        assert_eq!(encoded, "\"LOCAL_ONLY\"");
        assert_eq!(
            serde_json::from_str::<PlacementPolicy>(&encoded).unwrap(),
            PlacementPolicy::LocalOnly
        );
    }
}
