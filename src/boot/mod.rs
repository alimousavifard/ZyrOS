//! Boot protocol adapters and the ZyrOS-owned boot information boundary.

mod limine;
pub mod diagnostics;
pub(crate) mod contract_tests;
pub mod info;

pub use info::BootInfoSnapshot;
