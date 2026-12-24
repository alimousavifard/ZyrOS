// SPDX-License-Identifier: MIT OR Apache-2.0
//! Kernel-owned x86-64 GDT, TSS, and emergency IST stack.
//!
//! The bootloader's GDT is copied before a new 64-bit TSS descriptor is
//! appended. Existing selector indices and active code/data descriptors are
//! preserved; an obsolete entry-time TR slot is cleared if it lies inside the
//! copied table. This keeps the LGDT handoff compatible with current CS/SS
//! caches and any bootloader IDT entries still live during the short handoff.
//! The kernel then loads its own TSS. No privilege transition or external IRQ
//! is enabled by this module.

use core::arch::asm;
use core::mem::size_of;
#[cfg(any(
    feature = "qemu-user-mode-test",
    feature = "qemu-user-process-test",
    feature = "qemu-user-preempt-test",
    not(any(
        feature = "qemu-buddy-page-table-test",
        feature = "qemu-irq-entry-test",
        feature = "qemu-pm-clock-test"
    ))
))]
use core::sync::atomic::AtomicU64;
use core::sync::atomic::{AtomicBool, AtomicU16, Ordering};

use super::activation;
use super::paging_inspect::PageTableInspector;
use crate::memory::VirtualAddress;

const GDT_CAPACITY_ENTRIES: usize = 1024;
const IST_STACK_BYTES: usize = 16 * 1024;
const TSS_BYTES: u64 = 104;
const TSS_DESCRIPTOR_LIMIT: u64 = TSS_BYTES - 1;
const TSS_AVAILABLE_TYPE: u64 = 0x9;
const TSS_BUSY_TYPE: u64 = 0xb;

#[repr(C, packed)]
#[derive(Clone, Copy)]
struct Tss64 {
    reserved0: u32,
    rsp: [u64; 3],
    reserved1: u64,
    ist: [u64; 7],
    reserved2: u64,
    reserved3: u16,
    iomap_base: u16,
}

impl Tss64 {
    const EMPTY: Self = Self {
        reserved0: 0,
        rsp: [0; 3],
        reserved1: 0,
        ist: [0; 7],
        reserved2: 0,
        reserved3: 0,
        iomap_base: TSS_BYTES as u16,
    };
}

#[repr(C, align(16))]
struct GdtStorage([u64; GDT_CAPACITY_ENTRIES]);

#[repr(C, align(16))]
struct TssStorage(Tss64);

#[repr(C, align(16))]
struct IstStack([u8; IST_STACK_BYTES]);

#[repr(C, packed)]
struct DescriptorTablePointer {
    limit: u16,
    base: u64,
}

#[used]
static mut ZYROS_GDT: GdtStorage = GdtStorage([0; GDT_CAPACITY_ENTRIES]);

#[used]
static mut ZYROS_TSS: TssStorage = TssStorage(Tss64::EMPTY);

#[used]
static mut DOUBLE_FAULT_IST_STACK: IstStack = IstStack([0; IST_STACK_BYTES]);

static TSS_SELECTOR: AtomicU16 = AtomicU16::new(0);
static KERNEL_CS_SELECTOR: AtomicU16 = AtomicU16::new(0);
static KERNEL_SS_SELECTOR: AtomicU16 = AtomicU16::new(0);
static GDT_USED_ENTRIES: AtomicU16 = AtomicU16::new(0);
static INITIALIZED: AtomicBool = AtomicBool::new(false);
/// UM-01 (ADR-080): user descriptors appended after the TSS descriptor
/// inside the isolated profile window only.
#[cfg(any(
    feature = "qemu-user-mode-test",
    feature = "qemu-user-process-test",
    feature = "qemu-user-preempt-test",
    not(any(
        feature = "qemu-buddy-page-table-test",
        feature = "qemu-irq-entry-test",
        feature = "qemu-pm-clock-test"
    ))
))]
static USER_DESCRIPTORS_INSTALLED: AtomicBool = AtomicBool::new(false);
#[cfg(any(
    feature = "qemu-user-mode-test",
    feature = "qemu-user-process-test",
    feature = "qemu-user-preempt-test",
    not(any(
        feature = "qemu-buddy-page-table-test",
        feature = "qemu-irq-entry-test",
        feature = "qemu-pm-clock-test"
    ))
))]
static USER_ENTRY_RSP0: AtomicU64 = AtomicU64::new(0);

