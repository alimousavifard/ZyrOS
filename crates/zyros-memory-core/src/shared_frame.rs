// SPDX-License-Identifier: MIT OR Apache-2.0
//! Bounded reference counting for physical frames shared by address spaces.
//!
//! The registry owns each [`PhysicalFrame`] token and issues one non-copyable
//! reference token per live owner or mapping. A caller must acquire a reference
//! before publishing another alias and release that reference only after the
//! corresponding mapping or external use has been removed.
//!
//! The final reference release returns the owned frame token to the physical
//! frame allocator. If the allocator cannot accept the frame, the registry
//! restores the token and reference count and returns the reference to the
//! caller so the operation can be retried.
//!
//! This module deliberately uses caller-provided fixed-capacity storage and
//! performs no heap allocation. It does not perform page-table operations,
//! TLB invalidation, or SMP synchronization; those responsibilities belong to
//! the architecture/backend layer.

use core::sync::atomic::{AtomicUsize, Ordering};

use super::frame::{
    FrameAllocatorError, PhysicalFrame, PhysicalFrameAllocator,
};
use super::map::MemoryRegionSource;

static NEXT_REGISTRY_ID: AtomicUsize = AtomicUsize::new(1);

fn allocate_registry_id() -> Option<usize> {
    NEXT_REGISTRY_ID
        .fetch_update(Ordering::Relaxed, Ordering::Relaxed, |current| {
            current.checked_add(1)
        })
        .ok()
}

/// Errors returned by the bounded shared-physical-frame registry.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SharedPhysicalFrameError {
    RegistryIdentifierExhausted,
    WorkspaceNotEmpty,
    WorkspaceFull,
    GenerationExhausted,
    ReferenceCountOverflow,
    ReferenceCountUnderflow,
    UnknownReference,
    ReferenceFromDifferentRegistry,
    FrameAlreadyRegistered,
    FrameAllocator(FrameAllocatorError),
}

impl SharedPhysicalFrameError {
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::RegistryIdentifierExhausted => {
                "shared-frame registry identifier space is exhausted"
            }
            Self::WorkspaceNotEmpty => {
                "shared-frame registry storage contains live records"
            }
            Self::WorkspaceFull => "shared-frame registry workspace is full",
            Self::GenerationExhausted => {
                "shared-frame registry generation space is exhausted"
            }
            Self::ReferenceCountOverflow => {
                "shared physical-frame reference count overflows"
            }
            Self::ReferenceCountUnderflow => {
                "shared physical-frame reference count is inconsistent"
            }
            Self::UnknownReference => {
                "shared physical-frame reference is stale or unknown"
            }
            Self::ReferenceFromDifferentRegistry => {
                "shared physical-frame reference belongs to another registry"
            }
            Self::FrameAlreadyRegistered => {
                "physical frame already has a shared-frame registry record"
            }
            Self::FrameAllocator(error) => error.as_str(),
        }
    }
}

/// One live reference to a registry-owned physical frame.
///
/// This token is intentionally neither `Copy` nor `Clone`. Call
/// [`SharedPhysicalFrameRegistry::retain`] to create another independently
/// releasable reference. Every live reference must eventually be passed to
/// [`SharedPhysicalFrameRegistry::release`].
#[must_use = "release this shared-frame reference after its mapping or use ends"]
#[derive(Debug, PartialEq, Eq)]
pub struct SharedPhysicalFrameRef {
    registry_id: usize,
    slot_index: usize,
    generation: u64,
}

/// Read-only information about one registered shared physical frame.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct SharedPhysicalFrameInfo {
    physical_address: u64,
    reference_count: usize,
}

impl SharedPhysicalFrameInfo {
    pub const fn physical_address(self) -> u64 {
        self.physical_address
    }

    pub const fn reference_count(self) -> usize {
        self.reference_count
    }
}

/// Result of releasing one reference to a shared physical frame.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SharedPhysicalFrameRelease {
    /// The frame remains owned by the registry because other references exist.
    ReferencesRemain { remaining: usize },
    /// The final reference was released and the frame was returned to the PMM.
    LastReferenceReleased { physical_address: u64 },
}

/// A failed registration returns the original physical-frame ownership token.
#[must_use = "recover the frame token from a failed shared-frame registration"]
#[derive(Debug)]
pub struct SharedPhysicalFrameRegistrationError<'frame> {
    reason: SharedPhysicalFrameError,
    frame: PhysicalFrame<'frame>,
}

impl<'frame> SharedPhysicalFrameRegistrationError<'frame> {
    pub const fn reason(&self) -> SharedPhysicalFrameError {
        self.reason
    }

    pub fn into_frame(self) -> PhysicalFrame<'frame> {
        self.frame
    }
}

/// A failed release returns the reference token so the operation can be retried.
#[must_use = "retain and retry the returned shared-frame reference"]
#[derive(Debug, PartialEq, Eq)]
pub struct SharedPhysicalFrameReleaseError {
    reason: SharedPhysicalFrameError,
    reference: SharedPhysicalFrameRef,
}

