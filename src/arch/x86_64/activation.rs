// SPDX-License-Identifier: MIT OR Apache-2.0
//! x86-64 address-space preflight and guarded transition rollback primitives.
//!
//! The preflight captures processor paging state and verifies caller-supplied
//! critical mappings against a detached candidate. That read-only path never
//! writes CR3 or invalidates TLBs. Separate unsafe transition helpers arm a
//! one-shot old-CR3 rollback for the controlled QEMU exception probe.
//!
//! Passing the preflight is necessary but not sufficient for production
//! activation: all runtime mappings, exception-entry dependencies, rollback
//! behavior, and future per-CPU/TLB coordination must be proven independently.

use core::arch::{
    asm,
    x86_64::{__cpuid, __cpuid_count},
};
#[cfg(any(
    feature = "qemu-cr3-rollback-test",
    feature = "qemu-cr3-sustained-test",
    feature = "qemu-cr3-scheduler-test"
))]
use core::sync::atomic::AtomicBool;
use core::sync::atomic::{AtomicU64, AtomicU8, Ordering};

const RFLAGS_INTERRUPT_ENABLE: u64 = 1 << 9;

/// Return whether maskable interrupts are enabled on the current CPU.
///
/// This is a read-only observation of RFLAGS.IF. It does not execute `sti`
/// or `cli`, and it deliberately does not claim that an interrupt controller
/// is configured or that an interrupt handler is installed.
pub fn interrupts_enabled() -> bool {
    let rflags: u64;
    unsafe {
        // PUSHFQ/POP reads the current flags without changing IF. Do not mark
        // this assembly as `nostack`: PUSHFQ temporarily uses the current
        // kernel stack, even though POP restores RSP before returning.
        asm!(
            "pushfq",
            "pop {rflags}",
            rflags = out(reg) rflags,
            options(preserves_flags)
        );
    }

    rflags & RFLAGS_INTERRUPT_ENABLE != 0
}

use crate::memory::{PageMapping, PagePermissions, PageSize, VirtualAddress};

/// Read the current stack pointer without changing the stack or processor state.
///
/// # Safety
/// Must be called at CPL 0 in 64-bit mode.
pub unsafe fn read_current_stack_pointer() -> u64 {
    let value: u64;
    unsafe {
        asm!(
            "mov {value}, rsp",
            value = out(reg) value,
            options(nomem, nostack, preserves_flags)
        );
    }
    value
}

/// Read the current code-segment selector.
///
/// # Safety
/// Must be called at CPL 0 in 64-bit mode.
pub unsafe fn read_current_cs_selector() -> u16 {
    let value: u16;
    unsafe {
        asm!(
            "mov {value:x}, cs",
            value = out(reg) value,
            options(nomem, nostack, preserves_flags)
        );
    }
    value
}

/// Read the current stack-segment selector.
///
/// # Safety
/// Must be called at CPL 0 in 64-bit mode.
pub unsafe fn read_current_ss_selector() -> u16 {
    let value: u16;
    unsafe {
        asm!(
            "mov {value:x}, ss",
            value = out(reg) value,
            options(nomem, nostack, preserves_flags)
        );
    }
    value
}

/// Report whether the processor advertises PCID support.
pub fn pcid_supported() -> bool {
    __cpuid(1).ecx & (1 << 17) != 0
}

/// Report whether the processor advertises INVPCID support.
pub fn invpcid_supported() -> bool {
    let maximum_leaf = __cpuid(0).eax;
    maximum_leaf >= 7 && __cpuid_count(7, 0).ebx & (1 << 10) != 0
}

use super::borrowed_frame::{BorrowedPhysicalFrame, BorrowedPhysicalFrameError};
use super::paging_build::{DetachedPageTable, DetachedPageTranslation, PageTableBuildError};
use super::paging_inspect::{HardwarePagePermissions, PageTableInspectError, PageTableInspector};

const PAGE_BYTES: u64 = 4096;
const EFER_MSR: u32 = 0xc000_0080;

const CR0_PROTECTED_MODE: u64 = 1 << 0;
const CR0_WRITE_PROTECT: u64 = 1 << 16;
const CR0_PAGING: u64 = 1 << 31;

const CR4_PAE: u64 = 1 << 5;
const CR4_GLOBAL_PAGES: u64 = 1 << 7;
const CR4_LA57: u64 = 1 << 12;
const CR4_PCIDE: u64 = 1 << 17;
const CR4_SMEP: u64 = 1 << 20;
const CR4_SMAP: u64 = 1 << 21;

const EFER_LONG_MODE_ACTIVE: u64 = 1 << 10;
const EFER_NO_EXECUTE_ENABLE: u64 = 1 << 11;

/// Roles of virtual mappings that must survive a future address-space switch.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum CriticalMappingRole {
    KernelCode,
    KernelBootRequests,
    KernelReadOnlyData,
    KernelWritableData,
    KernelStack,
    InterruptDescriptorTable,
    GlobalDescriptorTable,
    TaskStateSegment,
    ActivePageTable,
    BootDirectMap,
}

impl CriticalMappingRole {
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::KernelCode => "kernel code",
            Self::KernelBootRequests => "kernel boot requests",
            Self::KernelReadOnlyData => "kernel read-only data",
            Self::KernelWritableData => "kernel writable data",
            Self::KernelStack => "current kernel stack",
            Self::InterruptDescriptorTable => "interrupt descriptor table",
            Self::GlobalDescriptorTable => "global descriptor table",
            Self::TaskStateSegment => "task state segment",
            Self::ActivePageTable => "active page-table frame",
            Self::BootDirectMap => "boot direct-map page-table access",
        }
    }
}

/// One required virtual page to reproduce and compare between address spaces.
///
/// Multiple entries may use the same role. The builder deduplicates entries
/// that refer to the same virtual page and rejects incompatible role policies.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct CriticalMapping {
    role: CriticalMappingRole,
    virtual_address: VirtualAddress,
}

impl CriticalMapping {
    pub const fn new(role: CriticalMappingRole, virtual_address: VirtualAddress) -> Self {
        Self {
            role,
            virtual_address,
        }
    }

    pub const fn role(self) -> CriticalMappingRole {
        self.role
    }

    pub const fn virtual_address(self) -> VirtualAddress {
        self.virtual_address
    }
}

/// A snapshot of the active processor paging state.
///
/// This is observational data only. Capturing it never changes a control
/// register or the active address space.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct PagingCpuState {
    cr0: u64,
    cr3: u64,
    cr4: u64,
    efer: u64,
    active_root_physical_address: u64,
    paging_levels: u8,
    physical_address_bits: u8,
}

impl PagingCpuState {
    /// Read CR0, CR3, CR4, and EFER on the current processor.
    ///
    /// # Safety
    /// The caller must execute at a privilege level that permits reading
    /// control registers and EFER. In the current kernel this means CPL 0.
    pub unsafe fn capture() -> Self {
        let cr0: u64;
        let cr3: u64;
        let cr4: u64;

        unsafe {
            asm!(
                "mov {value}, cr0",
                value = out(reg) cr0,
                options(nomem, nostack, preserves_flags)
            );
            asm!(
                "mov {value}, cr3",
                value = out(reg) cr3,
                options(nomem, nostack, preserves_flags)
            );
            asm!(
                "mov {value}, cr4",
                value = out(reg) cr4,
                options(nomem, nostack, preserves_flags)
            );
        }

        let efer_low: u32;
        let efer_high: u32;
        unsafe {
            asm!(
                "rdmsr",
                in("ecx") EFER_MSR,
                out("eax") efer_low,
                out("edx") efer_high,
                options(nomem, nostack, preserves_flags)
            );
        }
        let efer = ((efer_high as u64) << 32) | efer_low as u64;

        let maximum_extended_leaf = __cpuid(0x8000_0000).eax;
        let physical_address_bits = if maximum_extended_leaf >= 0x8000_0008 {
            (__cpuid(0x8000_0008).eax & 0xff) as u8
        } else {
            // The x86-64 architectural baseline.
            36
        };

        let physical_address_mask = if (32..=52).contains(&physical_address_bits) {
            ((1u64 << physical_address_bits) - 1) & !(PAGE_BYTES - 1)
        } else {
            0
        };
        let active_root_physical_address = cr3 & physical_address_mask;
        let paging_levels = if cr4 & CR4_LA57 != 0 { 5 } else { 4 };

        Self {
            cr0,
            cr3,
            cr4,
            efer,
            active_root_physical_address,
            paging_levels,
            physical_address_bits,
        }
    }

    /// Check that the captured processor state is suitable for a future
    /// controlled paging-root transition.
    pub fn validate(&self) -> Result<(), ActivationError> {
        if self.cr0 & CR0_PROTECTED_MODE == 0 {
            return Err(ActivationError::ProtectedModeDisabled);
        }
        if self.cr0 & CR0_PAGING == 0 {
            return Err(ActivationError::PagingDisabled);
        }
        if self.cr0 & CR0_WRITE_PROTECT == 0 {
            return Err(ActivationError::WriteProtectDisabled);
        }
        if self.cr4 & CR4_PAE == 0 {
            return Err(ActivationError::PaeDisabled);
        }
        if self.efer & EFER_LONG_MODE_ACTIVE == 0 {
            return Err(ActivationError::LongModeInactive);
        }
        if self.efer & EFER_NO_EXECUTE_ENABLE == 0 {
            return Err(ActivationError::NoExecuteDisabled);
        }
        if !(32..=52).contains(&self.physical_address_bits) {
            return Err(ActivationError::UnsupportedPhysicalAddressWidth);
        }
        if self.active_root_physical_address == 0
            || self.active_root_physical_address % PAGE_BYTES != 0
        {
            return Err(ActivationError::InvalidActiveRoot);
        }

        Ok(())
    }

    pub const fn raw_cr0(self) -> u64 {
        self.cr0
    }

    pub const fn raw_cr3(self) -> u64 {
        self.cr3
    }

    pub const fn raw_cr4(self) -> u64 {
        self.cr4
    }

    pub const fn raw_efer(self) -> u64 {
        self.efer
    }

    pub const fn active_root_physical_address(self) -> u64 {
        self.active_root_physical_address
    }

    pub const fn paging_levels(self) -> u8 {
        self.paging_levels
    }

    pub const fn physical_address_bits(self) -> u8 {
        self.physical_address_bits
    }

