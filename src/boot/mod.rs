// SPDX-License-Identifier: MIT OR Apache-2.0
//! Boot protocol adapters and the ZyrOS-owned boot information boundary.

pub mod acpi;
pub(crate) mod contract_tests;
pub mod diagnostics;
pub mod info;
mod limine;

pub use info::BootInfoSnapshot;
