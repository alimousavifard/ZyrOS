// SPDX-License-Identifier: MIT OR Apache-2.0
//! Allocation-free DMA ownership and platform-mapping contracts.
//!
//! This module defines portable ownership states and the contracts a platform
//! adapter must implement. It does not provide a hardware mapping backend,
//! perform architecture-specific cache maintenance, configure an IOMMU,
//! translate addresses on behalf of a device, or program a device.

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

impl DmaTransferDirection {
    /// Whether the device reads bytes from the DMA buffer during the transfer.
    pub const fn device_reads_buffer(self) -> bool {
        matches!(self, Self::ToDevice | Self::Bidirectional)
    }

    /// Whether the device writes bytes into the DMA buffer during the transfer.
    pub const fn device_writes_buffer(self) -> bool {
        matches!(self, Self::FromDevice | Self::Bidirectional)
    }

    /// Whether device-produced data must be synchronized for CPU access after
    /// the device has completed the transfer.
    ///
    /// A `ToDevice` transfer does not modify the buffer, so it does not need
    /// a post-transfer CPU cache synchronization operation.
    pub const fn requires_sync_for_cpu(self) -> bool {
        self.device_writes_buffer()
    }
}


/// A device-visible bus address.
///
/// This is deliberately a different type from a physical address. A platform
/// may use identity addressing, a bus translation window, or an IOMMU.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct DmaBusAddress(u64);

impl DmaBusAddress {
    pub const fn new(value: u64) -> Self {
        Self(value)
    }

    pub const fn value(self) -> u64 {
        self.0
    }
}

/// Constraints in the device-visible bus-address domain.
///
/// These are separate from `DmaAllocationConstraints`, which constrain the
/// CPU physical range selected by Buddy. An IOMMU or host bridge may translate
/// that physical range to a different bus address.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct DmaBusConstraints {
    max_address_exclusive: Option<u64>,
    alignment_bytes: u64,
    boundary_bytes: Option<u64>,
    max_transfer_bytes: Option<u64>,
}

impl DmaBusConstraints {
    pub const fn new() -> Self {
        Self {
            max_address_exclusive: None,
            alignment_bytes: 1,
            boundary_bytes: None,
            max_transfer_bytes: None,
        }
    }

    pub fn with_alignment_bytes(
        mut self,
        alignment_bytes: u64,
    ) -> Result<Self, DmaBusConstraintError> {
        if alignment_bytes == 0 || !alignment_bytes.is_power_of_two() {
            return Err(DmaBusConstraintError::InvalidAlignment);
        }
        self.alignment_bytes = alignment_bytes;
        Ok(self)
    }

    pub fn with_max_address_exclusive(
        mut self,
        max_address_exclusive: u64,
    ) -> Result<Self, DmaBusConstraintError> {
        if max_address_exclusive == 0 {
            return Err(DmaBusConstraintError::InvalidAddressLimit);
        }
        self.max_address_exclusive = Some(max_address_exclusive);
        Ok(self)
    }

    pub fn with_boundary_bytes(
        mut self,
        boundary_bytes: u64,
    ) -> Result<Self, DmaBusConstraintError> {
        if boundary_bytes == 0 || !boundary_bytes.is_power_of_two() {
            return Err(DmaBusConstraintError::InvalidBoundary);
        }
        self.boundary_bytes = Some(boundary_bytes);
        Ok(self)
    }

    pub fn with_max_transfer_bytes(
        mut self,
        max_transfer_bytes: u64,
    ) -> Result<Self, DmaBusConstraintError> {
        if max_transfer_bytes == 0 {
            return Err(DmaBusConstraintError::InvalidMaximumTransferBytes);
        }
        self.max_transfer_bytes = Some(max_transfer_bytes);
        Ok(self)
    }

    pub const fn max_address_exclusive(self) -> Option<u64> {
        self.max_address_exclusive
    }

    pub const fn alignment_bytes(self) -> u64 {
        self.alignment_bytes
    }

    pub const fn boundary_bytes(self) -> Option<u64> {
        self.boundary_bytes
    }

    pub const fn max_transfer_bytes(self) -> Option<u64> {
        self.max_transfer_bytes
    }

    pub(crate) fn permits(
        self,
        bus_start: u64,
        bus_end_exclusive: u64,
        byte_length: u64,
    ) -> bool {
        if bus_start % self.alignment_bytes != 0 {
            return false;
        }
        if self
            .max_address_exclusive
            .map_or(false, |limit| bus_end_exclusive > limit)
        {
            return false;
        }
        if self
            .max_transfer_bytes
            .map_or(false, |maximum| byte_length > maximum)
        {
            return false;
        }
        if let Some(boundary) = self.boundary_bytes {
            if byte_length > boundary {
                return false;
            }
            let offset = bus_start % boundary;
            if offset > boundary - byte_length {
                return false;
            }
        }
        true
    }
}

impl Default for DmaBusConstraints {
    fn default() -> Self {
        Self::new()
    }
}

/// Invalid device-visible bus constraint configuration.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum DmaBusConstraintError {
    InvalidAlignment,
    InvalidAddressLimit,
    InvalidBoundary,
    InvalidMaximumTransferBytes,
}

impl DmaBusConstraintError {
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::InvalidAlignment => "DMA bus alignment must be a non-zero power of two",
            Self::InvalidAddressLimit => "DMA bus exclusive address limit must be non-zero",
            Self::InvalidBoundary => "DMA bus boundary must be a non-zero power of two",
            Self::InvalidMaximumTransferBytes => "DMA maximum transfer size must be non-zero",
        }
    }
}

/// A mapping request in both physical and device-visible constraint domains.
///
/// The lifetime ties the request to the borrowed device-owned buffer view.
/// A platform mapping created from this request therefore cannot outlive that
/// buffer borrow.
#[derive(Debug, PartialEq, Eq)]
pub struct DmaMapRequest<'buffer> {
    device_id: DmaDeviceId,
    direction: DmaTransferDirection,
    physical_start: u64,
    physical_end_exclusive: u64,
    byte_length: u64,
    bus_constraints: DmaBusConstraints,
    _buffer_borrow: PhantomData<&'buffer ()>,
}

