// SPDX-License-Identifier: MIT OR Apache-2.0
#![forbid(unsafe_code)]

//! Authenticated device-fabric protocol contracts for ZyrOS.
//!
//! Adapted from RHELMA's canonical Node protocol. ZyrOS strengthens the trust
//! boundary: a message's embedded public key is provenance metadata, not a trust
//! anchor. Verification must use a key resolved from an authenticated identity store.

pub mod classification;
pub mod crypto;
pub mod envelope;
pub mod work_receipt;

pub use classification::{DataClassification, PlacementPolicy};
pub use envelope::{InMemoryReplayGuard, Provenance, ReplayGuard, SemanticEnvelope};
pub use work_receipt::{VerificationResult, WorkReceipt};
