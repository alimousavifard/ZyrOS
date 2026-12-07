// SPDX-License-Identifier: MIT OR Apache-2.0
//! Platform-neutral virtual-memory mapping descriptions.
//!
//! This module validates mapping intent only. It does not create page tables,
//! access physical memory, or assume a particular CPU, boot protocol, or ABI.
//! Architecture backends are responsible for validating hardware constraints
//! before applying a mapping.

/// A virtual address in the ZyrOS address model.
///
/// The value is intentionally not checked for canonicality here: that rule
/// depends on the active architecture and paging mode.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub struct VirtualAddress(u64);

impl VirtualAddress {
    pub const fn new(value: u64) -> Self {
        Self(value)
    }

    pub const fn value(self) -> u64 {
        self.0
    }

    pub fn checked_add(self, offset: u64) -> Option<Self> {
        self.0.checked_add(offset).map(Self)
    }
}

/// A physical address in the ZyrOS address model.
///
/// The active platform backend must check whether the address is representable
/// by its hardware and whether the referenced memory is valid for the caller.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub struct PhysicalAddress(u64);

impl PhysicalAddress {
    pub const fn new(value: u64) -> Self {
        Self(value)
    }

    pub const fn value(self) -> u64 {
        self.0
    }

    pub fn checked_add(self, offset: u64) -> Option<Self> {
        self.0.checked_add(offset).map(Self)
    }
}

/// Size of one virtual-memory mapping unit, expressed in bytes.
///
/// Any non-zero power of two is representable. An architecture backend may
/// support only a subset (for example 4 KiB and 2 MiB on a particular target).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct PageSize(u64);

impl PageSize {
    pub fn new(bytes: u64) -> Result<Self, VirtualMemoryError> {
        if bytes != 0 && (bytes & (bytes - 1)) == 0 {
            Ok(Self(bytes))
        } else {
            Err(VirtualMemoryError::InvalidPageSize)
        }
    }

    pub const fn bytes(self) -> u64 {
        self.0
    }

    pub const fn is_aligned(self, address: u64) -> bool {
        address & (self.0 - 1) == 0
    }
}

/// Logical permissions requested for one mapped page.
///
/// These are semantic permissions, not hardware page-table bits. A backend
/// translates them to its architecture's representation and may reject
/// combinations the hardware cannot express. Writable + executable mappings
/// are rejected by the common contract.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct PagePermissions {
    readable: bool,
    writable: bool,
    executable: bool,
}

impl PagePermissions {
    pub fn new(
        readable: bool,
        writable: bool,
        executable: bool,
    ) -> Result<Self, VirtualMemoryError> {
        if !readable && !writable && !executable {
            return Err(VirtualMemoryError::NoPermissions);
        }

        if writable && executable {
            return Err(VirtualMemoryError::WritableExecutable);
        }

        Ok(Self {
            readable,
            writable,
            executable,
        })
    }

    pub const fn is_readable(self) -> bool {
        self.readable
    }

    pub const fn is_writable(self) -> bool {
        self.writable
    }

    pub const fn is_executable(self) -> bool {
        self.executable
    }
}

/// A validated description of one virtual-to-physical page mapping.
///
/// This value is only a request/description; constructing it does not install
/// a mapping or transfer ownership of the physical memory. The caller must
/// keep the backing memory valid and allocated for as long as the mapping is
/// active.
#[must_use = "a page mapping description does not install the mapping"]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct PageMapping {
    virtual_start: VirtualAddress,
    physical_start: PhysicalAddress,
    page_size: PageSize,
    permissions: PagePermissions,
}

impl PageMapping {
    pub fn new(
        virtual_start: VirtualAddress,
        physical_start: PhysicalAddress,
        page_size: PageSize,
        permissions: PagePermissions,
    ) -> Result<Self, VirtualMemoryError> {
        if !page_size.is_aligned(virtual_start.value()) {
            return Err(VirtualMemoryError::MisalignedVirtualAddress);
        }

        if !page_size.is_aligned(physical_start.value()) {
            return Err(VirtualMemoryError::MisalignedPhysicalAddress);
        }

        // Validate the exclusive end addresses. This rejects a range that
        // would wrap around the address model before a backend sees it.
        virtual_start
            .checked_add(page_size.bytes())
            .ok_or(VirtualMemoryError::VirtualAddressOverflow)?;
        physical_start
            .checked_add(page_size.bytes())
            .ok_or(VirtualMemoryError::PhysicalAddressOverflow)?;

        Ok(Self {
            virtual_start,
            physical_start,
            page_size,
            permissions,
        })
    }

    pub const fn virtual_start(self) -> VirtualAddress {
        self.virtual_start
    }

    pub const fn physical_start(self) -> PhysicalAddress {
        self.physical_start
    }

    pub const fn page_size(self) -> PageSize {
        self.page_size
    }

    pub const fn permissions(self) -> PagePermissions {
        self.permissions
    }

    pub fn virtual_end_exclusive(self) -> VirtualAddress {
        // Safe because PageMapping::new checked this addition.
        VirtualAddress(self.virtual_start.value() + self.page_size.bytes())
    }

    /// Translate an address within this description, without consulting
    /// hardware page tables. Returns `None` when the address is outside it.
    pub fn physical_address_at(self, virtual_address: VirtualAddress) -> Option<PhysicalAddress> {
        let offset = virtual_address
            .value()
            .checked_sub(self.virtual_start.value())?;
        if offset >= self.page_size.bytes() {
            return None;
        }

        self.physical_start.checked_add(offset)
    }
}

/// Errors produced while validating a portable virtual-memory description.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum VirtualMemoryError {
    InvalidPageSize,
    NoPermissions,
    WritableExecutable,
    MisalignedVirtualAddress,
    MisalignedPhysicalAddress,
    VirtualAddressOverflow,
    PhysicalAddressOverflow,
}