impl DmaMapRequest<'_> {
    pub const fn device_id(&self) -> DmaDeviceId {
        self.device_id
    }

    pub const fn direction(&self) -> DmaTransferDirection {
        self.direction
    }

    pub const fn physical_start(&self) -> u64 {
        self.physical_start
    }

    pub const fn physical_end_exclusive(&self) -> u64 {
        self.physical_end_exclusive
    }

    pub const fn byte_length(&self) -> u64 {
        self.byte_length
    }

    pub const fn bus_constraints(&self) -> DmaBusConstraints {
        self.bus_constraints
    }
}

/// How a platform makes a physical range visible in a device's bus domain.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum DmaMappingKind {
    /// Identity mapping: the device bus address equals the CPU physical address.
    Direct,
    /// A platform bridge or host-controller translation maps the address.
    BusTranslated,
    /// An IOMMU mapping provides a device-visible I/O virtual address.
    Iommu,
}

/// Errors detected while constructing a validated platform mapping.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum DmaMappingError {
    BusAddressOverflow,
    BusConstraintsNotSatisfied,
    DirectMappingAddressMismatch,
}

impl DmaMappingError {
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::BusAddressOverflow => "DMA bus-address range overflows",
            Self::BusConstraintsNotSatisfied => {
                "DMA bus range does not satisfy the device-visible constraints"
            }
            Self::DirectMappingAddressMismatch => {
                "identity DMA mapping bus address differs from the physical address"
            }
        }
    }
}


/// Software lifecycle state of one device-visible DMA mapping.
///
/// The state advances only after the corresponding platform or device
/// operation has succeeded. It is a contract token, not hardware observation.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum DmaMappingState {
    /// The mapping exists, but pre-transfer synchronization has not completed.
    Mapped,
    /// Pre-transfer synchronization completed; the device has not been started.
    DeviceReady,
    /// The device may currently access the mapped buffer.
    InFlight,
    /// The device has completed the transfer and is quiescent.
    DeviceComplete,
    /// Device-written data has been synchronized for CPU access.
    CpuVisible,
}

/// Invalid transition in the DMA mapping lifecycle state machine.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum DmaMappingStateError {
    InvalidTransition,
    CpuSynchronizationNotRequired,
}

impl DmaMappingStateError {
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::InvalidTransition => "DMA mapping lifecycle transition is not valid",
            Self::CpuSynchronizationNotRequired => {
                "post-transfer CPU synchronization is not required for this direction"
            }
        }
    }
}

/// A failed mapping construction returns the platform handle for cleanup.
#[must_use = "retain or clean up the platform mapping handle"]
#[derive(Debug)]
pub struct DmaMappingBuildError<Handle> {
    reason: DmaMappingError,
    handle: Handle,
}

impl<Handle> DmaMappingBuildError<Handle> {
    pub const fn reason(&self) -> DmaMappingError {
        self.reason
    }

    /// Recover both the validation reason and the platform resource token.
    ///
    /// The caller remains responsible for releasing any mapping resource
    /// represented by the returned handle.
    pub fn into_parts(self) -> (DmaMappingError, Handle) {
        (self.reason, self.handle)
    }

    pub fn into_handle(self) -> Handle {
        self.handle
    }
}

/// Validated mapping between one physical buffer and its device-visible range.
///
/// The mapping is move-only and tied to the borrowed device buffer lifetime.
/// The platform-specific handle owns any IOMMU or host-bridge mapping resource.
#[must_use = "unmap the device mapping after the device is quiescent"]
#[derive(Debug)]
pub struct DmaPlatformMapping<'buffer, Handle> {
    request: DmaMapRequest<'buffer>,
    bus_address: DmaBusAddress,
    bus_end_address_exclusive: u64,
    kind: DmaMappingKind,
    handle: Handle,
    state: DmaMappingState,
}

impl<'buffer, Handle> DmaPlatformMapping<'buffer, Handle> {
    /// Build a mapping after the platform has selected its device-visible
    /// address and created any required platform resource.
    ///
    /// If validation fails, the original platform handle is returned so the
    /// adapter can release the resource it created.
    /// # Safety
    /// `handle` must be a valid platform-owned resource token associated with
    /// this mapping attempt. If construction succeeds, it must represent a
    /// live mapping of exactly the physical range in `request` for
    /// `request.device_id()`, using `bus_address`, and remain active until a
    /// successful `DmaPlatformOps::unmap_from_device` operation. If validation
    /// fails, the caller remains responsible for cleaning up the returned
    /// handle.
    pub unsafe fn new(
        request: DmaMapRequest<'buffer>,
        bus_address: DmaBusAddress,
        kind: DmaMappingKind,
        handle: Handle,
    ) -> Result<Self, DmaMappingBuildError<Handle>> {
        let bus_end_address_exclusive = match bus_address.0.checked_add(request.byte_length) {
            Some(end) => end,
            None => {
                return Err(DmaMappingBuildError {
                    reason: DmaMappingError::BusAddressOverflow,
                    handle,
                });
            }
        };

        if kind == DmaMappingKind::Direct && bus_address.0 != request.physical_start {
            return Err(DmaMappingBuildError {
                reason: DmaMappingError::DirectMappingAddressMismatch,
                handle,
            });
        }

        if !request.bus_constraints.permits(
            bus_address.0,
            bus_end_address_exclusive,
            request.byte_length,
        ) {
            return Err(DmaMappingBuildError {
                reason: DmaMappingError::BusConstraintsNotSatisfied,
                handle,
            });
        }

        Ok(Self {
            request,
            bus_address,
            bus_end_address_exclusive,
            kind,
            handle,
            state: DmaMappingState::Mapped,
        })
    }