impl SharedPhysicalFrameReleaseError {
    pub const fn reason(&self) -> SharedPhysicalFrameError {
        self.reason
    }

    pub fn into_reference(self) -> SharedPhysicalFrameRef {
        self.reference
    }
}

struct SharedPhysicalFrameRecord<'frame> {
    generation: u64,
    reference_count: usize,
    frame: PhysicalFrame<'frame>,
}

/// One caller-owned slot in a shared physical-frame registry.
///
/// Initialize unused storage with [`SharedPhysicalFrameSlot::EMPTY`].
pub struct SharedPhysicalFrameSlot<'frame> {
    record: Option<SharedPhysicalFrameRecord<'frame>>,
}

impl<'frame> SharedPhysicalFrameSlot<'frame> {
    pub const EMPTY: Self = Self { record: None };
}

/// Fixed-capacity registry that owns physical-frame tokens while aliases exist.
///
/// The registry uses a monotonically increasing process-wide identity and a
/// per-registry generation to reject references from other registries and
/// stale references after a slot is reused. The caller owns the slot storage.
#[must_use = "release every registered frame before dropping its registry"]
pub struct SharedPhysicalFrameRegistry<'slots, 'frame> {
    slots: &'slots mut [SharedPhysicalFrameSlot<'frame>],
    registry_id: usize,
    next_generation: u64,
}

