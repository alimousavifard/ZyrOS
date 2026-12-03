//! Boot protocol adapters and the ZyrOS-owned boot information boundary.

mod limine;
pub mod info;

pub use info::{BootInfoCaptureError, BootInfoSnapshot, MAX_BOOT_MEMORY_REGIONS};