    pub const fn write_protect_enabled(self) -> bool {
        self.cr0 & CR0_WRITE_PROTECT != 0
    }

    pub const fn nx_enabled(self) -> bool {
        self.efer & EFER_NO_EXECUTE_ENABLE != 0
    }

    pub const fn pcid_enabled(self) -> bool {
        self.cr4 & CR4_PCIDE != 0
    }

    pub const fn global_pages_enabled(self) -> bool {
        self.cr4 & CR4_GLOBAL_PAGES != 0
    }

    pub const fn smep_enabled(self) -> bool {
        self.cr4 & CR4_SMEP != 0
    }

    pub const fn smap_enabled(self) -> bool {
        self.cr4 & CR4_SMAP != 0
    }
}

/// Failure reasons from auditing the currently loaded 64-bit kernel code
/// descriptor in the active GDT.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum CodeSegmentAuditError {
    NullSelector,
    LdtSelector,
    NonzeroPrivilegeLevel,
    DescriptorOutsideGdt,
    AddressOverflow,
    DescriptorNotMapped,
    NotPresent,
    NotCodeSegment,
    WrongPrivilege,
    NotLongModeCode,
}

impl CodeSegmentAuditError {
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::NullSelector => "current CS selector is null",
            Self::LdtSelector => "current CS selector refers to an LDT",
            Self::NonzeroPrivilegeLevel => "current CS selector is not ring 0",
            Self::DescriptorOutsideGdt => "current CS descriptor lies outside the active GDT limit",
            Self::AddressOverflow => "current CS descriptor address overflows",
            Self::DescriptorNotMapped => {
                "current CS descriptor is not mapped in the active address space"
            }
            Self::NotPresent => "current CS descriptor is not present",
            Self::NotCodeSegment => "current CS descriptor is not a code segment",
            Self::WrongPrivilege => "current CS descriptor is not a DPL-0 segment",
            Self::NotLongModeCode => "current CS descriptor is not a 64-bit code segment",
        }
    }
}

/// Audit the code descriptor that IDT exception gates will use.
///
/// # Safety
/// `gdtr` must describe a readable GDT in the current address space. The
/// caller must retain the active address space while this read is performed.
pub unsafe fn audit_kernel_code_segment_descriptor(
    active: &PageTableInspector<'_>,
    gdtr: DescriptorTableRegister,
    selector: u16,
) -> Result<(), CodeSegmentAuditError> {
    if selector == 0 {
        return Err(CodeSegmentAuditError::NullSelector);
    }
    if selector & 0x04 != 0 {
        return Err(CodeSegmentAuditError::LdtSelector);
    }
    if selector & 0x03 != 0 {
        return Err(CodeSegmentAuditError::NonzeroPrivilegeLevel);
    }

    let descriptor_offset = (selector & !0x07) as u64;
    let descriptor_end = descriptor_offset
        .checked_add(7)
        .ok_or(CodeSegmentAuditError::AddressOverflow)?;
    if descriptor_end > gdtr.limit() as u64 {
        return Err(CodeSegmentAuditError::DescriptorOutsideGdt);
    }
    let descriptor_address = gdtr
        .base()
        .checked_add(descriptor_offset)
        .ok_or(CodeSegmentAuditError::AddressOverflow)?;
    let descriptor_last = descriptor_address
        .checked_add(7)
        .ok_or(CodeSegmentAuditError::AddressOverflow)?;
    let first_mapping = active
        .translate(VirtualAddress::new(descriptor_address))
        .map_err(|_| CodeSegmentAuditError::DescriptorNotMapped)?
        .ok_or(CodeSegmentAuditError::DescriptorNotMapped)?;
    let last_mapping = active
        .translate(VirtualAddress::new(descriptor_last))
        .map_err(|_| CodeSegmentAuditError::DescriptorNotMapped)?
        .ok_or(CodeSegmentAuditError::DescriptorNotMapped)?;
    if first_mapping.permissions().is_user_accessible()
        || last_mapping.permissions().is_user_accessible()
    {
        return Err(CodeSegmentAuditError::DescriptorNotMapped);
    }
    // SAFETY: the active page-table inspector proved that both ends of this
    // eight-byte descriptor are mapped in the current address space.
    // read_unaligned is required because GDTR.base need not be 8-byte aligned.
    let descriptor = unsafe { core::ptr::read_unaligned(descriptor_address as *const u64) };

    if descriptor & (1 << 47) == 0 {
        return Err(CodeSegmentAuditError::NotPresent);
    }
    if descriptor & (1 << 44) == 0 || descriptor & (1 << 43) == 0 {
        return Err(CodeSegmentAuditError::NotCodeSegment);
    }
    if descriptor & (0x03 << 45) != 0 {
        return Err(CodeSegmentAuditError::WrongPrivilege);
    }
    let long_mode = descriptor & (1 << 53) != 0;
    let default_size = descriptor & (1 << 54) != 0;
    if !long_mode || default_size {
        return Err(CodeSegmentAuditError::NotLongModeCode);
    }

    Ok(())
}

/// Current descriptor-table register values captured with SIDT or SGDT.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct DescriptorTableRegister {
    base: u64,
    limit: u16,
}

impl DescriptorTableRegister {
    pub const fn base(self) -> u64 {
        self.base
    }

    pub const fn limit(self) -> u16 {
        self.limit
    }

    pub fn end_inclusive(self) -> Option<u64> {
        self.base.checked_add(self.limit as u64)
    }
}

/// Linear address range of the currently loaded 64-bit Task State Segment.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct TaskStateSegment {
    base: u64,
    /// Bytes that must remain backed because the active TSS and any reachable
    /// I/O-permission bitmap may still be consulted by the processor.
    length: u64,
    /// Inclusive, granularity-adjusted limit from the 64-bit GDT descriptor.
    descriptor_limit: u64,
    /// Offset of the I/O-permission bitmap in the TSS; 0xffff commonly means
    /// that no bitmap is present when it exceeds the descriptor limit.
    iomap_base: u16,
}

impl TaskStateSegment {
    pub const fn base(self) -> u64 {
        self.base
    }

    pub const fn length(self) -> u64 {
        self.length
    }

    pub const fn descriptor_limit(self) -> u64 {
        self.descriptor_limit
    }

    pub const fn iomap_base(self) -> u16 {
        self.iomap_base
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum TaskStateSegmentError {
    LocalDescriptorTableSelector,
    UnexpectedNullTaskRegister,
    SelectorOutsideGdt,
    AddressOverflow,
    InvalidDescriptor,
    NotPresent,
    InvalidLimit,
    InvalidIoMapOffset,
    DescriptorUnmapped,
    DescriptorUserAccessible,
}

impl TaskStateSegmentError {
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::LocalDescriptorTableSelector => {
                "TR references an LDT selector; reclaim is deferred"
            }
            Self::UnexpectedNullTaskRegister => {
                "Limine base revision 5+ requires a loaded TR selector"
            }
            Self::SelectorOutsideGdt => "TR selector is outside the active GDT limit",
            Self::AddressOverflow => "TSS descriptor address or range overflows",
            Self::InvalidDescriptor => "TR does not reference a valid 64-bit TSS descriptor",
            Self::NotPresent => "active TSS descriptor is not present",
            Self::InvalidLimit => "active TSS descriptor has an invalid effective limit",
            Self::InvalidIoMapOffset => {
                "active TSS I/O-map offset overlaps the fixed TSS structure"
            }
            Self::DescriptorUnmapped => {
                "active TSS descriptor or I/O-map field is not mapped by the current address space"
            }
            Self::DescriptorUserAccessible => {
                "active TSS descriptor or I/O-map field is accessible from user mode"
            }
        }
    }
}

/// Return the selector currently held in TR without modifying the task register.
///
/// # Safety
/// The caller must execute at CPL 0, or at a privilege level where STR is
/// permitted by the active processor configuration.
pub unsafe fn read_current_tr_selector() -> u16 {
    let selector: u16;
    unsafe {
        asm!(
            "str {selector:x}",
            selector = out(reg) selector,
            options(nomem, nostack, preserves_flags)
        );
    }
    selector
}

/// Read the active LDTR selector. A non-zero LDT is not reclaimed in this
/// milestone; the caller must fail closed until its descriptor and backing
/// memory are explicitly inventoried.
pub unsafe fn read_current_ldtr_selector() -> u16 {
    let selector: u16;
    unsafe {
        asm!(
            "sldt {selector:x}",
            selector = out(reg) selector,
            options(nomem, nostack, preserves_flags)
        );
    }
    selector
}

/// Inspect the task-register state delivered directly by Limine. Limine base
/// revision 5+ guarantees that the entry TR cache has base=0 and limit=0, so
/// this entry-only helper deliberately does not dereference a GDT TSS slot.
/// Use `inspect_active_task_state_segment` after the kernel installs its own TSS.
///
/// # Safety
/// The caller must execute at CPL 0 while the active GDT remains mapped/stable.
pub unsafe fn inspect_current_task_state_segment(
    inspector: &PageTableInspector<'_>,
    gdtr: DescriptorTableRegister,
    limine_base_revision: u64,
) -> Result<Option<TaskStateSegment>, TaskStateSegmentError> {
    let selector = unsafe { read_current_tr_selector() };
    if limine_no_tss_state(limine_base_revision, selector)? {
        super::serial::write_str(
            "[TSS] Limine base revision 5+ entry state has no active TSS; no GDT slot is dereferenced.\r\n",
        );
        return Ok(None);
    }
    unsafe { inspect_task_state_segment_at_selector(inspector, gdtr, selector) }
}

/// Inspect the currently loaded kernel-owned TSS, regardless of the bootloader
/// entry contract. This is used after ZyrOS has copied the bootloader GDT,
/// appended its own TSS descriptor, and executed LTR.
///
/// # Safety
/// The caller must execute at CPL 0 while the active GDT and TSS remain mapped
/// and stable. The descriptor and TSS are read only; processor state is not
/// modified.
pub unsafe fn inspect_active_task_state_segment(
    inspector: &PageTableInspector<'_>,
    gdtr: DescriptorTableRegister,
) -> Result<Option<TaskStateSegment>, TaskStateSegmentError> {
    let selector = unsafe { read_current_tr_selector() };
    unsafe { inspect_task_state_segment_at_selector(inspector, gdtr, selector) }
}