impl<'slots, 'frame> SharedPhysicalFrameRegistry<'slots, 'frame> {
    /// Create a registry over empty caller-owned slots.
    ///
    /// The storage must not contain records from another live registry. This
    /// constructor rejects non-empty storage rather than silently dropping
    /// frame ownership tokens.
    pub fn new(
        slots: &'slots mut [SharedPhysicalFrameSlot<'frame>],
    ) -> Result<Self, SharedPhysicalFrameError> {
        if slots.iter().any(|slot| slot.record.is_some()) {
            return Err(SharedPhysicalFrameError::WorkspaceNotEmpty);
        }

        let registry_id = allocate_registry_id()
            .ok_or(SharedPhysicalFrameError::RegistryIdentifierExhausted)?;

        Ok(Self {
            slots,
            registry_id,
            next_generation: 1,
        })
    }

    /// Move an allocated frame token into the registry with one initial reference.
    ///
    /// On failure, the original frame token is returned unchanged.
    pub fn register<S: MemoryRegionSource>(
        &mut self,
        frame: PhysicalFrame<'frame>,
        allocator: &PhysicalFrameAllocator<'frame, S>,
    ) -> Result<SharedPhysicalFrameRef, SharedPhysicalFrameRegistrationError<'frame>> {
        if let Err(error) = allocator.validate_owned_frame(&frame) {
            return Err(SharedPhysicalFrameRegistrationError {
                reason: SharedPhysicalFrameError::FrameAllocator(error),
                frame,
            });
        }

        let physical_address = frame.start_address();
        if self.slots.iter().any(|slot| {
            slot.record
                .as_ref()
                .map(|record| record.frame.start_address() == physical_address)
                .unwrap_or(false)
        }) {
            return Err(SharedPhysicalFrameRegistrationError {
                reason: SharedPhysicalFrameError::FrameAlreadyRegistered,
                frame,
            });
        }

        let slot_index = match self.slots.iter().position(|slot| slot.record.is_none()) {
            Some(index) => index,
            None => {
                return Err(SharedPhysicalFrameRegistrationError {
                    reason: SharedPhysicalFrameError::WorkspaceFull,
                    frame,
                });
            }
        };

        let generation = self.next_generation;
        let next_generation = match generation.checked_add(1) {
            Some(next) => next,
            None => {
                return Err(SharedPhysicalFrameRegistrationError {
                    reason: SharedPhysicalFrameError::GenerationExhausted,
                    frame,
                });
            }
        };

        self.slots[slot_index].record = Some(SharedPhysicalFrameRecord {
            generation,
            reference_count: 1,
            frame,
        });
        self.next_generation = next_generation;

        Ok(SharedPhysicalFrameRef {
            registry_id: self.registry_id,
            slot_index,
            generation,
        })
    }

    /// Borrow the owned frame token for a mapping operation.
    ///
    /// The borrow prevents the registry from being mutably changed while the
    /// caller is using the token. The caller must keep one reference token for
    /// each mapping or external use that remains live.
    pub fn frame(
        &self,
        reference: &SharedPhysicalFrameRef,
    ) -> Result<&PhysicalFrame<'frame>, SharedPhysicalFrameError> {
        Ok(&self.checked_record(reference)?.frame)
    }

    /// Return the physical address and current reference count.
    pub fn info(
        &self,
        reference: &SharedPhysicalFrameRef,
    ) -> Result<SharedPhysicalFrameInfo, SharedPhysicalFrameError> {
        let record = self.checked_record(reference)?;
        Ok(SharedPhysicalFrameInfo {
            physical_address: record.frame.start_address(),
            reference_count: record.reference_count,
        })
    }

    /// Create an additional independently releasable reference.
    pub fn retain(
        &mut self,
        reference: &SharedPhysicalFrameRef,
    ) -> Result<SharedPhysicalFrameRef, SharedPhysicalFrameError> {
        let next_count = self
            .checked_record(reference)?
            .reference_count
            .checked_add(1)
            .ok_or(SharedPhysicalFrameError::ReferenceCountOverflow)?;

        let record = self.checked_record_mut(reference)?;
        record.reference_count = next_count;

        Ok(SharedPhysicalFrameRef {
            registry_id: reference.registry_id,
            slot_index: reference.slot_index,
            generation: reference.generation,
        })
    }

    /// Release one reference.
    ///
    /// If other references remain, only the count is decremented. The final
    /// release returns the registry-owned frame to `allocator`. If the PMM
    /// rejects the frame, the registry restores the frame and count and returns
    /// the original reference token inside the error.
    pub fn release<S: MemoryRegionSource>(
        &mut self,
        reference: SharedPhysicalFrameRef,
        allocator: &mut PhysicalFrameAllocator<'frame, S>,
    ) -> Result<SharedPhysicalFrameRelease, SharedPhysicalFrameReleaseError> {
        if reference.registry_id != self.registry_id {
            return Err(SharedPhysicalFrameReleaseError {
                reason: SharedPhysicalFrameError::ReferenceFromDifferentRegistry,
                reference,
            });
        }

        let slot = match self.slots.get_mut(reference.slot_index) {
            Some(slot) => slot,
            None => {
                return Err(SharedPhysicalFrameReleaseError {
                    reason: SharedPhysicalFrameError::UnknownReference,
                    reference,
                });
            }
        };

        let reference_count = match slot.record.as_ref() {
            Some(record) if record.generation == reference.generation => {
                record.reference_count
            }
            _ => {
                return Err(SharedPhysicalFrameReleaseError {
                    reason: SharedPhysicalFrameError::UnknownReference,
                    reference,
                });
            }
        };

        if reference_count == 0 {
            return Err(SharedPhysicalFrameReleaseError {
                reason: SharedPhysicalFrameError::ReferenceCountUnderflow,
                reference,
            });
        }

        if reference_count > 1 {
            let remaining = reference_count - 1;
            if let Some(record) = slot.record.as_mut() {
                record.reference_count = remaining;
            } else {
                return Err(SharedPhysicalFrameReleaseError {
                    reason: SharedPhysicalFrameError::UnknownReference,
                    reference,
                });
            }
            return Ok(SharedPhysicalFrameRelease::ReferencesRemain { remaining });
        }

        let record = match slot.record.take() {
            Some(record) => record,
            None => {
                return Err(SharedPhysicalFrameReleaseError {
                    reason: SharedPhysicalFrameError::UnknownReference,
                    reference,
                });
            }
        };
        let generation = record.generation;
        let physical_address = record.frame.start_address();

        match allocator.free_frame(record.frame) {
            Ok(()) => Ok(SharedPhysicalFrameRelease::LastReferenceReleased {
                physical_address,
            }),
            Err(failure) => {
                let reason = SharedPhysicalFrameError::FrameAllocator(failure.reason());
                let frame = failure.into_frame();
                slot.record = Some(SharedPhysicalFrameRecord {
                    generation,
                    reference_count: 1,
                    frame,
                });
                Err(SharedPhysicalFrameReleaseError {
                    reason,
                    reference,
                })
            }
        }
    }

    pub fn capacity(&self) -> usize {
        self.slots.len()
    }

    pub fn used(&self) -> usize {
        self.slots
            .iter()
            .filter(|slot| slot.record.is_some())
            .count()
    }

    pub fn available(&self) -> usize {
        self.capacity() - self.used()
    }

    pub fn is_empty(&self) -> bool {
        self.used() == 0
    }

    fn checked_record(
        &self,
        reference: &SharedPhysicalFrameRef,
    ) -> Result<&SharedPhysicalFrameRecord<'frame>, SharedPhysicalFrameError> {
        if reference.registry_id != self.registry_id {
            return Err(SharedPhysicalFrameError::ReferenceFromDifferentRegistry);
        }

        let slot = self
            .slots
            .get(reference.slot_index)
            .ok_or(SharedPhysicalFrameError::UnknownReference)?;
        match slot.record.as_ref() {
            Some(record) if record.generation == reference.generation => Ok(record),
            _ => Err(SharedPhysicalFrameError::UnknownReference),
        }
    }

    fn checked_record_mut(
        &mut self,
        reference: &SharedPhysicalFrameRef,
    ) -> Result<&mut SharedPhysicalFrameRecord<'frame>, SharedPhysicalFrameError> {
        if reference.registry_id != self.registry_id {
            return Err(SharedPhysicalFrameError::ReferenceFromDifferentRegistry);
        }

        let slot = self
            .slots
            .get_mut(reference.slot_index)
            .ok_or(SharedPhysicalFrameError::UnknownReference)?;
        match slot.record.as_mut() {
            Some(record) if record.generation == reference.generation => Ok(record),
            _ => Err(SharedPhysicalFrameError::UnknownReference),
        }
    }
}