extern "C" {
    static __zyros_bootstrap_stack_top: u8;
}

/// Install a copied kernel-owned GDT, a 64-bit TSS, and the Double Fault IST1
/// stack. Maskable interrupts must remain disabled; the function leaves them
/// disabled and does not enable user mode.
pub fn initialize() -> Result<(), &'static str> {
    unsafe {
        asm!("cli", options(nomem, nostack));
    }

    if INITIALIZED.load(Ordering::Acquire) {
        return if active_contract_valid() {
            Ok(())
        } else {
            Err("descriptor tables were initialized but the live contract changed")
        };
    }

    let paging_state = unsafe { activation::PagingCpuState::capture() };
    let linear_address_bits = if paging_state.paging_levels() == 5 {
        57
    } else {
        48
    };
    let old_gdtr = unsafe { activation::read_current_gdtr() };
    let old_cs = unsafe { activation::read_current_cs_selector() };
    let old_ss = unsafe { activation::read_current_ss_selector() };
    let old_tr = unsafe { activation::read_current_tr_selector() };
    let old_ldtr = unsafe { activation::read_current_ldtr_selector() };

    if old_ldtr != 0 {
        return Err("an active LDT cannot be carried into the kernel-owned GDT");
    }
    if old_gdtr.base() == 0 || !is_canonical(old_gdtr.base(), linear_address_bits) {
        return Err("the bootloader GDT base is null or non-canonical for the active paging mode");
    }
    if old_cs == 0 || old_cs & 0x7 != 0 {
        return Err("the active kernel CS is not a non-null ring-0 GDT selector");
    }
    if old_ss != 0 && old_ss & 0x7 != 0 {
        return Err("the active SS is not a ring-0 GDT selector");
    }
    if old_tr != 0 && old_tr & 0x7 != 0 {
        return Err("the Limine task-register selector is not a ring-0 GDT selector");
    }

    let old_bytes = old_gdtr.limit() as usize + 1;
    if old_bytes < 8 {
        return Err("the bootloader GDT does not contain a complete descriptor");
    }
    let old_entries = old_bytes
        .checked_add(7)
        .map(|bytes| bytes / 8)
        .ok_or("the bootloader GDT entry count overflows")?;
    let padded_old_bytes = old_entries
        .checked_mul(8)
        .ok_or("the padded bootloader GDT size overflows")?;
    let new_entries = old_entries
        .checked_add(2)
        .ok_or("the new GDT entry count overflows")?;
    if new_entries > GDT_CAPACITY_ENTRIES {
        return Err("the bootloader GDT leaves no room for an appended 16-byte TSS descriptor");
    }
    let new_limit = new_entries
        .checked_mul(8)
        .and_then(|bytes| bytes.checked_sub(1))
        .filter(|limit| *limit <= u16::MAX as usize)
        .ok_or("the new GDT limit exceeds the architectural 16-bit limit")?;

    let cs_offset = (old_cs & !0x7) as usize;
    if cs_offset
        .checked_add(8)
        .filter(|end| *end <= old_bytes)
        .is_none()
    {
        return Err("the active CS descriptor is outside the bootloader GDT");
    }
    if old_ss != 0 {
        let ss_offset = (old_ss & !0x7) as usize;
        if ss_offset
            .checked_add(8)
            .filter(|end| *end <= old_bytes)
            .is_none()
        {
            return Err("the active SS descriptor is outside the bootloader GDT");
        }
    }

    let gdt_ptr = unsafe { core::ptr::addr_of_mut!(ZYROS_GDT.0).cast::<u64>() };
    let new_gdt_base = gdt_ptr as u64;
    let new_gdt_end = new_gdt_base
        .checked_add(size_of::<GdtStorage>() as u64)
        .ok_or("the kernel GDT storage range overflows")?;
    let old_gdt_end = old_gdtr
        .base()
        .checked_add(old_bytes as u64)
        .ok_or("the bootloader GDT range overflows")?;
    if !is_canonical(new_gdt_base, linear_address_bits)
        || !is_canonical(new_gdt_end - 1, linear_address_bits)
        || !is_canonical(old_gdt_end - 1, linear_address_bits)
    {
        return Err(
            "the source or destination GDT range is non-canonical for the active paging mode",
        );
    }
    if old_gdtr.base() < new_gdt_end && new_gdt_base < old_gdt_end {
        return Err("the source and destination GDT ranges overlap");
    }

    // SAFETY: the CPU is currently using this GDT, so its complete descriptor
    // range is mapped in the active address space. The destination is a
    // distinct, aligned, kernel-owned static array with sufficient capacity.
    unsafe {
        let destination_bytes = gdt_ptr.cast::<u8>();
        core::ptr::copy_nonoverlapping(old_gdtr.base() as *const u8, destination_bytes, old_bytes);
        if padded_old_bytes > old_bytes {
            core::ptr::write_bytes(
                destination_bytes.add(old_bytes),
                0,
                padded_old_bytes - old_bytes,
            );
        }

        // Limine's base-revision-5+ handoff may leave TR loaded with a zero-base,
        // zero-limit descriptor. If its selector still addresses bytes inside
        // the copied GDT, clear that obsolete slot so it cannot become a stale
        // descriptor after bootloader memory is reclaimed. Active CS/SS entries
        // are never modified.
        if old_tr != 0 {
            let old_tr_offset = (old_tr & !0x7) as usize;
            if old_tr_offset < old_bytes {
                if old_tr_offset == cs_offset
                    || (old_ss != 0 && old_tr_offset == ((old_ss & !0x7) as usize))
                {
                    return Err("the stale TR descriptor overlaps an active CS or SS descriptor");
                }
                let stale_bytes = core::cmp::min(16, old_bytes - old_tr_offset);
                core::ptr::write_bytes(destination_bytes.add(old_tr_offset), 0, stale_bytes);
            }
        }
    }

    let ist_start = double_fault_ist_stack_range().0;
    let ist_end = double_fault_ist_stack_range().1;
    let bootstrap_stack_top = core::ptr::addr_of!(__zyros_bootstrap_stack_top) as u64;
    if ist_end <= ist_start
        || ist_end - ist_start != IST_STACK_BYTES as u64
        || ist_start & 0xf != 0
        || ist_end & 0xf != 0
        || !is_canonical(ist_start, linear_address_bits)
        || !is_canonical(ist_end - 1, linear_address_bits)
        || !is_canonical(ist_end, linear_address_bits)
        || bootstrap_stack_top == 0
        || bootstrap_stack_top & 0xf != 0
        || !is_canonical(bootstrap_stack_top, linear_address_bits)
    {
        return Err("the bootstrap or Double Fault IST stack bounds are invalid");
    }

    let tss_value = Tss64 {
        reserved0: 0,
        rsp: [bootstrap_stack_top, 0, 0],
        reserved1: 0,
        ist: [ist_end, 0, 0, 0, 0, 0, 0],
        reserved2: 0,
        reserved3: 0,
        // An I/O-map base beyond the descriptor limit means no I/O bitmap is
        // present; the fixed 104-byte TSS remains the complete backing object.
        iomap_base: TSS_BYTES as u16,
    };
    let tss_ptr = unsafe { core::ptr::addr_of_mut!(ZYROS_TSS.0) };
    unsafe {
        tss_ptr.write_unaligned(tss_value);
    }
    let tss_base = tss_ptr as u64;
    if !is_canonical(tss_base, linear_address_bits) {
        return Err("the kernel TSS base is non-canonical for the active paging mode");
    }
    let (tss_low, tss_high) = encode_tss_descriptor(tss_base, TSS_DESCRIPTOR_LIMIT)?;

    // Append after the copied table, preserving all active selector indices.
    // The TSS selector is the byte offset of the first appended descriptor.
    unsafe {
        gdt_ptr.add(old_entries).write_volatile(tss_low);
        gdt_ptr.add(old_entries + 1).write_volatile(tss_high);
    }
    let tss_selector = (old_entries * 8) as u16;
    let gdtr = DescriptorTablePointer {
        limit: new_limit as u16,
        base: new_gdt_base,
    };

    // Preserve the active CS selector and all copied descriptors. A far return
    // reloads CS from the new GDT while keeping the instruction stream valid.
    unsafe {
        asm!(
            "lgdt [{gdtr}]",
            "push {code_selector}",
            "lea rax, [rip + 2f]",
            "push rax",
            "retfq",
            "2:",
            gdtr = in(reg) &gdtr,
            code_selector = in(reg) old_cs as u64,
            out("rax") _,
            options(preserves_flags)
        );
        asm!(
            "ltr {selector:x}",
            selector = in(reg) tss_selector,
            options(nostack, preserves_flags)
        );
    }

    TSS_SELECTOR.store(tss_selector, Ordering::Release);
    KERNEL_CS_SELECTOR.store(old_cs, Ordering::Release);
    KERNEL_SS_SELECTOR.store(old_ss, Ordering::Release);
    GDT_USED_ENTRIES.store(new_entries as u16, Ordering::Release);

    if !active_contract_valid() {
        return Err(
            "the loaded GDTR, CS, TR, TSS descriptor, or IST stack failed read-back validation",
        );
    }

    INITIALIZED.store(true, Ordering::Release);
    Ok(())
}