unsafe fn inspect_task_state_segment_at_selector(
    inspector: &PageTableInspector<'_>,
    gdtr: DescriptorTableRegister,
    selector: u16,
) -> Result<Option<TaskStateSegment>, TaskStateSegmentError> {
    if selector == 0 {
        return Ok(None);
    }
    if selector & 0x4 != 0 {
        return Err(TaskStateSegmentError::LocalDescriptorTableSelector);
    }

    let descriptor_offset = (selector & !0x7) as u64;
    let descriptor_end = descriptor_offset
        .checked_add(16)
        .ok_or(TaskStateSegmentError::AddressOverflow)?;
    if descriptor_end > gdtr.limit() as u64 + 1 {
        return Err(TaskStateSegmentError::SelectorOutsideGdt);
    }

    let descriptor_address = gdtr
        .base()
        .checked_add(descriptor_offset)
        .ok_or(TaskStateSegmentError::AddressOverflow)?;
    let upper_address = descriptor_address
        .checked_add(8)
        .ok_or(TaskStateSegmentError::AddressOverflow)?;
    for address in [descriptor_address, upper_address] {
        let translation = inspector
            .translate(VirtualAddress::new(address))
            .map_err(|_| TaskStateSegmentError::DescriptorUnmapped)?
            .ok_or(TaskStateSegmentError::DescriptorUnmapped)?;
        if translation.permissions().is_user_accessible() {
            return Err(TaskStateSegmentError::DescriptorUserAccessible);
        }
    }
    // SAFETY: both descriptor words were proven mapped in the active root.
    let low = unsafe { (descriptor_address as *const u64).read_unaligned() };
    let high = unsafe { (upper_address as *const u64).read_unaligned() };
    let mut tss = decode_task_state_segment_descriptor(low, high)?;

    // The long-mode TSS has a fixed 104-byte structure. The I/O-map base is
    // the final u16 field at offset 102. Validate every page containing that
    // field before reading it through the current linear mapping.
    let iomap_field_address = tss
        .base
        .checked_add(TSS_IOMAP_BASE_OFFSET)
        .ok_or(TaskStateSegmentError::AddressOverflow)?;
    let iomap_field_end = iomap_field_address
        .checked_add(core::mem::size_of::<u16>() as u64)
        .ok_or(TaskStateSegmentError::AddressOverflow)?;
    let first_field_page = iomap_field_address & !(PAGE_BYTES - 1);
    let last_field_page = (iomap_field_end - 1) & !(PAGE_BYTES - 1);
    let mut field_page = first_field_page;
    loop {
        let translation = inspector
            .translate(VirtualAddress::new(field_page))
            .map_err(|_| TaskStateSegmentError::DescriptorUnmapped)?
            .ok_or(TaskStateSegmentError::DescriptorUnmapped)?;
        if translation.permissions().is_user_accessible() {
            return Err(TaskStateSegmentError::DescriptorUserAccessible);
        }
        if field_page == last_field_page {
            break;
        }
        field_page = field_page
            .checked_add(PAGE_BYTES)
            .ok_or(TaskStateSegmentError::AddressOverflow)?;
    }

    // SAFETY: the I/O-map-base field was proven mapped above.
    let iomap_base = unsafe { (iomap_field_address as *const u16).read_unaligned() };
    if (iomap_base as u64) < TSS_FIXED_BYTES {
        return Err(TaskStateSegmentError::InvalidIoMapOffset);
    }

    let required_length = required_tss_backing_length(tss.descriptor_limit, iomap_base)?;
    tss.length = required_length;
    tss.iomap_base = iomap_base;
    tss.base
        .checked_add(tss.length)
        .ok_or(TaskStateSegmentError::AddressOverflow)?;

    Ok(Some(tss))
}

const TSS_FIXED_BYTES: u64 = 104;
const TSS_IOMAP_BASE_OFFSET: u64 = 102;
/// 65,536 ports / 8 bits per byte, plus a conservative 8-byte guard word.
const TSS_MAX_IO_BITMAP_BYTES: u64 = 8_200;

fn required_tss_backing_length(
    descriptor_limit: u64,
    iomap_base: u16,
) -> Result<u64, TaskStateSegmentError> {
    if (iomap_base as u64) < TSS_FIXED_BYTES {
        return Err(TaskStateSegmentError::InvalidIoMapOffset);
    }
    let descriptor_length = descriptor_limit
        .checked_add(1)
        .ok_or(TaskStateSegmentError::AddressOverflow)?;
    if descriptor_length < TSS_FIXED_BYTES {
        return Err(TaskStateSegmentError::InvalidLimit);
    }
    if (iomap_base as u64) > descriptor_limit {
        return Ok(TSS_FIXED_BYTES);
    }
    let iomap_end = (iomap_base as u64)
        .checked_add(TSS_MAX_IO_BITMAP_BYTES)
        .ok_or(TaskStateSegmentError::AddressOverflow)?;
    Ok(core::cmp::min(descriptor_length, iomap_end))
}

/// Limine base revision 5 and newer guarantee that no TSS is present at entry.
const fn limine_base_revision_has_no_tss(loaded_base_revision: u64) -> bool {
    loaded_base_revision >= 5
}

fn limine_no_tss_state(
    loaded_base_revision: u64,
    tr_selector: u16,
) -> Result<bool, TaskStateSegmentError> {
    if !limine_base_revision_has_no_tss(loaded_base_revision) {
        return Ok(false);
    }
    if tr_selector == 0 {
        return Err(TaskStateSegmentError::UnexpectedNullTaskRegister);
    }
    Ok(true)
}

fn decode_task_state_segment_descriptor(
    low: u64,
    high: u64,
) -> Result<TaskStateSegment, TaskStateSegmentError> {
    let system_descriptor = (low >> 44) & 1 == 0;
    let descriptor_type = ((low >> 40) & 0x0f) as u8;
    let present = (low >> 47) & 1 != 0;
    let reserved_descriptor_bits = (low >> 53) & 0x3;
    if !system_descriptor
        || (descriptor_type != 0x9 && descriptor_type != 0xb)
        || reserved_descriptor_bits != 0
        || high >> 32 != 0
    {
        return Err(TaskStateSegmentError::InvalidDescriptor);
    }
    if !present {
        return Err(TaskStateSegmentError::NotPresent);
    }

    let raw_limit = (low & 0xffff) | (((low >> 48) & 0x0f) << 16);
    let granularity_4k = (low >> 55) & 1 != 0;
    // The G bit has the same 4-KiB granularity meaning as in segment
    // descriptors. It is not itself an invalid TSS descriptor flag.
    let effective_limit = if granularity_4k {
        raw_limit
            .checked_shl(12)
            .and_then(|limit| limit.checked_add(0xfff))
            .ok_or(TaskStateSegmentError::AddressOverflow)?
    } else {
        raw_limit
    };
    let descriptor_length = effective_limit
        .checked_add(1)
        .ok_or(TaskStateSegmentError::AddressOverflow)?;
    if descriptor_length < TSS_FIXED_BYTES {
        return Err(TaskStateSegmentError::InvalidLimit);
    }

    let base = ((low >> 16) & 0xffff)
        | (((low >> 32) & 0xff) << 16)
        | (((low >> 56) & 0xff) << 24)
        | ((high & 0xffff_ffff) << 32);
    if base == 0 {
        return Err(TaskStateSegmentError::InvalidDescriptor);
    }
    if base.checked_add(descriptor_length).is_none() {
        return Err(TaskStateSegmentError::AddressOverflow);
    }

    Ok(TaskStateSegment {
        base,
        length: descriptor_length,
        descriptor_limit: effective_limit,
        iomap_base: 0,
    })
}

/// Pure descriptor-decoding tests, independent of whether the bootloader has
/// loaded TR on the current QEMU or hardware platform.
pub fn test_task_state_segment_descriptor_contract() -> bool {
    // Limine base revision 5+ defines the active TR cache as base=0,
    // limit=0, with no TSS present. Do not infer a TSS from its GDT slot.
    if !limine_base_revision_has_no_tss(5)
        || !limine_base_revision_has_no_tss(6)
        || limine_base_revision_has_no_tss(4)
        || limine_no_tss_state(5, 0x38) != Ok(true)
        || limine_no_tss_state(6, 0x38) != Ok(true)
        || limine_no_tss_state(4, 0x38) != Ok(false)
        || limine_no_tss_state(5, 0) != Err(TaskStateSegmentError::UnexpectedNullTaskRegister)
    {
        return false;
    }

    let base = 0xffff_8000_1234_5678u64;
    let limit = 103u64;
    let low = (limit & 0xffff)
        | ((base & 0xffff) << 16)
        | (((base >> 16) & 0xff) << 32)
        | (0xbu64 << 40)
        | (1u64 << 47)
        | (((limit >> 16) & 0x0f) << 48)
        | (((base >> 24) & 0xff) << 56);
    let high = (base >> 32) & 0xffff_ffff;

    let decoded = match decode_task_state_segment_descriptor(low, high) {
        Ok(tss) => tss,
        Err(_) => return false,
    };
    if decoded.base() != base
        || decoded.length() != TSS_FIXED_BYTES
        || decoded.descriptor_limit() != 103
    {
        return false;
    }

    // G=1 scales the 20-bit limit in 4-KiB units; it is not an invalid flag.
    let granular = match decode_task_state_segment_descriptor(low | (1u64 << 55), high) {
        Ok(tss) => tss,
        Err(_) => return false,
    };
    if granular.descriptor_limit() != 0x67fff || granular.length() != 0x68000 {
        return false;
    }

    // A zero raw limit with G=1 still describes one 4-KiB page.
    let minimum_granular_low = (low & !0xffff) | (1u64 << 55);
    let minimum_granular = match decode_task_state_segment_descriptor(minimum_granular_low, high) {
        Ok(tss) => tss,
        Err(_) => return false,
    };
    if minimum_granular.descriptor_limit() != 0xfff || minimum_granular.length() != PAGE_BYTES {
        return false;
    }

    let short_low = (low & !0xffff) | 102;
    if decode_task_state_segment_descriptor(short_low, high)
        != Err(TaskStateSegmentError::InvalidLimit)
    {
        return false;
    }
    if decode_task_state_segment_descriptor(low & !(1u64 << 47), high)
        != Err(TaskStateSegmentError::NotPresent)
    {
        return false;
    }
    if decode_task_state_segment_descriptor(low | (1u64 << 53), high)
        != Err(TaskStateSegmentError::InvalidDescriptor)
    {
        return false;
    }
    if decode_task_state_segment_descriptor(low & !(0x0fu64 << 40), high)
        != Err(TaskStateSegmentError::InvalidDescriptor)
    {
        return false;
    }
    if decode_task_state_segment_descriptor(low, high | (1u64 << 40))
        != Err(TaskStateSegmentError::InvalidDescriptor)
    {
        return false;
    }

    // The descriptor limit bounds the optional I/O bitmap. Only bytes the
    // processor can actually consult need to remain reserved.
    if required_tss_backing_length(103, 104) != Ok(104)
        || required_tss_backing_length(0x67fff, 104) != Ok(8_304)
        || required_tss_backing_length(103, u16::MAX) != Ok(104)
        || required_tss_backing_length(0x1ffff, u16::MAX) != Ok(73_735)
        || required_tss_backing_length(103, 103) != Err(TaskStateSegmentError::InvalidIoMapOffset)
    {
        return false;
    }

    true
}