    pub const fn request(&self) -> &DmaMapRequest<'buffer> {
        &self.request
    }

    pub const fn bus_address(&self) -> DmaBusAddress {
        self.bus_address
    }

    pub const fn bus_end_address_exclusive(&self) -> u64 {
        self.bus_end_address_exclusive
    }

    pub const fn byte_length(&self) -> u64 {
        self.request.byte_length()
    }

    pub const fn kind(&self) -> DmaMappingKind {
        self.kind
    }

    pub const fn direction(&self) -> DmaTransferDirection {
        self.request.direction()
    }

    pub const fn requires_sync_for_cpu(&self) -> bool {
        self.direction().requires_sync_for_cpu()
    }

    pub const fn state(&self) -> DmaMappingState {
        self.state
    }

    /// Record successful pre-transfer synchronization.
    ///
    /// Call only after direction-aware cache maintenance and ordering succeed.
    pub fn mark_device_ready(&mut self) -> Result<(), DmaMappingStateError> {
        if self.state != DmaMappingState::Mapped {
            return Err(DmaMappingStateError::InvalidTransition);
        }
        self.state = DmaMappingState::DeviceReady;
        Ok(())
    }

    /// Record that the device start/doorbell operation has succeeded.
    pub fn mark_transfer_started(&mut self) -> Result<(), DmaMappingStateError> {
        if self.state != DmaMappingState::DeviceReady {
            return Err(DmaMappingStateError::InvalidTransition);
        }
        self.state = DmaMappingState::InFlight;
        Ok(())
    }

    /// Record confirmed transfer completion and device quiescence.
    pub fn mark_transfer_completed(&mut self) -> Result<(), DmaMappingStateError> {
        if self.state != DmaMappingState::InFlight {
            return Err(DmaMappingStateError::InvalidTransition);
        }
        self.state = DmaMappingState::DeviceComplete;
        Ok(())
    }

    /// Record successful post-transfer synchronization for CPU access.
    pub fn mark_cpu_synchronized(&mut self) -> Result<(), DmaMappingStateError> {
        if !self.requires_sync_for_cpu() {
            return Err(DmaMappingStateError::CpuSynchronizationNotRequired);
        }
        if self.state != DmaMappingState::DeviceComplete {
            return Err(DmaMappingStateError::InvalidTransition);
        }
        self.state = DmaMappingState::CpuVisible;
        Ok(())
    }

    /// Whether unmapping is safe under the recorded lifecycle contract.
    ///
    /// Mapped/DeviceReady may be cancelled only if the device was not started.
    /// InFlight is never unmap-safe. Device-write directions require successful
    /// CPU synchronization after confirmed completion.
    pub const fn can_unmap(&self) -> bool {
        match self.state {
            DmaMappingState::Mapped | DmaMappingState::DeviceReady => true,
            DmaMappingState::InFlight => false,
            DmaMappingState::DeviceComplete => !self.requires_sync_for_cpu(),
            DmaMappingState::CpuVisible => true,
        }
    }

    pub fn handle(&self) -> &Handle {
        &self.handle
    }
}

/// An unmap failure preserves the mapping token so the caller can retry.
#[must_use = "the mapping remains active when unmapping fails"]
#[derive(Debug)]
pub struct DmaPlatformUnmapError<'buffer, Error, Handle> {
    error: Error,
    mapping: DmaPlatformMapping<'buffer, Handle>,
}

impl<'buffer, Error, Handle> DmaPlatformUnmapError<'buffer, Error, Handle> {
    pub fn new(error: Error, mapping: DmaPlatformMapping<'buffer, Handle>) -> Self {
        Self { error, mapping }
    }

    pub fn into_parts(self) -> (Error, DmaPlatformMapping<'buffer, Handle>) {
        (self.error, self.mapping)
    }
}

/// Architecture/platform operations required to expose a DMA buffer to a device.
///
/// # Safety
/// Implementations must uphold the complete mapping and coherency contract:
/// `map_for_device` must map exactly the requested physical range for exactly
/// the requested device and satisfy the bus constraints. If it returns `Err`,
/// it must leave no partially-created device mapping or platform resource
/// active. If `DmaPlatformMapping::new` rejects a newly-created mapping, the
/// implementation must recover the handle from `DmaMappingBuildError` and
/// release that resource before returning `Err`.
///
/// `sync_for_device` is required for all transfer directions. It must apply
/// direction-aware cache maintenance and ordering before device access.
/// On success, the implementation must advance the mapping to `DeviceReady`;
/// on failure it must leave the state `Mapped`.
///
/// The driver must call `mark_transfer_started` only after the device start
/// operation succeeds, and `mark_transfer_completed` only after completion
/// and device quiescence are confirmed. A mapping in `InFlight` must never be
/// unmapped.
///
/// `sync_for_cpu` is required only for `FromDevice` and `Bidirectional`. On
/// success, the implementation must advance the mapping to `CpuVisible`; on
/// failure it must preserve `DeviceComplete`. The device must remain quiescent
/// while synchronization is retried.
///
/// `unmap_from_device` must reject a mapping for which `can_unmap()` is false,
/// preserving the live mapping token in its error. Device-write directions
/// require CPU synchronization after completion. Successful unmapping must
/// ensure that the device can no longer access the mapping.
///
/// Implementations are architecture and platform specific; the portable
/// memory core provides no hardware implementation.
pub unsafe trait DmaPlatformOps {
    type Error;
    type MappingHandle;

