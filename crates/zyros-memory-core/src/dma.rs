//! Allocation-free DMA buffer ownership and lifecycle contracts.
//!
//! This module deliberately models ownership transitions only. It does not
//! map physical memory, perform cache maintenance, create IOMMU mappings,
//! translate physical addresses into bus addresses, or program a device.

use core::marker::PhantomData;

use crate::{BuddyAllocation, DmaAllocationConstraints};

/// Stable platform-defined identifier for the device that owns a DMA buffer.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct DmaDeviceId(u32);

impl DmaDeviceId {
    pub const fn new(value: u32) -> Self {
        Self(value)
    }

    pub const fn value(self) -> u32 {
        self.0
    }
}

/// Direction of data movement for one device ownership interval.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum DmaTransferDirection {
    /// The CPU produces data and the device reads it.
    ToDevice,
    /// The device produces data and the CPU reads it after completion.
    FromDevice,
    /// Both the CPU and device may read and write during the transfer interval.
    Bidirectional,
}

/// CPU-side ownership state for a DMA allocation.
///
/// Values of this marker are created by `DmaBuffer` lifecycle operations.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct DmaCpuOwned;

/// Device-side ownership state for a DMA allocation.
///
/// Its fields are private so a caller cannot manufacture a device-owned
/// lifecycle token independently of `DmaBuffer::handoff_to_device`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct DmaDeviceOwned {
    device_id: DmaDeviceId,
    direction: DmaTransferDirection,
}

impl DmaDeviceOwned {
    pub const fn device_id(self) -> DmaDeviceId {
        self.device_id
    }

    pub const fn direction(self) -> DmaTransferDirection {
        self.direction
    }
}

/// Immutable geometry of one contiguous DMA buffer.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct DmaBufferInfo {
    physical_start: u64,
    end_address_exclusive: u64,
    byte_length: u64,
    frame_size_bytes: u64,
    frame_count: u64,
    order: u8,
}

impl DmaBufferInfo {
    pub const fn physical_start(self) -> u64 {
        self.physical_start
    }

    /// Physical end address, exclusive. This is not a device bus address.
    pub const fn end_address_exclusive(self) -> u64 {
        self.end_address_exclusive
    }

    pub const fn byte_length(self) -> u64 {
        self.byte_length
    }

    pub const fn frame_size_bytes(self) -> u64 {
        self.frame_size_bytes
    }

    pub const fn frame_count(self) -> u64 {
        self.frame_count
    }

    pub const fn order(self) -> u8 {
        self.order
    }
}

/// A non-owning device descriptor view borrowed from a device-owned buffer.
///
/// The view is intentionally not `Copy` or `Clone` and borrows the lifecycle
/// token, so it cannot outlive the corresponding device-owned buffer.
pub struct DmaDeviceBufferView<'view> {
    device_id: DmaDeviceId,
    direction: DmaTransferDirection,
    info: DmaBufferInfo,
    _buffer_borrow: PhantomData<&'view ()>,
}

impl DmaDeviceBufferView<'_> {
    pub const fn device_id(&self) -> DmaDeviceId {
        self.device_id
    }

    pub const fn direction(&self) -> DmaTransferDirection {
        self.direction
    }

    pub const fn physical_start(&self) -> u64 {
        self.info.physical_start()
    }

    pub const fn end_address_exclusive(&self) -> u64 {
        self.info.end_address_exclusive()
    }

    pub const fn byte_length(&self) -> u64 {
        self.info.byte_length()
    }

    pub const fn info(&self) -> DmaBufferInfo {
        self.info
    }
}

/// Errors detected while wrapping an existing buddy allocation as a DMA buffer.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum DmaBufferError {
    AddressOverflow,
    ConstraintsNotSatisfied,
}

impl DmaBufferError {
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::AddressOverflow => "DMA buffer physical range overflows",
            Self::ConstraintsNotSatisfied => {
                "buddy allocation does not satisfy the supplied DMA constraints"
            }
        }
    }
}

/// A failed DMA-buffer construction returns the original buddy token.
#[must_use = "retain or release the returned buddy allocation"]
#[derive(Debug)]
pub struct DmaBufferBuildError<'a> {
    reason: DmaBufferError,
    allocation: BuddyAllocation<'a>,
}