#[repr(C, packed)]
struct DescriptorTablePointer {
    limit: u16,
    base: u64,
}

/// Read the current IDTR without modifying it.
///
/// # Safety
/// The caller must execute in the kernel environment where descriptor-table
/// state is stable for the duration of the read.
pub unsafe fn read_current_idtr() -> DescriptorTableRegister {
    let mut pointer = DescriptorTablePointer { limit: 0, base: 0 };
    unsafe {
        asm!(
            "sidt [{address}]",
            address = in(reg) &mut pointer,
            options(nostack, preserves_flags)
        );
    }

    let limit = unsafe { core::ptr::addr_of!(pointer.limit).read_unaligned() };
    let base = unsafe { core::ptr::addr_of!(pointer.base).read_unaligned() };
    DescriptorTableRegister { base, limit }
}

/// Read the current GDTR without modifying it.
///
/// # Safety
/// The caller must execute in the kernel environment where descriptor-table
/// state is stable for the duration of the read.
pub unsafe fn read_current_gdtr() -> DescriptorTableRegister {
    let mut pointer = DescriptorTablePointer { limit: 0, base: 0 };
    unsafe {
        asm!(
            "sgdt [{address}]",
            address = in(reg) &mut pointer,
            options(nostack, preserves_flags)
        );
    }

    let limit = unsafe { core::ptr::addr_of!(pointer.limit).read_unaligned() };
    let base = unsafe { core::ptr::addr_of!(pointer.base).read_unaligned() };
    DescriptorTableRegister { base, limit }
}

/// Errors returned by the read-only activation preflight.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ActivationError {
    ProtectedModeDisabled,
    PagingDisabled,
    WriteProtectDisabled,
    PaeDisabled,
    LongModeInactive,
    NoExecuteDisabled,
    UnsupportedPhysicalAddressWidth,
    InvalidActiveRoot,
    ActiveInspectorMismatch,
    CandidateRootInvalid,
    CandidateRootIsActive,
    PagingLevelMismatch,
    PhysicalAddressWidthMismatch,
    NoCriticalMappings,
    ActiveMappingMissing(CriticalMappingRole),
    CandidateMappingMissing(CriticalMappingRole),
    PhysicalTargetMismatch(CriticalMappingRole),
    UnsafeActivePermissions(CriticalMappingRole),
    UnsafeCandidatePermissions(CriticalMappingRole),
    ActivePageTable(PageTableInspectError),
    CandidatePageTable(PageTableBuildError),
}

impl ActivationError {
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::ProtectedModeDisabled => "processor protected mode is disabled",
            Self::PagingDisabled => "processor paging is disabled",
            Self::WriteProtectDisabled => "supervisor write-protect is disabled",
            Self::PaeDisabled => "physical-address extension is disabled",
            Self::LongModeInactive => "64-bit long mode is not active",
            Self::NoExecuteDisabled => "execute-disable support is not enabled in EFER",
            Self::UnsupportedPhysicalAddressWidth => "CPU physical-address width is unsupported",
            Self::InvalidActiveRoot => "active CR3 does not contain a valid page-table root",
            Self::ActiveInspectorMismatch => {
                "captured CPU paging state differs from the active page-table inspector"
            }
            Self::CandidateRootInvalid => {
                "candidate page-table root is zero, misaligned, or out of range"
            }
            Self::CandidateRootIsActive => {
                "candidate page-table root is already the active CR3 root"
            }
            Self::PagingLevelMismatch => "candidate paging depth differs from the active CPU mode",
            Self::PhysicalAddressWidthMismatch => {
                "candidate physical-address width differs from the CPU"
            }
            Self::NoCriticalMappings => {
                "activation preflight requires at least one critical mapping"
            }
            Self::ActiveMappingMissing(role) => match role {
                CriticalMappingRole::KernelCode => "active kernel code mapping is missing",
                CriticalMappingRole::KernelBootRequests => {
                    "active kernel boot-request mapping is missing"
                }
                CriticalMappingRole::KernelReadOnlyData => {
                    "active kernel read-only data mapping is missing"
                }
                CriticalMappingRole::KernelWritableData => {
                    "active kernel writable data mapping is missing"
                }
                CriticalMappingRole::KernelStack => "active kernel stack mapping is missing",
                CriticalMappingRole::InterruptDescriptorTable => "active IDT mapping is missing",
                CriticalMappingRole::GlobalDescriptorTable => "active GDT mapping is missing",
                CriticalMappingRole::TaskStateSegment => "active TSS mapping is missing",
                CriticalMappingRole::ActivePageTable => {
                    "active page-table frame mapping is missing"
                }
                CriticalMappingRole::BootDirectMap => "active HHDM mapping is missing",
            },
            Self::CandidateMappingMissing(role) => match role {
                CriticalMappingRole::KernelCode => "candidate kernel code mapping is missing",
                CriticalMappingRole::KernelBootRequests => {
                    "candidate kernel boot-request mapping is missing"
                }
                CriticalMappingRole::KernelReadOnlyData => {
                    "candidate kernel read-only data mapping is missing"
                }
                CriticalMappingRole::KernelWritableData => {
                    "candidate kernel writable data mapping is missing"
                }
                CriticalMappingRole::KernelStack => "candidate kernel stack mapping is missing",
                CriticalMappingRole::InterruptDescriptorTable => "candidate IDT mapping is missing",
                CriticalMappingRole::GlobalDescriptorTable => "candidate GDT mapping is missing",
                CriticalMappingRole::TaskStateSegment => "candidate TSS mapping is missing",
                CriticalMappingRole::ActivePageTable => {
                    "candidate page-table frame mapping is missing"
                }
                CriticalMappingRole::BootDirectMap => "candidate HHDM mapping is missing",
            },
            Self::PhysicalTargetMismatch(_) => {
                "candidate maps a critical virtual address to a different physical address"
            }
            Self::UnsafeActivePermissions(_) => {
                "active critical mapping does not provide the access required by its role"
            }
            Self::UnsafeCandidatePermissions(_) => {
                "candidate critical mapping is not supervisor-only and W^X-safe for its role"
            }
            Self::ActivePageTable(error) => error.as_str(),
            Self::CandidatePageTable(error) => error.as_str(),
        }
    }
}

/// Successful report for a candidate that passed all supplied mapping checks.
///
/// This report is not an activation token and does not make the candidate safe
/// to load into CR3. The caller remains responsible for auditing every mapping
/// and all processor-specific transition requirements.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ActivationPreflightReport {
    active_root_physical_address: u64,
    candidate_root_physical_address: u64,
    paging_levels: u8,
    physical_address_bits: u8,
    critical_mappings_verified: usize,
    pcid_enabled: bool,
    global_pages_enabled: bool,
    smep_enabled: bool,
    smap_enabled: bool,
}

impl ActivationPreflightReport {
    pub const fn active_root_physical_address(self) -> u64 {
        self.active_root_physical_address
    }

    pub const fn candidate_root_physical_address(self) -> u64 {
        self.candidate_root_physical_address
    }

    pub const fn paging_levels(self) -> u8 {
        self.paging_levels
    }

    pub const fn physical_address_bits(self) -> u8 {
        self.physical_address_bits
    }

    pub const fn critical_mappings_verified(self) -> usize {
        self.critical_mappings_verified
    }

    pub const fn pcid_enabled(self) -> bool {
        self.pcid_enabled
    }

    pub const fn global_pages_enabled(self) -> bool {
        self.global_pages_enabled
    }

    pub const fn smep_enabled(self) -> bool {
        self.smep_enabled
    }

    pub const fn smap_enabled(self) -> bool {
        self.smap_enabled
    }
}

/// Errors returned while populating a detached root with critical kernel pages.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum CriticalMappingBuildError {
    NoCriticalMappings,
    CandidateNotEmpty,
    CandidateRootIsActive,
    PagingLevelMismatch,
    PhysicalAddressWidthMismatch,
    ActivePageTable(PageTableInspectError),
    ActiveMappingMissing(CriticalMappingRole),
    UnsafeActivePermissions(CriticalMappingRole),
    ConflictingRolePolicies,
    WorkspaceTooSmall,
    RuntimeRangeEmpty,
    RuntimeRangeOverflow,
    BorrowedFrame(BorrowedPhysicalFrameError),
    InvalidMappingDescriptor,
    CandidatePageTable(PageTableBuildError),
    RollbackFailed,
}