/// Validate the live GDT/TSS/IST contract without modifying processor state.
pub fn active_contract_valid() -> bool {
    let selector = TSS_SELECTOR.load(Ordering::Acquire);
    let code_selector = KERNEL_CS_SELECTOR.load(Ordering::Acquire);
    let stack_selector = KERNEL_SS_SELECTOR.load(Ordering::Acquire);
    let used_entries = GDT_USED_ENTRIES.load(Ordering::Acquire) as usize;
    if selector == 0
        || code_selector == 0
        || used_entries < 3
        || selector as usize != (used_entries - 2) * 8
    {
        return false;
    }

    let gdtr = unsafe { activation::read_current_gdtr() };
    let cs = unsafe { activation::read_current_cs_selector() };
    let ss = unsafe { activation::read_current_ss_selector() };
    let tr = unsafe { activation::read_current_tr_selector() };
    let ldtr = unsafe { activation::read_current_ldtr_selector() };
    #[cfg(any(
        feature = "qemu-user-mode-test",
        feature = "qemu-user-process-test",
        feature = "qemu-user-preempt-test",
        not(any(
            feature = "qemu-buddy-page-table-test",
            feature = "qemu-irq-entry-test",
            feature = "qemu-pm-clock-test"
        ))
    ))]
    let limit_entries = if USER_DESCRIPTORS_INSTALLED.load(Ordering::Acquire) {
        used_entries + 2
    } else {
        used_entries
    };
    #[cfg(not(any(
        feature = "qemu-user-mode-test",
        feature = "qemu-user-process-test",
        feature = "qemu-user-preempt-test",
        not(any(
            feature = "qemu-buddy-page-table-test",
            feature = "qemu-irq-entry-test",
            feature = "qemu-pm-clock-test"
        ))
    )))]
    let limit_entries = used_entries;
    let expected_limit = match limit_entries
        .checked_mul(8)
        .and_then(|bytes| bytes.checked_sub(1))
    {
        Some(limit) if limit <= u16::MAX as usize => limit as u16,
        _ => return false,
    };
    let expected_gdt_base = unsafe { core::ptr::addr_of!(ZYROS_GDT.0) as u64 };
    if gdtr.base() != expected_gdt_base
        || gdtr.limit() != expected_limit
        || cs != code_selector
        || ss != stack_selector
        || tr != selector
        || ldtr != 0
        || selector & 0x7 != 0
    {
        return false;
    }

    let descriptor_offset = selector as usize;
    if descriptor_offset
        .checked_add(16)
        .filter(|end| *end <= gdtr.limit() as usize + 1)
        .is_none()
    {
        return false;
    }
    let descriptor_index = descriptor_offset / 8;
    let gdt_ptr = unsafe { core::ptr::addr_of!(ZYROS_GDT.0).cast::<u64>() };
    let low = unsafe { gdt_ptr.add(descriptor_index).read_volatile() };
    let high = unsafe { gdt_ptr.add(descriptor_index + 1).read_volatile() };
    if ((low >> 40) & 0x0f) != TSS_BUSY_TYPE
        || low & (1 << 44) != 0
        || low & (0x3 << 45) != 0
        || low & (1 << 47) == 0
        || (low >> 52) & 0x7 != 0
    {
        return false;
    }
    let raw_limit = (low & 0xffff) | (((low >> 48) & 0x0f) << 16);
    if raw_limit != TSS_DESCRIPTOR_LIMIT || (low >> 55) & 1 != 0 {
        return false;
    }
    let descriptor_base = ((low >> 16) & 0xffff)
        | (((low >> 32) & 0xff) << 16)
        | (((low >> 56) & 0xff) << 24)
        | ((high & 0xffff_ffff) << 32);
    let tss_ptr = unsafe { core::ptr::addr_of!(ZYROS_TSS.0) };
    if descriptor_base != tss_ptr as u64 || high >> 32 != 0 {
        return false;
    }

    let rsp0 = unsafe { core::ptr::addr_of!((*tss_ptr).rsp[0]).read_unaligned() };
    let ist1 = unsafe { core::ptr::addr_of!((*tss_ptr).ist[0]).read_unaligned() };
    let iomap_base = unsafe { core::ptr::addr_of!((*tss_ptr).iomap_base).read_unaligned() };
    #[cfg(any(
        feature = "qemu-user-mode-test",
        feature = "qemu-user-process-test",
        feature = "qemu-user-preempt-test",
        not(any(
            feature = "qemu-buddy-page-table-test",
            feature = "qemu-irq-entry-test",
            feature = "qemu-pm-clock-test"
        ))
    ))]
    let expected_rsp0 = if USER_DESCRIPTORS_INSTALLED.load(Ordering::Acquire) {
        USER_ENTRY_RSP0.load(Ordering::Acquire)
    } else {
        core::ptr::addr_of!(__zyros_bootstrap_stack_top) as u64
    };
    #[cfg(not(any(
        feature = "qemu-user-mode-test",
        feature = "qemu-user-process-test",
        feature = "qemu-user-preempt-test",
        not(any(
            feature = "qemu-buddy-page-table-test",
            feature = "qemu-irq-entry-test",
            feature = "qemu-pm-clock-test"
        ))
    )))]
    let expected_rsp0 = core::ptr::addr_of!(__zyros_bootstrap_stack_top) as u64;
    #[cfg(any(
        feature = "qemu-user-mode-test",
        feature = "qemu-user-process-test",
        feature = "qemu-user-preempt-test",
        not(any(
            feature = "qemu-buddy-page-table-test",
            feature = "qemu-irq-entry-test",
            feature = "qemu-pm-clock-test"
        ))
    ))]
    if USER_DESCRIPTORS_INSTALLED.load(Ordering::Acquire) {
        // Window state: exact user descriptors after the TSS descriptor.
        let user_code = unsafe { gdt_ptr.add(used_entries).read_volatile() };
        let user_data = unsafe { gdt_ptr.add(used_entries + 1).read_volatile() };
        if user_code != crate::usermode::USER_CODE_DESCRIPTOR
            || user_data != crate::usermode::USER_DATA_DESCRIPTOR
            || expected_rsp0 == 0
        {
            return false;
        }
    }
    let (_, expected_ist1) = double_fault_ist_stack_range();

    size_of::<Tss64>() as u64 == TSS_BYTES
        && rsp0 == expected_rsp0
        && ist1 == expected_ist1
        && iomap_base as u64 == TSS_BYTES
}