impl<'a> DmaBufferBuildError<'a> {
    pub const fn reason(&self) -> DmaBufferError {
        self.reason
    }

    pub fn into_allocation(self) -> BuddyAllocation<'a> {
        self.allocation
    }
}

/// A move-only DMA allocation whose type records who currently owns it.
///
/// The generic `Ownership` is either [`DmaCpuOwned`] or [`DmaDeviceOwned`].
/// The token owns the underlying `BuddyAllocation`; it must be returned to the
/// issuing buddy allocator after the device has stopped using it.
///
/// Dropping this value does not return the allocation to the allocator. Keep
/// the token and explicitly call `into_allocation` after CPU ownership has
/// been restored, then pass the returned token to `crate::BuddyAllocator::free` or
/// `crate::BuddyZoneManager::free`.
#[must_use = "retain the DMA buffer token until its allocation is explicitly released"]
#[derive(Debug)]
pub struct DmaBuffer<'a, Ownership> {
    allocation: BuddyAllocation<'a>,
    info: DmaBufferInfo,
    ownership: Ownership,
}

impl<'a> DmaBuffer<'a, DmaCpuOwned> {
    /// Wrap an existing buddy allocation after validating its physical range
    /// against the DMA constraints that were required by the caller.
    ///
    /// This does not perform cache maintenance, mapping, pinning, or device
    /// setup. It only validates and records the physical geometry.
    pub fn from_allocation(
        allocation: BuddyAllocation<'a>,
        constraints: DmaAllocationConstraints,
    ) -> Result<Self, DmaBufferBuildError<'a>> {
        // The frame size comes from the issuing allocation token, never from
        // a caller-supplied value that could describe a different geometry.
        let byte_length = match allocation
            .frame_size_bytes()
            .checked_mul(allocation.frame_count())
        {
            Some(length) => length,
            None => {
                return Err(DmaBufferBuildError {
                    reason: DmaBufferError::AddressOverflow,
                    allocation,
                });
            }
        };
        let end_address_exclusive = match allocation.physical_start().checked_add(byte_length) {
            Some(end) => end,
            None => {
                return Err(DmaBufferBuildError {
                    reason: DmaBufferError::AddressOverflow,
                    allocation,
                });
            }
        };

        if !constraints.permits(
            allocation.physical_start(),
            end_address_exclusive,
            byte_length,
        ) {
            return Err(DmaBufferBuildError {
                reason: DmaBufferError::ConstraintsNotSatisfied,
                allocation,
            });
        }

        let info = DmaBufferInfo {
            physical_start: allocation.physical_start(),
            end_address_exclusive,
            byte_length,
            frame_size_bytes: allocation.frame_size_bytes(),
            frame_count: allocation.frame_count(),
            order: allocation.order(),
        };

        Ok(Self {
            allocation,
            info,
            ownership: DmaCpuOwned,
        })
    }

    pub const fn info(&self) -> DmaBufferInfo {
        self.info
    }

    pub const fn ownership(&self) -> DmaCpuOwned {
        self.ownership
    }

    /// Transfer the software ownership token to one device.
    ///
    /// The platform/driver must perform the direction-appropriate cache
    /// maintenance and memory ordering before making the buffer visible to
    /// hardware. This method itself performs no hardware operation.
    pub fn handoff_to_device(
        self,
        device_id: DmaDeviceId,
        direction: DmaTransferDirection,
    ) -> DmaBuffer<'a, DmaDeviceOwned> {
        DmaBuffer {
            allocation: self.allocation,
            info: self.info,
            ownership: DmaDeviceOwned {
                device_id,
                direction,
            },
        }
    }

    /// Recover the buddy allocation after CPU ownership has remained local.
    pub fn into_allocation(self) -> BuddyAllocation<'a> {
        self.allocation
    }
}

impl<'a> DmaBuffer<'a, DmaDeviceOwned> {
    pub const fn info(&self) -> DmaBufferInfo {
        self.info
    }

    pub const fn ownership(&self) -> DmaDeviceOwned {
        self.ownership
    }