impl CriticalMappingBuildError {
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::NoCriticalMappings => "critical kernel mapping list is empty",
            Self::CandidateNotEmpty => "critical kernel mapping builder requires an empty detached root",
            Self::CandidateRootIsActive => "critical kernel mapping builder refuses to modify the active root",
            Self::PagingLevelMismatch => "candidate paging depth differs from the active root",
            Self::PhysicalAddressWidthMismatch => "candidate physical-address width differs from the active root",
            Self::ActivePageTable(error) => error.as_str(),
            Self::ActiveMappingMissing(role) => match role {
                CriticalMappingRole::KernelCode => "active kernel code mapping is missing",
                CriticalMappingRole::KernelBootRequests => "active kernel boot-request mapping is missing",
                CriticalMappingRole::KernelReadOnlyData => "active kernel read-only data mapping is missing",
                CriticalMappingRole::KernelWritableData => "active kernel writable data mapping is missing",
                CriticalMappingRole::KernelStack => "active kernel stack mapping is missing",
                CriticalMappingRole::InterruptDescriptorTable => "active IDT mapping is missing",
                CriticalMappingRole::GlobalDescriptorTable => "active GDT mapping is missing",
                CriticalMappingRole::TaskStateSegment => "active TSS mapping is missing",
                CriticalMappingRole::ActivePageTable => "active page-table frame mapping is missing",
                CriticalMappingRole::BootDirectMap => "active boot direct-map mapping is missing",
            },
            Self::UnsafeActivePermissions(_) => "active critical mapping does not provide the access required by its role",
            Self::ConflictingRolePolicies => "one virtual page was assigned incompatible critical mapping roles",
            Self::WorkspaceTooSmall => "caller-provided critical-page workspace is too small",
            Self::RuntimeRangeEmpty => "runtime dependency range is empty",
            Self::RuntimeRangeOverflow => "runtime dependency page range overflows",
            Self::BorrowedFrame(error) => error.as_str(),
            Self::InvalidMappingDescriptor => "critical page could not be represented as a valid 4 KiB mapping",
            Self::CandidatePageTable(error) => error.as_str(),
            Self::RollbackFailed => "critical mapping rollback failed; discard the detached candidate and retain its table frames",
        }
    }
}

/// Append every 4 KiB page touched by a runtime dependency range.
///
/// The range is rounded outward so an unaligned descriptor base or object
/// length cannot leave its first or final backing page unmapped. Duplicate
/// pages are intentionally retained: the mapping builder verifies that all
/// roles assigned to one page request compatible effective permissions.
pub fn append_critical_range(
    workspace: &mut [CriticalMapping],
    count: &mut usize,
    role: CriticalMappingRole,
    virtual_start: u64,
    byte_length: u64,
) -> Result<usize, CriticalMappingBuildError> {
    const PAGE_BYTES: u64 = 4096;
    const PAGE_MASK: u64 = PAGE_BYTES - 1;

    if byte_length == 0 {
        return Err(CriticalMappingBuildError::RuntimeRangeEmpty);
    }
    let end = virtual_start
        .checked_add(byte_length)
        .ok_or(CriticalMappingBuildError::RuntimeRangeOverflow)?;
    let first_page = virtual_start & !PAGE_MASK;
    let end_page = end
        .checked_add(PAGE_MASK)
        .map(|value| value & !PAGE_MASK)
        .ok_or(CriticalMappingBuildError::RuntimeRangeOverflow)?;
    if end_page <= first_page {
        return Err(CriticalMappingBuildError::RuntimeRangeEmpty);
    }

    let mut added = 0usize;
    let mut page = first_page;
    while page < end_page {
        if *count >= workspace.len() {
            return Err(CriticalMappingBuildError::WorkspaceTooSmall);
        }
        workspace[*count] = CriticalMapping::new(role, VirtualAddress::new(page));
        *count += 1;
        added = added
            .checked_add(1)
            .ok_or(CriticalMappingBuildError::RuntimeRangeOverflow)?;
        page = page
            .checked_add(PAGE_BYTES)
            .ok_or(CriticalMappingBuildError::RuntimeRangeOverflow)?;
    }
    Ok(added)
}

fn candidate_permissions_for_role(
    role: CriticalMappingRole,
    source: HardwarePagePermissions,
) -> Result<PagePermissions, CriticalMappingBuildError> {
    let (writable, executable) = match role {
        CriticalMappingRole::KernelCode => (false, true),
        // Boot request records are consumed after handoff. The detached image
        // keeps them read-only and NX even though Limine needed write access
        // while populating their response pointers.
        CriticalMappingRole::KernelBootRequests | CriticalMappingRole::KernelReadOnlyData => {
            (false, false)
        }
        CriticalMappingRole::KernelWritableData
        | CriticalMappingRole::KernelStack
        | CriticalMappingRole::BootDirectMap => (true, false),
        // Descriptor tables may live outside the linker-defined image. Preserve
        // source writability for now, but always enforce NX.
        CriticalMappingRole::InterruptDescriptorTable
        | CriticalMappingRole::GlobalDescriptorTable
        | CriticalMappingRole::TaskStateSegment
        | CriticalMappingRole::ActivePageTable => (source.is_writable(), false),
    };

    PagePermissions::new(true, writable, executable)
        .map_err(|_| CriticalMappingBuildError::InvalidMappingDescriptor)
}

fn rollback_critical_pages(
    candidate: &mut DetachedPageTable<'_, '_, '_>,
    mapped_pages: &[u64],
    mapped_count: usize,
) -> bool {
    let mut restored = true;
    for index in (0..mapped_count).rev() {
        match candidate.unmap_4k(VirtualAddress::new(mapped_pages[index])) {
            Ok(Some(_)) => {}
            _ => restored = false,
        }
    }
    restored
}

/// Populate an empty detached root with the explicitly supplied required pages.
///
/// Each source page is borrowed from the active page tables and mapped with a
/// role-specific, supervisor-only policy. Kernel text is RX; boot request and
/// read-only image pages are RO/NX; writable image data, stack, and HHDM pages
/// are RW/NX. Descriptor-table pages remain NX and preserve source writability.
/// Duplicate virtual pages are installed once; incompatible role policies and
/// writable aliases of executable physical pages are rejected before writes.
///
/// The caller must provide every mapping needed after a future transition.
/// This function does not discover boot responses, allocator metadata, all HHDM
/// ranges, device mappings, or per-CPU state on its own.
///
/// # Safety
/// Every requested source must refer to stable ordinary RAM in the active
/// address space. The source mappings and physical backing pages must remain
/// valid until all corresponding candidate mappings have been removed. The
/// current kernel's code, stack, descriptor tables, and HHDM page-table pages
/// satisfy this contract while the active root remains unchanged. MMIO and
/// device memory must not be supplied.
pub unsafe fn populate_critical_mappings(
    active: &PageTableInspector<'_>,
    candidate: &mut DetachedPageTable<'_, '_, '_>,
    required: &[CriticalMapping],
    mapped_pages: &mut [u64],
) -> Result<usize, CriticalMappingBuildError> {
    if required.is_empty() {
        return Err(CriticalMappingBuildError::NoCriticalMappings);
    }
    if candidate.mapping_count() != 0 {
        return Err(CriticalMappingBuildError::CandidateNotEmpty);
    }
    if candidate.root_physical_address() == active.root_physical_address() {
        return Err(CriticalMappingBuildError::CandidateRootIsActive);
    }
    if candidate.levels() != active.levels() {
        return Err(CriticalMappingBuildError::PagingLevelMismatch);
    }
    if candidate.physical_address_bits() != active.physical_address_bits() {
        return Err(CriticalMappingBuildError::PhysicalAddressWidthMismatch);
    }

    let page_size = PageSize::new(PAGE_BYTES)
        .map_err(|_| CriticalMappingBuildError::InvalidMappingDescriptor)?;

    // Validate all active source mappings and detect conflicting aliases before
    // touching the candidate hierarchy.
    let mut unique_count = 0usize;
    for (index, critical) in required.iter().enumerate() {
        let active_translation = active
            .translate(critical.virtual_address())
            .map_err(CriticalMappingBuildError::ActivePageTable)?
            .ok_or(CriticalMappingBuildError::ActiveMappingMissing(
                critical.role(),
            ))?;
        validate_active_role_permissions(critical.role(), active_translation.permissions())
            .map_err(|_| CriticalMappingBuildError::UnsafeActivePermissions(critical.role()))?;

        let page = critical.virtual_address().value() & !(PAGE_BYTES - 1);
        let physical_page = active_translation.physical_address().value() & !(PAGE_BYTES - 1);
        let permissions =
            candidate_permissions_for_role(critical.role(), active_translation.permissions())?;
        let mut seen_before = false;
        for previous in &required[..index] {
            let previous_page = previous.virtual_address().value() & !(PAGE_BYTES - 1);
            let previous_translation = active
                .translate(previous.virtual_address())
                .map_err(CriticalMappingBuildError::ActivePageTable)?
                .ok_or(CriticalMappingBuildError::ActiveMappingMissing(
                    previous.role(),
                ))?;
            let previous_physical_page =
                previous_translation.physical_address().value() & !(PAGE_BYTES - 1);
            let previous_permissions = candidate_permissions_for_role(
                previous.role(),
                previous_translation.permissions(),
            )?;

            // A writable alias of an executable physical page would defeat
            // the intended W^X policy even when the virtual pages differ.
            if previous_physical_page == physical_page && previous_permissions != permissions {
                return Err(CriticalMappingBuildError::ConflictingRolePolicies);
            }

            if previous_page == page {
                if previous_permissions != permissions {
                    return Err(CriticalMappingBuildError::ConflictingRolePolicies);
                }
                seen_before = true;
            }
        }
        if !seen_before {
            unique_count = unique_count
                .checked_add(1)
                .ok_or(CriticalMappingBuildError::WorkspaceTooSmall)?;
        }
    }

    if unique_count > mapped_pages.len() {
        return Err(CriticalMappingBuildError::WorkspaceTooSmall);
    }

    let mut mapped_count = 0usize;
    for critical in required {
        let virtual_page = critical.virtual_address().value() & !(PAGE_BYTES - 1);
        if mapped_pages[..mapped_count].contains(&virtual_page) {
            continue;
        }

        let borrowed = match BorrowedPhysicalFrame::from_active_mapping(
            active,
            VirtualAddress::new(virtual_page),
        ) {
            Ok(frame) => frame,
            Err(error) => {
                if !rollback_critical_pages(candidate, mapped_pages, mapped_count) {
                    return Err(CriticalMappingBuildError::RollbackFailed);
                }
                return Err(CriticalMappingBuildError::BorrowedFrame(error));
            }
        };

        let permissions =
            match candidate_permissions_for_role(critical.role(), borrowed.source_permissions()) {
                Ok(value) => value,
                Err(error) => {
                    if !rollback_critical_pages(candidate, mapped_pages, mapped_count) {
                        return Err(CriticalMappingBuildError::RollbackFailed);
                    }
                    return Err(error);
                }
            };

        let mapping = match PageMapping::new(
            VirtualAddress::new(virtual_page),
            borrowed.physical_start(),
            page_size,
            permissions,
        ) {
            Ok(mapping) => mapping,
            Err(_) => {
                if !rollback_critical_pages(candidate, mapped_pages, mapped_count) {
                    return Err(CriticalMappingBuildError::RollbackFailed);
                }
                return Err(CriticalMappingBuildError::InvalidMappingDescriptor);
            }
        };

        // SAFETY: upheld by this function's contract; only stable ordinary RAM
        // pages from the current kernel, descriptor tables, stack, and HHDM are
        // accepted by the caller.
        if let Err(error) = unsafe { candidate.map_borrowed_4k(mapping, &borrowed) } {
            if !rollback_critical_pages(candidate, mapped_pages, mapped_count) {
                return Err(CriticalMappingBuildError::RollbackFailed);
            }
            return Err(CriticalMappingBuildError::CandidatePageTable(error));
        }

        mapped_pages[mapped_count] = virtual_page;
        mapped_count += 1;
    }

    Ok(mapped_count)
}