/// UM-01 (ADR-080): append user code/data descriptors (DPL3) after
/// the TSS descriptor and reload GDTR with the extended limit.
/// Existing selector indices are preserved; no CS/SS reload is needed
/// because only the limit grows. Returns the selectors with RPL 3.
/// Caller: IF=0, single BSP, baseline contract valid.
#[cfg(any(
    feature = "qemu-user-mode-test",
    feature = "qemu-user-process-test",
    feature = "qemu-user-preempt-test",
    not(any(
        feature = "qemu-buddy-page-table-test",
        feature = "qemu-irq-entry-test",
        feature = "qemu-pm-clock-test"
    ))
))]
pub fn install_user_descriptors(entry_rsp0: u64) -> Option<(u16, u16)> {
    if entry_rsp0 == 0 || entry_rsp0 & 0xf != 0 {
        return None;
    }
    if !INITIALIZED.load(Ordering::Acquire)
        || USER_DESCRIPTORS_INSTALLED.load(Ordering::Acquire)
        || !active_contract_valid()
    {
        return None;
    }
    let used_entries = GDT_USED_ENTRIES.load(Ordering::Acquire) as usize;
    if used_entries + 2 > GDT_CAPACITY_ENTRIES {
        return None;
    }
    let gdt_ptr = unsafe { core::ptr::addr_of_mut!(ZYROS_GDT.0).cast::<u64>() };
    // Slots beyond the original limit must still be zero.
    let code_slot = unsafe { gdt_ptr.add(used_entries).read_volatile() };
    let data_slot = unsafe { gdt_ptr.add(used_entries + 1).read_volatile() };
    if code_slot != 0 || data_slot != 0 {
        return None;
    }
    unsafe {
        gdt_ptr
            .add(used_entries)
            .write_volatile(crate::usermode::USER_CODE_DESCRIPTOR);
        gdt_ptr
            .add(used_entries + 1)
            .write_volatile(crate::usermode::USER_DATA_DESCRIPTOR);
    }
    let gdtr = DescriptorTablePointer {
        limit: ((used_entries + 2) * 8 - 1) as u16,
        base: gdt_ptr as u64,
    };
    unsafe {
        asm!(
            "lgdt [{gdtr}]",
            gdtr = in(reg) &gdtr,
            options(readonly, nostack, preserves_flags)
        );
    }
    // Point rsp0 at the dedicated entry stack before publishing the
    // window state, so the contract never observes a half-installed
    // window. The bootstrap stack stays live underneath and must not
    // be overwritten by CPL3-to-CPL0 entry pushes.
    let tss_ptr = unsafe { core::ptr::addr_of_mut!(ZYROS_TSS.0) };
    unsafe {
        core::ptr::addr_of_mut!((*tss_ptr).rsp[0]).write_unaligned(entry_rsp0);
    }
    USER_ENTRY_RSP0.store(entry_rsp0, Ordering::Release);
    USER_DESCRIPTORS_INSTALLED.store(true, Ordering::Release);
    let readback_code = unsafe { gdt_ptr.add(used_entries).read_volatile() };
    let readback_data = unsafe { gdt_ptr.add(used_entries + 1).read_volatile() };
    let live_gdtr = unsafe { activation::read_current_gdtr() };
    if readback_code != crate::usermode::USER_CODE_DESCRIPTOR
        || readback_data != crate::usermode::USER_DATA_DESCRIPTOR
        || live_gdtr.limit() != gdtr.limit
        || live_gdtr.base() != gdtr.base
        || rsp0() != entry_rsp0
        || !active_contract_valid()
    {
        return None;
    }
    Some((
        (used_entries * 8) as u16 | 0x3,
        ((used_entries + 1) * 8) as u16 | 0x3,
    ))
}

