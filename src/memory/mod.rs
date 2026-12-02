//! Early memory-map inspection. This module does not allocate or free memory.

pub mod map;

pub use map::{MemoryMapError, MemoryMapView};