    /// Create the device-visible mapping for the exact requested range.
    ///
    /// On error, no partial mapping or platform resource may remain active.
    /// If validation by `DmaPlatformMapping::new` fails after a platform
    /// resource has been created, release the recovered handle before returning.
    fn map_for_device<'buffer>(
        &mut self,
        request: DmaMapRequest<'buffer>,
    ) -> Result<DmaPlatformMapping<'buffer, Self::MappingHandle>, Self::Error>;

    /// Perform direction-aware pre-transfer cache maintenance and ordering.
    ///
    /// This operation is required for all directions: make CPU-produced bytes
    /// visible for `ToDevice`; prepare the range against dirty/stale CPU cache
    /// lines for `FromDevice`; and provide both guarantees for `Bidirectional`.
    ///
    /// # Safety
    /// The caller must ensure that the device has not started accessing this
    /// mapping and that the mapping is still active.
    unsafe fn sync_for_device<'buffer>(
        &mut self,
        mapping: &mut DmaPlatformMapping<'buffer, Self::MappingHandle>,
    ) -> Result<(), Self::Error>;

    /// Make device-produced data visible to the CPU after a transfer.
    ///
    /// Required for `FromDevice` and `Bidirectional`; must not be called for
    /// `ToDevice`. Check `mapping.requires_sync_for_cpu()` before calling.
    ///
    /// # Safety
    /// The caller must prove that the device has completed the transfer and
    /// can no longer access the mapped range.
    unsafe fn sync_for_cpu<'buffer>(
        &mut self,
        mapping: &mut DmaPlatformMapping<'buffer, Self::MappingHandle>,
    ) -> Result<(), Self::Error>;

    /// Remove the device-visible mapping while preserving its token on failure.
    ///
    /// # Safety
    /// The caller must prove that the device is quiescent and no in-flight
    /// transaction can access the mapped range.
    unsafe fn unmap_from_device<'buffer>(
        &mut self,
        mapping: DmaPlatformMapping<'buffer, Self::MappingHandle>,
    ) -> Result<(), DmaPlatformUnmapError<'buffer, Self::Error, Self::MappingHandle>>;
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

impl<'view> DmaDeviceBufferView<'view> {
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

