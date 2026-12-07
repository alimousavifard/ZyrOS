// SPDX-License-Identifier: MIT OR Apache-2.0
//! Common frame-granular contract for physical-memory allocation backends.
//!
//! The contract deliberately describes allocation ownership and accounting
//! only. It does not map or clear frames, maintain TLBs, pin memory, translate
//! bus addresses, synchronize DMA, or make a backend safe for concurrent use.

use crate::frame::{
    ClaimedBuddyPhysicalFrame, ClaimedBuddyPhysicalFrameFreeError,
    ClaimedBuddyZoneAuditError, ClaimedBuddyZoneManager, FrameAllocatorError,
    FrameFreeError, FrameSize, PhysicalFrame, PhysicalFrameAllocator,
};
use crate::map::MemoryRegionSource;

/// Minimal read-only identity shared by frame tokens from different backends.
pub trait PhysicalFrameToken {
    /// Physical start address of the owned frame.
    fn start_address(&self) -> u64;
}

impl<'a> PhysicalFrameToken for PhysicalFrame<'a> {
    fn start_address(&self) -> u64 {
        PhysicalFrame::start_address(self)
    }
}

impl<'claim, 'workspace, 'set, 'source, S: MemoryRegionSource> PhysicalFrameToken
    for ClaimedBuddyPhysicalFrame<'claim, 'workspace, 'set, 'source, S>
{
    fn start_address(&self) -> u64 {
        ClaimedBuddyPhysicalFrame::start_address(self)
    }
}

/// A failed release must return the original move-only frame token.
pub trait PhysicalFrameReleaseFailure {
    type FrameToken: PhysicalFrameToken;

    /// Recover the exact token rejected by the backend, for retry or recovery.
    fn into_frame(self) -> Self::FrameToken;
}

impl<'a> PhysicalFrameReleaseFailure for FrameFreeError<'a> {
    type FrameToken = PhysicalFrame<'a>;

    fn into_frame(self) -> Self::FrameToken {
        FrameFreeError::into_frame(self)
    }
}

impl<'claim, 'workspace, 'set, 'source, S: MemoryRegionSource>
    PhysicalFrameReleaseFailure
    for ClaimedBuddyPhysicalFrameFreeError<'claim, 'workspace, 'set, 'source, S>
{
    type FrameToken = ClaimedBuddyPhysicalFrame<'claim, 'workspace, 'set, 'source, S>;

    fn into_frame(self) -> Self::FrameToken {
        ClaimedBuddyPhysicalFrameFreeError::into_frame(self)
    }
}

/// Comparable accounting fields exposed by every frame-granular backend.
///
/// `available_frames` means immediately allocatable frames: PMM includes both
/// never-issued and reusable frames, while Buddy reports its free-frame count.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct PhysicalFrameBackendAccounting {
    frame_size: FrameSize,
    total_frames: u64,
    allocated_frames: u64,
    available_frames: u64,
}

impl PhysicalFrameBackendAccounting {
    pub const fn new(
        frame_size: FrameSize,
        total_frames: u64,
        allocated_frames: u64,
        available_frames: u64,
    ) -> Self {
        Self {
            frame_size,
            total_frames,
            allocated_frames,
            available_frames,
        }
    }

    pub const fn frame_size(self) -> FrameSize {
        self.frame_size
    }

    pub const fn total_frames(self) -> u64 {
        self.total_frames
    }

    pub const fn allocated_frames(self) -> u64 {
        self.allocated_frames
    }

    pub const fn available_frames(self) -> u64 {
        self.available_frames
    }

    /// Whether allocated and available inventory exactly covers the backend.
    pub const fn is_consistent(self) -> bool {
        match self.allocated_frames.checked_add(self.available_frames) {
            Some(total) => total == self.total_frames,
            None => false,
        }
    }

    /// Whether no frame token is currently held by a backend consumer.
    ///
    /// This is allocator-token quiescence only. It does not prove that CPU
    /// mappings, aliases, DMA operations, or device references have ended.
    pub const fn is_quiescent(self) -> bool {
        self.is_consistent() && self.allocated_frames == 0
    }
}

/// Errors produced while obtaining a normalized backend accounting snapshot.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PhysicalFrameBackendAuditError {
    PmmAccountingInconsistent,
    BuddyAudit(ClaimedBuddyZoneAuditError),
    AggregateAccountingMismatch,
}

impl PhysicalFrameBackendAuditError {
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::PmmAccountingInconsistent => {
                "PMM accounting is inconsistent with its issued and reusable frame inventory"
            }
            Self::BuddyAudit(_) => "claimed Buddy backend failed its metadata audit",
            Self::AggregateAccountingMismatch => {
                "normalized physical-frame backend accounting does not cover its inventory"
            }
        }
    }
}