/// UM-01: zero the user descriptor slots and restore the original
/// GDTR limit. The user context must already be dead; the selectors
/// were never loaded at CPL0.
#[cfg(any(
    feature = "qemu-user-mode-test",
    feature = "qemu-user-process-test",
    feature = "qemu-user-preempt-test",
    not(any(
        feature = "qemu-buddy-page-table-test",
        feature = "qemu-irq-entry-test",
        feature = "qemu-pm-clock-test"
    ))
))]
pub fn remove_user_descriptors() -> bool {
    if !USER_DESCRIPTORS_INSTALLED.load(Ordering::Acquire) {
        return false;
    }
    let used_entries = GDT_USED_ENTRIES.load(Ordering::Acquire) as usize;
    let gdt_ptr = unsafe { core::ptr::addr_of_mut!(ZYROS_GDT.0).cast::<u64>() };
    // Restore rsp0 to the bootstrap top while the window state is
    // still published, then zero slots and shrink the limit.
    let tss_ptr = unsafe { core::ptr::addr_of_mut!(ZYROS_TSS.0) };
    unsafe {
        core::ptr::addr_of_mut!((*tss_ptr).rsp[0])
            .write_unaligned(core::ptr::addr_of!(__zyros_bootstrap_stack_top) as u64);
    }
    unsafe {
        gdt_ptr.add(used_entries).write_volatile(0);
        gdt_ptr.add(used_entries + 1).write_volatile(0);
    }
    let gdtr = DescriptorTablePointer {
        limit: (used_entries * 8 - 1) as u16,
        base: gdt_ptr as u64,
    };
    unsafe {
        asm!(
            "lgdt [{gdtr}]",
            gdtr = in(reg) &gdtr,
            options(readonly, nostack, preserves_flags)
        );
    }
    USER_DESCRIPTORS_INSTALLED.store(false, Ordering::Release);
    USER_ENTRY_RSP0.store(0, Ordering::Release);
    let live_gdtr = unsafe { activation::read_current_gdtr() };
    live_gdtr.limit() == gdtr.limit
        && live_gdtr.base() == gdtr.base
        && unsafe { gdt_ptr.add(used_entries).read_volatile() } == 0
        && unsafe { gdt_ptr.add(used_entries + 1).read_volatile() } == 0
        && rsp0() == bootstrap_rsp0()
        && active_contract_valid()
}