/// Compare one detached candidate against the active address space.
///
/// The function checks CPU paging invariants, confirms that the active
/// inspector describes the captured CR3, validates candidate root geometry,
/// and compares every requested critical mapping. It never activates the
/// candidate and never changes processor state.
///
/// The required list should include at least kernel code, the current stack,
/// the IDT, the GDT, and the direct-map regions needed immediately after a
/// transition. A short sentinel list is only a preflight, not a proof that all
/// required mappings have been cloned.
pub fn preflight(
    cpu: &PagingCpuState,
    active: &PageTableInspector<'_>,
    candidate: &mut DetachedPageTable<'_, '_, '_>,
    required: &[CriticalMapping],
) -> Result<ActivationPreflightReport, ActivationError> {
    cpu.validate()?;

    if active.root_physical_address() != cpu.active_root_physical_address()
        || active.levels() != cpu.paging_levels()
        || active.physical_address_bits() != cpu.physical_address_bits()
    {
        return Err(ActivationError::ActiveInspectorMismatch);
    }

    if required.is_empty() {
        return Err(ActivationError::NoCriticalMappings);
    }

    let candidate_root = candidate.root_physical_address();
    let maximum_physical_address = 1u64 << cpu.physical_address_bits();

    if candidate_root == 0
        || candidate_root % PAGE_BYTES != 0
        || candidate_root >= maximum_physical_address
    {
        return Err(ActivationError::CandidateRootInvalid);
    }

    if candidate_root == cpu.active_root_physical_address() {
        return Err(ActivationError::CandidateRootIsActive);
    }

    if candidate.levels() != cpu.paging_levels() {
        return Err(ActivationError::PagingLevelMismatch);
    }

    if candidate.physical_address_bits() != cpu.physical_address_bits() {
        return Err(ActivationError::PhysicalAddressWidthMismatch);
    }

    // First validate that every sentinel is currently mapped and that its
    // active permissions meet the role-specific minimum. This prevents a
    // missing active mapping from being mistaken for a candidate defect.
    for critical in required {
        let active_translation = active
            .translate(critical.virtual_address())
            .map_err(ActivationError::ActivePageTable)?
            .ok_or(ActivationError::ActiveMappingMissing(critical.role()))?;

        validate_active_role_permissions(critical.role(), active_translation.permissions())?;
    }

    // Then compare the candidate with the active mapping at each sentinel.
    for critical in required {
        let active_translation = active
            .translate(critical.virtual_address())
            .map_err(ActivationError::ActivePageTable)?
            .ok_or(ActivationError::ActiveMappingMissing(critical.role()))?;

        let candidate_translation = candidate
            .translate(critical.virtual_address())
            .map_err(ActivationError::CandidatePageTable)?
            .ok_or(ActivationError::CandidateMappingMissing(critical.role()))?;

        if active_translation.physical_address() != candidate_translation.physical_address() {
            return Err(ActivationError::PhysicalTargetMismatch(critical.role()));
        }

        validate_candidate_role_permissions(
            critical.role(),
            active_translation.permissions(),
            candidate_translation,
        )?;
    }

    Ok(ActivationPreflightReport {
        active_root_physical_address: cpu.active_root_physical_address(),
        candidate_root_physical_address: candidate_root,
        paging_levels: cpu.paging_levels(),
        physical_address_bits: cpu.physical_address_bits(),
        critical_mappings_verified: required.len(),
        pcid_enabled: cpu.pcid_enabled(),
        global_pages_enabled: cpu.global_pages_enabled(),
        smep_enabled: cpu.smep_enabled(),
        smap_enabled: cpu.smap_enabled(),
    })
}

fn validate_active_role_permissions(
    role: CriticalMappingRole,
    permissions: HardwarePagePermissions,
) -> Result<(), ActivationError> {
    // Limine's initial HHDM and identity mappings may be RWX. The active
    // mapping is checked for the access the kernel currently relies on; the
    // candidate is separately required to tighten data mappings to NX.
    let valid = match role {
        CriticalMappingRole::KernelCode => {
            permissions.is_executable() && !permissions.is_user_accessible()
        }
        CriticalMappingRole::KernelWritableData
        | CriticalMappingRole::KernelStack
        | CriticalMappingRole::BootDirectMap
        | CriticalMappingRole::TaskStateSegment => {
            permissions.is_writable() && !permissions.is_user_accessible()
        }
        CriticalMappingRole::KernelBootRequests
        | CriticalMappingRole::KernelReadOnlyData
        | CriticalMappingRole::InterruptDescriptorTable
        | CriticalMappingRole::GlobalDescriptorTable
        | CriticalMappingRole::ActivePageTable => !permissions.is_user_accessible(),
    };

    if valid {
        Ok(())
    } else {
        Err(ActivationError::UnsafeActivePermissions(role))
    }
}

fn validate_candidate_role_permissions(
    role: CriticalMappingRole,
    active_permissions: HardwarePagePermissions,
    permissions: DetachedPageTranslation,
) -> Result<(), ActivationError> {
    // Candidate mappings must be supervisor-only and never writable+executable.
    // Code is RX, immutable image data is RO/NX, and writable data, stack, and
    // HHDM pages are RW/NX. Descriptor-table pages retain source writability.
    let valid = match role {
        CriticalMappingRole::KernelCode => {
            permissions.is_executable()
                && !permissions.is_writable()
                && !permissions.is_user_accessible()
        }
        CriticalMappingRole::KernelBootRequests | CriticalMappingRole::KernelReadOnlyData => {
            !permissions.is_writable()
                && !permissions.is_executable()
                && !permissions.is_user_accessible()
        }
        CriticalMappingRole::KernelWritableData
        | CriticalMappingRole::KernelStack
        | CriticalMappingRole::BootDirectMap => {
            permissions.is_writable()
                && !permissions.is_executable()
                && !permissions.is_user_accessible()
        }
        CriticalMappingRole::InterruptDescriptorTable
        | CriticalMappingRole::GlobalDescriptorTable
        | CriticalMappingRole::TaskStateSegment
        | CriticalMappingRole::ActivePageTable => {
            permissions.is_writable() == active_permissions.is_writable()
                && !permissions.is_executable()
                && !permissions.is_user_accessible()
        }
    };

    if valid {
        Ok(())
    } else {
        Err(ActivationError::UnsafeCandidatePermissions(role))
    }
}

// A transition is armed only after the caller has completed every read-only
// readiness audit and has disabled maskable interrupts. If an architectural
// exception occurs after the candidate root is loaded, the common exception
// dispatcher can restore this saved root before it performs diagnostics.
const ROLLBACK_IDLE: u8 = 0;
const ROLLBACK_ARMING: u8 = 1;
const ROLLBACK_ARMED: u8 = 2;
const ROLLBACK_IN_PROGRESS: u8 = 3;
const ROLLBACK_RESTORED: u8 = 4;
const ROLLBACK_FAILED: u8 = 5;
const CR3_NO_FLUSH: u64 = 1 << 63;
const CR4_PCID_ENABLE: u64 = 1 << 17;

static TRANSITION_ROLLBACK_STATE: AtomicU8 = AtomicU8::new(ROLLBACK_IDLE);
static TRANSITION_ROLLBACK_CR3: AtomicU64 = AtomicU64::new(0);

#[cfg(feature = "qemu-cr3-rollback-test")]
static TRANSITION_ROLLBACK_PROBE_ARMED: AtomicBool = AtomicBool::new(false);
#[cfg(feature = "qemu-cr3-rollback-test")]
static TRANSITION_ROLLBACK_PROBE_RECOVERED: AtomicBool = AtomicBool::new(false);
#[cfg(feature = "qemu-cr3-rollback-test")]
static TRANSITION_ROLLBACK_PROBE_CANDIDATE_CR3: AtomicU64 = AtomicU64::new(0);
#[cfg(feature = "qemu-cr3-rollback-test")]
static TRANSITION_ROLLBACK_PROBE_RIP: AtomicU64 = AtomicU64::new(0);

#[cfg(feature = "qemu-cr3-rollback-test")]
extern "C" {
    fn zyros_cr3_rollback_ud2_probe();
}

#[repr(C, align(16))]
struct InvpcidDescriptor {
    pcid: u64,
    linear_address: u64,
}

// INVPCID type 2 ignores the descriptor contents, but the architectural
// operand is still a 16-byte memory object and must remain mapped in both
// roots. Keeping it in read-only kernel data makes that dependency explicit.
#[used]
static INVPCID_ALL_CONTEXTS_DESCRIPTOR: InvpcidDescriptor = InvpcidDescriptor {
    pcid: 0,
    linear_address: 0,
};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct TransitionRollbackOutcome {
    expected_cr3: u64,
    active_before_rollback_cr3: u64,
    observed_cr3: u64,
}

impl TransitionRollbackOutcome {
    pub const fn expected_cr3(self) -> u64 {
        self.expected_cr3
    }
    pub const fn active_before_rollback_cr3(self) -> u64 {
        self.active_before_rollback_cr3
    }
    pub const fn observed_cr3(self) -> u64 {
        self.observed_cr3
    }
    pub const fn candidate_was_active(self) -> bool {
        self.active_before_rollback_cr3 != self.expected_cr3
    }
    pub const fn restored(self) -> bool {
        self.expected_cr3 == self.observed_cr3
    }
}