/// Frame-granular interface implemented by the PMM and claimed Buddy manager.
///
/// The associated token preserves each backend's concrete ownership and
/// lifetime rules. Callers can inspect its physical address through
/// [`PhysicalFrameToken`] and must return it to the same backend. A failed
/// release retains the token through [`PhysicalFrameReleaseFailure`].
///
/// The generic allocation method requests an unconstrained frame. Backend-
/// specific zone-class and DMA-placement requests remain available through
/// the native APIs and are not erased into this minimal contract.
///
/// This trait requires exclusive mutable access for allocation and release;
/// it is not a lock, synchronization primitive, or `Sync` guarantee. Before a
/// frame is returned, callers must remove all CPU mappings and aliases and
/// prove that no DMA/device reference remains. A successful allocation does
/// not imply zeroed contents or a CPU-accessible mapping.
pub trait PhysicalFrameBackend {
    type FrameToken: PhysicalFrameToken;
    type AllocationError;
    type FreeError: PhysicalFrameReleaseFailure<FrameToken = Self::FrameToken>;
    type AuditError;

    fn frame_size(&self) -> FrameSize;

    fn allocate_frame(&mut self) -> Result<Option<Self::FrameToken>, Self::AllocationError>;

    fn free_frame(&mut self, frame: Self::FrameToken) -> Result<(), Self::FreeError>;

    /// Whether the backend can accept every token in `frames` without a
    /// partial release. Implementations may conservatively reject a request.
    /// The slice is borrowed read-only; ownership remains with the caller.
    fn has_release_capacity(&self, frames: &[Option<Self::FrameToken>]) -> bool;

    fn audit(&self) -> Result<PhysicalFrameBackendAccounting, Self::AuditError>;
}

impl<'a, S: MemoryRegionSource> PhysicalFrameBackend for PhysicalFrameAllocator<'a, S> {
    type FrameToken = PhysicalFrame<'a>;
    type AllocationError = FrameAllocatorError;
    type FreeError = FrameFreeError<'a>;
    type AuditError = PhysicalFrameBackendAuditError;

    fn frame_size(&self) -> FrameSize {
        PhysicalFrameAllocator::frame_size(self)
    }

    fn allocate_frame(&mut self) -> Result<Option<Self::FrameToken>, Self::AllocationError> {
        PhysicalFrameAllocator::allocate_frame(self)
    }

    fn free_frame(&mut self, frame: Self::FrameToken) -> Result<(), Self::FreeError> {
        PhysicalFrameAllocator::free_frame(self, frame)
    }

    fn has_release_capacity(&self, frames: &[Option<Self::FrameToken>]) -> bool {
        let required = frames.iter().filter(|slot| slot.is_some()).count();
        self.free_storage_remaining() >= required
    }

    fn audit(&self) -> Result<PhysicalFrameBackendAccounting, Self::AuditError> {
        let snapshot = self.accounting_snapshot();
        if !snapshot.is_consistent() {
            return Err(PhysicalFrameBackendAuditError::PmmAccountingInconsistent);
        }

        let accounting = PhysicalFrameBackendAccounting::new(
            self.frame_size(),
            self.total_frames(),
            self.allocated_frames(),
            self.remaining_frames(),
        );
        if !accounting.is_consistent() {
            return Err(PhysicalFrameBackendAuditError::AggregateAccountingMismatch);
        }
        Ok(accounting)
    }
}

impl<'zones, 'claim, 'set, 'workspace, 'source, S: MemoryRegionSource>
    PhysicalFrameBackend
    for ClaimedBuddyZoneManager<'zones, 'claim, 'set, 'workspace, 'source, S>
{
    type FrameToken = ClaimedBuddyPhysicalFrame<'claim, 'workspace, 'set, 'source, S>;
    type AllocationError = crate::buddy::BuddyAllocatorError;
    type FreeError = ClaimedBuddyPhysicalFrameFreeError<'claim, 'workspace, 'set, 'source, S>;
    type AuditError = PhysicalFrameBackendAuditError;

    fn frame_size(&self) -> FrameSize {
        ClaimedBuddyZoneManager::frame_size(self)
    }

    fn allocate_frame(&mut self) -> Result<Option<Self::FrameToken>, Self::AllocationError> {
        ClaimedBuddyZoneManager::allocate_frame(self, None)
    }

    fn free_frame(&mut self, frame: Self::FrameToken) -> Result<(), Self::FreeError> {
        ClaimedBuddyZoneManager::free_frame(self, frame)
    }

    fn has_release_capacity(&self, frames: &[Option<Self::FrameToken>]) -> bool {
        ClaimedBuddyZoneManager::has_release_capacity_for_frames(self, frames)
    }

    fn audit(&self) -> Result<PhysicalFrameBackendAccounting, Self::AuditError> {
        let snapshot = ClaimedBuddyZoneManager::audit(self)
            .map_err(PhysicalFrameBackendAuditError::BuddyAudit)?;
        let accounting = PhysicalFrameBackendAccounting::new(
            self.frame_size(),
            snapshot.total_frames(),
            snapshot.allocated_frames(),
            snapshot.free_frames(),
        );
        if !accounting.is_consistent() {
            return Err(PhysicalFrameBackendAuditError::AggregateAccountingMismatch);
        }
        Ok(accounting)
    }
}