    /// Borrow the physical range and transfer metadata needed by a driver.
    ///
    /// The returned view is tied to this device-owned token's borrow. Its
    /// physical address must not be treated as a bus address without an
    /// architecture/platform translation step.
    pub fn device_view(&self) -> DmaDeviceBufferView<'_> {
        DmaDeviceBufferView {
            device_id: self.ownership.device_id,
            direction: self.ownership.direction,
            info: self.info,
            _buffer_borrow: PhantomData,
        }
    }

    /// Reclaim the buffer for CPU ownership after the device transfer.
    ///
    /// # Safety
    /// The caller must prove that the device has completed the transfer and
    /// can no longer read or write this buffer; all required device completion
    /// checks, memory barriers, cache maintenance, and any relevant IOMMU or
    /// bus-mapping teardown must already have been performed by the platform
    /// adapter. The memory core cannot observe hardware completion.
    pub unsafe fn complete_from_device(self) -> DmaBuffer<'a, DmaCpuOwned> {
        DmaBuffer {
            allocation: self.allocation,
            info: self.info,
            ownership: DmaCpuOwned,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{
        BuddyAllocator, BuddyFreeBlockSlot, BuddyZone, BuddyZoneClass, BuddyZoneManager, FrameSize,
    };

    fn frame_size() -> FrameSize {
        FrameSize::new(4096).expect("valid frame size")
    }

    fn allocator<'a>(
        base: u64,
        frame_count: u64,
        slots: &'a mut [BuddyFreeBlockSlot],
        bitmap: &'a mut [u64],
    ) -> BuddyAllocator<'a> {
        // SAFETY: every test uses one synthetic, aligned, exclusively-owned
        // range and gives this allocator dedicated metadata workspaces.
        unsafe { BuddyAllocator::new(base, frame_size(), frame_count, slots, bitmap) }
            .expect("valid synthetic buddy allocator")
    }

    #[test]
    fn dma_buffer_round_trips_cpu_device_cpu_and_releases_the_allocation() {
        let mut slots = [BuddyFreeBlockSlot::EMPTY; 8];
        let mut bitmap = [0u64; 1];
        let mut buddy = allocator(0x1_0000, 8, &mut slots, &mut bitmap);
        let constraints = DmaAllocationConstraints::new()
            .with_alignment_bytes(0x1000)
            .expect("valid alignment")
            .with_max_address_exclusive(0x1_8000)
            .expect("valid address limit")
            .with_boundary_bytes(0x4000)
            .expect("valid boundary")
            .with_max_allocation_bytes(0x1000)
            .expect("valid maximum size");

        let allocation = buddy
            .allocate_with_dma_constraints(0, constraints)
            .expect("constrained allocation")
            .expect("one frame is available");
        assert_eq!(allocation.frame_size_bytes(), 4096);
        let cpu_owned = DmaBuffer::from_allocation(allocation, constraints)
            .expect("allocation satisfies its DMA constraints");
        assert_eq!(cpu_owned.info().physical_start(), 0x1_0000);
        assert_eq!(cpu_owned.info().byte_length(), 0x1000);
        assert_eq!(cpu_owned.info().frame_size_bytes(), 4096);
        assert_eq!(cpu_owned.info().end_address_exclusive(), 0x1_1000);

        let device_owned = cpu_owned.handoff_to_device(
            DmaDeviceId::new(7),
            DmaTransferDirection::ToDevice,
        );
        {
            let view = device_owned.device_view();
            assert_eq!(view.device_id(), DmaDeviceId::new(7));
            assert_eq!(view.direction(), DmaTransferDirection::ToDevice);
            assert_eq!(view.physical_start(), 0x1_0000);
            assert_eq!(view.byte_length(), 0x1000);
        }

        // SAFETY: this synthetic test models a completed device transaction;
        // no hardware can access the fake physical range.
        let cpu_owned = unsafe { device_owned.complete_from_device() };
        let allocation = cpu_owned.into_allocation();
        buddy.free(allocation).expect("return the buddy allocation");
        assert_eq!(buddy.allocated_frames(), 0);
        assert_eq!(buddy.free_frames(), 8);
    }

    #[test]
    fn dma_buffer_rejects_unsatisfied_constraints_and_returns_the_token() {
        let mut slots = [BuddyFreeBlockSlot::EMPTY; 8];
        let mut bitmap = [0u64; 1];
        let mut buddy = allocator(0x1_0000, 8, &mut slots, &mut bitmap);
        let allocation = buddy.allocate(1).expect("allocate order one").unwrap();
        let too_small = DmaAllocationConstraints::new()
            .with_max_allocation_bytes(0x1000)
            .expect("valid maximum size");

        let error = DmaBuffer::from_allocation(allocation, too_small)
            .expect_err("two frames exceed a one-frame maximum");
        assert_eq!(error.reason(), DmaBufferError::ConstraintsNotSatisfied);
        assert_eq!(buddy.allocated_frames(), 2);
        buddy
            .free(error.into_allocation())
            .expect("failed construction returns the original allocation");
        assert_eq!(buddy.allocated_frames(), 0);
    }

    #[test]
    fn dma_buffer_records_from_device_and_bidirectional_directions() {
        let mut slots = [BuddyFreeBlockSlot::EMPTY; 8];
        let mut bitmap = [0u64; 1];
        let mut buddy = allocator(0x1_0000, 8, &mut slots, &mut bitmap);

        for direction in [
            DmaTransferDirection::FromDevice,
            DmaTransferDirection::Bidirectional,
        ] {
            let allocation = buddy.allocate(0).expect("allocate").unwrap();
            let cpu_owned =
                DmaBuffer::from_allocation(allocation, DmaAllocationConstraints::new())
                    .expect("unconstrained allocation is valid");
            let device_owned = cpu_owned.handoff_to_device(DmaDeviceId::new(9), direction);
            assert_eq!(device_owned.ownership().direction(), direction);
            // SAFETY: this is a synthetic state-machine test with no hardware.
            let cpu_owned = unsafe { device_owned.complete_from_device() };
            buddy
                .free(cpu_owned.into_allocation())
                .expect("release after device completion");
        }

        assert_eq!(buddy.allocated_frames(), 0);
    }

    #[test]
    fn dma_buffer_constraint_failure_returns_the_original_token() {
        // A BuddyAllocator already rejects overflowing zones, so the overflow
        // branch is defensive. This test instead verifies the error token
        // remains recoverable for the reachable constraint-failure path.
        let mut slots = [BuddyFreeBlockSlot::EMPTY; 4];
        let mut bitmap = [0u64; 1];
        let mut buddy = allocator(0x2_0000, 4, &mut slots, &mut bitmap);
        let allocation = buddy.allocate(0).unwrap().unwrap();
        let invalid = DmaAllocationConstraints::new()
            .with_max_address_exclusive(0x2_0000)
            .unwrap();
        let error = DmaBuffer::from_allocation(allocation, invalid).unwrap_err();
        assert_eq!(error.reason(), DmaBufferError::ConstraintsNotSatisfied);
        buddy.free(error.into_allocation()).unwrap();
    }

    #[test]
    fn manager_dma_buffer_lifecycle_routes_release_to_the_issuing_zone() {
        let mut slots = [BuddyFreeBlockSlot::EMPTY; 8];
        let mut bitmap = [0u64; 1];
        let zone = BuddyZone::new(
            BuddyZoneClass::new(3),
            allocator(0x4_0000, 8, &mut slots, &mut bitmap),
        );
        let mut zones = [zone];
        let mut manager = BuddyZoneManager::new(&mut zones).unwrap();
        let constraints = DmaAllocationConstraints::new()
            .with_max_address_exclusive(0x4_8000)
            .unwrap()
            .with_max_allocation_bytes(0x1000)
            .unwrap();

        let allocation = manager
            .allocate_with_dma_constraints(0, Some(BuddyZoneClass::new(3)), constraints)
            .unwrap()
            .unwrap();
        let cpu_owned = DmaBuffer::from_allocation(allocation, constraints).unwrap();
        let device_owned =
            cpu_owned.handoff_to_device(DmaDeviceId::new(42), DmaTransferDirection::FromDevice);

        // SAFETY: no hardware is active in this synthetic manager test.
        let cpu_owned = unsafe { device_owned.complete_from_device() };
        manager
            .free(cpu_owned.into_allocation())
            .expect("manager routes the token to its original zone");
        assert_eq!(manager.allocated_frames(), Some(0));
        assert_eq!(manager.free_frames(), Some(8));
    }
}