/// Arm one post-switch exception rollback.
///
/// # Safety
/// The caller must be executing at CPL 0 with maskable interrupts disabled on
/// the sole active processor. `old_cr3` must identify the currently active,
/// valid page-table root. Before switching, the candidate must preserve the
/// kernel text, writable data, current stack, IDT, exception handlers, and the
/// physical memory containing both page-table roots.
pub unsafe fn arm_transition_rollback(old_cr3: u64) -> Result<(), &'static str> {
    TRANSITION_ROLLBACK_STATE
        .compare_exchange(
            ROLLBACK_IDLE,
            ROLLBACK_ARMING,
            Ordering::AcqRel,
            Ordering::Acquire,
        )
        .map_err(|_| "a transition rollback is already armed or has already run")?;

    TRANSITION_ROLLBACK_CR3.store(old_cr3 & !CR3_NO_FLUSH, Ordering::Relaxed);
    TRANSITION_ROLLBACK_STATE.store(ROLLBACK_ARMED, Ordering::Release);
    Ok(())
}

/// If a transition is armed, restore the saved CR3 before exception logging.
///
/// Returns `None` when no transition is armed. A returned outcome compares the
/// CR3 observed after the rollback with the exact saved root and PCID/cache bits.
///
/// # Safety
/// Must only be called by the ring-0 architectural exception dispatcher while
/// executing on a stack and through an IDT that are mapped in both roots.
pub unsafe fn rollback_on_exception() -> Option<TransitionRollbackOutcome> {
    match TRANSITION_ROLLBACK_STATE.compare_exchange(
        ROLLBACK_ARMED,
        ROLLBACK_IN_PROGRESS,
        Ordering::AcqRel,
        Ordering::Acquire,
    ) {
        Ok(_) => {}
        Err(ROLLBACK_IN_PROGRESS) => {
            // A second exception while the rollback code itself is running is
            // not recoverable with the current single-stack/no-IST contract.
            // Stop immediately rather than recurse through diagnostics under
            // a possibly active candidate root.
            super::halt_forever();
        }
        Err(_) => return None,
    }

    let expected_cr3 = TRANSITION_ROLLBACK_CR3.load(Ordering::Acquire) & !CR3_NO_FLUSH;
    let active_before_rollback_cr3 = unsafe { read_current_cr3() } & !CR3_NO_FLUSH;
    unsafe { write_cr3_and_flush(expected_cr3) };
    let observed_cr3 = unsafe { read_current_cr3() } & !CR3_NO_FLUSH;
    let restored = expected_cr3 == observed_cr3;

    TRANSITION_ROLLBACK_STATE.store(
        if restored {
            ROLLBACK_RESTORED
        } else {
            ROLLBACK_FAILED
        },
        Ordering::Release,
    );

    Some(TransitionRollbackOutcome {
        expected_cr3,
        active_before_rollback_cr3,
        observed_cr3,
    })
}

unsafe fn read_current_cr3() -> u64 {
    let value: u64;
    unsafe {
        asm!(
            "mov {value}, cr3",
            value = out(reg) value,
            options(nomem, nostack, preserves_flags)
        );
    }
    value
}

unsafe fn read_current_cr4() -> u64 {
    let value: u64;
    unsafe {
        asm!(
            "mov {value}, cr4",
            value = out(reg) value,
            options(nomem, nostack, preserves_flags)
        );
    }
    value
}

unsafe fn write_current_cr4(value: u64) {
    unsafe {
        asm!(
            "mov cr4, {value}",
            value = in(reg) value,
            options(nostack, preserves_flags)
        );
    }
}

/// Load a paging root and perform the global-translation invalidation selected
/// by the same policy reported by `activation_readiness`.
///
/// A CR3 write with bit 63 clear invalidates non-global translations for the
/// selected PCID (or all non-global translations when PCID is disabled). When
/// PGE is active, INVPCID type 2 invalidates all contexts including globals if
/// PCID and INVPCID are available; otherwise toggling PGE flushes globals.
unsafe fn write_cr3_and_flush(value: u64) {
    let value = value & !CR3_NO_FLUSH;
    unsafe {
        asm!(
            "mov cr3, {value}",
            value = in(reg) value,
            options(nostack, preserves_flags)
        );
    }

    let cr4 = unsafe { read_current_cr4() };
    if cr4 & CR4_GLOBAL_PAGES == 0 {
        return;
    }

    if cr4 & CR4_PCID_ENABLE != 0 && pcid_supported() && invpcid_supported() {
        unsafe { invpcid_all_contexts() };
    } else {
        // MOV CR4 is serializing. Clearing PGE invalidates global entries;
        // restoring the exact original CR4 value preserves all other features.
        unsafe {
            write_current_cr4(cr4 & !CR4_GLOBAL_PAGES);
            write_current_cr4(cr4);
        }
    }
}

unsafe fn invpcid_all_contexts() {
    unsafe {
        asm!(
            "invpcid {kind}, [{descriptor}]",
            kind = in(reg) 2u64,
            descriptor = in(reg) &INVPCID_ALL_CONTEXTS_DESCRIPTOR,
            options(nostack, preserves_flags)
        );
    }
}

/// Arm the one-shot return path for the dedicated CR3 rollback probe.
///
/// This state is compiled only into the QEMU test profile. The exception
/// dispatcher may return from the injected #UD only when the old root was
/// restored and the candidate root was observed active immediately beforehand.
#[cfg(feature = "qemu-cr3-rollback-test")]
fn arm_cr3_rollback_probe_resume(candidate_cr3: u64, probe_rip: u64) -> bool {
    if TRANSITION_ROLLBACK_PROBE_RECOVERED.load(Ordering::Acquire)
        || candidate_cr3 == 0
        || probe_rip == 0
    {
        return false;
    }

    if TRANSITION_ROLLBACK_PROBE_ARMED
        .compare_exchange(false, true, Ordering::AcqRel, Ordering::Acquire)
        .is_err()
    {
        return false;
    }

    TRANSITION_ROLLBACK_PROBE_CANDIDATE_CR3.store(candidate_cr3 & !CR3_NO_FLUSH, Ordering::Release);
    TRANSITION_ROLLBACK_PROBE_RIP.store(probe_rip, Ordering::Release);
    true
}

/// Check the exact assembly probe address before dereferencing its opcode.
#[cfg(feature = "qemu-cr3-rollback-test")]
pub(super) fn is_cr3_rollback_probe_rip(fault_rip: u64) -> bool {
    fault_rip != 0 && TRANSITION_ROLLBACK_PROBE_RIP.load(Ordering::Acquire) == fault_rip
}

/// Consume the test-only resume authorization after a verified CR3 rollback.
///
/// The caller must already have validated the exception vector and the exact
/// UD2 instruction at the saved RIP. This function additionally requires that
/// the candidate was active and the old CR3 was observed restored.
#[cfg(feature = "qemu-cr3-rollback-test")]
pub(super) fn authorize_cr3_rollback_probe_resume(
    outcome: TransitionRollbackOutcome,
    fault_rip: u64,
) -> bool {
    let expected_probe_rip = TRANSITION_ROLLBACK_PROBE_RIP.load(Ordering::Acquire);
    let expected_candidate = TRANSITION_ROLLBACK_PROBE_CANDIDATE_CR3.load(Ordering::Acquire);
    if !outcome.restored()
        || !outcome.candidate_was_active()
        || outcome.active_before_rollback_cr3() != expected_candidate
        || fault_rip != expected_probe_rip
    {
        return false;
    }

    if TRANSITION_ROLLBACK_PROBE_ARMED
        .compare_exchange(true, false, Ordering::AcqRel, Ordering::Acquire)
        .is_err()
    {
        return false;
    }

    TRANSITION_ROLLBACK_PROBE_RECOVERED.store(true, Ordering::Release);
    true
}

/// Report whether the controlled exception returned to the original kernel
/// continuation after the old CR3 had been restored.
#[cfg(feature = "qemu-cr3-rollback-test")]
pub fn cr3_rollback_probe_recovered() -> bool {
    TRANSITION_ROLLBACK_PROBE_RECOVERED.load(Ordering::Acquire)
}

/// Test-only hardware probe: load the candidate CR3, raise #UD, and resume the
/// caller only after the exception path restores and verifies the old CR3.
///
/// # Safety
/// The caller must first arm rollback with the currently active CR3, disable
/// maskable interrupts, and prove that the candidate preserves the complete
/// exception-entry path and all memory used by `write_cr3_and_flush`.
#[cfg(feature = "qemu-cr3-rollback-test")]
pub unsafe fn switch_to_candidate_then_raise_ud(candidate_cr3: u64) -> bool {
    let probe_rip = zyros_cr3_rollback_ud2_probe as *const () as usize as u64;
    if !arm_cr3_rollback_probe_resume(candidate_cr3, probe_rip) {
        return false;
    }

    unsafe { write_cr3_and_flush(candidate_cr3) };
    // The assembly probe consists of exactly `ud2; ret`. The exception
    // dispatcher may skip only that UD2 after validating its exact address,
    // opcode, candidate CR3 and successful restoration of the old root.
    unsafe {
        zyros_cr3_rollback_ud2_probe();
    }

    cr3_rollback_probe_recovered()
}

// ---------------------------------------------------------------------------
// CR3-01 sustained candidate-root operation (ADR-078, profile-only).
//
// Unlike the ADR-027 rollback probe, the transition rollback is NOT armed
// here: the kernel deliberately lives on the candidate root, runs a
// deterministic workload, and recovers exactly one authorized guard #PF
// while the candidate is still active. Authorization is exact: vector 14,
// supervisor read of a not-present page (error code 0), CR2 equal to the
// armed guard address, saved RIP equal to the probe instruction, candidate
// CR3 observed active. Anything else falls through to the non-returning
// diagnostic halt. Production activation remains NO-GO.
// ---------------------------------------------------------------------------