    /// Create a platform mapping request without treating a physical address
    /// as a device bus address. The request cannot outlive this buffer borrow.
    pub fn mapping_request<'request>(
        &'request mut self,
        bus_constraints: DmaBusConstraints,
    ) -> DmaMapRequest<'request> {
        DmaMapRequest {
            device_id: self.device_id,
            direction: self.direction,
            physical_start: self.info.physical_start,
            physical_end_exclusive: self.info.end_address_exclusive,
            byte_length: self.info.byte_length,
            bus_constraints,
            _buffer_borrow: PhantomData,
        }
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
            let mut view = device_owned.device_view();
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
    fn mapping_lifecycle_rejects_invalid_transitions_and_inflight_unmap() {
        let mut slots = [BuddyFreeBlockSlot::EMPTY; 4];
        let mut bitmap = [0u64; 1];
        let mut buddy = allocator(0x5_4000, 4, &mut slots, &mut bitmap);
        let allocation = buddy.allocate(0).unwrap().unwrap();
        let cpu_owned =
            DmaBuffer::from_allocation(allocation, DmaAllocationConstraints::new()).unwrap();
        let device_owned =
            cpu_owned.handoff_to_device(DmaDeviceId::new(9), DmaTransferDirection::FromDevice);
        let mut view = device_owned.device_view();
        let request = view.mapping_request(DmaBusConstraints::new());

        // SAFETY: the fake handle represents a synthetic mapping only.
        let mut mapping = unsafe {
            DmaPlatformMapping::new(
                request,
                DmaBusAddress::new(0x9000_0000),
                DmaMappingKind::Iommu,
                99u32,
            )
        }
        .unwrap();

        assert_eq!(mapping.state(), DmaMappingState::Mapped);
        assert!(mapping.can_unmap());

        assert_eq!(
            mapping.mark_transfer_started(),
            Err(DmaMappingStateError::InvalidTransition)
        );
        assert_eq!(
            mapping.mark_transfer_completed(),
            Err(DmaMappingStateError::InvalidTransition)
        );
        assert_eq!(
            mapping.mark_cpu_synchronized(),
            Err(DmaMappingStateError::InvalidTransition)
        );

        mapping.mark_device_ready().unwrap();
        assert_eq!(mapping.state(), DmaMappingState::DeviceReady);
        mapping.mark_transfer_started().unwrap();
        assert_eq!(mapping.state(), DmaMappingState::InFlight);
        assert!(!mapping.can_unmap());
        mapping.mark_transfer_completed().unwrap();
        assert_eq!(mapping.state(), DmaMappingState::DeviceComplete);
        assert!(!mapping.can_unmap());
        mapping.mark_cpu_synchronized().unwrap();
        assert_eq!(mapping.state(), DmaMappingState::CpuVisible);
        assert!(mapping.can_unmap());

        drop(mapping);
        drop(view);
        // SAFETY: the synthetic test has no hardware mapping or device activity.
        let cpu_owned = unsafe { device_owned.complete_from_device() };
        buddy.free(cpu_owned.into_allocation()).unwrap();
        assert_eq!(buddy.allocated_frames(), 0);
    }

    #[test]
    fn to_device_mapping_can_unmap_after_completion_without_cpu_sync() {
        let mut slots = [BuddyFreeBlockSlot::EMPTY; 4];
        let mut bitmap = [0u64; 1];
        let mut buddy = allocator(0x5_C000, 4, &mut slots, &mut bitmap);
        let allocation = buddy.allocate(0).unwrap().unwrap();
        let cpu_owned =
            DmaBuffer::from_allocation(allocation, DmaAllocationConstraints::new()).unwrap();
        let device_owned =
            cpu_owned.handoff_to_device(DmaDeviceId::new(10), DmaTransferDirection::ToDevice);
        let mut view = device_owned.device_view();
        let request = view.mapping_request(DmaBusConstraints::new());

        // SAFETY: the fake handle represents a synthetic mapping only.
        let mut mapping = unsafe {
            DmaPlatformMapping::new(
                request,
                DmaBusAddress::new(0x9100_0000),
                DmaMappingKind::Iommu,
                100u32,
            )
        }
        .unwrap();

        mapping.mark_device_ready().unwrap();
        mapping.mark_transfer_started().unwrap();
        mapping.mark_transfer_completed().unwrap();
        assert_eq!(
            mapping.mark_cpu_synchronized(),
            Err(DmaMappingStateError::CpuSynchronizationNotRequired)
        );
        assert!(mapping.can_unmap());

        drop(mapping);
        drop(view);
        // SAFETY: this synthetic test has no hardware device or active mapping.
        let cpu_owned = unsafe { device_owned.complete_from_device() };
        buddy.free(cpu_owned.into_allocation()).unwrap();
        assert_eq!(buddy.allocated_frames(), 0);
    }

    #[test]
    fn transfer_directions_expose_device_access_and_cpu_sync_requirements() {
        let to_device = DmaTransferDirection::ToDevice;
        assert!(to_device.device_reads_buffer());
        assert!(!to_device.device_writes_buffer());
        assert!(!to_device.requires_sync_for_cpu());

        let from_device = DmaTransferDirection::FromDevice;
        assert!(!from_device.device_reads_buffer());
        assert!(from_device.device_writes_buffer());
        assert!(from_device.requires_sync_for_cpu());

        let bidirectional = DmaTransferDirection::Bidirectional;
        assert!(bidirectional.device_reads_buffer());
        assert!(bidirectional.device_writes_buffer());
        assert!(bidirectional.requires_sync_for_cpu());
    }

    #[test]
    fn bus_constraints_validate_configuration_and_ranges() {
        assert_eq!(
            DmaBusConstraints::new().with_alignment_bytes(0),
            Err(DmaBusConstraintError::InvalidAlignment)
        );
        assert_eq!(
            DmaBusConstraints::new().with_boundary_bytes(3000),
            Err(DmaBusConstraintError::InvalidBoundary)
        );
        assert_eq!(
            DmaBusConstraints::new().with_max_address_exclusive(0),
            Err(DmaBusConstraintError::InvalidAddressLimit)
        );
        assert_eq!(
            DmaBusConstraints::new().with_max_transfer_bytes(0),
            Err(DmaBusConstraintError::InvalidMaximumTransferBytes)
        );

        let constraints = DmaBusConstraints::new()
            .with_alignment_bytes(0x1000)
            .unwrap()
            .with_max_address_exclusive(0x9000)
            .unwrap()
            .with_boundary_bytes(0x4000)
            .unwrap()
            .with_max_transfer_bytes(0x2000)
            .unwrap();

        assert!(constraints.permits(0x4000, 0x5000, 0x1000));
        assert!(!constraints.permits(0x4001, 0x5001, 0x1000));
        assert!(!constraints.permits(0x7000, 0x9000, 0x2000));
        assert!(constraints.permits(0x8000, 0x9000, 0x1000));
        assert!(!constraints.permits(0x9000, 0xA000, 0x1000));
        assert!(!constraints.permits(0x4000, 0x7000, 0x3000));
    }

    #[test]
    fn mapping_request_keeps_physical_and_bus_address_domains_separate() {
        let mut slots = [BuddyFreeBlockSlot::EMPTY; 4];
        let mut bitmap = [0u64; 1];
        let mut buddy = allocator(0x2_0000, 4, &mut slots, &mut bitmap);
        let allocation = buddy.allocate(0).unwrap().unwrap();
        let cpu_owned =
            DmaBuffer::from_allocation(allocation, DmaAllocationConstraints::new()).unwrap();
        let device_owned = cpu_owned.handoff_to_device(
            DmaDeviceId::new(17),
            DmaTransferDirection::FromDevice,
        );
        let mut view = device_owned.device_view();
        let request = view.mapping_request(DmaBusConstraints::new());

        assert_eq!(request.device_id(), DmaDeviceId::new(17));
        assert_eq!(request.direction(), DmaTransferDirection::FromDevice);
        assert_eq!(request.physical_start(), 0x2_0000);
        assert_eq!(request.physical_end_exclusive(), 0x2_1000);
        assert_eq!(request.byte_length(), 0x1000);

        let mut platform = MockDmaPlatform {
            events: [0; 8],
            event_count: 0,
            fail_map: false,
            fail_sync_for_device: false,
            fail_sync_for_cpu: false,
            fail_unmap: false,
            active_mappings: 0,
        };
        let mapping = platform.map_for_device(request).unwrap();
        assert_eq!(mapping.bus_address().value(), 0x8000_0000);
        assert_eq!(mapping.bus_end_address_exclusive(), 0x8000_1000);
        assert_eq!(mapping.kind(), DmaMappingKind::Iommu);
        assert_eq!(*mapping.handle(), 77);

        // SAFETY: this synthetic test has no active hardware transaction.
        unsafe { platform.unmap_from_device(mapping).unwrap() };
        drop(view);
        // SAFETY: this synthetic test has no active hardware device.
        let cpu_owned = unsafe { device_owned.complete_from_device() };
        buddy.free(cpu_owned.into_allocation()).unwrap();
    }

    #[test]
    fn mapping_rejects_bus_overflow_and_returns_platform_handle() {
        let mut slots = [BuddyFreeBlockSlot::EMPTY; 4];
        let mut bitmap = [0u64; 1];
        let mut buddy = allocator(0x3_0000, 4, &mut slots, &mut bitmap);
        let allocation = buddy.allocate(0).unwrap().unwrap();
        let cpu_owned =
            DmaBuffer::from_allocation(allocation, DmaAllocationConstraints::new()).unwrap();
        let device_owned =
            cpu_owned.handoff_to_device(DmaDeviceId::new(2), DmaTransferDirection::ToDevice);
        let mut view = device_owned.device_view();
        let request = view.mapping_request(DmaBusConstraints::new());

        // SAFETY: the fake platform handle represents the synthetic mapping
        // attempt; validation is expected to reject its overflowing bus range.
        let error = unsafe {
            DmaPlatformMapping::new(
                request,
                DmaBusAddress::new(u64::MAX - 0x7ff),
                DmaMappingKind::Iommu,
                123u32,
            )
        }
        .unwrap_err();
        assert_eq!(error.reason(), DmaMappingError::BusAddressOverflow);
        assert_eq!(error.into_handle(), 123);

        drop(view);
        // SAFETY: no hardware is active in this synthetic test.
        let cpu_owned = unsafe { device_owned.complete_from_device() };
        buddy.free(cpu_owned.into_allocation()).unwrap();
    }

    #[test]
    fn mapping_rejects_bus_constraints_and_non_identity_direct_mapping() {
        let mut slots = [BuddyFreeBlockSlot::EMPTY; 4];
        let mut bitmap = [0u64; 1];
        let mut buddy = allocator(0x4_0000, 4, &mut slots, &mut bitmap);
        let allocation = buddy.allocate(0).unwrap().unwrap();
        let cpu_owned =
            DmaBuffer::from_allocation(allocation, DmaAllocationConstraints::new()).unwrap();
        let device_owned =
            cpu_owned.handoff_to_device(DmaDeviceId::new(3), DmaTransferDirection::ToDevice);
        let mut view = device_owned.device_view();

        let aligned_request = view.mapping_request(
            DmaBusConstraints::new()
                .with_alignment_bytes(0x1000)
                .unwrap(),
        );
        // SAFETY: this is a synthetic mapping attempt used to exercise
        // bus-address validation; no hardware mapping is installed.
        let alignment_error = unsafe {
            DmaPlatformMapping::new(
                aligned_request,
                DmaBusAddress::new(0x8000_0001),
                DmaMappingKind::Iommu,
                1u8,
            )
        }
        .unwrap_err();
        assert_eq!(
            alignment_error.reason(),
            DmaMappingError::BusConstraintsNotSatisfied
        );
        assert_eq!(alignment_error.into_handle(), 1);

        let direct_request = view.mapping_request(DmaBusConstraints::new());
        // SAFETY: this synthetic attempt deliberately supplies a non-identity
        // address for a Direct mapping and must be rejected.
        let direct_error = unsafe {
            DmaPlatformMapping::new(
                direct_request,
                DmaBusAddress::new(0x9000_0000),
                DmaMappingKind::Direct,
                2u8,
            )
        }
        .unwrap_err();
        assert_eq!(
            direct_error.reason(),
            DmaMappingError::DirectMappingAddressMismatch
        );
        assert_eq!(direct_error.into_handle(), 2);

        drop(view);
        // SAFETY: no hardware is active in this synthetic test.
        let cpu_owned = unsafe { device_owned.complete_from_device() };
        buddy.free(cpu_owned.into_allocation()).unwrap();
    }

    #[derive(Clone, Copy, Debug, PartialEq, Eq)]
    enum MockPlatformError {
        Failed,
    }

    struct MockDmaPlatform {
        events: [u8; 8],
        event_count: usize,
        fail_map: bool,
        fail_sync_for_device: bool,
        fail_sync_for_cpu: bool,
        fail_unmap: bool,
        active_mappings: usize,
    }

    // SAFETY: the mock maps only a synthetic test range, reports a fixed IOVA,
    // and its synchronization/unmap methods model the required call ordering.
    unsafe impl DmaPlatformOps for MockDmaPlatform {
        type Error = MockPlatformError;
        type MappingHandle = u32;

        fn map_for_device<'buffer>(
            &mut self,
            request: DmaMapRequest<'buffer>,
        ) -> Result<DmaPlatformMapping<'buffer, Self::MappingHandle>, Self::Error> {
            if self.fail_map {
                return Err(MockPlatformError::Failed);
            }

            self.active_mappings += 1;
            // SAFETY: the mock represents a live synthetic IOVA mapping for
            // the exact request and retains it until unmap consumes the token.
            match unsafe {
                DmaPlatformMapping::new(
                    request,
                    DmaBusAddress::new(0x8000_0000),
                    DmaMappingKind::Iommu,
                    77,
                )
            } {
                Ok(mapping) => {
                    self.events[self.event_count] = 1;
                    self.event_count += 1;
                    Ok(mapping)
                }
                Err(error) => {
                    // A real adapter must tear down the platform resource
                    // represented by this handle before reporting map failure.
                    let (_reason, _handle) = error.into_parts();
                    self.active_mappings -= 1;
                    Err(MockPlatformError::Failed)
                }
            }
        }

        unsafe fn sync_for_device<'buffer>(
            &mut self,
            mapping: &mut DmaPlatformMapping<'buffer, Self::MappingHandle>,
        ) -> Result<(), Self::Error> {
            if self.fail_sync_for_device {
                return Err(MockPlatformError::Failed);
            }
            mapping
                .mark_device_ready()
                .map_err(|_| MockPlatformError::Failed)?;
            self.events[self.event_count] = 2;
            self.event_count += 1;
            Ok(())
        }

        unsafe fn sync_for_cpu<'buffer>(
            &mut self,
            mapping: &mut DmaPlatformMapping<'buffer, Self::MappingHandle>,
        ) -> Result<(), Self::Error> {
            if self.fail_sync_for_cpu || !mapping.requires_sync_for_cpu() {
                return Err(MockPlatformError::Failed);
            }
            mapping
                .mark_cpu_synchronized()
                .map_err(|_| MockPlatformError::Failed)?;
            self.events[self.event_count] = 3;
            self.event_count += 1;
            Ok(())
        }

        unsafe fn unmap_from_device<'buffer>(
            &mut self,
            mapping: DmaPlatformMapping<'buffer, Self::MappingHandle>,
        ) -> Result<(), DmaPlatformUnmapError<'buffer, Self::Error, Self::MappingHandle>> {
            self.events[self.event_count] = 4;
            self.event_count += 1;
            if self.fail_unmap || !mapping.can_unmap() {
                Err(DmaPlatformUnmapError::new(MockPlatformError::Failed, mapping))
            } else {
                self.active_mappings -= 1;
                drop(mapping);
                Ok(())
            }
        }
    }

    #[test]
    fn platform_operations_follow_map_sync_complete_unmap_contract() {
        let mut slots = [BuddyFreeBlockSlot::EMPTY; 4];
        let mut bitmap = [0u64; 1];
        let mut buddy = allocator(0x5_0000, 4, &mut slots, &mut bitmap);
        let allocation = buddy.allocate(0).unwrap().unwrap();
        let cpu_owned =
            DmaBuffer::from_allocation(allocation, DmaAllocationConstraints::new()).unwrap();
        let device_owned =
            cpu_owned.handoff_to_device(DmaDeviceId::new(4), DmaTransferDirection::ToDevice);
        let mut view = device_owned.device_view();
        let request = view.mapping_request(
            DmaBusConstraints::new()
                .with_alignment_bytes(0x1000)
                .unwrap()
                .with_max_address_exclusive(0x9000_0000)
                .unwrap(),
        );
        let mut platform = MockDmaPlatform {
            events: [0; 8],
            event_count: 0,
            fail_map: false,
            fail_sync_for_device: false,
            fail_sync_for_cpu: false,
            fail_unmap: false,
            active_mappings: 0,
        };

        let mut mapping = platform.map_for_device(request).unwrap();
        assert_eq!(mapping.bus_address(), DmaBusAddress::new(0x8000_0000));
        assert_eq!(mapping.state(), DmaMappingState::Mapped);
        // SAFETY: the mock device is idle during pre-transfer synchronization.
        unsafe { platform.sync_for_device(&mut mapping).unwrap() };
        assert_eq!(mapping.state(), DmaMappingState::DeviceReady);
        mapping.mark_transfer_started().unwrap();
        assert_eq!(mapping.state(), DmaMappingState::InFlight);
        mapping.mark_transfer_completed().unwrap();
        assert_eq!(mapping.state(), DmaMappingState::DeviceComplete);
        assert!(mapping.can_unmap());
        // ToDevice does not produce device-written buffer contents.
        // SAFETY: the mock transfer completed and the device is quiescent.
        unsafe { platform.unmap_from_device(mapping).unwrap() };

        assert_eq!(&platform.events[..3], &[1, 2, 4]);
        assert_eq!(platform.event_count, 3);
        assert_eq!(platform.active_mappings, 0);

        drop(view);
        // SAFETY: the mock platform completed its synthetic transfer and
        // successfully removed the mock device mapping.
        let cpu_owned = unsafe { device_owned.complete_from_device() };
        buddy.free(cpu_owned.into_allocation()).unwrap();
        assert_eq!(buddy.allocated_frames(), 0);
    }

    #[test]
    fn mock_rejects_cpu_sync_for_to_device_mappings() {
        let mut slots = [BuddyFreeBlockSlot::EMPTY; 4];
        let mut bitmap = [0u64; 1];
        let mut buddy = allocator(0x5_8000, 4, &mut slots, &mut bitmap);
        let allocation = buddy.allocate(0).unwrap().unwrap();
        let cpu_owned =
            DmaBuffer::from_allocation(allocation, DmaAllocationConstraints::new()).unwrap();
        let device_owned =
            cpu_owned.handoff_to_device(DmaDeviceId::new(8), DmaTransferDirection::ToDevice);
        let mut view = device_owned.device_view();
        let request = view.mapping_request(DmaBusConstraints::new());
        let mut platform = MockDmaPlatform {
            events: [0; 8],
            event_count: 0,
            fail_map: false,
            fail_sync_for_device: false,
            fail_sync_for_cpu: false,
            fail_unmap: false,
            active_mappings: 0,
        };

        let mut mapping = platform.map_for_device(request).unwrap();
        assert!(!mapping.requires_sync_for_cpu());
        // SAFETY: the mock device is idle during pre-transfer synchronization.
        unsafe { platform.sync_for_device(&mut mapping).unwrap() };
        mapping.mark_transfer_started().unwrap();
        mapping.mark_transfer_completed().unwrap();
        // SAFETY: the device is quiescent; ToDevice does not require CPU sync.
        assert!(unsafe { platform.sync_for_cpu(&mut mapping) }.is_err());
        assert_eq!(platform.active_mappings, 1);
        assert!(mapping.can_unmap());

        // SAFETY: the mock device is quiescent.
        unsafe { platform.unmap_from_device(mapping).unwrap() };
        drop(view);
        // SAFETY: the mapping is removed and no device can access the buffer.
        let cpu_owned = unsafe { device_owned.complete_from_device() };
        buddy.free(cpu_owned.into_allocation()).unwrap();
        assert_eq!(buddy.allocated_frames(), 0);
    }

    #[test]
    fn failed_unmap_preserves_mapping_for_a_later_retry() {
        let mut slots = [BuddyFreeBlockSlot::EMPTY; 4];
        let mut bitmap = [0u64; 1];
        let mut buddy = allocator(0x6_0000, 4, &mut slots, &mut bitmap);
        let allocation = buddy.allocate(0).unwrap().unwrap();
        let cpu_owned =
            DmaBuffer::from_allocation(allocation, DmaAllocationConstraints::new()).unwrap();
        let device_owned =
            cpu_owned.handoff_to_device(DmaDeviceId::new(5), DmaTransferDirection::ToDevice);
        let mut view = device_owned.device_view();
        let request = view.mapping_request(DmaBusConstraints::new());
        let mut platform = MockDmaPlatform {
            events: [0; 8],
            event_count: 0,
            fail_map: false,
            fail_sync_for_device: false,
            fail_sync_for_cpu: false,
            fail_unmap: true,
            active_mappings: 0,
        };

        let mut mapping = platform.map_for_device(request).unwrap();
        assert!(!mapping.requires_sync_for_cpu());
        // SAFETY: the mock device is idle during pre-transfer synchronization.
        unsafe { platform.sync_for_device(&mut mapping).unwrap() };
        mapping.mark_transfer_started().unwrap();
        mapping.mark_transfer_completed().unwrap();

        // SAFETY: the mock transfer is complete and no device can access it.
        let error = unsafe {
            platform
                .unmap_from_device(mapping)
                .expect_err("failed unmap must return the live mapping token")
        };
        let (reason, mapping) = error.into_parts();
        assert_eq!(reason, MockPlatformError::Failed);
        assert_eq!(mapping.bus_address(), DmaBusAddress::new(0x8000_0000));
        assert_eq!(mapping.state(), DmaMappingState::DeviceComplete);
        assert!(mapping.can_unmap());

        platform.fail_unmap = false;
        // SAFETY: the mock device remains quiescent while the mapping is retried.
        unsafe { platform.unmap_from_device(mapping).unwrap() };
        assert_eq!(platform.event_count, 4);
        assert_eq!(platform.active_mappings, 0);

        drop(view);
        // SAFETY: the mock device is quiescent and the retry successfully
        // removed its synthetic mapping before CPU ownership is restored.
        let cpu_owned = unsafe { device_owned.complete_from_device() };
        buddy.free(cpu_owned.into_allocation()).unwrap();
        assert_eq!(buddy.allocated_frames(), 0);
    }

    #[test]
    fn map_failure_and_constraint_rejection_leave_no_active_mapping() {
        let mut slots = [BuddyFreeBlockSlot::EMPTY; 4];
        let mut bitmap = [0u64; 1];
        let mut buddy = allocator(0x7_0000, 4, &mut slots, &mut bitmap);
        let allocation = buddy.allocate(0).unwrap().unwrap();
        let cpu_owned =
            DmaBuffer::from_allocation(allocation, DmaAllocationConstraints::new()).unwrap();
        let device_owned =
            cpu_owned.handoff_to_device(DmaDeviceId::new(6), DmaTransferDirection::ToDevice);
        let mut view = device_owned.device_view();
        let mut platform = MockDmaPlatform {
            events: [0; 8],
            event_count: 0,
            fail_map: true,
            fail_sync_for_device: false,
            fail_sync_for_cpu: false,
            fail_unmap: false,
            active_mappings: 0,
        };

        let request = view.mapping_request(DmaBusConstraints::new());
        assert!(platform.map_for_device(request).is_err());
        assert_eq!(platform.active_mappings, 0);

        platform.fail_map = false;
        let restrictive_constraints = DmaBusConstraints::new()
            .with_max_address_exclusive(0x7000_0000)
            .unwrap();
        let request = view.mapping_request(restrictive_constraints);
        assert!(platform.map_for_device(request).is_err());
        // The mock created a platform resource before validation, then
        // recovered the handle and released that resource on rejection.
        assert_eq!(platform.active_mappings, 0);

        drop(view);
        // SAFETY: both mapping attempts failed before the device could access
        // the buffer, so returning ownership is safe in this synthetic test.
        let cpu_owned = unsafe { device_owned.complete_from_device() };
        buddy.free(cpu_owned.into_allocation()).unwrap();
        assert_eq!(buddy.allocated_frames(), 0);
    }

    #[test]
    fn synchronization_failures_keep_mapping_live_for_retry() {
        let mut slots = [BuddyFreeBlockSlot::EMPTY; 4];
        let mut bitmap = [0u64; 1];
        let mut buddy = allocator(0x8_0000, 4, &mut slots, &mut bitmap);
        let allocation = buddy.allocate(0).unwrap().unwrap();
        let cpu_owned =
            DmaBuffer::from_allocation(allocation, DmaAllocationConstraints::new()).unwrap();
        let device_owned =
            cpu_owned.handoff_to_device(DmaDeviceId::new(7), DmaTransferDirection::Bidirectional);
        let mut view = device_owned.device_view();
        let request = view.mapping_request(DmaBusConstraints::new());
        let mut platform = MockDmaPlatform {
            events: [0; 8],
            event_count: 0,
            fail_map: false,
            fail_sync_for_device: true,
            fail_sync_for_cpu: false,
            fail_unmap: false,
            active_mappings: 0,
        };

        let mut mapping = platform.map_for_device(request).unwrap();
        // SAFETY: the mock device has not started; a failed pre-transfer sync
        // must leave the mapping in Mapped and the device idle.
        assert!(unsafe { platform.sync_for_device(&mut mapping) }.is_err());
        assert_eq!(mapping.state(), DmaMappingState::Mapped);
        assert_eq!(platform.active_mappings, 1);

        platform.fail_sync_for_device = false;
        // SAFETY: the retry occurs before the mock device starts.
        unsafe { platform.sync_for_device(&mut mapping).unwrap() };
        assert_eq!(mapping.state(), DmaMappingState::DeviceReady);
        assert_eq!(platform.active_mappings, 1);

        mapping.mark_transfer_started().unwrap();
        assert_eq!(mapping.state(), DmaMappingState::InFlight);
        mapping.mark_transfer_completed().unwrap();
        assert_eq!(mapping.state(), DmaMappingState::DeviceComplete);

        platform.fail_sync_for_cpu = true;
        // SAFETY: the mock transfer is complete and the device is quiescent;
        // a failed CPU sync must preserve DeviceComplete for retry.
        assert!(unsafe { platform.sync_for_cpu(&mut mapping) }.is_err());
        assert_eq!(mapping.state(), DmaMappingState::DeviceComplete);
        assert_eq!(platform.active_mappings, 1);

        platform.fail_sync_for_cpu = false;
        // SAFETY: the device remains quiescent while CPU synchronization retries.
        unsafe { platform.sync_for_cpu(&mut mapping).unwrap() };
        assert_eq!(mapping.state(), DmaMappingState::CpuVisible);
        assert!(mapping.can_unmap());
        // SAFETY: the device is quiescent and the mapping is CPU-visible.
        unsafe { platform.unmap_from_device(mapping).unwrap() };
        assert_eq!(platform.active_mappings, 0);

        drop(view);
        // SAFETY: the mock mapping was removed and the device is quiescent.
        let cpu_owned = unsafe { device_owned.complete_from_device() };
        buddy.free(cpu_owned.into_allocation()).unwrap();
        assert_eq!(buddy.allocated_frames(), 0);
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