/// UM-01: current TSS rsp0.
#[cfg(any(
    feature = "qemu-user-mode-test",
    feature = "qemu-user-process-test",
    feature = "qemu-user-preempt-test",
    not(any(
        feature = "qemu-buddy-page-table-test",
        feature = "qemu-irq-entry-test",
        feature = "qemu-pm-clock-test"
    ))
))]
pub fn rsp0() -> u64 {
    let tss_ptr = unsafe { core::ptr::addr_of!(ZYROS_TSS.0) };
    unsafe { core::ptr::addr_of!((*tss_ptr).rsp[0]).read_unaligned() }
}

/// UM-01: bootstrap stack top (baseline rsp0).
#[cfg(any(
    feature = "qemu-user-mode-test",
    feature = "qemu-user-process-test",
    feature = "qemu-user-preempt-test",
    not(any(
        feature = "qemu-buddy-page-table-test",
        feature = "qemu-irq-entry-test",
        feature = "qemu-pm-clock-test"
    ))
))]
pub fn bootstrap_rsp0() -> u64 {
    core::ptr::addr_of!(__zyros_bootstrap_stack_top) as u64
}

/// Audit the active-root backing for the live IDT, GDT, TSS, and IST1 stack
/// before the final IST1 IDT is installed. Every touched page must be supervisor
/// RW/NX.
pub fn audit_active_mappings(inspector: &PageTableInspector<'_>) -> Result<(), &'static str> {
    if !active_contract_valid() {
        return Err("the live GDT/TSS descriptor contract is invalid");
    }
    let idtr = unsafe { activation::read_current_idtr() };
    let gdtr = unsafe { activation::read_current_gdtr() };
    let idt_length = idtr.limit() as u64 + 1;
    let gdt_length = gdtr.limit() as u64 + 1;
    let (tss_base, tss_length) = tss_range();
    let (ist_start, ist_end) = double_fault_ist_stack_range();
    let ist_length = ist_end
        .checked_sub(ist_start)
        .ok_or("the Double Fault IST1 stack range is invalid")?;

    audit_active_rw_nx_range(inspector, idtr.base(), idt_length)
        .map_err(|_| "the active kernel IDT is not supervisor RW/NX")?;
    audit_active_rw_nx_range(inspector, gdtr.base(), gdt_length)
        .map_err(|_| "the active kernel GDT is not supervisor RW/NX")?;
    audit_active_rw_nx_range(inspector, tss_base, tss_length)
        .map_err(|_| "the active kernel TSS is not supervisor RW/NX")?;
    audit_active_rw_nx_range(inspector, ist_start, ist_length)
        .map_err(|_| "the active Double Fault IST1 stack is not supervisor RW/NX")?;
    Ok(())
}

fn audit_active_rw_nx_range(
    inspector: &PageTableInspector<'_>,
    start: u64,
    length: u64,
) -> Result<(), ()> {
    const PAGE_BYTES: u64 = 4096;
    if length == 0 {
        return Err(());
    }
    let end = start.checked_add(length).ok_or(())?;
    let mut page = start & !(PAGE_BYTES - 1);
    let last_page = (end - 1) & !(PAGE_BYTES - 1);
    loop {
        let translation = inspector
            .translate(VirtualAddress::new(page))
            .map_err(|_| ())?
            .ok_or(())?;
        let permissions = translation.permissions();
        if !permissions.is_writable()
            || permissions.is_executable()
            || permissions.is_user_accessible()
        {
            return Err(());
        }
        if page == last_page {
            break;
        }
        page = page.checked_add(PAGE_BYTES).ok_or(())?;
    }
    Ok(())
}

/// Return the virtual range occupied by the active kernel-owned TSS.
pub fn tss_range() -> (u64, u64) {
    let base = unsafe { core::ptr::addr_of!(ZYROS_TSS.0) as u64 };
    (base, TSS_BYTES)
}

/// Return the half-open virtual range of the dedicated Double Fault IST1 stack.
pub fn double_fault_ist_stack_range() -> (u64, u64) {
    let start = unsafe { core::ptr::addr_of!(DOUBLE_FAULT_IST_STACK.0) as u64 };
    (start, start + IST_STACK_BYTES as u64)
}

/// Return the current IST1 stack top configured in the live TSS.
pub fn double_fault_ist1_top() -> u64 {
    let tss_ptr = unsafe { core::ptr::addr_of!(ZYROS_TSS.0) };
    unsafe { core::ptr::addr_of!((*tss_ptr).ist[0]).read_unaligned() }
}

/// Pure descriptor-encoding contract test, safe to run before loading the GDT.
pub fn test_descriptor_contract() -> bool {
    let base = 0xffff_8000_1234_5678u64;
    let (low, high) = match encode_tss_descriptor(base, TSS_DESCRIPTOR_LIMIT) {
        Ok(descriptor) => descriptor,
        Err(_) => return false,
    };
    let decoded_base = ((low >> 16) & 0xffff)
        | (((low >> 32) & 0xff) << 16)
        | (((low >> 56) & 0xff) << 24)
        | ((high & 0xffff_ffff) << 32);
    let raw_limit = (low & 0xffff) | (((low >> 48) & 0x0f) << 16);
    if decoded_base != base
        || raw_limit != TSS_DESCRIPTOR_LIMIT
        || ((low >> 40) & 0x0f) != TSS_AVAILABLE_TYPE
        || low & (1 << 47) == 0
        || high >> 32 != 0
    {
        return false;
    }

    // LTR changes the available 64-bit TSS descriptor type to busy in memory.
    let busy = (low & !(0x0f << 40)) | (TSS_BUSY_TYPE << 40);
    ((busy >> 40) & 0x0f) == TSS_BUSY_TYPE
        && encode_tss_descriptor(0, TSS_DESCRIPTOR_LIMIT).is_err()
        && encode_tss_descriptor(base, 102).is_err()
        && encode_tss_descriptor(0x0100_8000_0000_0000, TSS_DESCRIPTOR_LIMIT).is_err()
}

fn encode_tss_descriptor(base: u64, limit: u64) -> Result<(u64, u64), &'static str> {
    if base == 0 || !is_canonical_any(base) {
        return Err("TSS base is null or non-canonical");
    }
    if limit != TSS_DESCRIPTOR_LIMIT || base.checked_add(TSS_BYTES).is_none() {
        return Err("TSS descriptor must cover exactly the 104-byte fixed TSS");
    }

    let low = (limit & 0xffff)
        | ((base & 0x00ff_ffff) << 16)
        | (TSS_AVAILABLE_TYPE << 40)
        | (1 << 47)
        | (((limit >> 16) & 0x0f) << 48)
        | (((base >> 24) & 0xff) << 56);
    let high = (base >> 32) & 0xffff_ffff;
    Ok((low, high))
}

fn is_canonical_any(address: u64) -> bool {
    is_canonical(address, 48) || is_canonical(address, 57)
}

fn is_canonical(address: u64, linear_address_bits: u8) -> bool {
    let lower_mask = (1u64 << linear_address_bits) - 1;
    let upper_mask = !lower_mask;
    let sign_bit = 1u64 << (linear_address_bits - 1);
    let expected_upper = if address & sign_bit == 0 {
        0
    } else {
        upper_mask
    };
    address & upper_mask == expected_upper
}
