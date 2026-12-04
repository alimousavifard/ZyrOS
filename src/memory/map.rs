//! Platform-neutral descriptions of physical memory regions.
//!
//! Boot protocols and platform backends translate their native memory maps
//! into these small ZyrOS-owned types. The memory core does not depend on a
//! particular bootloader, firmware interface, CPU, or operating system ABI.

/// Normalized memory-region categories understood by the ZyrOS memory core.
///
/// Unknown source-specific values are preserved rather than rejected, but are
/// never considered allocatable by the physical frame allocator.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum MemoryRegionKind {
    Usable,
    Reserved,
    AcpiReclaimable,
    AcpiNvs,
    BadMemory,
    BootloaderReclaimable,
    /// Internal post-audit classification; never emitted by a boot adapter.
    ReclaimedBootloader,
    ExecutableAndModules,
    Framebuffer,
    ReservedMapped,
    Unknown(u64),
}

impl MemoryRegionKind {
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Usable => "USABLE",
            Self::Reserved => "RESERVED",
            Self::AcpiReclaimable => "ACPI_RECLAIMABLE",
            Self::AcpiNvs => "ACPI_NVS",
            Self::BadMemory => "BAD_MEMORY",
            Self::BootloaderReclaimable => "BOOTLOADER_RECLAIMABLE",
            Self::ReclaimedBootloader => "RECLAIMED_BOOTLOADER",
            Self::ExecutableAndModules => "EXECUTABLE_AND_MODULES",
            Self::Framebuffer => "FRAMEBUFFER",
            Self::ReservedMapped => "RESERVED_MAPPED",
            Self::Unknown(_) => "UNKNOWN",
        }
    }

    pub const fn is_usable(self) -> bool {
        matches!(self, Self::Usable)
    }

    /// Whether this region may be issued by the physical frame allocator.
    /// Bootloader memory becomes allocatable only after the reclaim adapter
    /// has produced `ReclaimedBootloader` from a verified handoff audit.
    pub const fn is_allocatable(self) -> bool {
        matches!(self, Self::Usable | Self::ReclaimedBootloader)
    }

    pub const fn is_reclaimed_bootloader(self) -> bool {
        matches!(self, Self::ReclaimedBootloader)
    }
}

/// A physical memory range expressed in bytes.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct MemoryRegion {
    pub base: u64,
    pub length: u64,
    pub kind: MemoryRegionKind,
}

/// Read-only interface consumed by the generic memory core.
///
/// Implementations may adapt a bootloader response, firmware map, hypervisor
/// description, or a platform-specific source. No allocation is required.
///
/// Contract: the source must be stable while borrowed and expose validated,
/// address-ordered, non-overlapping ranges. A source adapter is responsible
/// for validating its native representation before implementing this trait.
/// When a source is used to initialize a physical-frame allocator, the caller
/// must also ensure that no other live allocator manages overlapping
/// allocatable physical ranges.
pub trait MemoryRegionSource {
    fn region_count(&self) -> usize;

    /// Return a region by value. Invalid indexes must return `None`.
    fn region_at(&self, index: usize) -> Option<MemoryRegion>;
}
