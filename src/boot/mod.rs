// SPDX-License-Identifier: MIT OR Apache-2.0
//! Boot protocol adapters, diagnostics, and staged kernel bring-up helpers.

pub mod acpi;
pub(crate) mod activation;
pub(crate) mod allocator;
pub(crate) mod buddy_handoff;
pub(crate) mod capture;
pub(crate) mod contract_tests;
pub(crate) mod cpu_init;
pub mod diagnostics;
pub mod info;
mod limine;
pub(crate) mod orchestrator;
pub(crate) mod reservations;
pub(crate) mod workspaces;

pub use info::BootInfoSnapshot;
pub(crate) use limine::MINIMUM_LIMINE_BASE_REVISION;