#[cfg(any(
    feature = "qemu-cr3-sustained-test",
    feature = "qemu-cr3-scheduler-test"
))]
static SUSTAINED_FAULT_ARMED: AtomicBool = AtomicBool::new(false);
#[cfg(any(
    feature = "qemu-cr3-sustained-test",
    feature = "qemu-cr3-scheduler-test"
))]
static SUSTAINED_FAULT_RECOVERED: AtomicBool = AtomicBool::new(false);
#[cfg(any(
    feature = "qemu-cr3-sustained-test",
    feature = "qemu-cr3-scheduler-test"
))]
static SUSTAINED_CANDIDATE_CR3: AtomicU64 = AtomicU64::new(0);
#[cfg(any(
    feature = "qemu-cr3-sustained-test",
    feature = "qemu-cr3-scheduler-test"
))]
static SUSTAINED_GUARD_ADDRESS: AtomicU64 = AtomicU64::new(0);
#[cfg(any(
    feature = "qemu-cr3-sustained-test",
    feature = "qemu-cr3-scheduler-test"
))]
static SUSTAINED_PROBE_RIP: AtomicU64 = AtomicU64::new(0);
#[cfg(any(
    feature = "qemu-cr3-sustained-test",
    feature = "qemu-cr3-scheduler-test"
))]
static SUSTAINED_FAULT_CR2: AtomicU64 = AtomicU64::new(0);
#[cfg(any(
    feature = "qemu-cr3-sustained-test",
    feature = "qemu-cr3-scheduler-test"
))]
static SUSTAINED_FAULT_ERROR: AtomicU64 = AtomicU64::new(u64::MAX);

#[cfg(any(
    feature = "qemu-cr3-sustained-test",
    feature = "qemu-cr3-scheduler-test"
))]
extern "C" {
    fn zyros_cr3_sustained_guard_probe(address: u64) -> u64;
}

/// SMEP/SMAP advertisement from CPUID leaf 7 EBX (bits 7 and 20).
#[cfg(any(
    feature = "qemu-cr3-sustained-test",
    feature = "qemu-cr3-scheduler-test",
    feature = "qemu-user-mode-test",
    feature = "qemu-user-process-test",
    feature = "qemu-user-preempt-test"
))]
pub fn smep_smap_advertised() -> (bool, bool) {
    let maximum_leaf = __cpuid(0).eax;
    if maximum_leaf < 7 {
        return (false, false);
    }
    let ebx = __cpuid_count(7, 0).ebx;
    (ebx & (1 << 7) != 0, ebx & (1 << 20) != 0)
}

/// Enable SMEP/SMAP in CR4 when advertised; returns the prior CR4 so the
/// caller can restore it exactly after switching back. No-op bits that
/// are not advertised are never set.
///
/// # Safety
/// CPL 0, single BSP, interrupts disabled. Enabling SMAP faults on
/// supervisor access to user pages; the caller must not touch user
/// mappings while enabled (none exist in this profile).
#[cfg(any(
    feature = "qemu-cr3-sustained-test",
    feature = "qemu-cr3-scheduler-test",
    feature = "qemu-user-mode-test",
    feature = "qemu-user-process-test",
    feature = "qemu-user-preempt-test"
))]
pub unsafe fn enable_smep_smap_if_advertised() -> u64 {
    let (smep, smap) = smep_smap_advertised();
    let prior = unsafe { read_current_cr4() };
    let mut next = prior;
    if smep {
        next |= CR4_SMEP;
    }
    if smap {
        next |= CR4_SMAP;
    }
    if next != prior {
        unsafe { write_current_cr4(next) };
    }
    prior
}

/// Restore CR4 exactly after the sustained window.
///
/// # Safety
/// Same contract as `enable_smep_smap_if_advertised`; `prior` must be the
/// value it returned.
#[cfg(any(
    feature = "qemu-cr3-sustained-test",
    feature = "qemu-cr3-scheduler-test",
    feature = "qemu-user-mode-test",
    feature = "qemu-user-process-test",
    feature = "qemu-user-preempt-test"
))]
pub unsafe fn restore_cr4(prior: u64) {
    if unsafe { read_current_cr4() } != prior {
        unsafe { write_current_cr4(prior) };
    }
}

/// Current CR4 value for audit records.
#[cfg(any(
    feature = "qemu-cr3-sustained-test",
    feature = "qemu-cr3-scheduler-test",
    feature = "qemu-user-mode-test",
    feature = "qemu-user-process-test",
    feature = "qemu-user-preempt-test"
))]
pub fn current_cr4() -> u64 {
    unsafe { read_current_cr4() }
}

/// Load a paging root with the audited flush policy. Used for both the
/// switch to the candidate and the switch back in the sustained profile.
///
/// # Safety
/// Caller must have completed the 21-blocker audit, disabled interrupts,
/// and proven the target root preserves kernel text/data, current stack,
/// IDT/GDT/TSS, serial path and both roots' frames.
#[cfg(any(
    feature = "qemu-cr3-sustained-test",
    feature = "qemu-cr3-scheduler-test",
    feature = "qemu-user-mode-test",
    feature = "qemu-user-process-test",
    feature = "qemu-user-preempt-test"
))]
pub unsafe fn load_cr3_sustained(value: u64) {
    unsafe { write_cr3_and_flush(value) }
}

/// Observed CR3 with the write-only no-flush bit cleared.
#[cfg(any(
    feature = "qemu-cr3-sustained-test",
    feature = "qemu-cr3-scheduler-test",
    feature = "qemu-user-mode-test",
    feature = "qemu-user-process-test",
    feature = "qemu-user-preempt-test"
))]
pub fn observed_cr3() -> u64 {
    (unsafe { read_current_cr3() }) & !CR3_NO_FLUSH
}

/// Arm the one-shot guard-fault authorization for the sustained profile.
#[cfg(any(
    feature = "qemu-cr3-sustained-test",
    feature = "qemu-cr3-scheduler-test"
))]
pub fn arm_sustained_guard_fault(candidate_cr3: u64, guard_address: u64) -> bool {
    if candidate_cr3 == 0 || guard_address == 0 {
        return false;
    }
    if SUSTAINED_FAULT_ARMED
        .compare_exchange(false, true, Ordering::AcqRel, Ordering::Acquire)
        .is_err()
    {
        return false;
    }
    SUSTAINED_CANDIDATE_CR3.store(candidate_cr3 & !CR3_NO_FLUSH, Ordering::Release);
    SUSTAINED_GUARD_ADDRESS.store(guard_address, Ordering::Release);
    SUSTAINED_PROBE_RIP.store(
        zyros_cr3_sustained_guard_probe as *const () as usize as u64,
        Ordering::Release,
    );
    true
}

/// Consume the guard-fault authorization from the exception dispatcher.
/// Returns the resume RIP only on an exact match of every field; the
/// candidate root must still be active (no rollback is armed).
#[cfg(any(
    feature = "qemu-cr3-sustained-test",
    feature = "qemu-cr3-scheduler-test"
))]
pub(super) fn authorize_sustained_guard_fault(
    vector: u64,
    error_code: u64,
    fault_rip: u64,
    fault_address: u64,
    cs: u64,
) -> Option<u64> {
    if vector != 14
        || error_code != 0
        || cs & 0x3 != 0
        || fault_address != SUSTAINED_GUARD_ADDRESS.load(Ordering::Acquire)
        || fault_rip != SUSTAINED_PROBE_RIP.load(Ordering::Acquire)
        || observed_cr3() != SUSTAINED_CANDIDATE_CR3.load(Ordering::Acquire)
    {
        return None;
    }
    if SUSTAINED_FAULT_ARMED
        .compare_exchange(true, false, Ordering::AcqRel, Ordering::Acquire)
        .is_err()
    {
        return None;
    }
    SUSTAINED_FAULT_CR2.store(fault_address, Ordering::Release);
    SUSTAINED_FAULT_ERROR.store(error_code, Ordering::Release);
    SUSTAINED_FAULT_RECOVERED.store(true, Ordering::Release);
    // The probe is exactly `mov rax, [rdi]` (3 bytes) then `ret`.
    fault_rip.checked_add(3)
}

#[cfg(any(
    feature = "qemu-cr3-sustained-test",
    feature = "qemu-cr3-scheduler-test"
))]
pub fn sustained_guard_fault_recovered() -> bool {
    SUSTAINED_FAULT_RECOVERED.load(Ordering::Acquire)
}

#[cfg(any(
    feature = "qemu-cr3-sustained-test",
    feature = "qemu-cr3-scheduler-test"
))]
pub fn sustained_fault_evidence() -> (u64, u64) {
    (
        SUSTAINED_FAULT_CR2.load(Ordering::Acquire),
        SUSTAINED_FAULT_ERROR.load(Ordering::Acquire),
    )
}

/// Execute the guard probe read. Faults exactly once when the guard
/// address is unmapped in the active (candidate) root; the dispatcher
/// resumes at the following `ret` only under the armed authorization.
///
/// # Safety
/// Authorization must be armed for this exact address and candidate CR3,
/// interrupts disabled, candidate root active.
#[cfg(any(
    feature = "qemu-cr3-sustained-test",
    feature = "qemu-cr3-scheduler-test"
))]
pub unsafe fn run_sustained_guard_probe(guard_address: u64) {
    unsafe {
        zyros_cr3_sustained_guard_probe(guard_address);
    }
}

/// CR3-02 (ADR-079): consume the one-shot guard authorization for a
/// kill instead of a resume. Same exact field match as the sustained
/// resume path (vector, error code, CPL, CR2, probe RIP, candidate
/// CR3 observed active, one-shot CAS), plus the probe argument
/// register must name the guard page. Returns true only on an exact
/// match; the caller (scheduler engine) has already verified its own
/// state (victim current/Running, lock depth zero, not in IRQ, tick
/// ownership armed, frame inside the victim stack window) and never
/// resumes the faulting context.
#[cfg(feature = "qemu-cr3-scheduler-test")]
pub(crate) fn authorize_guard_kill(
    vector: u64,
    error_code: u64,
    fault_rip: u64,
    fault_address: u64,
    cs: u64,
    argument: u64,
) -> bool {
    if argument != fault_address {
        return false;
    }
    authorize_sustained_guard_fault(vector, error_code, fault_rip, fault_address, cs).is_some()
}

/// CR3-02: execute the guard probe read from the victim worker. The
/// read faults on the candidate-only guard page; the dispatcher
/// kills the victim under the armed authorization and never returns
/// here. A return means the guard was mapped, which the victim
/// reports as the retained `guard-mapped` failure.
///
/// # Safety
/// Authorization must be armed for this exact address and candidate
/// CR3, candidate root active, caller is the victim worker.
#[cfg(feature = "qemu-cr3-scheduler-test")]
pub unsafe fn run_guard_probe(guard_address: u64) {
    unsafe {
        zyros_cr3_sustained_guard_probe(guard_address);
    }
}
