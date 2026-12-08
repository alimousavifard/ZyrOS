// SPDX-License-Identifier: MIT OR Apache-2.0
#![no_std]
#![no_main]

use core::arch::asm;
use core::panic::PanicInfo;

const BOOTSTRAP_STACK_BYTES: usize = 64 * 1024;
const BOOTSTRAP_STACK_FILL_PATTERN: u64 = 0xA55A_A55A_A55A_A55A;

// Limine enters at _start using a bootloader-owned stack. Switch immediately
// to a kernel-owned stack before entering Rust, so every subsequent stack page
// has linker-defined bounds and can be audited as part of the kernel image.
core::arch::global_asm!(
    r#"
    .section .text._start,"ax"
    .global _start
    .type _start, @function
_start:
        cli
        cld
        // Paint the complete bootstrap stack before using it. The x86-64
        // backend scans this pattern later to report conservative high-water
        // usage and verify the reserved bottom canary zone.
        lea rdi, [rip + __zyros_bootstrap_stack_start]
        mov ecx, {stack_words}
        mov rax, {stack_pattern}
        rep stosq
        lea rsp, [rip + __zyros_bootstrap_stack_top]
        and rsp, -16
        xor rbp, rbp
        call zyros_kernel_main

.Lzyros_bootstrap_halt:
        cli
        hlt
        jmp .Lzyros_bootstrap_halt
    .size _start, .-_start
    "#,
    stack_words = const BOOTSTRAP_STACK_BYTES / 8,
    stack_pattern = const BOOTSTRAP_STACK_FILL_PATTERN,
);

extern "C" {
    fn _start();
}

#[allow(dead_code)]
#[repr(C, align(4096))]
struct BootstrapStack([u8; BOOTSTRAP_STACK_BYTES]);

#[used]
#[link_section = ".bootstrap_stack"]
static mut ZYROS_BOOTSTRAP_STACK: BootstrapStack = BootstrapStack([0; BOOTSTRAP_STACK_BYTES]);

mod arch;
mod boot;
mod memory;

// One-shot authority for the machine's single boot-time physical-memory domain.
static ZYROS_PHYSICAL_MEMORY_DOMAIN_OWNER: memory::PhysicalMemoryDomainOwner =
    memory::PhysicalMemoryDomainOwner::new();

const MEMORY_RESERVATION_CAPACITY: usize = 1024;
const PMM_FREE_STORAGE_CAPACITY: usize = 640;
const PMM_RESTORED_FREE_STORAGE_CAPACITY: usize = 640;
const ACTIVE_PAGE_TABLE_FRAME_CAPACITY: usize = 128;

// Fixed, kernel-owned metadata storage. It is placed in the linker-defined
// writable image and is itself covered by the KernelImage reservations built
// before the physical frame allocator is enabled.
#[used]
#[link_section = ".bss.zyros_memory_reservations"]
static mut ZYROS_MEMORY_RESERVATION_STORAGE: core::mem::MaybeUninit<
    [memory::MemoryReservationSlot; MEMORY_RESERVATION_CAPACITY],
> = core::mem::MaybeUninit::uninit();

// Large, fixed-capacity boot workspaces belong to writable kernel-image BSS,
// not to the bounded bootstrap stack. Their exact ranges are still inventoried
// and reserved as allocator metadata before the PMM can issue frames.
#[used]
#[link_section = ".bss.zyros_pmm_free_storage"]
static mut ZYROS_PMM_FREE_STORAGE: [u64; PMM_FREE_STORAGE_CAPACITY] =
    [0; PMM_FREE_STORAGE_CAPACITY];

#[used]
#[link_section = ".bss.zyros_pmm_restored_free_storage"]
static mut ZYROS_PMM_RESTORED_FREE_STORAGE: [u64; PMM_RESTORED_FREE_STORAGE_CAPACITY] =
    [0; PMM_RESTORED_FREE_STORAGE_CAPACITY];

#[used]
#[link_section = ".bss.zyros_active_page_table_frames"]
static mut ZYROS_ACTIVE_PAGE_TABLE_FRAME_STORAGE:
    [arch::x86_64::paging_inspect::PageTableFrameRecord; ACTIVE_PAGE_TABLE_FRAME_CAPACITY] =
    [arch::x86_64::paging_inspect::PageTableFrameRecord::EMPTY;
        ACTIVE_PAGE_TABLE_FRAME_CAPACITY];

// Bounded boot-time workspaces for source-derived Buddy planning and
// construction. These arrays live inside the linker-owned kernel image and are
// therefore excluded from the PMM by the existing KernelImage reservation.
// The 256 MiB QEMU profile fits within these capacities; larger memory maps
// safely retain PMM as the active allocator until a dynamic metadata arena is
// implemented. The descriptor arenas are preparation for the late-boot batch
// activation; they do not themselves activate Buddy or change ownership.
const BUDDY_FREE_BLOCK_STORAGE_CAPACITY: usize = 65_536;
const BUDDY_BITMAP_STORAGE_CAPACITY: usize = 2_048;
const BUDDY_ZONE_PLAN_CAPACITY: usize = 128;
const BUDDY_ZONE_CLAIM_WORD_CAPACITY: usize =
    (BUDDY_ZONE_PLAN_CAPACITY + usize::BITS as usize - 1) / usize::BITS as usize;
const BUDDY_DESCRIPTOR_STORAGE_WORDS: usize = 8_192;

// Raw, page-aligned descriptor arenas for the next late-boot batch activation.
// They are deliberately byte storage: the concrete prepared/committed allocator
// types carry boot-local lifetimes and are initialized only after the exact
// handoff domain and claim set exist. Before casting, the activation path must
// check size_of::<T>() * zone_count, align_of::<T>(), and the storage capacity.
#[repr(C, align(4096))]
struct BuddyDescriptorStorage([core::mem::MaybeUninit<u64>; BUDDY_DESCRIPTOR_STORAGE_WORDS]);

#[used]
#[link_section = ".bss.zyros_buddy_prepared_descriptors"]
static mut ZYROS_BUDDY_PREPARED_DESCRIPTOR_STORAGE: BuddyDescriptorStorage =
    BuddyDescriptorStorage([core::mem::MaybeUninit::uninit(); BUDDY_DESCRIPTOR_STORAGE_WORDS]);

#[used]
#[link_section = ".bss.zyros_buddy_committed_descriptors"]
static mut ZYROS_BUDDY_COMMITTED_DESCRIPTOR_STORAGE: BuddyDescriptorStorage =
    BuddyDescriptorStorage([core::mem::MaybeUninit::uninit(); BUDDY_DESCRIPTOR_STORAGE_WORDS]);

#[used]
#[link_section = ".bss.zyros_buddy_zone_plans"]
static mut ZYROS_BUDDY_ZONE_PLAN_STORAGE: [memory::MemoryZonePlan; BUDDY_ZONE_PLAN_CAPACITY] =
    [memory::MemoryZonePlan::EMPTY; BUDDY_ZONE_PLAN_CAPACITY];

#[used]
#[link_section = ".bss.zyros_buddy_zone_claims"]
static mut ZYROS_BUDDY_ZONE_CLAIM_STORAGE: [core::sync::atomic::AtomicUsize;
    BUDDY_ZONE_CLAIM_WORD_CAPACITY] =
    [const { core::sync::atomic::AtomicUsize::new(0) }; BUDDY_ZONE_CLAIM_WORD_CAPACITY];

#[used]
#[link_section = ".bss.zyros_buddy_free_blocks"]
static mut ZYROS_BUDDY_FREE_BLOCK_STORAGE: [memory::BuddyFreeBlockSlot;
    BUDDY_FREE_BLOCK_STORAGE_CAPACITY] =
    [memory::BuddyFreeBlockSlot::EMPTY; BUDDY_FREE_BLOCK_STORAGE_CAPACITY];

#[used]
#[link_section = ".bss.zyros_buddy_bitmap"]
static mut ZYROS_BUDDY_BITMAP_STORAGE: [u64; BUDDY_BITMAP_STORAGE_CAPACITY] =
    [0; BUDDY_BITMAP_STORAGE_CAPACITY];

// The complete kernel-image mapping audit now covers the bounded Buddy
// metadata arrays as part of the writable KernelImage segment. Keep its
// descriptor workspace out of the 64 KiB bootstrap stack.
const CRITICAL_MAPPING_CAPACITY: usize = 1_024;

#[used]
#[link_section = ".bss.zyros_critical_mapping_workspace"]
static mut ZYROS_CRITICAL_MAPPING_WORKSPACE: [arch::x86_64::activation::CriticalMapping;
    CRITICAL_MAPPING_CAPACITY] = [arch::x86_64::activation::CriticalMapping::new(
    arch::x86_64::activation::CriticalMappingRole::KernelCode,
    memory::VirtualAddress::new(0),
); CRITICAL_MAPPING_CAPACITY];

#[used]
#[link_section = ".bss.zyros_critical_page_workspace"]
static mut ZYROS_CRITICAL_PAGE_WORKSPACE: [u64; CRITICAL_MAPPING_CAPACITY] =
    [0; CRITICAL_MAPPING_CAPACITY];

// Limine protocol markers and base revision tag.
#[used]
#[link_section = ".limine_requests_start"]
static LIMINE_REQUESTS_START: [u64; 4] = [
    0xf6b8_f4b3_9de7_d1ae,
    0xfab9_1a69_40fc_b9cf,
    0x785c_6ed0_15d3_e316,
    0x181e_920a_7852_b9d9,
];

#[used]
#[link_section = ".limine_requests"]
static mut LIMINE_BASE_REVISION: [u64; 3] = [0xf956_2b2d_5c95_a6c8, 0x6a7b_3849_4453_6bdc, 5];

const LIMINE_BASE_REVISION_MAGIC2: u64 = 0x6a7b_3849_4453_6bdc;
const MINIMUM_LIMINE_BASE_REVISION: u64 = 5;

/// Read the bootloader-updated Limine base-revision tag without allowing the
/// compiler to fold the boot-time fields back to their initial constants.
fn loaded_limine_base_revision() -> Option<u64> {
    let tag = core::ptr::addr_of!(LIMINE_BASE_REVISION).cast::<u64>();
    let loaded_revision = unsafe { tag.add(1).read_volatile() };
    let request_status = unsafe { tag.add(2).read_volatile() };

    if request_status == 0
        && loaded_revision != LIMINE_BASE_REVISION_MAGIC2
        && loaded_revision >= MINIMUM_LIMINE_BASE_REVISION
    {
        Some(loaded_revision)
    } else {
        None
    }
}

#[used]
#[link_section = ".limine_requests_end"]
static LIMINE_REQUESTS_END: [u64; 2] = [0xadc0_e053_1bb1_0d03, 0x9572_709f_3176_4c62];

/// Write directly to QEMU's x86 debug console (I/O port 0xE9).
/// This is independent of COM1 initialization and gives CI an early marker.
#[inline]
fn debugcon_write_str(message: &str) {
    for byte in message.bytes() {
        unsafe {
            asm!(
                "out dx, al",
                in("dx") 0x00e9u16,
                in("al") byte,
                options(nomem, nostack, preserves_flags)
            );
        }
    }
}

/// Report a bootstrap-stack audit failure with the exact RSP and linker bounds.
/// This deliberately fails closed: diagnostics never relax the stack check.
#[inline(always)]
fn report_bootstrap_stack_audit_failure(
    context: &'static str,
    error: arch::x86_64::stack::BootstrapStackAuditFailure,
) -> ! {
    arch::x86_64::serial::write_str("[FAIL] Bootstrap stack watermark audit ");
    arch::x86_64::serial::write_str(context);
    arch::x86_64::serial::write_str(": ");
    arch::x86_64::serial::write_str(error.as_str());
    arch::x86_64::serial::write_str("\r\n");

    if let Some(pointer) = error.pointer_diagnostic() {
        let current_rsp = pointer.current_rsp();
        let start = pointer.start();
        let end = pointer.end();
        let canary_end = pointer.canary_end();

        arch::x86_64::serial::write_str("[STACK-DIAG] rsp=");
        arch::x86_64::serial::write_hex_u64(current_rsp);
        arch::x86_64::serial::write_str(" start=");
        arch::x86_64::serial::write_hex_u64(start);
        arch::x86_64::serial::write_str(" end=");
        arch::x86_64::serial::write_hex_u64(end);
        arch::x86_64::serial::write_str(" canary_end=");
        arch::x86_64::serial::write_hex_u64(canary_end);
        arch::x86_64::serial::write_str(" stack_bytes=");
        arch::x86_64::serial::write_dec_u64(end - start);
        arch::x86_64::serial::write_str("\r\n");

        arch::x86_64::serial::write_str("[STACK-DIAG] relation=");
        if current_rsp < start {
            arch::x86_64::serial::write_str("below_start bytes_below_start=");
            arch::x86_64::serial::write_dec_u64(start - current_rsp);
        } else if current_rsp <= canary_end {
            arch::x86_64::serial::write_str("inside_canary bytes_into_canary=");
            arch::x86_64::serial::write_dec_u64(current_rsp - start);
        } else if current_rsp >= end {
            arch::x86_64::serial::write_str("above_end bytes_above_end=");
            arch::x86_64::serial::write_dec_u64(current_rsp - end);
        } else {
            arch::x86_64::serial::write_str("inside_usable_range offset_from_start=");
            arch::x86_64::serial::write_dec_u64(current_rsp - start);
        }
        arch::x86_64::serial::write_str("\r\n");

        if current_rsp <= end {
            arch::x86_64::serial::write_str("[STACK-DIAG] depth_from_top_bytes=");
            arch::x86_64::serial::write_dec_u64(end - current_rsp);
            arch::x86_64::serial::write_str("\r\n");
        }
    }

    debugcon_write_str("[DEBUG] ZYROS_BOOTSTRAP_STACK_WATERMARK_FAILED\r\n");
    arch::x86_64::halt_forever();
}

/// Allocate one frame for a bounded boot-time smoke test or stop with a useful diagnostic.
fn allocate_frame_or_halt<'a, S: memory::MemoryRegionSource>(
    allocator: &mut memory::PhysicalFrameAllocator<'a, S>,
    context: &'static str,
    debug_marker: &'static str,
) -> memory::PhysicalFrame<'a> {
    match allocator.allocate_frame() {
        Ok(Some(frame)) => frame,
        Ok(None) => {
            arch::x86_64::serial::write_str("[FAIL] ");
            arch::x86_64::serial::write_str(context);
            arch::x86_64::serial::write_str(": no allocatable frame available\r\n");
            debugcon_write_str(debug_marker);
            arch::x86_64::halt_forever();
        }
        Err(error) => {
            arch::x86_64::serial::write_str("[FAIL] ");
            arch::x86_64::serial::write_str(context);
            arch::x86_64::serial::write_str(": ");
            arch::x86_64::serial::write_str(error.as_str());
            arch::x86_64::serial::write_str("\r\n");
            debugcon_write_str(debug_marker);
            arch::x86_64::halt_forever();
        }
    }
}

fn candidate_range_matches_active(
    active: &arch::x86_64::paging_inspect::PageTableInspector<'_>,
    candidate: &mut arch::x86_64::paging_build::DetachedPageTable<'_, '_, '_>,
    virtual_start: u64,
    byte_length: u64,
) -> bool {
    const PAGE_BYTES: u64 = 4096;
    if byte_length == 0 {
        return false;
    }
    let end = match virtual_start.checked_add(byte_length) {
        Some(value) => value,
        None => return false,
    };
    let mut page = virtual_start & !(PAGE_BYTES - 1);
    let end_page = match end.checked_add(PAGE_BYTES - 1) {
        Some(value) => value & !(PAGE_BYTES - 1),
        None => return false,
    };
    while page < end_page {
        let active_translation = match active.translate(memory::VirtualAddress::new(page)) {
            Ok(Some(value)) => value,
            _ => return false,
        };
        let candidate_translation = match candidate.translate(memory::VirtualAddress::new(page)) {
            Ok(Some(value)) => value,
            _ => return false,
        };
        if (active_translation.physical_address().value() & !(PAGE_BYTES - 1))
            != (candidate_translation.physical_address().value() & !(PAGE_BYTES - 1))
            || candidate_translation.is_executable()
            || candidate_translation.is_user_accessible()
            || candidate_translation.is_writable() != active_translation.permissions().is_writable()
        {
            return false;
        }
        page = match page.checked_add(PAGE_BYTES) {
            Some(value) => value,
            None => return false,
        };
    }
    true
}

fn candidate_hhdm_frame_is_safe(
    candidate: &mut arch::x86_64::paging_build::DetachedPageTable<'_, '_, '_>,
    hhdm_offset: u64,
    physical_address: u64,
) -> bool {
    let virtual_address = match hhdm_offset.checked_add(physical_address) {
        Some(value) => value,
        None => return false,
    };
    match candidate.translate(memory::VirtualAddress::new(virtual_address)) {
        Ok(Some(translation)) => {
            translation.physical_address().value() == physical_address
                && translation.is_writable()
                && !translation.is_executable()
                && !translation.is_user_accessible()
        }
        _ => false,
    }
}

fn append_critical_range_or_halt(
    workspace: &mut [arch::x86_64::activation::CriticalMapping],
    count: &mut usize,
    role: arch::x86_64::activation::CriticalMappingRole,
    virtual_start: u64,
    byte_length: u64,
    context: &'static str,
) {
    if let Err(error) = arch::x86_64::activation::append_critical_range(
        workspace,
        count,
        role,
        virtual_start,
        byte_length,
    ) {
        arch::x86_64::serial::write_str("[FAIL] ");
        arch::x86_64::serial::write_str(context);
        arch::x86_64::serial::write_str(": ");
        arch::x86_64::serial::write_str(error.as_str());
        arch::x86_64::serial::write_str("\r\n");
        debugcon_write_str("[DEBUG] ZYROS_COMPLETE_KERNEL_ADDRESS_SPACE_FAILED\r\n");
        arch::x86_64::halt_forever();
    }
}

#[derive(Clone, Copy)]
struct BuddyBatchPreflightReport {
    zone_count: usize,
    total_frames: u64,
    free_block_slots: usize,
    bitmap_words: usize,
    prepared_slot_bytes: usize,
    prepared_storage_bytes: usize,
    committed_slot_bytes: usize,
    committed_storage_bytes: usize,
}

#[derive(Clone, Copy)]
enum BuddyBatchPreflightError {
    InvalidPlanSet,
    WorkspaceCapacity,
    Claim,
    Preparation,
    ManagerValidation,
    ClaimLeak,
}

impl BuddyBatchPreflightError {
    const fn as_str(self) -> &'static str {
        match self {
            Self::InvalidPlanSet => "Buddy batch plan set is empty or inconsistent",
            Self::WorkspaceCapacity => {
                "Buddy batch metadata or descriptor workspace is too small or misaligned"
            }
            Self::Claim => "Buddy batch could not acquire every source-derived zone claim",
            Self::Preparation => "Buddy batch could not prepare every source-derived zone",
            Self::ManagerValidation => {
                "PreparedClaimedBuddyZoneManager rejected the complete prepared set"
            }
            Self::ClaimLeak => "Buddy batch cleanup left one or more zone claims active",
        }
    }
}

/// Construct every source-derived Buddy zone at once and validate the complete
/// prepared set. Rehearsal callers set `retain_prepared_batch=false`, causing
/// every claim to be dropped before PMM restoration. The final C1 caller sets
/// it to true and receives the still-reversible prepared manager for commit.
///
/// The descriptor arenas contain raw `MaybeUninit<u64>` storage. The prepared
/// Option slots are initialized to `None` before a typed slice is formed.
/// Committed output slots remain `MaybeUninit` until the manager's infallible
/// commit moves every prepared allocator into the complete output prefix.
fn prepare_buddy_batch_preflight<'zones, 'claim, 'set, 'workspace, 'source, S>(
    claim_set: &'claim memory::frame::BuddyZonePlanClaimSet<'set, 'source, S>,
    free_blocks_storage: &'workspace mut [memory::BuddyFreeBlockSlot],
    bitmap_storage: &'workspace mut [u64],
    prepared_descriptor_storage: &'zones mut [core::mem::MaybeUninit<u64>],
    committed_descriptor_storage: &'zones mut [core::mem::MaybeUninit<u64>],
    retain_prepared_batch: bool,
) -> Result<
    (
        Option<
            memory::frame::PreparedClaimedBuddyZoneManager<
                'zones,
                'claim,
                'set,
                'workspace,
                'source,
                S,
            >,
        >,
        BuddyBatchPreflightReport,
    ),
    BuddyBatchPreflightError,
>
where
    S: memory::MemoryRegionSource,
{
    type Prepared<'claim, 'set, 'workspace, 'source, S: memory::MemoryRegionSource> =
        memory::PreparedClaimedBuddyAllocator<'claim, 'set, 'workspace, 'source, S>;
    type Committed<'claim, 'set, 'workspace, 'source, S: memory::MemoryRegionSource> =
        memory::frame::ClaimedBuddyAllocator<'claim, 'set, 'workspace, 'source, S>;

    let zone_count = claim_set.plan_count();
    let summary = claim_set.summary();
    if zone_count == 0 || summary.zone_count() != zone_count {
        return Err(BuddyBatchPreflightError::InvalidPlanSet);
    }

    let prepared_slot_size =
        core::mem::size_of::<Option<Prepared<'claim, 'set, 'workspace, 'source, S>>>();
    let committed_slot_size = core::mem::size_of::<
        core::mem::MaybeUninit<Committed<'claim, 'set, 'workspace, 'source, S>>,
    >();
    let prepared_required_bytes = prepared_slot_size
        .checked_mul(zone_count)
        .ok_or(BuddyBatchPreflightError::WorkspaceCapacity)?;
    let committed_required_bytes = committed_slot_size
        .checked_mul(zone_count)
        .ok_or(BuddyBatchPreflightError::WorkspaceCapacity)?;
    let prepared_capacity_bytes = core::mem::size_of_val(prepared_descriptor_storage);
    let committed_capacity_bytes = core::mem::size_of_val(committed_descriptor_storage);

    let prepared_base = prepared_descriptor_storage.as_mut_ptr();
    let committed_base = committed_descriptor_storage.as_mut_ptr();
    let prepared_alignment =
        core::mem::align_of::<Option<Prepared<'claim, 'set, 'workspace, 'source, S>>>();
    let committed_alignment = core::mem::align_of::<
        core::mem::MaybeUninit<Committed<'claim, 'set, 'workspace, 'source, S>>,
    >();

    if summary.full_capacity_free_block_slots() > free_blocks_storage.len()
        || summary.required_bitmap_words() > bitmap_storage.len()
        || prepared_required_bytes > prepared_capacity_bytes
        || committed_required_bytes > committed_capacity_bytes
        || (prepared_base as usize) % prepared_alignment != 0
        || (committed_base as usize) % committed_alignment != 0
    {
        return Err(BuddyBatchPreflightError::WorkspaceCapacity);
    }

    let prepared_slots_ptr =
        prepared_base.cast::<Option<Prepared<'claim, 'set, 'workspace, 'source, S>>>();
    let committed_slots_ptr = committed_base
        .cast::<core::mem::MaybeUninit<Committed<'claim, 'set, 'workspace, 'source, S>>>();

    // SAFETY: capacity and alignment were checked above. Every Option slot is
    // initialized before a reference to the typed slice is created.
    for index in 0..zone_count {
        unsafe {
            prepared_slots_ptr.add(index).write(None);
        }
    }

    let free_blocks_base = free_blocks_storage.as_mut_ptr();
    let free_blocks_capacity = free_blocks_storage.len();
    let bitmap_base = bitmap_storage.as_mut_ptr();
    let bitmap_capacity = bitmap_storage.len();

    let mut free_block_cursor = 0usize;
    let mut bitmap_cursor = 0usize;

    let preparation_result = (|| -> Result<(), BuddyBatchPreflightError> {
        // SAFETY: the slots were initialized to None above, and this mutable
        // slice is the only typed access to the prepared descriptor arena.
        let prepared_slots =
            unsafe { core::slice::from_raw_parts_mut(prepared_slots_ptr, zone_count) };

        for index in 0..zone_count {
            let claim = claim_set
                .claim(index)
                .map_err(|_| BuddyBatchPreflightError::Claim)?;
            let plan = claim.plan();

            let free_slot_count = plan
                .full_capacity_free_block_slots()
                .filter(|count| *count > 0)
                .ok_or(BuddyBatchPreflightError::WorkspaceCapacity)?;
            let bitmap_word_count = plan
                .required_bitmap_words()
                .filter(|count| *count > 0)
                .ok_or(BuddyBatchPreflightError::WorkspaceCapacity)?;

            let free_block_end = free_block_cursor
                .checked_add(free_slot_count)
                .filter(|end| *end <= free_blocks_capacity)
                .ok_or(BuddyBatchPreflightError::WorkspaceCapacity)?;
            let bitmap_end = bitmap_cursor
                .checked_add(bitmap_word_count)
                .filter(|end| *end <= bitmap_capacity)
                .ok_or(BuddyBatchPreflightError::WorkspaceCapacity)?;

            // SAFETY: checked monotonic cursors partition the free-block and
            // bitmap arrays into disjoint per-zone slices. Each prepared
            // allocator retains only its own pair of slices.
            let free_blocks: &'workspace mut [memory::BuddyFreeBlockSlot] = unsafe {
                core::slice::from_raw_parts_mut(
                    free_blocks_base.add(free_block_cursor),
                    free_slot_count,
                )
            };
            let bitmap: &'workspace mut [u64] = unsafe {
                core::slice::from_raw_parts_mut(bitmap_base.add(bitmap_cursor), bitmap_word_count)
            };

            let prepared = claim
                .prepare_buddy_allocator(free_blocks, bitmap)
                .map_err(|_| BuddyBatchPreflightError::Preparation)?;
            if prepared.plan() != plan {
                drop(prepared);
                return Err(BuddyBatchPreflightError::Preparation);
            }

            prepared_slots[index] = Some(prepared);
            free_block_cursor = free_block_end;
            bitmap_cursor = bitmap_end;
        }

        if free_block_cursor != summary.full_capacity_free_block_slots()
            || bitmap_cursor != summary.required_bitmap_words()
        {
            return Err(BuddyBatchPreflightError::WorkspaceCapacity);
        }
        Ok(())
    })();

    if let Err(error) = preparation_result {
        // SAFETY: no manager borrows the descriptor slice yet. Every initialized
        // Some slot is taken and dropped, releasing its reversible claim.
        let prepared_slots =
            unsafe { core::slice::from_raw_parts_mut(prepared_slots_ptr, zone_count) };
        for slot in prepared_slots.iter_mut() {
            drop(slot.take());
        }
        return Err(error);
    }

    // SAFETY: every prepared slot is Some and committed storage has sufficient
    // capacity/alignment. MaybeUninit slots are valid before initialization.
    let manager_result = unsafe {
        let prepared_slots = core::slice::from_raw_parts_mut(prepared_slots_ptr, zone_count);
        let committed_slots = core::slice::from_raw_parts_mut(committed_slots_ptr, zone_count);
        memory::PreparedClaimedBuddyZoneManager::new(prepared_slots, committed_slots)
    };

    let manager = match manager_result {
        Ok(manager) => manager,
        Err(_) => {
            // `new` performs all checks before returning Err and does not
            // consume any prepared slot or initialize a committed output.
            let prepared_slots =
                unsafe { core::slice::from_raw_parts_mut(prepared_slots_ptr, zone_count) };
            for slot in prepared_slots.iter_mut() {
                drop(slot.take());
            }
            return Err(BuddyBatchPreflightError::ManagerValidation);
        }
    };

    if manager.zone_count() != zone_count
        || manager.total_frames() != summary.frame_count()
        || claim_set.claimed_count() != zone_count
    {
        drop(manager);
        // SAFETY: the prepared manager has been dropped, so its exclusive
        // descriptor borrow has ended. Release every reversible plan claim.
        let prepared_slots =
            unsafe { core::slice::from_raw_parts_mut(prepared_slots_ptr, zone_count) };
        for slot in prepared_slots.iter_mut() {
            drop(slot.take());
        }
        return Err(BuddyBatchPreflightError::ClaimLeak);
    }

    let report = BuddyBatchPreflightReport {
        zone_count,
        total_frames: summary.frame_count(),
        free_block_slots: free_block_cursor,
        bitmap_words: bitmap_cursor,
        prepared_slot_bytes: prepared_slot_size,
        prepared_storage_bytes: prepared_required_bytes,
        committed_slot_bytes: committed_slot_size,
        committed_storage_bytes: committed_required_bytes,
    };
    if retain_prepared_batch {
        return Ok((Some(manager), report));
    }

    // The reversible rehearsal deliberately drops the complete manager and
    // every prepared zone before the claim set is released and PMM restored.
    drop(manager);
    let prepared_slots = unsafe { core::slice::from_raw_parts_mut(prepared_slots_ptr, zone_count) };
    for slot in prepared_slots.iter_mut() {
        drop(slot.take());
    }
    if claim_set.claimed_count() != 0 {
        return Err(BuddyBatchPreflightError::ClaimLeak);
    }
    Ok((None, report))
}
/// Translate a virtual byte range through the active page tables and add
/// one reservation record for every physical 4 KiB page it touches.
fn reserve_virtual_range(
    inspector: &arch::x86_64::paging_inspect::PageTableInspector<'_>,
    registry: &mut memory::MemoryReservationRegistry<'_>,
    virtual_start: u64,
    byte_length: u64,
    kind: memory::MemoryReservationKind,
    owner: memory::MemoryReservationOwner,
    lifetime: memory::ReservationLifetime,
) -> Result<u64, &'static str> {
    const PAGE_BYTES: u64 = 4096;
    const PAGE_MASK: u64 = PAGE_BYTES - 1;

    if byte_length == 0 {
        return Err("reservation virtual range is empty");
    }
    let virtual_end = virtual_start
        .checked_add(byte_length)
        .ok_or("reservation virtual range overflows")?;
    let first_page = virtual_start & !PAGE_MASK;
    let end_page = virtual_end
        .checked_add(PAGE_MASK)
        .map(|value| value & !PAGE_MASK)
        .ok_or("reservation virtual range rounding overflows")?;
    if end_page <= first_page {
        return Err("reservation virtual range is invalid");
    }

    let mut page = first_page;
    let mut reserved_pages = 0u64;
    while page < end_page {
        let translation = inspector
            .translate(memory::VirtualAddress::new(page))
            .map_err(|error| error.as_str())?
            .ok_or("reservation virtual page is not mapped")?;
        let physical = translation.physical_address().value();
        if physical & PAGE_MASK != 0 {
            return Err("reservation translation is not physically page-aligned");
        }
        registry
            .reserve(physical, PAGE_BYTES, kind, owner, lifetime)
            .map_err(|error| error.as_str())?;
        reserved_pages = reserved_pages
            .checked_add(1)
            .ok_or("reservation page counter overflows")?;
        page = page
            .checked_add(PAGE_BYTES)
            .ok_or("reservation page iteration overflows")?;
    }

    Ok(reserved_pages)
}

/// Reserve the physical pages backing a live runtime object such as IDT, GDT,
/// or TSS. Existing claims determine the owner for nested pages; otherwise
/// ownership is inferred from the normalized boot memory map.
fn reserve_runtime_object_range(
    inspector: &arch::x86_64::paging_inspect::PageTableInspector<'_>,
    registry: &mut memory::MemoryReservationRegistry<'_>,
    memory_map: &impl memory::MemoryRegionSource,
    virtual_start: u64,
    byte_length: u64,
    kind: memory::MemoryReservationKind,
    lifetime: memory::ReservationLifetime,
) -> Result<u64, &'static str> {
    const PAGE_BYTES: u64 = 4096;
    const PAGE_MASK: u64 = PAGE_BYTES - 1;

    if virtual_start == 0 || byte_length == 0 {
        return Err("runtime-object range is empty");
    }
    let virtual_end = virtual_start
        .checked_add(byte_length)
        .ok_or("runtime-object range overflows")?;
    let mut virtual_page = virtual_start & !PAGE_MASK;
    let virtual_end_page = virtual_end
        .checked_add(PAGE_MASK)
        .map(|value| value & !PAGE_MASK)
        .ok_or("runtime-object range rounding overflows")?;
    if virtual_end_page <= virtual_page {
        return Err("runtime-object range is invalid");
    }

    let mut reserved_pages = 0u64;
    while virtual_page < virtual_end_page {
        let translation = inspector
            .translate(memory::VirtualAddress::new(virtual_page))
            .map_err(|error| error.as_str())?
            .ok_or("runtime-object page is not mapped")?;
        let physical_page = translation.physical_address().value();
        if physical_page & PAGE_MASK != 0 {
            return Err("runtime-object translation is not page-aligned");
        }

        let owner = match registry.owner_for_overlapping_range(physical_page, PAGE_BYTES) {
            Some(owner) => owner,
            None => arch::x86_64::memory_inventory::owner_for_physical_range(
                memory_map,
                physical_page,
                PAGE_BYTES,
            )
            .map_err(|error| error.as_str())?,
        };
        registry
            .reserve(physical_page, PAGE_BYTES, kind, owner, lifetime)
            .map_err(|error| error.as_str())?;
        reserved_pages = reserved_pages
            .checked_add(1)
            .ok_or("runtime-object page counter overflows")?;
        virtual_page = virtual_page
            .checked_add(PAGE_BYTES)
            .ok_or("runtime-object page iteration overflows")?;
    }

    Ok(reserved_pages)
}

/// Rust kernel entry point, called only after the assembly trampoline has
/// switched from Limine's temporary stack to the dedicated ZyrOS bootstrap stack.
#[no_mangle]
pub extern "C" fn zyros_kernel_main() -> ! {
    debugcon_write_str("[DEBUG] ZYROS_KERNEL_ENTRY\r\n");

    arch::x86_64::serial::initialize();
    debugcon_write_str("[DEBUG] COM1_INITIALIZED\r\n");

    let boot_cpu = arch::x86_64::cpu::CpuInfo::detect();
    let boot_cpu_vendor = boot_cpu.vendor_bytes();
    arch::x86_64::serial::write_str("[CPU] vendor=");
    match core::str::from_utf8(&boot_cpu_vendor) {
        Ok(vendor) => arch::x86_64::serial::write_str(vendor),
        Err(_) => arch::x86_64::serial::write_str("unknown"),
    }
    arch::x86_64::serial::write_str(" family=");
    arch::x86_64::serial::write_dec_u64(boot_cpu.family() as u64);
    arch::x86_64::serial::write_str(" model=");
    arch::x86_64::serial::write_dec_u64(boot_cpu.model() as u64);
    arch::x86_64::serial::write_str(" stepping=");
    arch::x86_64::serial::write_dec_u64(boot_cpu.stepping() as u64);
    arch::x86_64::serial::write_str(" max_basic_leaf=");
    arch::x86_64::serial::write_dec_u64(boot_cpu.max_basic_leaf() as u64);
    arch::x86_64::serial::write_str(" max_extended_leaf=");
    arch::x86_64::serial::write_hex_u64(boot_cpu.max_extended_leaf() as u64);
    arch::x86_64::serial::write_str(" apic_id=");
    arch::x86_64::serial::write_dec_u64(boot_cpu.topology().apic_id() as u64);
    arch::x86_64::serial::write_str(" package_id=");
    arch::x86_64::serial::write_dec_u64(boot_cpu.topology().package_id() as u64);
    arch::x86_64::serial::write_str(" core_id=");
    arch::x86_64::serial::write_dec_u64(boot_cpu.topology().core_id() as u64);
    arch::x86_64::serial::write_str(" thread_id=");
    arch::x86_64::serial::write_dec_u64(boot_cpu.topology().thread_id() as u64);
    arch::x86_64::serial::write_str(" topology=");
    arch::x86_64::serial::write_str(boot_cpu.topology().source().as_str());
    arch::x86_64::serial::write_str(" logicals_at_topology_level=");
    arch::x86_64::serial::write_dec_u64(
        boot_cpu.topology().logical_processors_at_topology_level() as u64
    );
    arch::x86_64::serial::write_str(" logicals_per_core=");
    arch::x86_64::serial::write_dec_u64(boot_cpu.topology().logical_processors_per_core() as u64);
    arch::x86_64::serial::write_str("\r\n");

    let cpu_features = boot_cpu.features();
    arch::x86_64::serial::write_str("[CPU-FEATURES] apic=");
    arch::x86_64::serial::write_dec_u64(cpu_features.apic() as u64);
    arch::x86_64::serial::write_str(" x2apic=");
    arch::x86_64::serial::write_dec_u64(cpu_features.x2apic() as u64);
    arch::x86_64::serial::write_str(" pcid=");
    arch::x86_64::serial::write_dec_u64(cpu_features.pcid() as u64);
    arch::x86_64::serial::write_str(" invpcid=");
    arch::x86_64::serial::write_dec_u64(cpu_features.invpcid() as u64);
    arch::x86_64::serial::write_str(" nx=");
    arch::x86_64::serial::write_dec_u64(cpu_features.nx() as u64);
    arch::x86_64::serial::write_str(" smep=");
    arch::x86_64::serial::write_dec_u64(cpu_features.smep() as u64);
    arch::x86_64::serial::write_str(" smap=");
    arch::x86_64::serial::write_dec_u64(cpu_features.smap() as u64);
    arch::x86_64::serial::write_str(" la57=");
    arch::x86_64::serial::write_dec_u64(cpu_features.la57() as u64);
    arch::x86_64::serial::write_str(" tsc=");
    arch::x86_64::serial::write_dec_u64(cpu_features.tsc() as u64);
    arch::x86_64::serial::write_str(" tsc_deadline=");
    arch::x86_64::serial::write_dec_u64(cpu_features.tsc_deadline() as u64);
    arch::x86_64::serial::write_str(" invariant_tsc=");
    arch::x86_64::serial::write_dec_u64(cpu_features.invariant_tsc() as u64);
    arch::x86_64::serial::write_str(" 1g_pages=");
    arch::x86_64::serial::write_dec_u64(cpu_features.one_gib_pages() as u64);
    arch::x86_64::serial::write_str(" rdtscp=");
    arch::x86_64::serial::write_dec_u64(cpu_features.rdtscp() as u64);
    arch::x86_64::serial::write_str(" long_mode=");
    arch::x86_64::serial::write_dec_u64(cpu_features.long_mode() as u64);
    arch::x86_64::serial::write_str(" fsgsbase=");
    arch::x86_64::serial::write_dec_u64(cpu_features.fsgsbase() as u64);
    arch::x86_64::serial::write_str(" rdrand=");
    arch::x86_64::serial::write_dec_u64(cpu_features.rdrand() as u64);
    arch::x86_64::serial::write_str(" rdseed=");
    arch::x86_64::serial::write_dec_u64(cpu_features.rdseed() as u64);
    arch::x86_64::serial::write_str(" sse2=");
    arch::x86_64::serial::write_dec_u64(cpu_features.sse2() as u64);
    arch::x86_64::serial::write_str(" physical_bits=");
    arch::x86_64::serial::write_dec_u64(boot_cpu.physical_address_bits() as u64);
    arch::x86_64::serial::write_str(" linear_bits=");
    arch::x86_64::serial::write_dec_u64(boot_cpu.linear_address_bits() as u64);
    arch::x86_64::serial::write_str("\r\n");
    debugcon_write_str("[DEBUG] ZYROS_CPU_DISCOVERY_CAPTURED\r\n");

    if !arch::x86_64::activation_readiness::test_contract() {
        arch::x86_64::serial::write_str(
            "[FAIL] Activation-readiness decision contract test failed.\r\n",
        );
        debugcon_write_str("[DEBUG] ZYROS_ACTIVATION_READINESS_CONTRACT_FAILED\r\n");
        arch::x86_64::halt_forever();
    }
    arch::x86_64::serial::write_str(
        "[ OK ] Activation-readiness decision and CR3 encoding contract test passed\r\n",
    );
    debugcon_write_str("[DEBUG] ZYROS_ACTIVATION_READINESS_CONTRACT_PASSED\r\n");

    if !arch::x86_64::descriptor_tables::test_descriptor_contract() {
        arch::x86_64::serial::write_str(
            "[FAIL] Kernel GDT/TSS descriptor encoding contract test failed.\r\n",
        );
        debugcon_write_str("[DEBUG] ZYROS_DESCRIPTOR_TABLE_CONTRACT_FAILED\r\n");
        arch::x86_64::halt_forever();
    }
    arch::x86_64::serial::write_str(
        "[ OK ] Kernel GDT/TSS descriptor encoding contract test passed\r\n",
    );
    debugcon_write_str("[DEBUG] ZYROS_DESCRIPTOR_TABLE_CONTRACT_PASSED\r\n");

    let limine_base_revision = match loaded_limine_base_revision() {
        Some(revision) => revision,
        None => {
            arch::x86_64::serial::write_str(
                "[FAIL] Limine base revision 5 or newer was not acknowledged by the bootloader.\r\n",
            );
            debugcon_write_str("[DEBUG] ZYROS_LIMINE_BASE_REVISION_FAILED\r\n");
            arch::x86_64::halt_forever();
        }
    };
    arch::x86_64::serial::write_str("[BOOT] Limine base revision=");
    arch::x86_64::serial::write_dec_u64(limine_base_revision);
    arch::x86_64::serial::write_str("\r\n");

    // Install an IST0-only kernel IDT first. It remains valid across the GDT
    // copy because the current CS descriptor and selector index are preserved.
    arch::x86_64::exceptions::initialize_bootstrap();

    if let Err(error) = arch::x86_64::descriptor_tables::initialize() {
        arch::x86_64::serial::write_str("[FAIL] Kernel-owned GDT/TSS initialization: ");
        arch::x86_64::serial::write_str(error);
        arch::x86_64::serial::write_str("\r\n");
        debugcon_write_str("[DEBUG] ZYROS_DESCRIPTOR_TABLES_FAILED\r\n");
        arch::x86_64::halt_forever();
    }
    arch::x86_64::serial::write_str("[ OK ] ZyrOS-owned GDT installed and TSS loaded\r\n");
    debugcon_write_str("[DEBUG] ZYROS_DESCRIPTOR_TABLES_INSTALLED\r\n");
    let (ist_stack_start, ist_stack_end) =
        arch::x86_64::descriptor_tables::double_fault_ist_stack_range();
    arch::x86_64::serial::write_str("[TSS] selector=");
    arch::x86_64::serial::write_hex_u64(unsafe {
        arch::x86_64::activation::read_current_tr_selector()
    } as u64);
    arch::x86_64::serial::write_str(" ist1_start=");
    arch::x86_64::serial::write_hex_u64(ist_stack_start);
    arch::x86_64::serial::write_str(" ist1_end=");
    arch::x86_64::serial::write_hex_u64(ist_stack_end);
    arch::x86_64::serial::write_str("\r\n");
    arch::x86_64::serial::write_str(
        "[ OK ] Dedicated 16 KiB Double Fault IST1 stack configured\r\n",
    );
    debugcon_write_str("[DEBUG] ZYROS_DOUBLE_FAULT_IST1_CONFIGURED\r\n");

    arch::x86_64::serial::write_str("\r\n");
    arch::x86_64::serial::write_str("================================\r\n");
    arch::x86_64::serial::write_str("             ZyrOS\r\n");
    arch::x86_64::serial::write_str("       ZyrOS Kernel ");
    arch::x86_64::serial::write_str(env!("CARGO_PKG_VERSION"));
    arch::x86_64::serial::write_str(
        " (exclusive memory-domain ownership / allocator identity)\r\n",
    );
    arch::x86_64::serial::write_str("================================\r\n");
    arch::x86_64::serial::write_str("[ OK ] Bootloader handoff received\r\n");
    arch::x86_64::serial::write_str("[ OK ] Rust kernel entry reached\r\n");
    arch::x86_64::serial::write_str("[ OK ] COM1 serial output initialized\r\n");

    arch::x86_64::serial::write_str("[INFO] Capturing bootloader responses...\r\n");

    let boot_info =
        match unsafe { boot::BootInfoSnapshot::capture_from_limine(limine_base_revision) } {
            Ok(snapshot) => snapshot,
            Err(error) => {
                arch::x86_64::serial::write_str("[FAIL] Boot information capture: ");
                arch::x86_64::serial::write_str(error.as_str());
                arch::x86_64::serial::write_str("\r\n");
                debugcon_write_str("[DEBUG] ZYROS_BOOT_INFO_CAPTURE_FAILED\r\n");
                arch::x86_64::halt_forever();
            }
        };

    let hhdm_offset = boot_info.hhdm_offset();
    // This is an immutable view of ZyrOS-owned static snapshot storage. It is
    // retained separately because the non-Copy BootInfoSnapshot is moved into
    // the reclaim-map/PMM ownership chain below.
    let boot_memory_regions = boot_info.memory_regions();

    arch::x86_64::serial::write_str("[ OK ] Limine memory-map response validated and copied\r\n");
    arch::x86_64::serial::write_str("[ OK ] Limine HHDM response validated and copied\r\n");
    arch::x86_64::serial::write_str(
        "[ OK ] Limine response pointers cleared after snapshot capture\r\n",
    );
    arch::x86_64::serial::write_str("[ OK ] ZyrOS-owned boot information snapshot captured\r\n");
    arch::x86_64::serial::write_str("[BOOT] memory_regions=");
    arch::x86_64::serial::write_dec_u64(boot_info.memory_region_count() as u64);
    arch::x86_64::serial::write_str(" hhdm_offset=");
    arch::x86_64::serial::write_hex_u64(hhdm_offset);
    arch::x86_64::serial::write_str(" retained_bootloader_pointers=0\r\n");
    debugcon_write_str("[DEBUG] ZYROS_BOOT_INFO_SNAPSHOT_CAPTURED\r\n");

    match boot_info.acpi_discovery() {
        boot::acpi::AcpiDiscovery::Available(snapshot) => {
            arch::x86_64::serial::write_str("[ACPI-RSDP] available=1 revision=");
            arch::x86_64::serial::write_dec_u64(snapshot.revision() as u64);
            arch::x86_64::serial::write_str(" physical=");
            arch::x86_64::serial::write_hex_u64(snapshot.physical_address());
            arch::x86_64::serial::write_str(" root_kind=");
            arch::x86_64::serial::write_str(snapshot.root_kind().as_str());
            arch::x86_64::serial::write_str(" root_physical=");
            arch::x86_64::serial::write_hex_u64(snapshot.root_physical_address());
            arch::x86_64::serial::write_str("\r\n");
            debugcon_write_str("[DEBUG] ZYROS_ACPI_RSDP_SNAPSHOT_VALIDATED\r\n");
            let root_table = snapshot.root_table();
            arch::x86_64::serial::write_str("[ACPI-ROOT] available=1 kind=");
            arch::x86_64::serial::write_str(snapshot.root_kind().as_str());
            arch::x86_64::serial::write_str(" physical=");
            arch::x86_64::serial::write_hex_u64(snapshot.root_physical_address());
            arch::x86_64::serial::write_str(" revision=");
            arch::x86_64::serial::write_dec_u64(root_table.revision() as u64);
            arch::x86_64::serial::write_str(" length=");
            arch::x86_64::serial::write_dec_u64(root_table.length() as u64);
            arch::x86_64::serial::write_str(" entries=");
            arch::x86_64::serial::write_dec_u64(root_table.entry_count() as u64);
            arch::x86_64::serial::write_str(" checksum=valid\r\n");
            debugcon_write_str("[DEBUG] ZYROS_ACPI_ROOT_TABLE_SNAPSHOT_VALIDATED\r\n");
        }
        boot::acpi::AcpiDiscovery::Unavailable(error) => {
            arch::x86_64::serial::write_str("[WARN] ACPI RSDP unavailable: ");
            arch::x86_64::serial::write_str(error.as_str());
            arch::x86_64::serial::write_str("; APIC and IRQ setup remain disabled\r\n");
            debugcon_write_str("[DEBUG] ZYROS_ACPI_RSDP_UNAVAILABLE\r\n");
        }
    }

    if !boot::acpi::test_rsdp_parser_contract() {
        arch::x86_64::serial::write_str("[FAIL] ACPI RSDP parser contract test failed.\r\n");
        debugcon_write_str("[DEBUG] ZYROS_ACPI_RSDP_PARSER_TEST_FAILED\r\n");
        arch::x86_64::halt_forever();
    }
    arch::x86_64::serial::write_str(
        "[ OK ] ACPI RSDP/root-table parser and ACPI memory-map contract tests passed\r\n",
    );
    debugcon_write_str("[DEBUG] ZYROS_ACPI_RSDP_PARSER_TEST_PASSED\r\n");
    debugcon_write_str("[DEBUG] ZYROS_ACPI_ROOT_TABLE_PARSER_TEST_PASSED\r\n");

    if !boot::info::test_snapshot_copy_contract() {
        arch::x86_64::serial::write_str("[FAIL] Boot snapshot copy contract test failed.\r\n");
        debugcon_write_str("[DEBUG] ZYROS_BOOT_SNAPSHOT_COPY_TEST_FAILED\r\n");
        arch::x86_64::halt_forever();
    }
    arch::x86_64::serial::write_str("[ OK ] Boot snapshot copy contract test passed\r\n");
    debugcon_write_str("[DEBUG] ZYROS_BOOT_SNAPSHOT_COPY_TEST_PASSED\r\n");

    if !boot::diagnostics::report_memory_map(&boot_info) {
        arch::x86_64::serial::write_str(
            "[FAIL] Could not read a ZyrOS-owned memory-region entry.\r\n",
        );
        debugcon_write_str("[DEBUG] ZYROS_BOOT_SNAPSHOT_READ_FAILED\r\n");
        arch::x86_64::halt_forever();
    }

    arch::x86_64::serial::write_str("[INFO] Initializing physical frame allocator...\r\n");
    let frame_size = match memory::FrameSize::new(arch::x86_64::BASE_PAGE_SIZE) {
        Ok(size) => size,
        Err(error) => {
            arch::x86_64::serial::write_str("[FAIL] Architecture frame size: ");
            arch::x86_64::serial::write_str(error.as_str());
            arch::x86_64::serial::write_str("\r\n");
            arch::x86_64::halt_forever();
        }
    };

    // This view consumes the HHDM mapping supplied by the bootloader. It
    // does not create or modify page tables and is isolated in x86-64 code.
    let direct_map =
        match unsafe { arch::x86_64::direct_map::DirectMapView::new(hhdm_offset, frame_size) } {
            Ok(view) => view,
            Err(error) => {
                arch::x86_64::serial::write_str("[FAIL] x86-64 direct-map view: ");
                arch::x86_64::serial::write_str(error.as_str());
                arch::x86_64::serial::write_str("\r\n");
                debugcon_write_str("[DEBUG] ZYROS_DIRECT_MAP_INIT_FAILED\r\n");
                arch::x86_64::halt_forever();
            }
        };
    arch::x86_64::serial::write_str("[ OK ] x86-64 boot direct-map view initialized\r\n");
    if direct_map.offset() != hhdm_offset || direct_map.frame_size().bytes() != frame_size.bytes() {
        arch::x86_64::serial::write_str("[FAIL] Direct-map view configuration mismatch.\r\n");
        debugcon_write_str("[DEBUG] ZYROS_DIRECT_MAP_CONFIG_FAILED\r\n");
        arch::x86_64::halt_forever();
    }

    // PMM reuse metadata is caller-owned and remains borrowed for the original
    // allocator lifetime. Its capacity must cover the largest bounded release
    // batch: 512 detached candidate page-table frames plus the 21 test-fixture
    // frames that may already be in the reuse stack. Keep rollback storage
    // equally sized because it reconstructs the allocator after a failed
    // pre-commit ownership rehearsal. Both BSS workspaces are separately
    // reserved and audited inside the writable kernel-image segment below.
    // SAFETY: the boot CPU is the sole user of these fixed BSS workspaces.
    // Their storage is part of the writable kernel image, is zero-initialized
    // before Rust entry, and remains exclusively borrowed by the PMM lifecycle.
    let free_storage = unsafe {
        core::slice::from_raw_parts_mut(
            core::ptr::addr_of_mut!(ZYROS_PMM_FREE_STORAGE).cast::<u64>(),
            PMM_FREE_STORAGE_CAPACITY,
        )
    };
    let restored_free_storage = unsafe {
        core::slice::from_raw_parts_mut(
            core::ptr::addr_of_mut!(ZYROS_PMM_RESTORED_FREE_STORAGE).cast::<u64>(),
            PMM_RESTORED_FREE_STORAGE_CAPACITY,
        )
    };
    let free_storage_capacity = free_storage.len() as u64;
    let free_storage_virtual_start = free_storage.as_ptr() as usize as u64;
    let free_storage_byte_length = core::mem::size_of_val(free_storage) as u64;
    let restored_free_storage_virtual_start = restored_free_storage.as_ptr() as usize as u64;
    let restored_free_storage_byte_length = core::mem::size_of_val(restored_free_storage) as u64;

    let page_table_inspector =
        match unsafe { arch::x86_64::paging_inspect::PageTableInspector::current(&direct_map) } {
            Ok(inspector) => inspector,
            Err(error) => {
                arch::x86_64::serial::write_str("[FAIL] Active page-table inspector: ");
                arch::x86_64::serial::write_str(error.as_str());
                arch::x86_64::serial::write_str("\r\n");
                debugcon_write_str("[DEBUG] ZYROS_PAGE_TABLE_INSPECTION_FAILED\r\n");
                arch::x86_64::halt_forever();
            }
        };

    if let Err(error) =
        arch::x86_64::descriptor_tables::audit_active_mappings(&page_table_inspector)
    {
        arch::x86_64::serial::write_str("[FAIL] Active IDT/GDT/TSS/IST1 mapping audit: ");
        arch::x86_64::serial::write_str(error);
        arch::x86_64::serial::write_str("\r\n");
        debugcon_write_str("[DEBUG] ZYROS_ACTIVE_IST_MAPPING_AUDIT_FAILED\r\n");
        arch::x86_64::halt_forever();
    }
    arch::x86_64::serial::write_str(
        "[ OK ] Active IDT/GDT/TSS/IST1 backing mappings verified RW/NX\r\n",
    );
    debugcon_write_str("[DEBUG] ZYROS_ACTIVE_IST_MAPPING_AUDIT_PASSED\r\n");

    // The final IDT uses IST1 only after the active stack and descriptor
    // backing pages have been proven supervisor RW/NX in the current root.
    arch::x86_64::exceptions::initialize();

    let kernel_image_layout =
        match unsafe { arch::x86_64::kernel_image::KernelImageLayout::from_linker_symbols() } {
            Ok(layout) => layout,
            Err(error) => {
                arch::x86_64::serial::write_str("[FAIL] Kernel image linker layout: ");
                arch::x86_64::serial::write_str(error.as_str());
                arch::x86_64::serial::write_str("\r\n");
                debugcon_write_str("[DEBUG] ZYROS_KERNEL_IMAGE_AUDIT_FAILED\r\n");
                arch::x86_64::halt_forever();
            }
        };

    let kernel_image_report = match kernel_image_layout.audit_active(&page_table_inspector) {
        Ok(report) => report,
        Err(error) => {
            arch::x86_64::serial::write_str("[FAIL] Kernel image active mapping audit: ");
            arch::x86_64::serial::write_str(error.as_str());
            arch::x86_64::serial::write_str("\r\n");
            debugcon_write_str("[DEBUG] ZYROS_KERNEL_IMAGE_AUDIT_FAILED\r\n");
            arch::x86_64::halt_forever();
        }
    };

    for index in 0..5usize {
        let segment = match kernel_image_report.segment(index) {
            Some(segment) => segment,
            None => {
                arch::x86_64::serial::write_str(
                    "[FAIL] Kernel image audit report is incomplete.\r\n",
                );
                debugcon_write_str("[DEBUG] ZYROS_KERNEL_IMAGE_AUDIT_FAILED\r\n");
                arch::x86_64::halt_forever();
            }
        };

        arch::x86_64::serial::write_str("[KIMG] ");
        arch::x86_64::serial::write_str(segment.kind().as_str());
        arch::x86_64::serial::write_str(" pages=");
        arch::x86_64::serial::write_dec_u64(segment.page_count());
        arch::x86_64::serial::write_str(" writable=");
        arch::x86_64::serial::write_dec_u64(segment.writable_pages());
        arch::x86_64::serial::write_str(" executable=");
        arch::x86_64::serial::write_dec_u64(segment.executable_pages());
        arch::x86_64::serial::write_str(" W+X=");
        arch::x86_64::serial::write_dec_u64(segment.writable_executable_pages());
        arch::x86_64::serial::write_str("\r\n");
    }

    arch::x86_64::serial::write_str("[KIMG] total_pages=");
    arch::x86_64::serial::write_dec_u64(kernel_image_report.total_pages());
    arch::x86_64::serial::write_str(" writable_executable_pages=");
    arch::x86_64::serial::write_dec_u64(kernel_image_report.writable_executable_pages());
    arch::x86_64::serial::write_str("\r\n");
    arch::x86_64::serial::write_str(
        "[ OK ] Kernel ELF image layout and active mappings audited\r\n",
    );
    debugcon_write_str("[DEBUG] ZYROS_KERNEL_IMAGE_AUDIT_PASSED\r\n");

    // Inventory the active CR3 hierarchy before considering any future
    // address-space transition. The inventory is read-only and bounded.
    // SAFETY: this boot-time inventory has one exclusive BSP owner. The
    // zeroed BSS records are initialized by the inventory routine before use.
    let mut active_page_table_frames = unsafe {
        core::slice::from_raw_parts_mut(
            core::ptr::addr_of_mut!(ZYROS_ACTIVE_PAGE_TABLE_FRAME_STORAGE)
                .cast::<arch::x86_64::paging_inspect::PageTableFrameRecord>(),
            ACTIVE_PAGE_TABLE_FRAME_CAPACITY,
        )
    };
    let mut empty_page_table_storage: [arch::x86_64::paging_inspect::PageTableFrameRecord; 0] = [];
    if page_table_inspector.inventory_table_frames(&mut empty_page_table_storage)
        != Err(arch::x86_64::paging_inspect::PageTableInspectError::TableInventoryStorageFull)
    {
        arch::x86_64::serial::write_str(
            "[FAIL] Empty page-table inventory workspace was not rejected.\r\n",
        );
        debugcon_write_str("[DEBUG] ZYROS_RUNTIME_MEMORY_INVENTORY_FAILED\r\n");
        arch::x86_64::halt_forever();
    }

    let active_page_table_frame_count = match page_table_inspector
        .inventory_table_frames(active_page_table_frames.as_mut())
    {
        Ok(count) if count > 0 => count,
        Ok(_) => {
            arch::x86_64::serial::write_str("[FAIL] Active page-table inventory was empty.\r\n");
            debugcon_write_str("[DEBUG] ZYROS_RUNTIME_MEMORY_INVENTORY_FAILED\r\n");
            arch::x86_64::halt_forever();
        }
        Err(error) => {
            arch::x86_64::serial::write_str("[FAIL] Active page-table inventory: ");
            arch::x86_64::serial::write_str(error.as_str());
            arch::x86_64::serial::write_str("\r\n");
            debugcon_write_str("[DEBUG] ZYROS_RUNTIME_MEMORY_INVENTORY_FAILED\r\n");
            arch::x86_64::halt_forever();
        }
    };
    let active_page_table_records = &active_page_table_frames[..active_page_table_frame_count];

    if active_page_table_records[0].physical_address()
        != page_table_inspector.root_physical_address()
        || active_page_table_records[0].level() != page_table_inspector.levels()
    {
        arch::x86_64::serial::write_str(
            "[FAIL] Active page-table inventory root record is inconsistent.\r\n",
        );
        debugcon_write_str("[DEBUG] ZYROS_RUNTIME_MEMORY_INVENTORY_FAILED\r\n");
        arch::x86_64::halt_forever();
    }

    for (index, record) in active_page_table_records.iter().enumerate() {
        if record.physical_address() == 0
            || record.physical_address() % arch::x86_64::BASE_PAGE_SIZE != 0
            || record.level() == 0
            || record.level() > page_table_inspector.levels()
        {
            arch::x86_64::serial::write_str(
                "[FAIL] Active page-table inventory contains an invalid record.\r\n",
            );
            debugcon_write_str("[DEBUG] ZYROS_RUNTIME_MEMORY_INVENTORY_FAILED\r\n");
            arch::x86_64::halt_forever();
        }
        if active_page_table_records[..index]
            .iter()
            .any(|previous| previous.physical_address() == record.physical_address())
        {
            arch::x86_64::serial::write_str(
                "[FAIL] Active page-table inventory contains a duplicate frame.\r\n",
            );
            debugcon_write_str("[DEBUG] ZYROS_RUNTIME_MEMORY_INVENTORY_FAILED\r\n");
            arch::x86_64::halt_forever();
        }
    }

    let page_table_ownership =
        match arch::x86_64::memory_inventory::audit_page_table_frame_ownership(
            &boot_info,
            active_page_table_records,
        ) {
            Ok(report) => report,
            Err(error) => {
                arch::x86_64::serial::write_str("[FAIL] Active page-table memory ownership: ");
                arch::x86_64::serial::write_str(error.as_str());
                arch::x86_64::serial::write_str("\r\n");
                debugcon_write_str("[DEBUG] ZYROS_RUNTIME_MEMORY_INVENTORY_FAILED\r\n");
                arch::x86_64::halt_forever();
            }
        };

    if let Err(error) = arch::x86_64::memory_inventory::audit_page_table_frame_hhdm(
        &page_table_inspector,
        active_page_table_records,
        hhdm_offset,
    ) {
        arch::x86_64::serial::write_str("[FAIL] Active page-table HHDM audit: ");
        arch::x86_64::serial::write_str(error.as_str());
        arch::x86_64::serial::write_str("\r\n");
        debugcon_write_str("[DEBUG] ZYROS_RUNTIME_MEMORY_INVENTORY_FAILED\r\n");
        arch::x86_64::halt_forever();
    }

    let direct_map_report = match arch::x86_64::memory_inventory::audit_boot_direct_map(
        &page_table_inspector,
        &boot_info,
        hhdm_offset,
    ) {
        Ok(report) => report,
        Err(error) => {
            arch::x86_64::serial::write_str("[FAIL] Required HHDM range audit: ");
            arch::x86_64::serial::write_str(error.as_str());
            arch::x86_64::serial::write_str("\r\n");
            debugcon_write_str("[DEBUG] ZYROS_RUNTIME_MEMORY_INVENTORY_FAILED\r\n");
            arch::x86_64::halt_forever();
        }
    };

    // Capture descriptor-table locations while the current boot environment
    // is stable. The values are reused by the later activation preflight.
    if !arch::x86_64::activation::test_task_state_segment_descriptor_contract() {
        arch::x86_64::serial::write_str(
            "[FAIL] Task State Segment descriptor contract test failed.\r\n",
        );
        debugcon_write_str("[DEBUG] ZYROS_TSS_DESCRIPTOR_TEST_FAILED\r\n");
        arch::x86_64::halt_forever();
    }
    arch::x86_64::serial::write_str(
        "[ OK ] Limine entry-state and TSS descriptor decoding contract test passed\r\n",
    );
    debugcon_write_str("[DEBUG] ZYROS_TSS_DESCRIPTOR_TEST_PASSED\r\n");

    let idtr = unsafe { arch::x86_64::activation::read_current_idtr() };
    let gdtr = unsafe { arch::x86_64::activation::read_current_gdtr() };
    let cs_selector = unsafe { arch::x86_64::activation::read_current_cs_selector() };
    let ss_selector = unsafe { arch::x86_64::activation::read_current_ss_selector() };
    let tr_selector = unsafe { arch::x86_64::activation::read_current_tr_selector() };
    arch::x86_64::serial::write_str("[DESC] TR=");
    arch::x86_64::serial::write_hex_u64(tr_selector as u64);
    arch::x86_64::serial::write_str(" GDTR.base=");
    arch::x86_64::serial::write_hex_u64(gdtr.base());
    arch::x86_64::serial::write_str(" GDTR.limit=");
    arch::x86_64::serial::write_hex_u64(gdtr.limit() as u64);
    arch::x86_64::serial::write_str(" IDTR.base=");
    arch::x86_64::serial::write_hex_u64(idtr.base());
    arch::x86_64::serial::write_str(" IDTR.limit=");
    arch::x86_64::serial::write_hex_u64(idtr.limit() as u64);
    arch::x86_64::serial::write_str("\r\n");
    let ldtr_selector = unsafe { arch::x86_64::activation::read_current_ldtr_selector() };
    if ldtr_selector != 0 {
        arch::x86_64::serial::write_str(
            "[FAIL] Active LDT is not inventoried; bootloader memory reclaim is unsafe.\r\n",
        );
        debugcon_write_str("[DEBUG] ZYROS_BOOTLOADER_RECLAIM_READINESS_FAILED\r\n");
        arch::x86_64::halt_forever();
    }
    let current_tss = match unsafe {
        arch::x86_64::activation::inspect_active_task_state_segment(&page_table_inspector, gdtr)
    } {
        Ok(tss) => tss,
        Err(error) => {
            arch::x86_64::serial::write_str("[FAIL] Active task-state segment inspection: ");
            arch::x86_64::serial::write_str(error.as_str());
            arch::x86_64::serial::write_str("\r\n");
            debugcon_write_str("[DEBUG] ZYROS_BOOTLOADER_RECLAIM_READINESS_FAILED\r\n");
            arch::x86_64::halt_forever();
        }
    };
    let task_state_segment_range = current_tss.map(|tss| (tss.base(), tss.length()));
    if let Some(tss) = current_tss {
        arch::x86_64::serial::write_str("[TSS] active_kernel_tss_base=");
        arch::x86_64::serial::write_hex_u64(tss.base());
        arch::x86_64::serial::write_str(" descriptor_limit=");
        arch::x86_64::serial::write_hex_u64(tss.descriptor_limit());
        arch::x86_64::serial::write_str(" iomap_base=");
        arch::x86_64::serial::write_hex_u64(tss.iomap_base() as u64);
        arch::x86_64::serial::write_str(" reserved_bytes=");
        arch::x86_64::serial::write_dec_u64(tss.length());
        arch::x86_64::serial::write_str("\r\n");
    } else {
        arch::x86_64::serial::write_str(
            "[FAIL] no active kernel-owned TSS backing range was reported.\r\n",
        );
        debugcon_write_str("[DEBUG] ZYROS_TSS_INSPECTION_FAILED\r\n");
        arch::x86_64::halt_forever();
    }

    // Build the physical ownership ledger before the PMM is allowed to issue
    // frames. The registry storage itself is in the writable kernel image and
    // is therefore covered by the image-page reservations below.
    let reservation_slots = unsafe {
        core::slice::from_raw_parts_mut(
            core::ptr::addr_of_mut!(ZYROS_MEMORY_RESERVATION_STORAGE)
                .cast::<core::mem::MaybeUninit<memory::MemoryReservationSlot>>(),
            MEMORY_RESERVATION_CAPACITY,
        )
    };
    let mut reservation_registry = memory::MemoryReservationRegistry::new_uninit(reservation_slots);

    let mut kernel_image_reserved_pages = 0u64;
    let mut bootstrap_stack_reserved_pages = 0u64;
    for page in kernel_image_layout.pages() {
        let is_bootstrap_stack =
            page.kind() == arch::x86_64::kernel_image::KernelImageSegmentKind::BootstrapStack;
        let kind = if is_bootstrap_stack {
            memory::MemoryReservationKind::BootstrapStack
        } else {
            memory::MemoryReservationKind::KernelImage
        };
        let reserved = match reserve_virtual_range(
            &page_table_inspector,
            &mut reservation_registry,
            page.virtual_address().value(),
            4096,
            kind,
            memory::MemoryReservationOwner::Kernel,
            memory::ReservationLifetime::Permanent,
        ) {
            Ok(count) => count,
            Err(error) => {
                arch::x86_64::serial::write_str("[FAIL] Kernel image physical reservation: ");
                arch::x86_64::serial::write_str(error);
                arch::x86_64::serial::write_str("\r\n");
                debugcon_write_str("[DEBUG] ZYROS_MEMORY_RESERVATIONS_FAILED\r\n");
                arch::x86_64::halt_forever();
            }
        };
        let counter = if is_bootstrap_stack {
            &mut bootstrap_stack_reserved_pages
        } else {
            &mut kernel_image_reserved_pages
        };
        *counter = match (*counter).checked_add(reserved) {
            Some(count) => count,
            None => {
                arch::x86_64::serial::write_str(
                    "[FAIL] Kernel image reservation counter overflow.\r\n",
                );
                debugcon_write_str("[DEBUG] ZYROS_MEMORY_RESERVATIONS_FAILED\r\n");
                arch::x86_64::halt_forever();
            }
        };
    }

    let (snapshot_virtual_start, snapshot_byte_length) =
        boot::BootInfoSnapshot::storage_virtual_range();
    let snapshot_reserved_pages = match reserve_virtual_range(
        &page_table_inspector,
        &mut reservation_registry,
        snapshot_virtual_start,
        snapshot_byte_length,
        memory::MemoryReservationKind::BootInfoSnapshot,
        memory::MemoryReservationOwner::Kernel,
        memory::ReservationLifetime::Permanent,
    ) {
        Ok(count) => count,
        Err(error) => {
            arch::x86_64::serial::write_str("[FAIL] Boot snapshot physical reservation: ");
            arch::x86_64::serial::write_str(error);
            arch::x86_64::serial::write_str("\r\n");
            debugcon_write_str("[DEBUG] ZYROS_MEMORY_RESERVATIONS_FAILED\r\n");
            arch::x86_64::halt_forever();
        }
    };

    let mut active_page_table_reserved_frames = 0u64;
    for record in active_page_table_records {
        let physical_page = record.physical_address();
        let owner = match reservation_registry
            .owner_for_overlapping_range(physical_page, arch::x86_64::BASE_PAGE_SIZE)
        {
            Some(owner) => owner,
            None => match arch::x86_64::memory_inventory::owner_for_physical_range(
                &boot_info,
                physical_page,
                arch::x86_64::BASE_PAGE_SIZE,
            ) {
                Ok(owner) => owner,
                Err(error) => {
                    arch::x86_64::serial::write_str(
                        "[FAIL] Active page-table owner classification: ",
                    );
                    arch::x86_64::serial::write_str(error.as_str());
                    arch::x86_64::serial::write_str("\r\n");
                    debugcon_write_str("[DEBUG] ZYROS_MEMORY_RESERVATIONS_FAILED\r\n");
                    arch::x86_64::halt_forever();
                }
            },
        };
        if let Err(error) = reservation_registry.reserve(
            physical_page,
            arch::x86_64::BASE_PAGE_SIZE,
            memory::MemoryReservationKind::ActivePageTable,
            owner,
            memory::ReservationLifetime::UntilActiveAddressSpaceRetired,
        ) {
            arch::x86_64::serial::write_str("[FAIL] Active page-table reservation: ");
            arch::x86_64::serial::write_str(error.as_str());
            arch::x86_64::serial::write_str("\r\n");
            debugcon_write_str("[DEBUG] ZYROS_MEMORY_RESERVATIONS_FAILED\r\n");
            arch::x86_64::halt_forever();
        }
        active_page_table_reserved_frames = match active_page_table_reserved_frames.checked_add(1) {
            Some(count) => count,
            None => {
                arch::x86_64::serial::write_str(
                    "[FAIL] Active page-table reservation counter overflow.\r\n",
                );
                debugcon_write_str("[DEBUG] ZYROS_MEMORY_RESERVATIONS_FAILED\r\n");
                arch::x86_64::halt_forever();
            }
        };
    }

    let idt_reserved_pages = match reserve_runtime_object_range(
        &page_table_inspector,
        &mut reservation_registry,
        &boot_info,
        idtr.base(),
        idtr.limit() as u64 + 1,
        memory::MemoryReservationKind::DescriptorTable,
        memory::ReservationLifetime::Permanent,
    ) {
        Ok(count) => count,
        Err(error) => {
            arch::x86_64::serial::write_str("[FAIL] IDT reservation: ");
            arch::x86_64::serial::write_str(error);
            arch::x86_64::serial::write_str("\r\n");
            debugcon_write_str("[DEBUG] ZYROS_MEMORY_RESERVATIONS_FAILED\r\n");
            arch::x86_64::halt_forever();
        }
    };
    let gdt_reserved_pages = match reserve_runtime_object_range(
        &page_table_inspector,
        &mut reservation_registry,
        &boot_info,
        gdtr.base(),
        gdtr.limit() as u64 + 1,
        memory::MemoryReservationKind::DescriptorTable,
        memory::ReservationLifetime::UntilReplaced,
    ) {
        Ok(count) => count,
        Err(error) => {
            arch::x86_64::serial::write_str("[FAIL] GDT reservation: ");
            arch::x86_64::serial::write_str(error);
            arch::x86_64::serial::write_str("\r\n");
            debugcon_write_str("[DEBUG] ZYROS_MEMORY_RESERVATIONS_FAILED\r\n");
            arch::x86_64::halt_forever();
        }
    };

    let task_state_segment_reserved_pages = match current_tss {
        Some(tss) => match reserve_runtime_object_range(
            &page_table_inspector,
            &mut reservation_registry,
            &boot_info,
            tss.base(),
            tss.length(),
            memory::MemoryReservationKind::TaskStateSegment,
            memory::ReservationLifetime::UntilReplaced,
        ) {
            Ok(count) => count,
            Err(error) => {
                arch::x86_64::serial::write_str("[FAIL] Active TSS reservation: ");
                arch::x86_64::serial::write_str(error);
                arch::x86_64::serial::write_str("\r\n");
                debugcon_write_str("[DEBUG] ZYROS_MEMORY_RESERVATIONS_FAILED\r\n");
                arch::x86_64::halt_forever();
            }
        },
        None => 0,
    };

    let allocator_metadata_reserved_pages = match reserve_virtual_range(
        &page_table_inspector,
        &mut reservation_registry,
        free_storage_virtual_start,
        free_storage_byte_length,
        memory::MemoryReservationKind::AllocatorMetadata,
        memory::MemoryReservationOwner::Kernel,
        memory::ReservationLifetime::Permanent,
    ) {
        Ok(count) => count,
        Err(error) => {
            arch::x86_64::serial::write_str("[FAIL] Allocator metadata physical reservation: ");
            arch::x86_64::serial::write_str(error);
            arch::x86_64::serial::write_str("\r\n");
            debugcon_write_str("[DEBUG] ZYROS_MEMORY_RESERVATIONS_FAILED\r\n");
            arch::x86_64::halt_forever();
        }
    };

    let restored_allocator_metadata_reserved_pages = match reserve_virtual_range(
        &page_table_inspector,
        &mut reservation_registry,
        restored_free_storage_virtual_start,
        restored_free_storage_byte_length,
        memory::MemoryReservationKind::AllocatorMetadata,
        memory::MemoryReservationOwner::Kernel,
        memory::ReservationLifetime::Permanent,
    ) {
        Ok(count) => count,
        Err(error) => {
            arch::x86_64::serial::write_str(
                "[FAIL] Restored allocator metadata physical reservation: ",
            );
            arch::x86_64::serial::write_str(error);
            arch::x86_64::serial::write_str("\r\n");
            debugcon_write_str("[DEBUG] ZYROS_MEMORY_RESERVATIONS_FAILED\r\n");
            arch::x86_64::halt_forever();
        }
    };

    let reservation_audit = match arch::x86_64::memory_inventory::audit_reservation_coverage(
        &boot_info,
        &reservation_registry,
    ) {
        Ok(report) => report,
        Err(error) => {
            arch::x86_64::serial::write_str("[FAIL] Physical reservation audit: ");
            arch::x86_64::serial::write_str(error.as_str());
            arch::x86_64::serial::write_str("\r\n");
            debugcon_write_str("[DEBUG] ZYROS_MEMORY_RESERVATIONS_FAILED\r\n");
            arch::x86_64::halt_forever();
        }
    };

    arch::x86_64::serial::write_str("[RESERVATION] records=");
    arch::x86_64::serial::write_dec_u64(reservation_audit.record_count());
    arch::x86_64::serial::write_str(" claim_bytes=");
    arch::x86_64::serial::write_dec_u64(reservation_audit.recorded_bytes());
    arch::x86_64::serial::write_str(" kernel_owned_records=");
    arch::x86_64::serial::write_dec_u64(reservation_audit.kernel_owned_records());
    arch::x86_64::serial::write_str(" bootloader_owned_records=");
    arch::x86_64::serial::write_dec_u64(reservation_audit.bootloader_owned_records());
    arch::x86_64::serial::write_str(" firmware_owned_records=");
    arch::x86_64::serial::write_dec_u64(reservation_audit.firmware_owned_records());
    arch::x86_64::serial::write_str(" device_owned_records=");
    arch::x86_64::serial::write_dec_u64(reservation_audit.device_owned_records());
    arch::x86_64::serial::write_str(" unknown_owned_records=");
    arch::x86_64::serial::write_dec_u64(reservation_audit.unknown_owned_records());
    arch::x86_64::serial::write_str(" kernel_image_pages=");
    arch::x86_64::serial::write_dec_u64(kernel_image_reserved_pages);
    arch::x86_64::serial::write_str(" bootstrap_stack_pages=");
    arch::x86_64::serial::write_dec_u64(bootstrap_stack_reserved_pages);
    arch::x86_64::serial::write_str(" snapshot_pages=");
    arch::x86_64::serial::write_dec_u64(snapshot_reserved_pages);
    arch::x86_64::serial::write_str(" active_table_frames=");
    arch::x86_64::serial::write_dec_u64(active_page_table_reserved_frames);
    arch::x86_64::serial::write_str(" allocator_metadata_pages=");
    arch::x86_64::serial::write_dec_u64(allocator_metadata_reserved_pages);
    arch::x86_64::serial::write_str(" restored_allocator_metadata_pages=");
    arch::x86_64::serial::write_dec_u64(restored_allocator_metadata_reserved_pages);
    arch::x86_64::serial::write_str(" idt_pages=");
    arch::x86_64::serial::write_dec_u64(idt_reserved_pages);
    arch::x86_64::serial::write_str(" gdt_pages=");
    arch::x86_64::serial::write_dec_u64(gdt_reserved_pages);
    arch::x86_64::serial::write_str(" tss_pages=");
    arch::x86_64::serial::write_dec_u64(task_state_segment_reserved_pages);
    arch::x86_64::serial::write_str("\r\n");
    arch::x86_64::serial::write_str("[ OK ] Kernel image, bootstrap stack, boot snapshot, active page tables, IDT/GDT/TSS, IST stack, and allocator metadata reserved\r\n");
    debugcon_write_str("[DEBUG] ZYROS_MEMORY_RESERVATIONS_PASSED\r\n");

    if !memory::reclaim::test_bootloader_reclaim_contract() {
        arch::x86_64::serial::write_str("[FAIL] Bootloader reclaim map contract test failed.\r\n");
        debugcon_write_str("[DEBUG] ZYROS_BOOTLOADER_RECLAIM_TEST_FAILED\r\n");
        arch::x86_64::halt_forever();
    }
    arch::x86_64::serial::write_str("[ OK ] Bootloader reclaim map contract test passed\r\n");
    debugcon_write_str("[DEBUG] ZYROS_BOOTLOADER_RECLAIM_TEST_PASSED\r\n");

    let bootstrap_stack_for_reclaim = kernel_image_layout.bootstrap_stack();
    let stack_report_before_reclaim = match arch::x86_64::stack::audit_bootstrap_stack(
        bootstrap_stack_for_reclaim.start(),
        bootstrap_stack_for_reclaim.end(),
    ) {
        Ok(report) => report,
        Err(error) => report_bootstrap_stack_audit_failure("before reclaim", error),
    };
    let current_rsp_before_reclaim = stack_report_before_reclaim.current_rsp();
    arch::x86_64::serial::write_str("[STACK] pre_reclaim_high_water_bytes=");
    arch::x86_64::serial::write_dec_u64(stack_report_before_reclaim.high_water_bytes());
    arch::x86_64::serial::write_str(" headroom_bytes=");
    arch::x86_64::serial::write_dec_u64(stack_report_before_reclaim.headroom_bytes());
    arch::x86_64::serial::write_str(" canary_bytes=");
    arch::x86_64::serial::write_dec_u64(stack_report_before_reclaim.canary_bytes());
    arch::x86_64::serial::write_str("\r\n");
    debugcon_write_str("[DEBUG] ZYROS_BOOTSTRAP_STACK_WATERMARK_PASSED\r\n");
    if bootstrap_stack_for_reclaim.end() - bootstrap_stack_for_reclaim.start()
        != BOOTSTRAP_STACK_BYTES as u64
    {
        arch::x86_64::serial::write_str(
            "[FAIL] Bootstrap stack size is not the required 64 KiB before reclaim.\r\n",
        );
        debugcon_write_str("[DEBUG] ZYROS_BOOTLOADER_RECLAIM_READINESS_FAILED\r\n");
        arch::x86_64::halt_forever();
    }
    let (boot_info, reclaim_evidence) =
        match arch::x86_64::memory_inventory::audit_bootloader_reclaim_readiness(
            &page_table_inspector,
            boot_info,
            active_page_table_records,
            page_table_ownership,
            direct_map_report,
            &reservation_registry,
            hhdm_offset,
            idtr.base(),
            idtr.limit(),
            gdtr.base(),
            gdtr.limit(),
            task_state_segment_range,
            ldtr_selector,
            arch::x86_64::activation::interrupts_enabled(),
            bootstrap_stack_for_reclaim,
            current_rsp_before_reclaim,
        ) {
            Ok(evidence) => evidence,
            Err(error) => {
                arch::x86_64::serial::write_str("[FAIL] Bootloader reclaim readiness audit: ");
                arch::x86_64::serial::write_str(error.as_str());
                arch::x86_64::serial::write_str("\r\n");
                debugcon_write_str("[DEBUG] ZYROS_BOOTLOADER_RECLAIM_READINESS_FAILED\r\n");
                arch::x86_64::halt_forever();
            }
        };
    arch::x86_64::serial::write_str(
        "[ OK ] Active bootstrap stack and bootloader memory lifecycle readiness audit passed\r\n",
    );
    debugcon_write_str("[DEBUG] ZYROS_BOOTLOADER_RECLAIM_READINESS_PASSED\r\n");

    let reclaimed_memory_map = match memory::BootloaderReclaimMap::prepare(
        boot_info,
        &reservation_registry,
        reclaim_evidence,
    ) {
        Ok(memory_map) => memory_map,
        Err(error) => {
            arch::x86_64::serial::write_str("[FAIL] Bootloader reclaim map preparation: ");
            arch::x86_64::serial::write_str(error.as_str());
            arch::x86_64::serial::write_str("\r\n");
            debugcon_write_str("[DEBUG] ZYROS_BOOTLOADER_RECLAIM_MAP_FAILED\r\n");
            arch::x86_64::halt_forever();
        }
    };
    let reclaim_report = reclaimed_memory_map.report();
    arch::x86_64::serial::write_str("[RECLAIM] regions=");
    arch::x86_64::serial::write_dec_u64(reclaim_report.region_count());
    arch::x86_64::serial::write_str(" raw_bytes=");
    arch::x86_64::serial::write_dec_u64(reclaim_report.bytes());
    arch::x86_64::serial::write_str(" active_page_table_frames=");
    arch::x86_64::serial::write_dec_u64(reclaim_report.active_page_table_frames());
    arch::x86_64::serial::write_str(" bootloader_page_table_frames=");
    arch::x86_64::serial::write_dec_u64(reclaim_report.bootloader_page_table_frames());
    arch::x86_64::serial::write_str(" descriptor_table_pages=");
    arch::x86_64::serial::write_dec_u64(reclaim_report.descriptor_table_pages());
    arch::x86_64::serial::write_str(" task_state_segment_pages=");
    arch::x86_64::serial::write_dec_u64(reclaim_report.task_state_segment_pages());
    arch::x86_64::serial::write_str(" direct_map_regions=");
    arch::x86_64::serial::write_dec_u64(reclaim_report.direct_map_regions());
    arch::x86_64::serial::write_str(" reservation_records=");
    arch::x86_64::serial::write_dec_u64(reclaim_report.reservation_records());
    arch::x86_64::serial::write_str("\r\n");

    // SAFETY: the verified Limine snapshot and reclaim audit establish the one
    // physical-memory domain owned by this boot-time PMM. No other live PMM is
    // created for these allocatable ranges. The domain token is consumed below.
    let physical_memory_domain = match unsafe {
        memory::PhysicalMemoryDomain::claim_exclusive(
            &ZYROS_PHYSICAL_MEMORY_DOMAIN_OWNER,
            reclaimed_memory_map,
        )
    } {
        Ok(domain) => domain,
        Err(error) => {
            arch::x86_64::serial::write_str("[FAIL] Physical-memory domain claim: ");
            arch::x86_64::serial::write_str(error.as_str());
            arch::x86_64::serial::write_str("\r\n");
            debugcon_write_str("[DEBUG] ZYROS_PHYSICAL_MEMORY_DOMAIN_CLAIM_FAILED\r\n");
            arch::x86_64::halt_forever();
        }
    };
    let frame_allocator = match memory::PhysicalFrameAllocator::new_with_reservations(
        physical_memory_domain,
        frame_size,
        free_storage,
        &reservation_registry,
    ) {
        Ok(allocator) => allocator,
        Err(error) => {
            arch::x86_64::serial::write_str("[FAIL] Physical frame allocator: ");
            arch::x86_64::serial::write_str(error.as_str());
            arch::x86_64::serial::write_str("\r\n");
            debugcon_write_str("[DEBUG] ZYROS_FRAME_ALLOCATOR_INIT_FAILED\r\n");
            arch::x86_64::halt_forever();
        }
    };

    if frame_allocator.reclaimed_bootloader_frames() == 0
        || frame_allocator.bootloader_reserved_frames() == 0
    {
        arch::x86_64::serial::write_str(
            "[FAIL] Bootloader reclaim did not preserve dependencies and admit free frames.\r\n",
        );
        debugcon_write_str("[DEBUG] ZYROS_BOOTLOADER_RECLAIM_PMM_FAILED\r\n");
        arch::x86_64::halt_forever();
    }

    arch::x86_64::serial::write_str(
        "[ OK ] Bootloader-reclaimable memory admitted to PMM after reservation exclusions\r\n",
    );
    debugcon_write_str("[DEBUG] ZYROS_BOOTLOADER_RECLAIM_PMM_PASSED\r\n");
    arch::x86_64::serial::write_str("[ OK ] Physical frame allocator initialized\r\n");
    arch::x86_64::serial::write_str("[PMM] frame_size=");
    arch::x86_64::serial::write_hex_u64(frame_allocator.frame_size().bytes());
    arch::x86_64::serial::write_str(" total_frames=");
    arch::x86_64::serial::write_dec_u64(frame_allocator.total_frames());
    arch::x86_64::serial::write_str(" usable_frames=");
    arch::x86_64::serial::write_dec_u64(frame_allocator.usable_frames());
    arch::x86_64::serial::write_str(" reclaimed_bootloader_frames=");
    arch::x86_64::serial::write_dec_u64(frame_allocator.reclaimed_bootloader_frames());
    arch::x86_64::serial::write_str(" bootloader_reserved_frames=");
    arch::x86_64::serial::write_dec_u64(frame_allocator.bootloader_reserved_frames());
    arch::x86_64::serial::write_str(" free_storage_capacity=");
    arch::x86_64::serial::write_dec_u64(free_storage_capacity);
    arch::x86_64::serial::write_str(" reserved_frames=");
    arch::x86_64::serial::write_dec_u64(frame_allocator.reserved_frames());
    arch::x86_64::serial::write_str(" reservation_records=");
    arch::x86_64::serial::write_dec_u64(frame_allocator.reservation_count() as u64);
    arch::x86_64::serial::write_str("\r\n");

    // Run the portable Buddy zone planner against the exact normalized map and
    // reservation ledger already consumed by the active PMM. This is a
    // descriptive parity audit only: it does not construct Buddy allocators,
    // claim physical ranges a second time, or change the active PMM.
    let buddy_zone_summary = match memory::MemoryMapZonePlanner::summarize(
        frame_allocator.memory_map(),
        Some(&reservation_registry),
        frame_size,
        18,
        memory::MemoryZoneClassPolicy::new(
            memory::BuddyZoneClass::new(1),
            memory::BuddyZoneClass::new(2),
        ),
    ) {
        Ok(summary) => summary,
        Err(error) => {
            arch::x86_64::serial::write_str("[FAIL] Buddy zone planning audit: ");
            arch::x86_64::serial::write_str(error.as_str());
            arch::x86_64::serial::write_str("\r\n");
            debugcon_write_str("[DEBUG] ZYROS_BUDDY_ZONE_PLAN_AUDIT_FAILED\r\n");
            arch::x86_64::halt_forever();
        }
    };

    if buddy_zone_summary.zone_count() == 0
        || buddy_zone_summary.frame_count() != frame_allocator.total_frames()
        || buddy_zone_summary.frame_size_bytes() != frame_size.bytes()
    {
        arch::x86_64::serial::write_str(
            "[FAIL] Buddy zone plan does not match the active PMM frame inventory.\r\n",
        );
        arch::x86_64::serial::write_str("[BUDDY-PLAN] planned_frames=");
        arch::x86_64::serial::write_dec_u64(buddy_zone_summary.frame_count());
        arch::x86_64::serial::write_str(" pmm_frames=");
        arch::x86_64::serial::write_dec_u64(frame_allocator.total_frames());
        arch::x86_64::serial::write_str(" zones=");
        arch::x86_64::serial::write_dec_u64(buddy_zone_summary.zone_count() as u64);
        arch::x86_64::serial::write_str("\r\n");
        debugcon_write_str("[DEBUG] ZYROS_BUDDY_ZONE_PLAN_PARITY_FAILED\r\n");
        arch::x86_64::halt_forever();
    }

    arch::x86_64::serial::write_str("[BUDDY-PLAN] zones=");
    arch::x86_64::serial::write_dec_u64(buddy_zone_summary.zone_count() as u64);
    arch::x86_64::serial::write_str(" frames=");
    arch::x86_64::serial::write_dec_u64(buddy_zone_summary.frame_count());
    arch::x86_64::serial::write_str(" max_order=");
    arch::x86_64::serial::write_dec_u64(buddy_zone_summary.max_order().unwrap_or(0) as u64);
    arch::x86_64::serial::write_str(" largest_zone_frames=");
    arch::x86_64::serial::write_dec_u64(buddy_zone_summary.largest_zone_frames());
    arch::x86_64::serial::write_str("\r\n");
    arch::x86_64::serial::write_str(
        "[ OK ] Buddy zone plan matches active PMM allocatable-frame inventory\r\n",
    );
    debugcon_write_str("[DEBUG] ZYROS_BUDDY_ZONE_PLAN_PARITY_PASSED\r\n");

    // Compute the complete raw metadata-array budget before any future global
    // PMM-to-Buddy handoff. This remains a read-only preflight: no Buddy zone
    // is constructed and the active PMM retains every allocatable frame.
    let buddy_claim_words = match buddy_zone_summary.required_claim_words() {
        Some(words) if words > 0 => words,
        _ => {
            arch::x86_64::serial::write_str(
                "[FAIL] Buddy zone claim-workspace requirement is invalid.\r\n",
            );
            debugcon_write_str("[DEBUG] ZYROS_BUDDY_METADATA_PREFLIGHT_FAILED\r\n");
            arch::x86_64::halt_forever();
        }
    };
    let buddy_metadata_bytes = match buddy_zone_summary.full_capacity_metadata_bytes() {
        Some(bytes) if bytes > 0 => bytes,
        _ => {
            arch::x86_64::serial::write_str(
                "[FAIL] Buddy metadata workspace size overflowed or is empty.\r\n",
            );
            debugcon_write_str("[DEBUG] ZYROS_BUDDY_METADATA_PREFLIGHT_FAILED\r\n");
            arch::x86_64::halt_forever();
        }
    };
    if buddy_zone_summary.required_bitmap_words() == 0
        || buddy_zone_summary.full_capacity_free_block_slots() as u64
            != buddy_zone_summary.frame_count()
    {
        arch::x86_64::serial::write_str(
            "[FAIL] Buddy metadata workspace does not cover the complete planned inventory.\r\n",
        );
        debugcon_write_str("[DEBUG] ZYROS_BUDDY_METADATA_PREFLIGHT_FAILED\r\n");
        arch::x86_64::halt_forever();
    }
    arch::x86_64::serial::write_str("[BUDDY-METADATA] zones=");
    arch::x86_64::serial::write_dec_u64(buddy_zone_summary.zone_count() as u64);
    arch::x86_64::serial::write_str(" frames=");
    arch::x86_64::serial::write_dec_u64(buddy_zone_summary.frame_count());
    arch::x86_64::serial::write_str(" bitmap_words=");
    arch::x86_64::serial::write_dec_u64(buddy_zone_summary.required_bitmap_words() as u64);
    arch::x86_64::serial::write_str(" free_block_slots=");
    arch::x86_64::serial::write_dec_u64(buddy_zone_summary.full_capacity_free_block_slots() as u64);
    arch::x86_64::serial::write_str(" claim_words=");
    arch::x86_64::serial::write_dec_u64(buddy_claim_words as u64);
    arch::x86_64::serial::write_str(" raw_bytes=");
    arch::x86_64::serial::write_dec_u64(buddy_metadata_bytes as u64);
    arch::x86_64::serial::write_str("\r\n");
    arch::x86_64::serial::write_str(
        "[ OK ] Complete multi-zone Buddy metadata workspace preflight passed\r\n",
    );
    debugcon_write_str("[DEBUG] ZYROS_BUDDY_METADATA_PREFLIGHT_PASSED\r\n");

    // Rehearse the reversible PMM-to-Buddy domain handoff before issuing any
    // PMM frame tokens. This validates the real domain, plan, and exclusive
    // claim APIs without constructing a Buddy allocator or committing ownership.
    let handoff_classes = memory::MemoryZoneClassPolicy::new(
        memory::BuddyZoneClass::new(1),
        memory::BuddyZoneClass::new(2),
    );
    let pmm_handoff_before = frame_allocator.accounting_snapshot();
    if arch::x86_64::activation::interrupts_enabled()
        || !pmm_handoff_before.is_quiescent()
        || pmm_handoff_before.issued_frames() != 0
        || pmm_handoff_before.reusable_frames() != 0
        || pmm_handoff_before.total_frames() != buddy_zone_summary.frame_count()
    {
        arch::x86_64::serial::write_str(
            "[FAIL] PMM-to-Buddy handoff rehearsal requires disabled interrupts and a quiescent, parity-checked PMM.\r\n",
        );
        debugcon_write_str("[DEBUG] ZYROS_PMM_BUDDY_HANDOFF_REHEARSAL_FAILED\r\n");
        arch::x86_64::halt_forever();
    }

    // SAFETY: this is early single-BSP boot with maskable interrupts disabled;
    // no device/DMA clients or competing allocators have been started, and the
    // PMM has issued no frame tokens. The active HHDM remains the serialized
    // access path, but this rehearsal only reads the copied map/reservation
    // metadata while the PMM domain is detached and never dereferences a
    // transferred allocatable frame. The domain is restored before allocation.
    let handoff_domain = match unsafe { frame_allocator.into_handoff_domain() } {
        Ok(domain) => domain,
        Err(failure) => {
            arch::x86_64::serial::write_str("[FAIL] PMM-to-Buddy domain handoff rehearsal: ");
            arch::x86_64::serial::write_str(failure.reason().as_str());
            arch::x86_64::serial::write_str("\r\n");
            debugcon_write_str("[DEBUG] ZYROS_PMM_BUDDY_HANDOFF_REHEARSAL_FAILED\r\n");
            arch::x86_64::halt_forever();
        }
    };
    let handoff_accounting = handoff_domain.accounting();
    let handoff_reservation_count = handoff_domain.reservation_count();
    if handoff_accounting != pmm_handoff_before
        || !handoff_accounting.is_quiescent()
        || handoff_accounting.issued_frames() != 0
        || handoff_accounting.reusable_frames() != 0
        || handoff_domain.frame_size().bytes() != frame_size.bytes()
        || handoff_domain.total_frames() != buddy_zone_summary.frame_count()
        || handoff_reservation_count == 0
    {
        arch::x86_64::serial::write_str(
            "[FAIL] Handoff domain accounting or reservation identity is inconsistent.\r\n",
        );
        debugcon_write_str("[DEBUG] ZYROS_PMM_BUDDY_HANDOFF_REHEARSAL_FAILED\r\n");
        arch::x86_64::halt_forever();
    }

    // SAFETY: this single-BSP boot path owns the BSS plan workspace. The
    // previous rehearsal has no live borrow of it, and the checked capacity
    // bounds the returned slice.
    let handoff_plans_storage = unsafe {
        core::slice::from_raw_parts_mut(
            core::ptr::addr_of_mut!(ZYROS_BUDDY_ZONE_PLAN_STORAGE).cast::<memory::MemoryZonePlan>(),
            BUDDY_ZONE_PLAN_CAPACITY,
        )
    };
    let handoff_plan_count =
        match handoff_domain.plan_zones(18, handoff_classes, handoff_plans_storage) {
            Ok(count) if count > 0 && count <= handoff_plans_storage.len() => count,
            Ok(_) => {
                arch::x86_64::serial::write_str(
                    "[FAIL] Handoff domain produced an empty or oversized Buddy plan set.\r\n",
                );
                debugcon_write_str("[DEBUG] ZYROS_PMM_BUDDY_HANDOFF_REHEARSAL_FAILED\r\n");
                arch::x86_64::halt_forever();
            }
            Err(error) => {
                arch::x86_64::serial::write_str("[FAIL] Handoff domain Buddy planning: ");
                arch::x86_64::serial::write_str(error.as_str());
                arch::x86_64::serial::write_str("\r\n");
                debugcon_write_str("[DEBUG] ZYROS_PMM_BUDDY_HANDOFF_REHEARSAL_FAILED\r\n");
                arch::x86_64::halt_forever();
            }
        };
    let handoff_plans = &handoff_plans_storage[..handoff_plan_count];
    let handoff_summary =
        match handoff_domain.validate_zone_plans(18, handoff_classes, handoff_plans) {
            Ok(summary) => summary,
            Err(error) => {
                arch::x86_64::serial::write_str(
                    "[FAIL] Handoff domain source-derived plan validation: ",
                );
                arch::x86_64::serial::write_str(error.as_str());
                arch::x86_64::serial::write_str("\r\n");
                debugcon_write_str("[DEBUG] ZYROS_PMM_BUDDY_HANDOFF_REHEARSAL_FAILED\r\n");
                arch::x86_64::halt_forever();
            }
        };
    if handoff_summary != buddy_zone_summary
        || handoff_summary.zone_count() != handoff_plan_count
        || handoff_summary.required_claim_words() != Some(buddy_claim_words)
    {
        arch::x86_64::serial::write_str(
            "[FAIL] Replayed handoff plan differs from the PMM-derived Buddy preflight.\r\n",
        );
        debugcon_write_str("[DEBUG] ZYROS_PMM_BUDDY_HANDOFF_REHEARSAL_FAILED\r\n");
        arch::x86_64::halt_forever();
    }
    if handoff_summary.max_order().map_or(true, |order| order < 3) {
        arch::x86_64::serial::write_str(
            "[FAIL] Buddy inventory cannot satisfy the required order-3 runtime hardening test.\r\n",
        );
        debugcon_write_str("[DEBUG] ZYROS_BUDDY_RUNTIME_STRESS_UNAVAILABLE\r\n");
        arch::x86_64::halt_forever();
    }

    // Preserve the exact per-zone inventory used by every boot profile. This
    // makes profile-to-profile differences auditable instead of comparing only
    // aggregate frame and zone counts.
    arch::x86_64::serial::write_str("[BUDDY-ZONE-INVENTORY] zones=");
    arch::x86_64::serial::write_dec_u64(handoff_plan_count as u64);
    arch::x86_64::serial::write_str(" frames=");
    arch::x86_64::serial::write_dec_u64(handoff_summary.frame_count());
    arch::x86_64::serial::write_str(" largest_zone_frames=");
    arch::x86_64::serial::write_dec_u64(handoff_summary.largest_zone_frames());
    arch::x86_64::serial::write_str(" max_order=");
    arch::x86_64::serial::write_dec_u64(handoff_summary.max_order().unwrap_or(0) as u64);
    arch::x86_64::serial::write_str("\r\n");
    for (index, plan) in handoff_plans.iter().copied().enumerate() {
        arch::x86_64::serial::write_str("[BUDDY-ZONE-PLAN] index=");
        arch::x86_64::serial::write_dec_u64(index as u64);
        arch::x86_64::serial::write_str(" base=");
        arch::x86_64::serial::write_hex_u64(plan.base_address());
        arch::x86_64::serial::write_str(" frames=");
        arch::x86_64::serial::write_dec_u64(plan.frame_count());
        arch::x86_64::serial::write_str(" order=");
        arch::x86_64::serial::write_dec_u64(plan.order() as u64);
        arch::x86_64::serial::write_str(" class=");
        arch::x86_64::serial::write_dec_u64(plan.class().value() as u64);
        arch::x86_64::serial::write_str("\r\n");
    }
    debugcon_write_str("[DEBUG] ZYROS_BUDDY_ZONE_INVENTORY_REPORTED\r\n");

    // SAFETY: this claim bitset is dedicated to the one active claim set.
    // The preceding rehearsal has released and verified every bit as zero.
    let handoff_claim_words = unsafe {
        core::slice::from_raw_parts_mut(
            core::ptr::addr_of_mut!(ZYROS_BUDDY_ZONE_CLAIM_STORAGE)
                .cast::<core::sync::atomic::AtomicUsize>(),
            BUDDY_ZONE_CLAIM_WORD_CAPACITY,
        )
    };
    let claim_set = match handoff_domain.claim_zone_plans(
        18,
        handoff_classes,
        handoff_plans,
        handoff_claim_words,
    ) {
        Ok(claim_set) => claim_set,
        Err(error) => {
            arch::x86_64::serial::write_str("[FAIL] Exclusive Buddy zone-plan claim set: ");
            arch::x86_64::serial::write_str(error.as_str());
            arch::x86_64::serial::write_str("\r\n");
            debugcon_write_str("[DEBUG] ZYROS_PMM_BUDDY_HANDOFF_REHEARSAL_FAILED\r\n");
            arch::x86_64::halt_forever();
        }
    };
    if claim_set.summary() != handoff_summary || claim_set.plan_count() != handoff_plan_count {
        arch::x86_64::serial::write_str(
            "[FAIL] Exclusive Buddy claim set does not match the validated plan inventory.\r\n",
        );
        debugcon_write_str("[DEBUG] ZYROS_PMM_BUDDY_HANDOFF_REHEARSAL_FAILED\r\n");
        arch::x86_64::halt_forever();
    }

    let first_handoff_claim = match claim_set.claim(0) {
        Ok(claim) => claim,
        Err(error) => {
            arch::x86_64::serial::write_str("[FAIL] First exclusive Buddy zone claim: ");
            arch::x86_64::serial::write_str(error.as_str());
            arch::x86_64::serial::write_str("\r\n");
            debugcon_write_str("[DEBUG] ZYROS_PMM_BUDDY_HANDOFF_REHEARSAL_FAILED\r\n");
            arch::x86_64::halt_forever();
        }
    };
    if claim_set.claimed_count() != 1 || claim_set.claim(0).is_ok() {
        arch::x86_64::serial::write_str("[FAIL] Duplicate Buddy zone claim was not rejected.\r\n");
        debugcon_write_str("[DEBUG] ZYROS_PMM_BUDDY_HANDOFF_REHEARSAL_FAILED\r\n");
        arch::x86_64::halt_forever();
    }
    drop(first_handoff_claim);
    if claim_set.claimed_count() != 0 {
        arch::x86_64::serial::write_str(
            "[FAIL] Buddy zone claim did not release its uncommitted claim bit.\r\n",
        );
        debugcon_write_str("[DEBUG] ZYROS_PMM_BUDDY_HANDOFF_REHEARSAL_FAILED\r\n");
        arch::x86_64::halt_forever();
    }

    // Prepare every zone concurrently in its own metadata slices, then run the
    // complete-set manager validation. This phase deliberately drops the
    // prepared batch before restoring PMM; it does not commit ownership.
    let free_blocks_storage = unsafe {
        core::slice::from_raw_parts_mut(
            core::ptr::addr_of_mut!(ZYROS_BUDDY_FREE_BLOCK_STORAGE)
                .cast::<memory::BuddyFreeBlockSlot>(),
            BUDDY_FREE_BLOCK_STORAGE_CAPACITY,
        )
    };
    let bitmap_storage = unsafe {
        core::slice::from_raw_parts_mut(
            core::ptr::addr_of_mut!(ZYROS_BUDDY_BITMAP_STORAGE).cast::<u64>(),
            BUDDY_BITMAP_STORAGE_CAPACITY,
        )
    };
    let prepared_descriptor_storage = unsafe {
        core::slice::from_raw_parts_mut(
            core::ptr::addr_of_mut!(ZYROS_BUDDY_PREPARED_DESCRIPTOR_STORAGE)
                .cast::<core::mem::MaybeUninit<u64>>(),
            BUDDY_DESCRIPTOR_STORAGE_WORDS,
        )
    };
    let committed_descriptor_storage = unsafe {
        core::slice::from_raw_parts_mut(
            core::ptr::addr_of_mut!(ZYROS_BUDDY_COMMITTED_DESCRIPTOR_STORAGE)
                .cast::<core::mem::MaybeUninit<u64>>(),
            BUDDY_DESCRIPTOR_STORAGE_WORDS,
        )
    };

    let batch_preflight_result = match prepare_buddy_batch_preflight(
        &claim_set,
        free_blocks_storage,
        bitmap_storage,
        prepared_descriptor_storage,
        committed_descriptor_storage,
        false,
    ) {
        Ok((None, report)) => Ok(report),
        Ok((Some(prepared_manager), _)) => {
            drop(prepared_manager);
            Err(BuddyBatchPreflightError::ClaimLeak)
        }
        Err(error) => Err(error),
    };
    if claim_set.claimed_count() != 0 {
        arch::x86_64::serial::write_str(
            "[FAIL] Buddy claim rehearsal left outstanding plan claims.\r\n",
        );
        debugcon_write_str("[DEBUG] ZYROS_PMM_BUDDY_HANDOFF_REHEARSAL_FAILED\r\n");
        arch::x86_64::halt_forever();
    }
    drop(claim_set);
    if handoff_claim_words
        .iter()
        .any(|word| word.load(core::sync::atomic::Ordering::Acquire) != 0)
    {
        arch::x86_64::serial::write_str(
            "[FAIL] Buddy claim workspace was not cleared after the reversible rehearsal.\r\n",
        );
        debugcon_write_str("[DEBUG] ZYROS_PMM_BUDDY_HANDOFF_REHEARSAL_FAILED\r\n");
        arch::x86_64::halt_forever();
    }

    let (restored_domain, restored_reservations, restored_frame_size, restored_accounting) =
        match handoff_domain.into_domain_parts() {
            Ok(parts) => parts,
            Err(_) => {
                arch::x86_64::serial::write_str("[FAIL] Reversible Buddy rehearsal committed or retained a domain claim unexpectedly.\r\n");
                debugcon_write_str("[DEBUG] ZYROS_PMM_BUDDY_HANDOFF_REHEARSAL_FAILED\r\n");
                arch::x86_64::halt_forever();
            }
        };
    let restored_reservations = match restored_reservations {
        Some(reservations) => reservations,
        None => {
            arch::x86_64::serial::write_str(
                "[FAIL] Reversible Buddy rehearsal lost the PMM reservation source.\r\n",
            );
            debugcon_write_str("[DEBUG] ZYROS_PMM_BUDDY_HANDOFF_REHEARSAL_FAILED\r\n");
            arch::x86_64::halt_forever();
        }
    };
    let mut frame_allocator = match memory::PhysicalFrameAllocator::new_with_reservations(
        restored_domain,
        restored_frame_size,
        restored_free_storage,
        restored_reservations,
    ) {
        Ok(allocator) => allocator,
        Err(error) => {
            arch::x86_64::serial::write_str(
                "[FAIL] PMM restoration after Buddy handoff rehearsal: ",
            );
            arch::x86_64::serial::write_str(error.as_str());
            arch::x86_64::serial::write_str("\r\n");
            debugcon_write_str("[DEBUG] ZYROS_PMM_BUDDY_HANDOFF_REHEARSAL_FAILED\r\n");
            arch::x86_64::halt_forever();
        }
    };
    let restored_pmm_accounting = frame_allocator.accounting_snapshot();
    if restored_accounting != pmm_handoff_before
        || restored_pmm_accounting != pmm_handoff_before
        || !restored_accounting.is_quiescent()
        || restored_accounting.issued_frames() != 0
        || restored_accounting.reusable_frames() != 0
        || !restored_pmm_accounting.is_quiescent()
        || restored_pmm_accounting.issued_frames() != 0
        || restored_pmm_accounting.reusable_frames() != 0
        || restored_accounting.total_frames() != frame_allocator.total_frames()
        || frame_allocator.total_frames() != buddy_zone_summary.frame_count()
        || frame_allocator.frame_size().bytes() != frame_size.bytes()
        || frame_allocator.reservation_count() != handoff_reservation_count
    {
        arch::x86_64::serial::write_str(
            "[FAIL] Restored PMM inventory differs from the pre-handoff accounting.\r\n",
        );
        debugcon_write_str("[DEBUG] ZYROS_PMM_BUDDY_HANDOFF_REHEARSAL_FAILED\r\n");
        arch::x86_64::halt_forever();
    }

    // Report batch validation only after all prepared claims were dropped and
    // the original PMM inventory was reconstructed and audited.
    match batch_preflight_result {
        Ok(report) => {
            arch::x86_64::serial::write_str("[BUDDY-BATCH-PREFLIGHT] zones=");
            arch::x86_64::serial::write_dec_u64(report.zone_count as u64);
            arch::x86_64::serial::write_str(" frames=");
            arch::x86_64::serial::write_dec_u64(report.total_frames);
            arch::x86_64::serial::write_str(" prepared=");
            arch::x86_64::serial::write_dec_u64(report.zone_count as u64);
            arch::x86_64::serial::write_str(" audited=");
            arch::x86_64::serial::write_dec_u64(report.zone_count as u64);
            arch::x86_64::serial::write_str(" free_block_slots=");
            arch::x86_64::serial::write_dec_u64(report.free_block_slots as u64);
            arch::x86_64::serial::write_str(" bitmap_words=");
            arch::x86_64::serial::write_dec_u64(report.bitmap_words as u64);
            arch::x86_64::serial::write_str(" prepared_slot_bytes=");
            arch::x86_64::serial::write_dec_u64(report.prepared_slot_bytes as u64);
            arch::x86_64::serial::write_str(" prepared_required_bytes=");
            arch::x86_64::serial::write_dec_u64(report.prepared_storage_bytes as u64);
            arch::x86_64::serial::write_str(" prepared_capacity_bytes=");
            arch::x86_64::serial::write_dec_u64(
                (BUDDY_DESCRIPTOR_STORAGE_WORDS * core::mem::size_of::<u64>()) as u64,
            );
            arch::x86_64::serial::write_str(" committed_slot_bytes=");
            arch::x86_64::serial::write_dec_u64(report.committed_slot_bytes as u64);
            arch::x86_64::serial::write_str(" committed_required_bytes=");
            arch::x86_64::serial::write_dec_u64(report.committed_storage_bytes as u64);
            arch::x86_64::serial::write_str(" committed_capacity_bytes=");
            arch::x86_64::serial::write_dec_u64(
                (BUDDY_DESCRIPTOR_STORAGE_WORDS * core::mem::size_of::<u64>()) as u64,
            );
            arch::x86_64::serial::write_str(" manager_preflight=1 committed=0 restored=1\r\n");
            arch::x86_64::serial::write_str(
                "[ OK ] All source-derived Buddy zones were simultaneously prepared and batch-validated; PMM restored without ownership commit\r\n",
            );
            debugcon_write_str("[DEBUG] ZYROS_BUDDY_BATCH_PREFLIGHT_PASSED\r\n");
            // Preserve the older CI marker while consumers migrate to the
            // more precise batch-preflight marker.
            debugcon_write_str("[DEBUG] ZYROS_BUDDY_CONSTRUCTION_REHEARSAL_PASSED\r\n");
        }
        Err(BuddyBatchPreflightError::WorkspaceCapacity) => {
            // Capacity is a supported fallback: the handoff remains reversible
            // and the PMM is reconstructed below. The 256 MiB CI profile is
            // expected to fit and its QEMU gate requires the success marker.
            arch::x86_64::serial::write_str(
                "[BUDDY-BATCH-PREFLIGHT] skipped=workspace-capacity committed=0 restored=1\r\n",
            );
            debugcon_write_str("[DEBUG] ZYROS_BUDDY_BATCH_PREFLIGHT_SKIPPED_CAPACITY\r\n");
        }
        Err(error) => {
            arch::x86_64::serial::write_str("[FAIL] Buddy batch preflight: ");
            arch::x86_64::serial::write_str(error.as_str());
            arch::x86_64::serial::write_str("\r\n");
            debugcon_write_str("[DEBUG] ZYROS_BUDDY_BATCH_PREFLIGHT_FAILED\r\n");
            arch::x86_64::halt_forever();
        }
    }
    arch::x86_64::serial::write_str("[PMM-BUDDY-HANDOFF] zones=");
    arch::x86_64::serial::write_dec_u64(handoff_plan_count as u64);
    arch::x86_64::serial::write_str(" frames=");
    arch::x86_64::serial::write_dec_u64(handoff_summary.frame_count());
    arch::x86_64::serial::write_str(" claim_words=");
    arch::x86_64::serial::write_dec_u64(buddy_claim_words as u64);
    arch::x86_64::serial::write_str(" duplicate_rejected=1 restored=1\r\n");
    arch::x86_64::serial::write_str("[ OK ] Reversible PMM-to-Buddy domain handoff and exclusive zone-claim rehearsal passed\r\n");
    debugcon_write_str("[DEBUG] ZYROS_PMM_BUDDY_HANDOFF_REHEARSAL_PASSED\r\n");

    // The frame token is move-only: it cannot be copied or cloned in safe Rust.
    let mut frames: [Option<memory::PhysicalFrame<'_>>; 3] = [None, None, None];
    let mut original_addresses = [0u64; 3];
    let mut previous_address = 0u64;

    for index in 0..3usize {
        let frame = match frame_allocator.allocate_frame() {
            Ok(Some(frame)) => frame,
            Ok(None) => {
                arch::x86_64::serial::write_str(
                    "[FAIL] Physical frame allocator ran out during smoke test.\r\n",
                );
                debugcon_write_str("[DEBUG] ZYROS_FRAME_ALLOCATION_TEST_FAILED\r\n");
                arch::x86_64::halt_forever();
            }
            Err(error) => {
                arch::x86_64::serial::write_str("[FAIL] Physical frame allocation: ");
                arch::x86_64::serial::write_str(error.as_str());
                arch::x86_64::serial::write_str("\r\n");
                debugcon_write_str("[DEBUG] ZYROS_FRAME_ALLOCATION_TEST_FAILED\r\n");
                arch::x86_64::halt_forever();
            }
        };

        let address = frame.start_address();
        if address % frame_allocator.frame_size().bytes() != 0
            || (index > 0 && address <= previous_address)
        {
            arch::x86_64::serial::write_str(
                "[FAIL] Physical frame alignment or uniqueness check failed.\r\n",
            );
            debugcon_write_str("[DEBUG] ZYROS_FRAME_ALLOCATION_TEST_FAILED\r\n");
            arch::x86_64::halt_forever();
        }

        arch::x86_64::serial::write_str("[PMM] allocated[");
        arch::x86_64::serial::write_dec_u64(index as u64);
        arch::x86_64::serial::write_str("]=");
        arch::x86_64::serial::write_hex_u64(address);
        arch::x86_64::serial::write_str("\r\n");

        original_addresses[index] = address;
        previous_address = address;
        frames[index] = Some(frame);
    }

    // Release the middle frame and verify that the next allocation reuses it.
    let middle_address = frames[1].as_ref().unwrap().start_address();
    let middle_frame = frames[1].take().unwrap();
    if let Err(failure) = frame_allocator.free_frame(middle_frame) {
        arch::x86_64::serial::write_str("[FAIL] Physical frame release: ");
        arch::x86_64::serial::write_str(failure.reason().as_str());
        arch::x86_64::serial::write_str("\r\n");
        let _returned_frame = failure.into_frame();
        debugcon_write_str("[DEBUG] ZYROS_FRAME_RELEASE_TEST_FAILED\r\n");
        arch::x86_64::halt_forever();
    }

    if frame_allocator.allocated_frames() != 2 || frame_allocator.reusable_frames() != 1 {
        arch::x86_64::serial::write_str(
            "[FAIL] Frame counters are inconsistent after release.\r\n",
        );
        debugcon_write_str("[DEBUG] ZYROS_FRAME_RELEASE_TEST_FAILED\r\n");
        arch::x86_64::halt_forever();
    }

    let reused_middle = match frame_allocator.allocate_frame() {
        Ok(Some(frame)) => frame,
        Ok(None) => {
            arch::x86_64::serial::write_str(
                "[FAIL] Released frame was not available for reuse.\r\n",
            );
            debugcon_write_str("[DEBUG] ZYROS_FRAME_REUSE_TEST_FAILED\r\n");
            arch::x86_64::halt_forever();
        }
        Err(error) => {
            arch::x86_64::serial::write_str("[FAIL] Reusing a released frame: ");
            arch::x86_64::serial::write_str(error.as_str());
            arch::x86_64::serial::write_str("\r\n");
            debugcon_write_str("[DEBUG] ZYROS_FRAME_REUSE_TEST_FAILED\r\n");
            arch::x86_64::halt_forever();
        }
    };

    if reused_middle.start_address() != middle_address {
        arch::x86_64::serial::write_str("[FAIL] Allocator did not reuse the released frame.\r\n");
        debugcon_write_str("[DEBUG] ZYROS_FRAME_REUSE_TEST_FAILED\r\n");
        arch::x86_64::halt_forever();
    }
    frames[1] = Some(reused_middle);

    // Return all three frames, then allocate again and verify uniqueness.
    for slot in frames.iter_mut() {
        let frame = slot.take().unwrap();
        if let Err(failure) = frame_allocator.free_frame(frame) {
            arch::x86_64::serial::write_str("[FAIL] Returning frame to reuse workspace: ");
            arch::x86_64::serial::write_str(failure.reason().as_str());
            arch::x86_64::serial::write_str("\r\n");
            let _returned_frame = failure.into_frame();
            debugcon_write_str("[DEBUG] ZYROS_FRAME_RELEASE_TEST_FAILED\r\n");
            arch::x86_64::halt_forever();
        }
    }

    if frame_allocator.allocated_frames() != 0 || frame_allocator.reusable_frames() != 3 {
        arch::x86_64::serial::write_str(
            "[FAIL] Frame counters are inconsistent after returning all frames.\r\n",
        );
        debugcon_write_str("[DEBUG] ZYROS_FRAME_RELEASE_TEST_FAILED\r\n");
        arch::x86_64::halt_forever();
    }

    // This audit proves that every PMM-issued token has been returned to the
    // bounded reuse workspace. It does not prove that external mappings,
    // aliases, or device references have been removed; those remain separate
    // platform ownership obligations before any future allocator handoff.
    let pmm_quiescence = frame_allocator.accounting_snapshot();
    if !pmm_quiescence.is_consistent() || !pmm_quiescence.is_quiescent() {
        arch::x86_64::serial::write_str("[FAIL] PMM token-quiescence accounting audit failed.\r\n");
        debugcon_write_str("[DEBUG] ZYROS_PMM_QUIESCENCE_AUDIT_FAILED\r\n");
        arch::x86_64::halt_forever();
    }
    arch::x86_64::serial::write_str("[PMM-AUDIT] quiescent=1 issued=");
    arch::x86_64::serial::write_dec_u64(pmm_quiescence.issued_frames());
    arch::x86_64::serial::write_str(" reusable=");
    arch::x86_64::serial::write_dec_u64(pmm_quiescence.reusable_frames() as u64);
    arch::x86_64::serial::write_str(" never_issued=");
    arch::x86_64::serial::write_dec_u64(pmm_quiescence.never_issued_frames().unwrap_or(0));
    arch::x86_64::serial::write_str("\r\n");
    arch::x86_64::serial::write_str(
        "[ OK ] PMM frame-token quiescence accounting audit passed\r\n",
    );
    debugcon_write_str("[DEBUG] ZYROS_PMM_QUIESCENCE_AUDIT_PASSED\r\n");

    let mut reused_frames: [Option<memory::PhysicalFrame<'_>>; 3] = [None, None, None];
    let mut reused_addresses = [0u64; 3];
    for index in 0..3usize {
        let frame = match frame_allocator.allocate_frame() {
            Ok(Some(frame)) => frame,
            Ok(None) => {
                arch::x86_64::serial::write_str("[FAIL] Reuse workspace unexpectedly empty.\r\n");
                debugcon_write_str("[DEBUG] ZYROS_FRAME_REUSE_TEST_FAILED\r\n");
                arch::x86_64::halt_forever();
            }
            Err(error) => {
                arch::x86_64::serial::write_str("[FAIL] Reallocating released frame: ");
                arch::x86_64::serial::write_str(error.as_str());
                arch::x86_64::serial::write_str("\r\n");
                debugcon_write_str("[DEBUG] ZYROS_FRAME_REUSE_TEST_FAILED\r\n");
                arch::x86_64::halt_forever();
            }
        };

        let address = frame.start_address();
        if !original_addresses.contains(&address) || reused_addresses[..index].contains(&address) {
            arch::x86_64::serial::write_str("[FAIL] Reused frame is unknown or duplicated.\r\n");
            debugcon_write_str("[DEBUG] ZYROS_FRAME_REUSE_TEST_FAILED\r\n");
            arch::x86_64::halt_forever();
        }
        reused_addresses[index] = address;
        reused_frames[index] = Some(frame);
    }

    if reused_frames.iter().any(|slot| slot.is_none()) {
        arch::x86_64::serial::write_str(
            "[FAIL] Reallocated frame ownership tokens were not retained.\r\n",
        );
        debugcon_write_str("[DEBUG] ZYROS_FRAME_REUSE_TEST_FAILED\r\n");
        arch::x86_64::halt_forever();
    }

    if frame_allocator.allocated_frames() != 3
        || frame_allocator.reusable_frames() != 0
        || frame_allocator.issued_frames() != 3
    {
        arch::x86_64::serial::write_str(
            "[FAIL] Frame allocator counters failed the reuse test.\r\n",
        );
        debugcon_write_str("[DEBUG] ZYROS_FRAME_REUSE_TEST_FAILED\r\n");
        arch::x86_64::halt_forever();
    }

    let pmm_live_accounting = frame_allocator.accounting_snapshot();
    if !pmm_live_accounting.is_consistent()
        || pmm_live_accounting.is_quiescent()
        || pmm_live_accounting.allocated_frames() != 3
    {
        arch::x86_64::serial::write_str("[FAIL] PMM live-token accounting audit failed.\r\n");
        debugcon_write_str("[DEBUG] ZYROS_PMM_LIVE_ACCOUNTING_AUDIT_FAILED\r\n");
        arch::x86_64::halt_forever();
    }

    // Access only an allocated frame from the validated Limine Usable map.
    // The bounded window performs volatile byte access without exposing a
    // raw pointer or changing the active page tables.
    {
        let test_frame = reused_frames[0].as_mut().unwrap();
        let mut window = match unsafe { direct_map.view_frame(test_frame) } {
            Ok(window) => window,
            Err(error) => {
                arch::x86_64::serial::write_str("[FAIL] Physical frame direct-map view: ");
                arch::x86_64::serial::write_str(error.as_str());
                arch::x86_64::serial::write_str("\r\n");
                debugcon_write_str("[DEBUG] ZYROS_DIRECT_MAP_TEST_FAILED\r\n");
                arch::x86_64::halt_forever();
            }
        };

        if window.is_empty() || window.len() < 2 {
            arch::x86_64::serial::write_str(
                "[FAIL] Physical frame is too small for direct-map test.\r\n",
            );
            debugcon_write_str("[DEBUG] ZYROS_DIRECT_MAP_TEST_FAILED\r\n");
            arch::x86_64::halt_forever();
        }

        let frame_length = window.len();
        let last_offset = frame_length - 1;
        let out_of_bounds = frame_length;

        // Seed every byte so the test proves that zero_fill covers the entire
        // frame, not just the first and last locations.
        for offset in 0..frame_length {
            if window.write_byte(offset, 0xA5).is_err() {
                arch::x86_64::serial::write_str(
                    "[FAIL] Physical frame zero-fill seed write failed.\r\n",
                );
                debugcon_write_str("[DEBUG] ZYROS_FRAME_ZERO_FILL_FAILED\r\n");
                arch::x86_64::halt_forever();
            }
        }

        window.zero_fill();
        for offset in 0..frame_length {
            if window.read_byte(offset) != Ok(0) {
                arch::x86_64::serial::write_str(
                    "[FAIL] Physical frame zero-fill left non-zero data.\r\n",
                );
                debugcon_write_str("[DEBUG] ZYROS_FRAME_ZERO_FILL_FAILED\r\n");
                arch::x86_64::halt_forever();
            }
        }

        if window.write_byte(0, 0xA5).is_err()
            || window.write_byte(last_offset, 0x5A).is_err()
            || window.read_byte(0) != Ok(0xA5)
            || window.read_byte(last_offset) != Ok(0x5A)
            || window.read_byte(out_of_bounds).is_ok()
            || window.write_byte(out_of_bounds, 0).is_ok()
        {
            arch::x86_64::serial::write_str(
                "[FAIL] Physical frame direct-map read/write test failed.\r\n",
            );
            debugcon_write_str("[DEBUG] ZYROS_DIRECT_MAP_TEST_FAILED\r\n");
            arch::x86_64::halt_forever();
        }

        // Leave the smoke-test frame clean for subsequent page-table tests.
        window.zero_fill();
    }

    if !boot::contract_tests::test_kernel_frame_provider_contract(&direct_map, &mut frame_allocator)
    {
        arch::x86_64::serial::write_str(
            "[FAIL] Kernel physical-frame provider contract test failed.\r\n",
        );
        debugcon_write_str("[DEBUG] ZYROS_KERNEL_FRAME_PROVIDER_FAILED\r\n");
        arch::x86_64::halt_forever();
    }
    arch::x86_64::serial::write_str("[ OK ] Kernel physical-frame provider allocation, zero-fill, and release contract passed\r\n");
    debugcon_write_str("[DEBUG] ZYROS_KERNEL_FRAME_PROVIDER_PASSED\r\n");

    arch::x86_64::serial::write_str(
        "[ OK ] Physical frame zero-fill initialization test passed\r\n",
    );
    debugcon_write_str("[DEBUG] ZYROS_FRAME_ZERO_FILL_PASSED\r\n");
    arch::x86_64::serial::write_str("[ OK ] Physical frame direct-map access test passed\r\n");
    debugcon_write_str("[DEBUG] ZYROS_DIRECT_MAP_TEST_PASSED\r\n");

    arch::x86_64::serial::write_str("[PMM] active_frames=");
    arch::x86_64::serial::write_dec_u64(frame_allocator.allocated_frames());
    arch::x86_64::serial::write_str(" reusable_frames=");
    arch::x86_64::serial::write_dec_u64(frame_allocator.reusable_frames() as u64);
    arch::x86_64::serial::write_str(" remaining_frames=");
    arch::x86_64::serial::write_dec_u64(frame_allocator.remaining_frames());
    arch::x86_64::serial::write_str(" issued_frames=");
    arch::x86_64::serial::write_dec_u64(frame_allocator.issued_frames());
    arch::x86_64::serial::write_str("\r\n");
    arch::x86_64::serial::write_str("[ OK ] Physical frame allocation smoke test passed\r\n");
    arch::x86_64::serial::write_str("[ OK ] Physical frame release/reuse smoke test passed\r\n");
    debugcon_write_str("[DEBUG] ZYROS_FRAME_ALLOCATOR_TEST_PASSED\r\n");

    if !boot::contract_tests::test_bounded_reuse_workspace() {
        arch::x86_64::serial::write_str("[FAIL] Bounded frame reuse workspace test failed.\r\n");
        debugcon_write_str("[DEBUG] ZYROS_FRAME_WORKSPACE_TEST_FAILED\r\n");
        arch::x86_64::halt_forever();
    }
    arch::x86_64::serial::write_str("[ OK ] Bounded frame reuse workspace test passed\r\n");
    debugcon_write_str("[DEBUG] ZYROS_FRAME_WORKSPACE_TEST_PASSED\r\n");

    if !boot::contract_tests::test_allocator_identity_is_unique() {
        arch::x86_64::serial::write_str(
            "[FAIL] Physical-frame allocator identity isolation test failed.\r\n",
        );
        debugcon_write_str("[DEBUG] ZYROS_FRAME_ALLOCATOR_ID_TEST_FAILED\r\n");
        arch::x86_64::halt_forever();
    }
    arch::x86_64::serial::write_str(
        "[ OK ] Physical-frame allocator identity isolation test passed\r\n",
    );
    debugcon_write_str("[DEBUG] ZYROS_FRAME_ALLOCATOR_ID_TEST_PASSED\r\n");

    if !boot::contract_tests::test_shared_physical_frame_reference_management() {
        arch::x86_64::serial::write_str(
            "[FAIL] Shared physical-frame reference management test failed.\r\n",
        );
        debugcon_write_str("[DEBUG] ZYROS_SHARED_PHYSICAL_FRAME_TEST_FAILED\r\n");
        arch::x86_64::halt_forever();
    }
    arch::x86_64::serial::write_str(
        "[ OK ] Shared physical-frame reference management and retryable release test passed\r\n",
    );
    debugcon_write_str("[DEBUG] ZYROS_SHARED_PHYSICAL_FRAME_TEST_PASSED\r\n");

    if !arch::x86_64::cpu::test_contract() {
        arch::x86_64::serial::write_str("[FAIL] x86-64 CPU discovery contract test failed.\r\n");
        debugcon_write_str("[DEBUG] ZYROS_CPU_DISCOVERY_CONTRACT_FAILED\r\n");
        arch::x86_64::halt_forever();
    }
    arch::x86_64::serial::write_str(
        "[ OK ] x86-64 CPU feature and topology discovery contract test passed\r\n",
    );
    debugcon_write_str("[DEBUG] ZYROS_CPU_DISCOVERY_CONTRACT_PASSED\r\n");

    if !arch::x86_64::tlb::test_contract() {
        arch::x86_64::serial::write_str(
            "[FAIL] x86-64 TLB invalidation planning contract test failed.\r\n",
        );
        debugcon_write_str("[DEBUG] ZYROS_TLB_INVALIDATION_CONTRACT_FAILED\r\n");
        arch::x86_64::halt_forever();
    }
    arch::x86_64::serial::write_str(
        "[ OK ] x86-64 TLB invalidation planning contract test passed\r\n",
    );
    debugcon_write_str("[DEBUG] ZYROS_TLB_INVALIDATION_CONTRACT_PASSED\r\n");

    if !unsafe { arch::x86_64::tlb::test_local_page_invalidation() } {
        arch::x86_64::serial::write_str(
            "[FAIL] local x86-64 TLB invalidation smoke test failed.\r\n",
        );
        debugcon_write_str("[DEBUG] ZYROS_TLB_LOCAL_INVALIDATION_FAILED\r\n");
        arch::x86_64::halt_forever();
    }
    arch::x86_64::serial::write_str("[ OK ] local x86-64 TLB invalidation smoke test passed\r\n");
    debugcon_write_str("[DEBUG] ZYROS_TLB_LOCAL_INVALIDATION_PASSED\r\n");

    if !boot::contract_tests::test_memory_reservation_contract() {
        arch::x86_64::serial::write_str(
            "[FAIL] Physical memory reservation contract test failed.\r\n",
        );
        debugcon_write_str("[DEBUG] ZYROS_MEMORY_RESERVATION_TEST_FAILED\r\n");
        arch::x86_64::halt_forever();
    }
    arch::x86_64::serial::write_str(
        "[ OK ] Physical memory reservation and allocator exclusion test passed\r\n",
    );
    debugcon_write_str("[DEBUG] ZYROS_MEMORY_RESERVATION_TEST_PASSED\r\n");

    if !boot::contract_tests::test_claimed_multi_zone_buddy_audit() {
        arch::x86_64::serial::write_str(
            "[FAIL] Claimed multi-zone Buddy accounting audit test failed.\r\n",
        );
        debugcon_write_str("[DEBUG] ZYROS_CLAIMED_MULTI_ZONE_BUDDY_AUDIT_FAILED\r\n");
        arch::x86_64::halt_forever();
    }
    arch::x86_64::serial::write_str(
        "[ OK ] Claimed multi-zone Buddy accounting audit test passed\r\n",
    );
    debugcon_write_str("[DEBUG] ZYROS_CLAIMED_MULTI_ZONE_BUDDY_AUDIT_PASSED\r\n");

    if !boot::contract_tests::test_virtual_memory_contract() {
        arch::x86_64::serial::write_str("[FAIL] Portable virtual-memory contract test failed.\r\n");
        debugcon_write_str("[DEBUG] ZYROS_VIRTUAL_MEMORY_CONTRACT_FAILED\r\n");
        arch::x86_64::halt_forever();
    }
    arch::x86_64::serial::write_str("[ OK ] Portable virtual-memory contract test passed\r\n");
    debugcon_write_str("[DEBUG] ZYROS_VIRTUAL_MEMORY_CONTRACT_PASSED\r\n");

    if !boot::contract_tests::test_address_space_lifecycle() {
        arch::x86_64::serial::write_str("[FAIL] Portable address-space lifecycle test failed.\r\n");
        debugcon_write_str("[DEBUG] ZYROS_ADDRESS_SPACE_LIFECYCLE_FAILED\r\n");
        arch::x86_64::halt_forever();
    }
    arch::x86_64::serial::write_str(
        "[ OK ] Portable address-space mapping/guard lifecycle test passed\r\n",
    );
    debugcon_write_str("[DEBUG] ZYROS_ADDRESS_SPACE_LIFECYCLE_PASSED\r\n");

    if !boot::contract_tests::test_kernel_image_layout_contract() {
        arch::x86_64::serial::write_str("[FAIL] Kernel image layout contract test failed.\r\n");
        debugcon_write_str("[DEBUG] ZYROS_KERNEL_IMAGE_LAYOUT_CONTRACT_FAILED\r\n");
        arch::x86_64::halt_forever();
    }
    arch::x86_64::serial::write_str("[ OK ] Kernel image layout contract test passed\r\n");
    debugcon_write_str("[DEBUG] ZYROS_KERNEL_IMAGE_LAYOUT_CONTRACT_PASSED\r\n");

    if !boot::contract_tests::test_intermediate_page_table_accessed_bit_policy() {
        arch::x86_64::serial::write_str(
            "[FAIL] x86-64 intermediate page-table Accessed-bit policy contract test failed.\r\n",
        );
        debugcon_write_str("[DEBUG] ZYROS_INTERMEDIATE_PAGING_ACCESSED_POLICY_FAILED\r\n");
        arch::x86_64::halt_forever();
    }
    arch::x86_64::serial::write_str(
        "[ OK ] x86-64 intermediate page-table Accessed-bit policy contract test passed\r\n",
    );
    debugcon_write_str("[DEBUG] ZYROS_INTERMEDIATE_PAGING_ACCESSED_POLICY_PASSED\r\n");

    if !arch::x86_64::stack::test_contract() {
        arch::x86_64::serial::write_str(
            "[FAIL] Bootstrap stack watermark contract test failed.\r\n",
        );
        debugcon_write_str("[DEBUG] ZYROS_BOOTSTRAP_STACK_WATERMARK_CONTRACT_FAILED\r\n");
        arch::x86_64::halt_forever();
    }
    arch::x86_64::serial::write_str(
        "[ OK ] Bootstrap stack watermark and canary-zone contract test passed\r\n",
    );
    debugcon_write_str("[DEBUG] ZYROS_BOOTSTRAP_STACK_WATERMARK_CONTRACT_PASSED\r\n");

    let bootstrap_stack = kernel_image_layout.bootstrap_stack();
    let allocator_object_virtual_start = core::ptr::addr_of!(frame_allocator) as usize as u64;
    let allocator_object_byte_length = core::mem::size_of_val(&frame_allocator) as u64;
    let allocator_object_audit = match arch::x86_64::memory_inventory::audit_bootstrap_stack_object(
        &page_table_inspector,
        bootstrap_stack,
        allocator_object_virtual_start,
        allocator_object_byte_length,
    ) {
        Ok(report) => report,
        Err(error) => {
            arch::x86_64::serial::write_str("[FAIL] Physical allocator object inventory: ");
            arch::x86_64::serial::write_str(error.as_str());
            arch::x86_64::serial::write_str("\r\n");
            debugcon_write_str("[DEBUG] ZYROS_RUNTIME_MEMORY_INVENTORY_FAILED\r\n");
            arch::x86_64::halt_forever();
        }
    };
    let writable_data_segment = kernel_image_layout.writable_data();
    let free_workspace_audit =
        match arch::x86_64::memory_inventory::audit_writable_kernel_image_object(
            &page_table_inspector,
            writable_data_segment,
            free_storage_virtual_start,
            free_storage_byte_length,
        ) {
            Ok(report) => report,
            Err(error) => {
                arch::x86_64::serial::write_str(
                    "[FAIL] Physical allocator metadata workspace inventory: ",
                );
                arch::x86_64::serial::write_str(error.as_str());
                arch::x86_64::serial::write_str("\r\n");
                debugcon_write_str("[DEBUG] ZYROS_RUNTIME_MEMORY_INVENTORY_FAILED\r\n");
                arch::x86_64::halt_forever();
            }
        };
    let restored_free_workspace_audit =
        match arch::x86_64::memory_inventory::audit_writable_kernel_image_object(
            &page_table_inspector,
            writable_data_segment,
            restored_free_storage_virtual_start,
            restored_free_storage_byte_length,
        ) {
            Ok(report) => report,
            Err(error) => {
                arch::x86_64::serial::write_str(
                    "[FAIL] Restored physical allocator metadata workspace inventory: ",
                );
                arch::x86_64::serial::write_str(error.as_str());
                arch::x86_64::serial::write_str("\r\n");
                debugcon_write_str("[DEBUG] ZYROS_RUNTIME_MEMORY_INVENTORY_FAILED\r\n");
                arch::x86_64::halt_forever();
            }
        };

    arch::x86_64::serial::write_str("[MEMORY] active_page_table_frames=");
    arch::x86_64::serial::write_dec_u64(page_table_ownership.total_frames());
    arch::x86_64::serial::write_str(" bootloader_reclaimable=");
    arch::x86_64::serial::write_dec_u64(page_table_ownership.bootloader_reclaimable_frames());
    arch::x86_64::serial::write_str(" other_protected=");
    arch::x86_64::serial::write_dec_u64(page_table_ownership.other_protected_frames());
    arch::x86_64::serial::write_str("\r\n");
    arch::x86_64::serial::write_str("[MEMORY] hhdm_regions=");
    arch::x86_64::serial::write_dec_u64(direct_map_report.region_count());
    arch::x86_64::serial::write_str(" mapping_spans=");
    arch::x86_64::serial::write_dec_u64(direct_map_report.mapping_span_count());
    arch::x86_64::serial::write_str(" bytes_audited=");
    arch::x86_64::serial::write_dec_u64(direct_map_report.bytes_audited());
    arch::x86_64::serial::write_str("\r\n");
    arch::x86_64::serial::write_str("[ALLOC-META] allocator_object_pages=");
    arch::x86_64::serial::write_dec_u64(allocator_object_audit.page_count());
    arch::x86_64::serial::write_str(" free_workspace_bss_pages=");
    arch::x86_64::serial::write_dec_u64(free_workspace_audit.page_count());
    arch::x86_64::serial::write_str(" restored_free_workspace_bss_pages=");
    arch::x86_64::serial::write_dec_u64(restored_free_workspace_audit.page_count());
    arch::x86_64::serial::write_str("\r\n");
    arch::x86_64::serial::write_str("[ OK ] Active page-table frames, allocator metadata, and required HHDM ranges inventoried\r\n");
    debugcon_write_str("[DEBUG] ZYROS_RUNTIME_MEMORY_INVENTORY_PASSED\r\n");

    arch::x86_64::serial::write_str("[PAGING] levels=");
    arch::x86_64::serial::write_dec_u64(page_table_inspector.levels() as u64);
    arch::x86_64::serial::write_str(" root=");
    arch::x86_64::serial::write_hex_u64(page_table_inspector.root_physical_address());
    arch::x86_64::serial::write_str(" physical_bits=");
    arch::x86_64::serial::write_dec_u64(page_table_inspector.physical_address_bits() as u64);
    arch::x86_64::serial::write_str("\r\n");

    let frame_physical_address = reused_frames[0].as_ref().unwrap().start_address();
    let hhdm_virtual_address = match hhdm_offset.checked_add(frame_physical_address) {
        Some(address) => address,
        None => {
            arch::x86_64::serial::write_str("[FAIL] HHDM virtual address overflow.\r\n");
            debugcon_write_str("[DEBUG] ZYROS_PAGE_TABLE_INSPECTION_FAILED\r\n");
            arch::x86_64::halt_forever();
        }
    };

    let hhdm_translation =
        match page_table_inspector.translate(memory::VirtualAddress::new(hhdm_virtual_address)) {
            Ok(Some(translation)) => translation,
            Ok(None) => {
                arch::x86_64::serial::write_str(
                    "[FAIL] Allocated frame is absent from the active HHDM.\r\n",
                );
                debugcon_write_str("[DEBUG] ZYROS_PAGE_TABLE_INSPECTION_FAILED\r\n");
                arch::x86_64::halt_forever();
            }
            Err(error) => {
                arch::x86_64::serial::write_str("[FAIL] HHDM page-table walk: ");
                arch::x86_64::serial::write_str(error.as_str());
                arch::x86_64::serial::write_str("\r\n");
                debugcon_write_str("[DEBUG] ZYROS_PAGE_TABLE_INSPECTION_FAILED\r\n");
                arch::x86_64::halt_forever();
            }
        };

    if hhdm_translation.physical_address().value() != frame_physical_address
        || !hhdm_translation.permissions().is_writable()
        || hhdm_translation.permissions().is_user_accessible()
    {
        arch::x86_64::serial::write_str(
            "[FAIL] HHDM translation or effective permissions are incorrect.\r\n",
        );
        debugcon_write_str("[DEBUG] ZYROS_PAGE_TABLE_INSPECTION_FAILED\r\n");
        arch::x86_64::halt_forever();
    }

    let kernel_virtual_address = memory::VirtualAddress::new(_start as *const () as usize as u64);
    let kernel_translation = match page_table_inspector.translate(kernel_virtual_address) {
        Ok(Some(translation)) => translation,
        Ok(None) => {
            arch::x86_64::serial::write_str(
                "[FAIL] Kernel entry is absent from active page tables.\r\n",
            );
            debugcon_write_str("[DEBUG] ZYROS_PAGE_TABLE_INSPECTION_FAILED\r\n");
            arch::x86_64::halt_forever();
        }
        Err(error) => {
            arch::x86_64::serial::write_str("[FAIL] Kernel page-table walk: ");
            arch::x86_64::serial::write_str(error.as_str());
            arch::x86_64::serial::write_str("\r\n");
            debugcon_write_str("[DEBUG] ZYROS_PAGE_TABLE_INSPECTION_FAILED\r\n");
            arch::x86_64::halt_forever();
        }
    };

    if !kernel_translation.permissions().is_executable()
        || kernel_translation.permissions().is_user_accessible()
    {
        arch::x86_64::serial::write_str(
            "[FAIL] Kernel entry mapping has unexpected effective permissions.\r\n",
        );
        debugcon_write_str("[DEBUG] ZYROS_PAGE_TABLE_INSPECTION_FAILED\r\n");
        arch::x86_64::halt_forever();
    }

    let noncanonical_address = 1u64 << page_table_inspector.linear_address_bits();
    if page_table_inspector
        .translate(memory::VirtualAddress::new(noncanonical_address))
        .err()
        != Some(arch::x86_64::paging_inspect::PageTableInspectError::NonCanonicalVirtualAddress)
    {
        arch::x86_64::serial::write_str(
            "[FAIL] Non-canonical virtual address was not rejected.\r\n",
        );
        debugcon_write_str("[DEBUG] ZYROS_PAGE_TABLE_INSPECTION_FAILED\r\n");
        arch::x86_64::halt_forever();
    }

    arch::x86_64::serial::write_str("[PAGING] HHDM page_size=");
    arch::x86_64::serial::write_hex_u64(hhdm_translation.page_size_bytes());
    arch::x86_64::serial::write_str(" frame_va=");
    arch::x86_64::serial::write_hex_u64(hhdm_virtual_address);
    arch::x86_64::serial::write_str(" -> frame_pa=");
    arch::x86_64::serial::write_hex_u64(hhdm_translation.physical_address().value());
    arch::x86_64::serial::write_str("\r\n");

    arch::x86_64::serial::write_str("[PAGING] kernel_va=");
    arch::x86_64::serial::write_hex_u64(_start as *const () as usize as u64);
    arch::x86_64::serial::write_str(" -> kernel_pa=");
    arch::x86_64::serial::write_hex_u64(kernel_translation.physical_address().value());
    arch::x86_64::serial::write_str("\r\n");

    arch::x86_64::serial::write_str("[ OK ] Active x86-64 page-table inspection test passed\r\n");
    debugcon_write_str("[DEBUG] ZYROS_PAGE_TABLE_INSPECTION_PASSED\r\n");

    // The three reused-frame smoke-test tokens have no later consumers. Return
    // them before constructing the long-lived detached paging fixtures.
    let reused_frames_allocated_before_release = frame_allocator.allocated_frames();
    let mut reused_frames_released = 0usize;
    for slot in reused_frames.iter_mut() {
        let Some(frame) = slot.take() else {
            arch::x86_64::serial::write_str(
                "[FAIL] Reused-frame smoke-test token was missing at final release.\r\n",
            );
            debugcon_write_str("[DEBUG] ZYROS_PMM_TEST_FIXTURE_RECLAIM_FAILED\r\n");
            arch::x86_64::halt_forever();
        };
        if let Err(failure) = frame_allocator.free_frame(frame) {
            arch::x86_64::serial::write_str("[FAIL] Returning reused-frame smoke-test token: ");
            arch::x86_64::serial::write_str(failure.reason().as_str());
            arch::x86_64::serial::write_str("\r\n");
            let _returned_frame = failure.into_frame();
            debugcon_write_str("[DEBUG] ZYROS_PMM_TEST_FIXTURE_RECLAIM_FAILED\r\n");
            arch::x86_64::halt_forever();
        }
        reused_frames_released += 1;
    }
    if reused_frames_released != 3
        || frame_allocator.allocated_frames() + reused_frames_released as u64
            != reused_frames_allocated_before_release
    {
        arch::x86_64::serial::write_str(
            "[FAIL] Reused-frame smoke-test release accounting is inconsistent.\r\n",
        );
        debugcon_write_str("[DEBUG] ZYROS_PMM_TEST_FIXTURE_RECLAIM_FAILED\r\n");
        arch::x86_64::halt_forever();
    }
    arch::x86_64::serial::write_str("[PMM-TEST-FIXTURE-RELEASE] reused_frames=3 returned=3\r\n");
    debugcon_write_str("[DEBUG] ZYROS_REUSED_SMOKE_FRAMES_RECLAIMED\r\n");

    // Build a separate, allocator-owned x86-64 page-table hierarchy.
    // The hierarchy is intentionally detached: CR3 and active Limine tables
    // remain untouched. A fixed caller-owned pool bounds the number of tables.
    const TABLE_FRAME_CAPACITY: usize = 12;
    const TEST_MAPPING_COUNT: usize = 5;
    const NATIVE_BACKING_FRAME_COUNT: usize = 6;

    let page_table_levels = page_table_inspector.levels();
    let mut native_table_frames: [Option<memory::PhysicalFrame<'_>>; TABLE_FRAME_CAPACITY] = [
        None, None, None, None, None, None, None, None, None, None, None, None,
    ];
    let mut native_table_frame_active = [false; TABLE_FRAME_CAPACITY];

    for slot in native_table_frames.iter_mut() {
        *slot = Some(allocate_frame_or_halt(
            &mut frame_allocator,
            "Native page-table workspace allocation",
            "[DEBUG] ZYROS_NATIVE_PAGING_TEST_FAILED\r\n",
        ));
    }

    let mut native_backing_frames: [Option<memory::PhysicalFrame<'_>>; NATIVE_BACKING_FRAME_COUNT] =
        [None, None, None, None, None, None];
    for slot in native_backing_frames.iter_mut() {
        *slot = Some(allocate_frame_or_halt(
            &mut frame_allocator,
            "Native mapping backing-frame allocation",
            "[DEBUG] ZYROS_MULTI_MAPPING_TEST_FAILED\r\n",
        ));
    }

    let mut native_page_table = match unsafe {
        arch::x86_64::paging_build::DetachedPageTable::new(
            &direct_map,
            &mut native_table_frames,
            &mut native_table_frame_active,
            page_table_levels,
            page_table_inspector.physical_address_bits(),
        )
    } {
        Ok(table) => table,
        Err(error) => {
            arch::x86_64::serial::write_str("[FAIL] Detached page-table initialization: ");
            arch::x86_64::serial::write_str(error.as_str());
            arch::x86_64::serial::write_str("\r\n");
            debugcon_write_str("[DEBUG] ZYROS_NATIVE_PAGING_TEST_FAILED\r\n");
            arch::x86_64::halt_forever();
        }
    };

    let native_page_size = match memory::PageSize::new(4096) {
        Ok(size) => size,
        Err(_) => {
            arch::x86_64::serial::write_str("[FAIL] Could not describe native 4 KiB mapping.\r\n");
            debugcon_write_str("[DEBUG] ZYROS_MULTI_MAPPING_TEST_FAILED\r\n");
            arch::x86_64::halt_forever();
        }
    };
    let permissions_read_write = match memory::PagePermissions::new(true, true, false) {
        Ok(permissions) => permissions,
        Err(_) => {
            arch::x86_64::serial::write_str(
                "[FAIL] Could not describe read/write page permissions.\r\n",
            );
            debugcon_write_str("[DEBUG] ZYROS_MULTI_MAPPING_TEST_FAILED\r\n");
            arch::x86_64::halt_forever();
        }
    };
    let permissions_read_only = match memory::PagePermissions::new(true, false, false) {
        Ok(permissions) => permissions,
        Err(_) => {
            arch::x86_64::serial::write_str(
                "[FAIL] Could not describe read-only page permissions.\r\n",
            );
            debugcon_write_str("[DEBUG] ZYROS_MULTI_MAPPING_TEST_FAILED\r\n");
            arch::x86_64::halt_forever();
        }
    };
    let permissions_read_execute = match memory::PagePermissions::new(true, false, true) {
        Ok(permissions) => permissions,
        Err(_) => {
            arch::x86_64::serial::write_str(
                "[FAIL] Could not describe read/execute page permissions.\r\n",
            );
            debugcon_write_str("[DEBUG] ZYROS_MULTI_MAPPING_TEST_FAILED\r\n");
            arch::x86_64::halt_forever();
        }
    };

    // These addresses deliberately exercise progressively different branches:
    // same PT, new PT, new PD, and new PDPT/PML4 branch. All are canonical in
    // both four-level and five-level paging modes.
    let native_base = 0x0000_4000_0000_0000u64;
    let native_virtual_addresses = [
        native_base,
        native_base + 0x1000,
        native_base + 0x20_0000,
        native_base + 0x4000_0000,
        native_base + (1u64 << 39),
    ];
    let mut native_mappings: [Option<memory::PageMapping>; TEST_MAPPING_COUNT] =
        [None, None, None, None, None];

    for index in 0..TEST_MAPPING_COUNT {
        let backing_frame = native_backing_frames[index].as_ref().unwrap();
        let permissions = match index {
            0 | 3 => permissions_read_write,
            2 => permissions_read_execute,
            _ => permissions_read_only,
        };
        let mapping = match memory::PageMapping::new(
            memory::VirtualAddress::new(native_virtual_addresses[index]),
            memory::PhysicalAddress::new(backing_frame.start_address()),
            native_page_size,
            permissions,
        ) {
            Ok(mapping) => mapping,
            Err(_) => {
                arch::x86_64::serial::write_str(
                    "[FAIL] Native page mapping descriptor was rejected.\r\n",
                );
                debugcon_write_str("[DEBUG] ZYROS_MULTI_MAPPING_TEST_FAILED\r\n");
                arch::x86_64::halt_forever();
            }
        };

        if let Err(error) = native_page_table.map_4k(mapping, backing_frame) {
            arch::x86_64::serial::write_str(
                "[FAIL] Native multi-mapping page-table construction: ",
            );
            arch::x86_64::serial::write_str(error.as_str());
            arch::x86_64::serial::write_str("\r\n");
            debugcon_write_str("[DEBUG] ZYROS_MULTI_MAPPING_TEST_FAILED\r\n");
            arch::x86_64::halt_forever();
        }

        if let Err(error) = native_page_table.verify_mapping(mapping, backing_frame) {
            arch::x86_64::serial::write_str("[FAIL] Native page mapping verification: ");
            arch::x86_64::serial::write_str(error.as_str());
            arch::x86_64::serial::write_str("\r\n");
            debugcon_write_str("[DEBUG] ZYROS_MULTI_MAPPING_TEST_FAILED\r\n");
            arch::x86_64::halt_forever();
        }

        native_mappings[index] = Some(mapping);
    }

    if native_page_table.mapping_count() != TEST_MAPPING_COUNT {
        arch::x86_64::serial::write_str(
            "[FAIL] Detached page-table mapping count is inconsistent.\r\n",
        );
        debugcon_write_str("[DEBUG] ZYROS_MULTI_MAPPING_TEST_FAILED\r\n");
        arch::x86_64::halt_forever();
    }

    // Independently translate a byte within every mapping and verify the
    // physical offset plus the effective leaf permissions.
    let translation_offsets = [0x321u64, 0x101, 0x200, 0x55, 0x777];
    for index in 0..TEST_MAPPING_COUNT {
        let mapping = native_mappings[index].unwrap();
        let backing_frame = native_backing_frames[index].as_ref().unwrap();
        let offset = translation_offsets[index];
        let virtual_address = memory::VirtualAddress::new(mapping.virtual_start().value() + offset);
        let translation = match native_page_table.translate(virtual_address) {
            Ok(Some(translation)) => translation,
            _ => {
                arch::x86_64::serial::write_str(
                    "[FAIL] Detached multi-mapping translation failed.\r\n",
                );
                debugcon_write_str("[DEBUG] ZYROS_MULTI_MAPPING_TEST_FAILED\r\n");
                arch::x86_64::halt_forever();
            }
        };

        let expected_writable = index == 0 || index == 3;
        let expected_executable = index == 2;
        if translation.physical_address().value() != backing_frame.start_address() + offset
            || translation.page_size_bytes() != 4096
            || translation.is_writable() != expected_writable
            || translation.is_executable() != expected_executable
            || translation.is_user_accessible()
        {
            arch::x86_64::serial::write_str(
                "[FAIL] Detached mapping translation or permissions mismatch.\r\n",
            );
            debugcon_write_str("[DEBUG] ZYROS_MULTI_MAPPING_TEST_FAILED\r\n");
            arch::x86_64::halt_forever();
        }
    }

    // This page shares an existing PT branch but has no leaf entry.
    let unmapped_virtual_address = memory::VirtualAddress::new(native_base + 0x2000);
    match native_page_table.translate(unmapped_virtual_address) {
        Ok(None) => {}
        _ => {
            arch::x86_64::serial::write_str(
                "[FAIL] Detached page-table walker accepted an unmapped page.\r\n",
            );
            debugcon_write_str("[DEBUG] ZYROS_MULTI_MAPPING_TEST_FAILED\r\n");
            arch::x86_64::halt_forever();
        }
    }

    let noncanonical_detached_address =
        memory::VirtualAddress::new(1u64 << page_table_inspector.linear_address_bits());
    if native_page_table
        .translate(noncanonical_detached_address)
        .err()
        != Some(arch::x86_64::paging_build::PageTableBuildError::NonCanonicalVirtualAddress)
    {
        arch::x86_64::serial::write_str(
            "[FAIL] Detached page-table walker accepted a non-canonical address.\r\n",
        );
        debugcon_write_str("[DEBUG] ZYROS_MULTI_MAPPING_TEST_FAILED\r\n");
        arch::x86_64::halt_forever();
    }

    // Exercise permission changes on a detached 4 KiB leaf. The test moves
    // RW/NX -> RO/NX -> RX -> RW/NX, verifies every effective permission, and
    // confirms that translation identity and mapping accounting never change.
    let protection_test_address = native_mappings[0].unwrap().virtual_start();
    let mapping_count_before_protection = native_page_table.mapping_count();

    let previous_rw =
        match native_page_table.protect_4k(protection_test_address, permissions_read_only) {
            Ok(Some(previous)) => previous,
            _ => {
                arch::x86_64::serial::write_str(
                    "[FAIL] Detached RW-to-RO/NX protection transition failed.\r\n",
                );
                debugcon_write_str("[DEBUG] ZYROS_PAGE_PROTECTION_TEST_FAILED\r\n");
                arch::x86_64::halt_forever();
            }
        };
    let read_only = match native_page_table.translate(protection_test_address) {
        Ok(Some(current)) => current,
        _ => {
            arch::x86_64::serial::write_str(
                "[FAIL] Read-only detached mapping could not be translated.\r\n",
            );
            debugcon_write_str("[DEBUG] ZYROS_PAGE_PROTECTION_TEST_FAILED\r\n");
            arch::x86_64::halt_forever();
        }
    };
    if !previous_rw.is_writable()
        || previous_rw.is_executable()
        || read_only.is_writable()
        || read_only.is_executable()
        || read_only.is_user_accessible()
        || read_only.physical_address() != previous_rw.physical_address()
    {
        arch::x86_64::serial::write_str("[FAIL] RW-to-RO/NX transition changed mapping identity or permissions incorrectly.\r\n");
        debugcon_write_str("[DEBUG] ZYROS_PAGE_PROTECTION_TEST_FAILED\r\n");
        arch::x86_64::halt_forever();
    }

    let previous_ro =
        match native_page_table.protect_4k(protection_test_address, permissions_read_execute) {
            Ok(Some(previous)) => previous,
            _ => {
                arch::x86_64::serial::write_str(
                    "[FAIL] Detached RO/NX-to-RX protection transition failed.\r\n",
                );
                debugcon_write_str("[DEBUG] ZYROS_PAGE_PROTECTION_TEST_FAILED\r\n");
                arch::x86_64::halt_forever();
            }
        };
    let read_execute = match native_page_table.translate(protection_test_address) {
        Ok(Some(current)) => current,
        _ => {
            arch::x86_64::serial::write_str(
                "[FAIL] RX detached mapping could not be translated.\r\n",
            );
            debugcon_write_str("[DEBUG] ZYROS_PAGE_PROTECTION_TEST_FAILED\r\n");
            arch::x86_64::halt_forever();
        }
    };
    if previous_ro.is_writable()
        || previous_ro.is_executable()
        || read_execute.is_writable()
        || !read_execute.is_executable()
        || read_execute.is_user_accessible()
        || read_execute.physical_address() != read_only.physical_address()
    {
        arch::x86_64::serial::write_str("[FAIL] RO/NX-to-RX transition changed mapping identity or permissions incorrectly.\r\n");
        debugcon_write_str("[DEBUG] ZYROS_PAGE_PROTECTION_TEST_FAILED\r\n");
        arch::x86_64::halt_forever();
    }

    let previous_rx =
        match native_page_table.protect_4k(protection_test_address, permissions_read_write) {
            Ok(Some(previous)) => previous,
            _ => {
                arch::x86_64::serial::write_str(
                    "[FAIL] Detached RX-to-RW/NX protection transition failed.\r\n",
                );
                debugcon_write_str("[DEBUG] ZYROS_PAGE_PROTECTION_TEST_FAILED\r\n");
                arch::x86_64::halt_forever();
            }
        };
    let restored_rw = match native_page_table.translate(protection_test_address) {
        Ok(Some(current)) => current,
        _ => {
            arch::x86_64::serial::write_str(
                "[FAIL] Restored RW/NX detached mapping could not be translated.\r\n",
            );
            debugcon_write_str("[DEBUG] ZYROS_PAGE_PROTECTION_TEST_FAILED\r\n");
            arch::x86_64::halt_forever();
        }
    };
    if previous_rx.is_writable()
        || !previous_rx.is_executable()
        || !restored_rw.is_writable()
        || restored_rw.is_executable()
        || restored_rw.is_user_accessible()
        || restored_rw.physical_address() != read_execute.physical_address()
        || native_page_table.mapping_count() != mapping_count_before_protection
    {
        arch::x86_64::serial::write_str(
            "[FAIL] RX-to-RW/NX transition or mapping accounting verification failed.\r\n",
        );
        debugcon_write_str("[DEBUG] ZYROS_PAGE_PROTECTION_TEST_FAILED\r\n");
        arch::x86_64::halt_forever();
    }

    if native_page_table.protect_4k(unmapped_virtual_address, permissions_read_only) != Ok(None)
        || native_page_table
            .protect_4k(noncanonical_detached_address, permissions_read_only)
            .err()
            != Some(arch::x86_64::paging_build::PageTableBuildError::NonCanonicalVirtualAddress)
    {
        arch::x86_64::serial::write_str(
            "[FAIL] Detached page protection accepted a missing or non-canonical mapping.\r\n",
        );
        debugcon_write_str("[DEBUG] ZYROS_PAGE_PROTECTION_TEST_FAILED\r\n");
        arch::x86_64::halt_forever();
    }

    arch::x86_64::serial::write_str(
        "[ OK ] Detached 4 KiB page permission-protection lifecycle test passed\r\n",
    );
    debugcon_write_str("[DEBUG] ZYROS_PAGE_PROTECTION_TEST_PASSED\r\n");

    // Reserve an explicitly non-present guard leaf in the same PT branch as
    // the existing fixtures. Hardware must still see a not-present PTE, while
    // the detached walker reports the software guard marker distinctly.
    let guard_test_address = unmapped_virtual_address;
    let guard_backing = native_backing_frames[5].as_ref().unwrap();
    let guard_mapping = match memory::PageMapping::new(
        guard_test_address,
        memory::PhysicalAddress::new(guard_backing.start_address()),
        native_page_size,
        permissions_read_write,
    ) {
        Ok(mapping) => mapping,
        Err(_) => {
            arch::x86_64::serial::write_str(
                "[FAIL] Guard-page collision fixture could not be described.\r\n",
            );
            debugcon_write_str("[DEBUG] ZYROS_GUARD_PAGE_TEST_FAILED\r\n");
            arch::x86_64::halt_forever();
        }
    };
    let mappings_before_guard = native_page_table.mapping_count();
    let guards_before_guard = native_page_table.guard_count();

    if native_page_table
        .reserve_guard_4k(guard_test_address)
        .is_err()
        || native_page_table.guard_count() != guards_before_guard + 1
        || native_page_table.mapping_count() != mappings_before_guard
        || native_page_table.translate(guard_test_address).err()
            != Some(arch::x86_64::paging_build::PageTableBuildError::GuardPageEncountered)
        || native_page_table
            .protect_4k(guard_test_address, permissions_read_only)
            .err()
            != Some(arch::x86_64::paging_build::PageTableBuildError::GuardPageEncountered)
        || native_page_table.unmap_4k(guard_test_address).err()
            != Some(arch::x86_64::paging_build::PageTableBuildError::GuardPageEncountered)
        || native_page_table.reserve_guard_4k(guard_test_address).err()
            != Some(arch::x86_64::paging_build::PageTableBuildError::GuardPageAlreadyReserved)
        || native_page_table.map_4k(guard_mapping, guard_backing).err()
            != Some(arch::x86_64::paging_build::PageTableBuildError::GuardPageReserved)
    {
        arch::x86_64::serial::write_str(
            "[FAIL] Guard-page reservation did not remain non-present and exclusive.\r\n",
        );
        debugcon_write_str("[DEBUG] ZYROS_GUARD_PAGE_TEST_FAILED\r\n");
        arch::x86_64::halt_forever();
    }

    if native_page_table.release_guard_4k(guard_test_address) != Ok(true)
        || native_page_table.guard_count() != guards_before_guard
        || native_page_table.mapping_count() != mappings_before_guard
        || native_page_table.translate(guard_test_address) != Ok(None)
        || native_page_table.release_guard_4k(guard_test_address) != Ok(false)
        || native_page_table
            .reserve_guard_4k(memory::VirtualAddress::new(native_base + 0x2001))
            .err()
            != Some(arch::x86_64::paging_build::PageTableBuildError::GuardPageMisaligned)
        || native_page_table
            .reserve_guard_4k(noncanonical_detached_address)
            .err()
            != Some(arch::x86_64::paging_build::PageTableBuildError::NonCanonicalVirtualAddress)
        || native_page_table
            .reserve_guard_4k(native_mappings[0].unwrap().virtual_start())
            .err()
            != Some(arch::x86_64::paging_build::PageTableBuildError::EntryAlreadyOccupied)
        || native_page_table
            .release_guard_4k(native_mappings[0].unwrap().virtual_start())
            .err()
            != Some(arch::x86_64::paging_build::PageTableBuildError::GuardPageNotReserved)
        || native_page_table
            .release_guard_4k(noncanonical_detached_address)
            .err()
            != Some(arch::x86_64::paging_build::PageTableBuildError::NonCanonicalVirtualAddress)
    {
        arch::x86_64::serial::write_str(
            "[FAIL] Guard-page release, accounting, or input validation failed.\r\n",
        );
        debugcon_write_str("[DEBUG] ZYROS_GUARD_PAGE_TEST_FAILED\r\n");
        arch::x86_64::halt_forever();
    }

    arch::x86_64::serial::write_str(
        "[ OK ] Detached guard-page reservation and release test passed\r\n",
    );
    debugcon_write_str("[DEBUG] ZYROS_GUARD_PAGE_TEST_PASSED\r\n");

    // A second mapping of an occupied virtual page must be rejected without
    // changing the existing translation or the mapping count.
    if native_page_table
        .map_4k(
            native_mappings[0].unwrap(),
            native_backing_frames[0].as_ref().unwrap(),
        )
        .err()
        != Some(arch::x86_64::paging_build::PageTableBuildError::EntryAlreadyOccupied)
    {
        arch::x86_64::serial::write_str("[FAIL] Duplicate detached mapping was not rejected.\r\n");
        debugcon_write_str("[DEBUG] ZYROS_MULTI_MAPPING_TEST_FAILED\r\n");
        arch::x86_64::halt_forever();
    }

    // A new PML4 branch requires three additional tables. The 12-frame pool
    // is deliberately sized so this request must fail before modifying it.
    let exhausted_virtual_address = memory::VirtualAddress::new(native_base + (1u64 << 40));
    let exhausted_mapping = match memory::PageMapping::new(
        exhausted_virtual_address,
        memory::PhysicalAddress::new(native_backing_frames[0].as_ref().unwrap().start_address()),
        native_page_size,
        permissions_read_only,
    ) {
        Ok(mapping) => mapping,
        Err(_) => {
            arch::x86_64::serial::write_str(
                "[FAIL] Could not describe workspace-exhaustion test mapping.\r\n",
            );
            debugcon_write_str("[DEBUG] ZYROS_MULTI_MAPPING_TEST_FAILED\r\n");
            arch::x86_64::halt_forever();
        }
    };
    let available_frames_before_exhaustion = native_page_table.available_table_frames();
    arch::x86_64::serial::write_str("[PAGING] table_frames_available_before_exhaustion=");
    arch::x86_64::serial::write_dec_u64(available_frames_before_exhaustion as u64);
    arch::x86_64::serial::write_str(" required_for_new_branch=3\r\n");

    // The fixture must have fewer than the three frames needed for a new
    // four-level branch (PDPT, PD, and PT). This remains true in both 4-level
    // and 5-level paging modes with this 12-frame workspace.
    if available_frames_before_exhaustion >= 3 {
        arch::x86_64::serial::write_str(
            "[FAIL] Workspace-exhaustion fixture has enough frames for the requested branch.\r\n",
        );
        debugcon_write_str("[DEBUG] ZYROS_MULTI_MAPPING_TEST_FAILED\r\n");
        arch::x86_64::halt_forever();
    }

    let used_frames_before_exhaustion = native_page_table.used_table_frames();
    let mappings_before_exhaustion = native_page_table.mapping_count();
    if native_page_table
        .map_4k(
            exhausted_mapping,
            native_backing_frames[0].as_ref().unwrap(),
        )
        .err()
        != Some(arch::x86_64::paging_build::PageTableBuildError::TableWorkspaceExhausted)
        || native_page_table.used_table_frames() != used_frames_before_exhaustion
        || native_page_table.mapping_count() != mappings_before_exhaustion
        || native_page_table.translate(exhausted_virtual_address) != Ok(None)
    {
        arch::x86_64::serial::write_str(
            "[FAIL] Page-table workspace exhaustion was not atomic.\r\n",
        );
        debugcon_write_str("[DEBUG] ZYROS_MULTI_MAPPING_TEST_FAILED\r\n");
        arch::x86_64::halt_forever();
    }

    arch::x86_64::serial::write_str("[ OK ] Detached page-table translation test passed\r\n");
    debugcon_write_str("[DEBUG] ZYROS_DETACHED_TRANSLATION_PASSED\r\n");
    // Remove all test mappings. A backing frame remains owned by the caller;
    // only empty intermediate page-table frames return to the builder pool.
    for index in 0..TEST_MAPPING_COUNT {
        let mapping = native_mappings[index].unwrap();
        let expected_physical = native_backing_frames[index]
            .as_ref()
            .unwrap()
            .start_address();
        let removed = match native_page_table.unmap_4k(mapping.virtual_start()) {
            Ok(Some(translation)) => translation,
            _ => {
                arch::x86_64::serial::write_str("[FAIL] Detached page-table unmap failed.\r\n");
                debugcon_write_str("[DEBUG] ZYROS_UNMAP_RECLAIM_TEST_FAILED\r\n");
                arch::x86_64::halt_forever();
            }
        };

        if removed.physical_address().value() != expected_physical
            || removed.page_size_bytes() != 4096
            || native_page_table.translate(mapping.virtual_start()) != Ok(None)
            || native_page_table.mapping_count() != TEST_MAPPING_COUNT - index - 1
        {
            arch::x86_64::serial::write_str(
                "[FAIL] Unmapped page translation or mapping count mismatch.\r\n",
            );
            debugcon_write_str("[DEBUG] ZYROS_UNMAP_RECLAIM_TEST_FAILED\r\n");
            arch::x86_64::halt_forever();
        }
    }

    if native_page_table.used_table_frames() != 1
        || native_page_table.available_table_frames() != TABLE_FRAME_CAPACITY - 1
        || native_page_table.mapping_count() != 0
        || native_page_table.unmap_4k(native_mappings[0].unwrap().virtual_start()) != Ok(None)
    {
        arch::x86_64::serial::write_str(
            "[FAIL] Empty page-table branches were not fully reclaimed.\r\n",
        );
        debugcon_write_str("[DEBUG] ZYROS_UNMAP_RECLAIM_TEST_FAILED\r\n");
        arch::x86_64::halt_forever();
    }

    // Reuse the reclaimed table-frame slots for a fresh mapping, then remove
    // it again. This verifies that reclamation is useful, not just accounting.
    let reuse_mapping = native_mappings[0].unwrap();
    let reuse_backing = native_backing_frames[0].as_ref().unwrap();
    if native_page_table
        .map_4k(reuse_mapping, reuse_backing)
        .is_err()
        || native_page_table
            .verify_mapping(reuse_mapping, reuse_backing)
            .is_err()
        || native_page_table.used_table_frames() != page_table_levels as usize
        || native_page_table
            .unmap_4k(reuse_mapping.virtual_start())
            .is_err()
        || native_page_table.used_table_frames() != 1
        || native_page_table.mapping_count() != 0
    {
        arch::x86_64::serial::write_str("[FAIL] Reclaimed page-table frame reuse test failed.\r\n");
        debugcon_write_str("[DEBUG] ZYROS_UNMAP_RECLAIM_TEST_FAILED\r\n");
        arch::x86_64::halt_forever();
    }

    arch::x86_64::serial::write_str(
        "[ OK ] Detached page-table unmap and empty-table reclamation test passed\r\n",
    );
    debugcon_write_str("[DEBUG] ZYROS_UNMAP_RECLAIM_TEST_PASSED\r\n");

    // Guard-only branches own intermediate page-table frames too. Releasing
    // the final guard must prune the empty branch and return every table frame.
    let guard_branch_address = exhausted_virtual_address;
    if native_page_table.used_table_frames() != 1
        || native_page_table
            .reserve_guard_4k(guard_branch_address)
            .is_err()
        || native_page_table.guard_count() != 1
        || native_page_table.used_table_frames() <= 1
        || native_page_table.translate(guard_branch_address).err()
            != Some(arch::x86_64::paging_build::PageTableBuildError::GuardPageEncountered)
        || native_page_table.release_guard_4k(guard_branch_address) != Ok(true)
        || native_page_table.guard_count() != 0
        || native_page_table.used_table_frames() != 1
        || native_page_table.available_table_frames() != TABLE_FRAME_CAPACITY - 1
        || native_page_table.translate(guard_branch_address) != Ok(None)
    {
        arch::x86_64::serial::write_str(
            "[FAIL] Guard-only page-table branch reclamation failed.\r\n",
        );
        debugcon_write_str("[DEBUG] ZYROS_GUARD_PAGE_RECLAIM_FAILED\r\n");
        arch::x86_64::halt_forever();
    }

    arch::x86_64::serial::write_str(
        "[ OK ] Guard-only page-table branch reclamation test passed\r\n",
    );
    debugcon_write_str("[DEBUG] ZYROS_GUARD_PAGE_RECLAIM_PASSED\r\n");

    // Borrow an existing active kernel-code page without transferring its
    // ownership, then reproduce it as an RX leaf in the detached candidate.
    let borrowed_kernel_page =
        match arch::x86_64::borrowed_frame::BorrowedPhysicalFrame::from_active_mapping(
            &page_table_inspector,
            kernel_virtual_address,
        ) {
            Ok(frame) => frame,
            Err(error) => {
                arch::x86_64::serial::write_str("[FAIL] Borrowing active kernel page: ");
                arch::x86_64::serial::write_str(error.as_str());
                arch::x86_64::serial::write_str("\r\n");
                debugcon_write_str("[DEBUG] ZYROS_BORROWED_FRAME_FAILED\r\n");
                arch::x86_64::halt_forever();
            }
        };

    let borrowed_kernel_virtual_page =
        memory::VirtualAddress::new(kernel_virtual_address.value() & !(4096 - 1));
    if borrowed_kernel_page.source_virtual_page() != borrowed_kernel_virtual_page
        || borrowed_kernel_page
            .source_permissions()
            .is_user_accessible()
        || !borrowed_kernel_page.source_permissions().is_executable()
    {
        arch::x86_64::serial::write_str(
            "[FAIL] Borrowed kernel page proof has invalid source metadata.\r\n",
        );
        debugcon_write_str("[DEBUG] ZYROS_BORROWED_FRAME_FAILED\r\n");
        arch::x86_64::halt_forever();
    }

    let borrowed_kernel_mapping = match memory::PageMapping::new(
        borrowed_kernel_virtual_page,
        borrowed_kernel_page.physical_start(),
        native_page_size,
        permissions_read_execute,
    ) {
        Ok(mapping) => mapping,
        Err(_) => {
            arch::x86_64::serial::write_str(
                "[FAIL] Borrowed kernel mapping descriptor was rejected.\r\n",
            );
            debugcon_write_str("[DEBUG] ZYROS_BORROWED_FRAME_FAILED\r\n");
            arch::x86_64::halt_forever();
        }
    };

    if unsafe { native_page_table.map_borrowed_4k(borrowed_kernel_mapping, &borrowed_kernel_page) }
        .is_err()
    {
        arch::x86_64::serial::write_str(
            "[FAIL] Detached page table rejected a valid borrowed kernel page.\r\n",
        );
        debugcon_write_str("[DEBUG] ZYROS_BORROWED_FRAME_FAILED\r\n");
        arch::x86_64::halt_forever();
    }

    let borrowed_translation = match native_page_table.translate(borrowed_kernel_virtual_page) {
        Ok(Some(translation)) => translation,
        _ => {
            arch::x86_64::serial::write_str(
                "[FAIL] Borrowed kernel page translation was not found.\r\n",
            );
            debugcon_write_str("[DEBUG] ZYROS_BORROWED_FRAME_FAILED\r\n");
            arch::x86_64::halt_forever();
        }
    };

    if borrowed_translation.physical_address() != borrowed_kernel_page.physical_start()
        || borrowed_translation.page_size_bytes() != 4096
        || borrowed_translation.is_writable()
        || !borrowed_translation.is_executable()
        || borrowed_translation.is_user_accessible()
        || native_page_table.mapping_count() != 1
    {
        arch::x86_64::serial::write_str(
            "[FAIL] Borrowed kernel mapping translation or permissions mismatch.\r\n",
        );
        debugcon_write_str("[DEBUG] ZYROS_BORROWED_FRAME_FAILED\r\n");
        arch::x86_64::halt_forever();
    }

    if unsafe { native_page_table.map_borrowed_4k(borrowed_kernel_mapping, &borrowed_kernel_page) }
        != Err(arch::x86_64::paging_build::PageTableBuildError::EntryAlreadyOccupied)
        || native_page_table.mapping_count() != 1
    {
        arch::x86_64::serial::write_str(
            "[FAIL] Duplicate borrowed mapping changed the detached hierarchy.\r\n",
        );
        debugcon_write_str("[DEBUG] ZYROS_BORROWED_FRAME_FAILED\r\n");
        arch::x86_64::halt_forever();
    }

    // Kernel text is normally not writable. If the active source mapping is
    // read-only, prove that the borrowed-page API refuses to grant write access.
    if !borrowed_kernel_page.source_permissions().is_writable() {
        let writable_permissions = match memory::PagePermissions::new(true, true, false) {
            Ok(permissions) => permissions,
            Err(_) => {
                arch::x86_64::serial::write_str(
                    "[FAIL] Writable permission descriptor could not be created.\r\n",
                );
                debugcon_write_str("[DEBUG] ZYROS_BORROWED_FRAME_FAILED\r\n");
                arch::x86_64::halt_forever();
            }
        };
        let escalation_mapping = match memory::PageMapping::new(
            borrowed_kernel_virtual_page,
            borrowed_kernel_page.physical_start(),
            native_page_size,
            writable_permissions,
        ) {
            Ok(mapping) => mapping,
            Err(_) => {
                arch::x86_64::serial::write_str(
                    "[FAIL] Permission-escalation test descriptor was rejected.\r\n",
                );
                debugcon_write_str("[DEBUG] ZYROS_BORROWED_FRAME_FAILED\r\n");
                arch::x86_64::halt_forever();
            }
        };
        if unsafe { native_page_table.map_borrowed_4k(escalation_mapping, &borrowed_kernel_page) }
            != Err(arch::x86_64::paging_build::PageTableBuildError::BorrowedPermissionEscalation)
            || native_page_table.mapping_count() != 1
        {
            arch::x86_64::serial::write_str(
                "[FAIL] Borrowed mapping allowed permission escalation.\r\n",
            );
            debugcon_write_str("[DEBUG] ZYROS_BORROWED_FRAME_FAILED\r\n");
            arch::x86_64::halt_forever();
        }
    }

    let noncanonical_source =
        memory::VirtualAddress::new(1u64 << page_table_inspector.linear_address_bits());
    if arch::x86_64::borrowed_frame::BorrowedPhysicalFrame::from_active_mapping(
        &page_table_inspector,
        noncanonical_source,
    )
    .err()
        != Some(
            arch::x86_64::borrowed_frame::BorrowedPhysicalFrameError::ActivePageTable(
                arch::x86_64::paging_inspect::PageTableInspectError::NonCanonicalVirtualAddress,
            ),
        )
    {
        arch::x86_64::serial::write_str(
            "[FAIL] Borrowed-frame proof accepted a non-canonical source address.\r\n",
        );
        debugcon_write_str("[DEBUG] ZYROS_BORROWED_FRAME_FAILED\r\n");
        arch::x86_64::halt_forever();
    }

    match native_page_table.unmap_4k(borrowed_kernel_virtual_page) {
        Ok(Some(removed))
            if removed.physical_address() == borrowed_kernel_page.physical_start()
                && native_page_table.mapping_count() == 0 => {}
        _ => {
            arch::x86_64::serial::write_str(
                "[FAIL] Borrowed kernel mapping could not be removed cleanly.\r\n",
            );
            debugcon_write_str("[DEBUG] ZYROS_BORROWED_FRAME_FAILED\r\n");
            arch::x86_64::halt_forever();
        }
    }

    arch::x86_64::serial::write_str("[ OK ] Borrowed active physical-page mapping test passed\r\n");
    debugcon_write_str("[DEBUG] ZYROS_BORROWED_FRAME_PASSED\r\n");

    // The native detached hierarchy has now removed its last borrowed mapping,
    // all owned leaves, and all guards. Reclaim its complete 12-token workspace
    // through the existing empty-root/reclaimability contract.
    if native_page_table.mapping_count() != 0
        || native_page_table.guard_count() != 0
        || native_page_table.used_table_frames() != 1
    {
        arch::x86_64::serial::write_str(
            "[FAIL] Native page-table fixture is not empty at final reclamation.\r\n",
        );
        debugcon_write_str("[DEBUG] ZYROS_PMM_TEST_FIXTURE_RECLAIM_FAILED\r\n");
        arch::x86_64::halt_forever();
    }
    let native_table_allocated_before_release = frame_allocator.allocated_frames();
    let mut reclaimed_native_tables =
        match unsafe { native_page_table.into_reclaimable_frames(&mut frame_allocator) } {
            Ok(reclaimed) => reclaimed,
            Err((error, _table)) => {
                arch::x86_64::serial::write_str(
                    "[FAIL] Native page-table fixture reclamation preflight: ",
                );
                arch::x86_64::serial::write_str(error.as_str());
                arch::x86_64::serial::write_str("\r\n");
                debugcon_write_str("[DEBUG] ZYROS_PMM_TEST_FIXTURE_RECLAIM_FAILED\r\n");
                arch::x86_64::halt_forever();
            }
        };
    let native_tables_released = match reclaimed_native_tables.release_all() {
        Ok(count) => count,
        Err(error) => {
            arch::x86_64::serial::write_str("[FAIL] Returning native page-table fixture frames: ");
            arch::x86_64::serial::write_str(error.as_str());
            arch::x86_64::serial::write_str("\r\n");
            debugcon_write_str("[DEBUG] ZYROS_PMM_TEST_FIXTURE_RECLAIM_FAILED\r\n");
            arch::x86_64::halt_forever();
        }
    };
    if native_tables_released != TABLE_FRAME_CAPACITY
        || reclaimed_native_tables.remaining_frames() != 0
    {
        arch::x86_64::serial::write_str(
            "[FAIL] Native page-table fixture reclamation count is inconsistent.\r\n",
        );
        debugcon_write_str("[DEBUG] ZYROS_PMM_TEST_FIXTURE_RECLAIM_FAILED\r\n");
        arch::x86_64::halt_forever();
    }
    drop(reclaimed_native_tables);
    if native_table_frames.iter().any(Option::is_some)
        || frame_allocator.allocated_frames() + TABLE_FRAME_CAPACITY as u64
            != native_table_allocated_before_release
    {
        arch::x86_64::serial::write_str(
            "[FAIL] Native page-table fixture release did not restore PMM accounting.\r\n",
        );
        debugcon_write_str("[DEBUG] ZYROS_PMM_TEST_FIXTURE_RECLAIM_FAILED\r\n");
        arch::x86_64::halt_forever();
    }
    arch::x86_64::serial::write_str(
        "[PMM-TEST-FIXTURE-RELEASE] native_table_frames=12 returned=12\r\n",
    );
    debugcon_write_str("[DEBUG] ZYROS_NATIVE_TABLE_FRAMES_RECLAIMED\r\n");

    // Create two independently backed address spaces and keep both attached
    // simultaneously. Each receives the same virtual address but a different
    // physical backing frame and a distinct detached page-table root.
    const REGISTERED_TABLE_FRAME_CAPACITY: usize = 16;

    let mut space_a_table_frames: [Option<memory::PhysicalFrame<'_>>;
        REGISTERED_TABLE_FRAME_CAPACITY] = [
        None, None, None, None, None, None, None, None, None, None, None, None, None, None, None,
        None,
    ];
    let mut space_a_table_frame_active = [false; REGISTERED_TABLE_FRAME_CAPACITY];

    let mut space_b_table_frames: [Option<memory::PhysicalFrame<'_>>;
        REGISTERED_TABLE_FRAME_CAPACITY] = [
        None, None, None, None, None, None, None, None, None, None, None, None, None, None, None,
        None,
    ];
    let mut space_b_table_frame_active = [false; REGISTERED_TABLE_FRAME_CAPACITY];

    for slot in space_a_table_frames.iter_mut() {
        *slot = Some(allocate_frame_or_halt(
            &mut frame_allocator,
            "Address-space A page-table frame allocation",
            "[DEBUG] ZYROS_MULTI_ADDRESS_SPACE_FAILED\r\n",
        ));
    }
    for slot in space_b_table_frames.iter_mut() {
        *slot = Some(allocate_frame_or_halt(
            &mut frame_allocator,
            "Address-space B page-table frame allocation",
            "[DEBUG] ZYROS_MULTI_ADDRESS_SPACE_FAILED\r\n",
        ));
    }

    let mut registered_slots = [
        memory::AddressSpaceSlot::EMPTY,
        memory::AddressSpaceSlot::EMPTY,
    ];
    let mut registered_registry = memory::AddressSpaceRegistry::new(&mut registered_slots);

    let space_a_id = match registered_registry.create() {
        Ok(id) => id,
        Err(error) => {
            arch::x86_64::serial::write_str("[FAIL] Address-space A registry creation: ");
            arch::x86_64::serial::write_str(error.as_str());
            arch::x86_64::serial::write_str("\r\n");
            debugcon_write_str("[DEBUG] ZYROS_MULTI_ADDRESS_SPACE_FAILED\r\n");
            arch::x86_64::halt_forever();
        }
    };
    let space_b_id = match registered_registry.create() {
        Ok(id) => id,
        Err(error) => {
            arch::x86_64::serial::write_str("[FAIL] Address-space B registry creation: ");
            arch::x86_64::serial::write_str(error.as_str());
            arch::x86_64::serial::write_str("\r\n");
            debugcon_write_str("[DEBUG] ZYROS_MULTI_ADDRESS_SPACE_FAILED\r\n");
            arch::x86_64::halt_forever();
        }
    };

    if space_a_id == space_b_id
        || registered_registry
            .lease_two_mut(space_a_id, space_a_id)
            .err()
            != Some(memory::AddressSpaceError::SameAddressSpace)
        || registered_registry
            .lease_mut(space_a_id)
            .map(|record| record.id())
            != Ok(space_a_id)
        || registered_registry
            .lease_two_mut(space_b_id, space_a_id)
            .is_err()
    {
        arch::x86_64::serial::write_str(
            "[FAIL] Registry mutable address-space lease validation failed.\r\n",
        );
        debugcon_write_str("[DEBUG] ZYROS_MULTI_ADDRESS_SPACE_FAILED\r\n");
        arch::x86_64::halt_forever();
    }

    let space_a_page_table = match unsafe {
        arch::x86_64::paging_build::DetachedPageTable::new(
            &direct_map,
            &mut space_a_table_frames,
            &mut space_a_table_frame_active,
            page_table_levels,
            page_table_inspector.physical_address_bits(),
        )
    } {
        Ok(table) => table,
        Err(error) => {
            arch::x86_64::serial::write_str("[FAIL] Address-space A page-table initialization: ");
            arch::x86_64::serial::write_str(error.as_str());
            arch::x86_64::serial::write_str("\r\n");
            debugcon_write_str("[DEBUG] ZYROS_MULTI_ADDRESS_SPACE_FAILED\r\n");
            arch::x86_64::halt_forever();
        }
    };

    let space_b_page_table = match unsafe {
        arch::x86_64::paging_build::DetachedPageTable::new(
            &direct_map,
            &mut space_b_table_frames,
            &mut space_b_table_frame_active,
            page_table_levels,
            page_table_inspector.physical_address_bits(),
        )
    } {
        Ok(table) => table,
        Err(error) => {
            arch::x86_64::serial::write_str("[FAIL] Address-space B page-table initialization: ");
            arch::x86_64::serial::write_str(error.as_str());
            debugcon_write_str("[DEBUG] ZYROS_MULTI_ADDRESS_SPACE_FAILED\r\n");
            arch::x86_64::halt_forever();
        }
    };

    if space_a_page_table.root_physical_address() == space_b_page_table.root_physical_address() {
        arch::x86_64::serial::write_str(
            "[FAIL] Independent address spaces share a page-table root.\r\n",
        );
        debugcon_write_str("[DEBUG] ZYROS_MULTI_ADDRESS_SPACE_FAILED\r\n");
        arch::x86_64::halt_forever();
    }

    {
        let (space_a_record, space_b_record) =
            match registered_registry.lease_two_mut(space_a_id, space_b_id) {
                Ok(records) => records,
                Err(error) => {
                    arch::x86_64::serial::write_str(
                        "[FAIL] Leasing independent address-space records: ",
                    );
                    arch::x86_64::serial::write_str(error.as_str());
                    arch::x86_64::serial::write_str("\r\n");
                    debugcon_write_str("[DEBUG] ZYROS_MULTI_ADDRESS_SPACE_FAILED\r\n");
                    arch::x86_64::halt_forever();
                }
            };

        let mut space_a = match arch::x86_64::address_space::RegisteredAddressSpace::attach_record(
            space_a_record,
            space_a_page_table,
        ) {
            Ok(space) => space,
            Err(error) => {
                arch::x86_64::serial::write_str("[FAIL] Attaching address-space A: ");
                arch::x86_64::serial::write_str(error.as_str());
                arch::x86_64::serial::write_str("\r\n");
                debugcon_write_str("[DEBUG] ZYROS_MULTI_ADDRESS_SPACE_FAILED\r\n");
                arch::x86_64::halt_forever();
            }
        };

        let mut space_b = match arch::x86_64::address_space::RegisteredAddressSpace::attach_record(
            space_b_record,
            space_b_page_table,
        ) {
            Ok(space) => space,
            Err(error) => {
                arch::x86_64::serial::write_str("[FAIL] Attaching address-space B: ");
                arch::x86_64::serial::write_str(error.as_str());
                arch::x86_64::serial::write_str("\r\n");
                debugcon_write_str("[DEBUG] ZYROS_MULTI_ADDRESS_SPACE_FAILED\r\n");
                arch::x86_64::halt_forever();
            }
        };

        let shared_virtual_address = memory::VirtualAddress::new(native_base + 0x1000_0000_0000);
        let space_a_backing = native_backing_frames[0].as_ref().unwrap();
        let space_b_backing = native_backing_frames[1].as_ref().unwrap();

        if space_a_backing.start_address() == space_b_backing.start_address() {
            arch::x86_64::serial::write_str(
                "[FAIL] Independent address spaces received the same backing frame.\r\n",
            );
            debugcon_write_str("[DEBUG] ZYROS_MULTI_ADDRESS_SPACE_FAILED\r\n");
            arch::x86_64::halt_forever();
        }

        let space_a_mapping = match memory::PageMapping::new(
            shared_virtual_address,
            memory::PhysicalAddress::new(space_a_backing.start_address()),
            native_page_size,
            permissions_read_only,
        ) {
            Ok(mapping) => mapping,
            Err(_) => {
                arch::x86_64::serial::write_str(
                    "[FAIL] Address-space A mapping descriptor was rejected.\r\n",
                );
                debugcon_write_str("[DEBUG] ZYROS_MULTI_ADDRESS_SPACE_FAILED\r\n");
                arch::x86_64::halt_forever();
            }
        };
        let space_b_mapping = match memory::PageMapping::new(
            shared_virtual_address,
            memory::PhysicalAddress::new(space_b_backing.start_address()),
            native_page_size,
            permissions_read_only,
        ) {
            Ok(mapping) => mapping,
            Err(_) => {
                arch::x86_64::serial::write_str(
                    "[FAIL] Address-space B mapping descriptor was rejected.\r\n",
                );
                debugcon_write_str("[DEBUG] ZYROS_MULTI_ADDRESS_SPACE_FAILED\r\n");
                arch::x86_64::halt_forever();
            }
        };

        if space_a.map_4k(space_a_mapping, space_a_backing).is_err()
            || space_b.map_4k(space_b_mapping, space_b_backing).is_err()
            || space_a.mapping_count() != 1
            || space_b.mapping_count() != 1
            || space_a.info().map(|info| info.mapping_count()) != Ok(1)
            || space_b.info().map(|info| info.mapping_count()) != Ok(1)
            || space_a.info().map(|info| info.page_table_branch_count())
                != Ok(space_a.page_table_branch_count())
            || space_b.info().map(|info| info.page_table_branch_count())
                != Ok(space_b.page_table_branch_count())
        {
            arch::x86_64::serial::write_str(
                "[FAIL] Independent address-space mapping/accounting failed.\r\n",
            );
            debugcon_write_str("[DEBUG] ZYROS_MULTI_ADDRESS_SPACE_FAILED\r\n");
            arch::x86_64::halt_forever();
        }

        // The registry-backed adapter must expose permission updates without
        // changing the logical mapping count. Restore the original RO/NX
        // policy before continuing the independent-root translation checks.
        if space_a
            .protect_4k(shared_virtual_address, permissions_read_write)
            .is_err()
            || space_a
                .translate(shared_virtual_address)
                .map(|translation| translation.map(|value| value.is_writable()))
                != Ok(Some(true))
            || space_a.mapping_count() != 1
            || space_a.info().map(|info| info.mapping_count()) != Ok(1)
            || space_a
                .protect_4k(shared_virtual_address, permissions_read_only)
                .is_err()
            || space_a
                .translate(shared_virtual_address)
                .map(|translation| translation.map(|value| value.is_writable()))
                != Ok(Some(false))
            || space_a.mapping_count() != 1
            || space_a.info().map(|info| info.mapping_count()) != Ok(1)
        {
            arch::x86_64::serial::write_str(
                "[FAIL] Registered address-space permission update or accounting failed.\r\n",
            );
            debugcon_write_str("[DEBUG] ZYROS_MULTI_ADDRESS_SPACE_FAILED\r\n");
            arch::x86_64::halt_forever();
        }

        // The same virtual address must resolve to different physical frames
        // in the two detached roots.
        let translated_a = match space_a.translate(shared_virtual_address) {
            Ok(Some(translation)) => translation,
            _ => {
                arch::x86_64::serial::write_str("[FAIL] Address-space A translation failed.\r\n");
                debugcon_write_str("[DEBUG] ZYROS_MULTI_ADDRESS_SPACE_FAILED\r\n");
                arch::x86_64::halt_forever();
            }
        };
        let translated_b = match space_b.translate(shared_virtual_address) {
            Ok(Some(translation)) => translation,
            _ => {
                arch::x86_64::serial::write_str("[FAIL] Address-space B translation failed.\r\n");
                debugcon_write_str("[DEBUG] ZYROS_MULTI_ADDRESS_SPACE_FAILED\r\n");
                arch::x86_64::halt_forever();
            }
        };

        if translated_a.physical_address().value() != space_a_backing.start_address()
            || translated_b.physical_address().value() != space_b_backing.start_address()
            || translated_a.physical_address() == translated_b.physical_address()
            || translated_a.is_writable()
            || translated_b.is_writable()
            || translated_a.is_executable()
            || translated_b.is_executable()
            || translated_a.is_user_accessible()
            || translated_b.is_user_accessible()
        {
            arch::x86_64::serial::write_str(
                "[FAIL] Same virtual address was not isolated between address spaces.\r\n",
            );
            debugcon_write_str("[DEBUG] ZYROS_MULTI_ADDRESS_SPACE_FAILED\r\n");
            arch::x86_64::halt_forever();
        }

        // Duplicate mapping in A must not alter either registry record.
        if space_a.map_4k(space_a_mapping, space_a_backing)
            != Err(
                arch::x86_64::address_space::RegisteredAddressSpaceError::PageTable(
                    arch::x86_64::paging_build::PageTableBuildError::EntryAlreadyOccupied,
                ),
            )
            || space_a.info().map(|info| info.mapping_count()) != Ok(1)
            || space_b.info().map(|info| info.mapping_count()) != Ok(1)
        {
            arch::x86_64::serial::write_str(
                "[FAIL] Failed mapping changed an address-space registry record.\r\n",
            );
            debugcon_write_str("[DEBUG] ZYROS_MULTI_ADDRESS_SPACE_FAILED\r\n");
            arch::x86_64::halt_forever();
        }

        if space_a.retire().err()
            != Some(
                arch::x86_64::address_space::RegisteredAddressSpaceError::Registry(
                    memory::AddressSpaceError::MappingsRemain,
                ),
            )
            || space_a.mark_ready().is_err()
            || space_b.mark_ready().is_err()
            || space_a.info().map(|info| info.state()) != Ok(memory::AddressSpaceState::Ready)
            || space_b.info().map(|info| info.state()) != Ok(memory::AddressSpaceState::Ready)
        {
            arch::x86_64::serial::write_str(
                "[FAIL] Independent address-space ready transition failed.\r\n",
            );
            debugcon_write_str("[DEBUG] ZYROS_MULTI_ADDRESS_SPACE_FAILED\r\n");
            arch::x86_64::halt_forever();
        }

        // Install one supervisor-only kernel-half mapping into both roots.
        // Both roots must resolve the same VA to the same physical backing frame.
        let shared_kernel_virtual = memory::VirtualAddress::new(0xffff_8000_1000_0000);
        let shared_kernel_backing = native_backing_frames[2].as_ref().unwrap();
        let shared_kernel_page = match memory::PageMapping::new(
            shared_kernel_virtual,
            memory::PhysicalAddress::new(shared_kernel_backing.start_address()),
            native_page_size,
            permissions_read_execute,
        ) {
            Ok(mapping) => mapping,
            Err(_) => {
                arch::x86_64::serial::write_str(
                    "[FAIL] Shared kernel mapping descriptor was rejected.\r\n",
                );
                debugcon_write_str("[DEBUG] ZYROS_SHARED_KERNEL_MAPPING_FAILED\r\n");
                arch::x86_64::halt_forever();
            }
        };
        let shared_kernel_mapping = match arch::x86_64::kernel_mapping::SharedKernelMapping::new(
            shared_kernel_page,
            page_table_levels,
        ) {
            Ok(mapping) => mapping,
            Err(error) => {
                arch::x86_64::serial::write_str("[FAIL] Shared kernel mapping validation: ");
                arch::x86_64::serial::write_str(error.as_str());
                arch::x86_64::serial::write_str("\r\n");
                debugcon_write_str("[DEBUG] ZYROS_SHARED_KERNEL_MAPPING_FAILED\r\n");
                arch::x86_64::halt_forever();
            }
        };

        if arch::x86_64::kernel_mapping::SharedKernelMapping::new(
            space_a_mapping,
            page_table_levels,
        ) != Err(arch::x86_64::kernel_mapping::SharedKernelMappingError::NotKernelHalf)
        {
            arch::x86_64::serial::write_str(
                "[FAIL] User-half mapping was accepted as a shared kernel mapping.\r\n",
            );
            debugcon_write_str("[DEBUG] ZYROS_SHARED_KERNEL_MAPPING_FAILED\r\n");
            arch::x86_64::halt_forever();
        }

        if shared_kernel_mapping
            .map_into_two(&mut space_a, &mut space_b, shared_kernel_backing)
            .is_err()
            || space_a.mapping_count() != 2
            || space_b.mapping_count() != 2
        {
            arch::x86_64::serial::write_str(
                "[FAIL] Shared kernel mapping installation failed.\r\n",
            );
            debugcon_write_str("[DEBUG] ZYROS_SHARED_KERNEL_MAPPING_FAILED\r\n");
            arch::x86_64::halt_forever();
        }

        let shared_a = match space_a.translate(shared_kernel_virtual) {
            Ok(Some(translation)) => translation,
            _ => {
                arch::x86_64::serial::write_str(
                    "[FAIL] Shared kernel mapping missing from address-space A.\r\n",
                );
                debugcon_write_str("[DEBUG] ZYROS_SHARED_KERNEL_MAPPING_FAILED\r\n");
                arch::x86_64::halt_forever();
            }
        };
        let shared_b = match space_b.translate(shared_kernel_virtual) {
            Ok(Some(translation)) => translation,
            _ => {
                arch::x86_64::serial::write_str(
                    "[FAIL] Shared kernel mapping missing from address-space B.\r\n",
                );
                debugcon_write_str("[DEBUG] ZYROS_SHARED_KERNEL_MAPPING_FAILED\r\n");
                arch::x86_64::halt_forever();
            }
        };
        if shared_a.physical_address() != shared_b.physical_address()
            || shared_a.physical_address().value() != shared_kernel_backing.start_address()
            || shared_a.is_writable()
            || shared_b.is_writable()
            || !shared_a.is_executable()
            || !shared_b.is_executable()
            || shared_a.is_user_accessible()
            || shared_b.is_user_accessible()
        {
            arch::x86_64::serial::write_str(
                "[FAIL] Shared kernel mapping physical target or permissions differ.\r\n",
            );
            debugcon_write_str("[DEBUG] ZYROS_SHARED_KERNEL_MAPPING_FAILED\r\n");
            arch::x86_64::halt_forever();
        }

        // Exercise shared-frame references through the real registered
        // address-space mapping and unmapping APIs. One registry-owned frame is
        // mapped into both roots; removing either alias must not free it.
        let shared_allocated_before = frame_allocator.allocated_frames();
        let shared_backing_frame = allocate_frame_or_halt(
            &mut frame_allocator,
            "Shared address-space backing-frame allocation",
            "[DEBUG] ZYROS_SHARED_FRAME_MAPPING_FAILED\r\n",
        );
        let shared_backing_address = shared_backing_frame.start_address();
        let mut shared_frame_slots = [memory::SharedPhysicalFrameSlot::EMPTY];
        let mut shared_frame_registry =
            match memory::SharedPhysicalFrameRegistry::new(&mut shared_frame_slots) {
                Ok(registry) => registry,
                Err(error) => {
                    arch::x86_64::serial::write_str(
                        "[FAIL] Shared-frame mapping registry creation: ",
                    );
                    arch::x86_64::serial::write_str(error.as_str());
                    arch::x86_64::serial::write_str("\r\n");
                    debugcon_write_str("[DEBUG] ZYROS_SHARED_FRAME_MAPPING_FAILED\r\n");
                    arch::x86_64::halt_forever();
                }
            };
        let shared_owner_reference =
            match shared_frame_registry.register(shared_backing_frame, &frame_allocator) {
                Ok(reference) => reference,
                Err(error) => {
                    arch::x86_64::serial::write_str("[FAIL] Shared-frame ownership registration: ");
                    arch::x86_64::serial::write_str(error.reason().as_str());
                    arch::x86_64::serial::write_str("\r\n");
                    let _returned_frame = error.into_frame();
                    debugcon_write_str("[DEBUG] ZYROS_SHARED_FRAME_MAPPING_FAILED\r\n");
                    arch::x86_64::halt_forever();
                }
            };

        let shared_mapping_virtual =
            memory::VirtualAddress::new(shared_virtual_address.value() + 0x1000);
        let shared_mapping = match memory::PageMapping::new(
            shared_mapping_virtual,
            memory::PhysicalAddress::new(shared_backing_address),
            native_page_size,
            permissions_read_only,
        ) {
            Ok(mapping) => mapping,
            Err(_) => {
                arch::x86_64::serial::write_str(
                    "[FAIL] Shared-frame mapping descriptor was rejected.\r\n",
                );
                debugcon_write_str("[DEBUG] ZYROS_SHARED_FRAME_MAPPING_FAILED\r\n");
                arch::x86_64::halt_forever();
            }
        };

        // A mapping descriptor for a different physical frame must fail after
        // the temporary reference is retained, then roll that reference back.
        let mismatched_shared_mapping = match memory::PageMapping::new(
            shared_mapping_virtual,
            memory::PhysicalAddress::new(space_a_backing.start_address()),
            native_page_size,
            permissions_read_only,
        ) {
            Ok(mapping) => mapping,
            Err(_) => {
                arch::x86_64::serial::write_str(
                    "[FAIL] Mismatched shared-frame mapping descriptor was rejected.\r\n",
                );
                debugcon_write_str("[DEBUG] ZYROS_SHARED_FRAME_MAPPING_FAILED\r\n");
                arch::x86_64::halt_forever();
            }
        };
        let mismatched_shared_map = space_a.map_shared_4k(
            mismatched_shared_mapping,
            &mut shared_frame_registry,
            &shared_owner_reference,
            &mut frame_allocator,
        );
        match mismatched_shared_map {
            Err(error) => {
                let expected_cause = error.cause()
                    == arch::x86_64::address_space::SharedFrameMapCause::AddressSpace(
                        arch::x86_64::address_space::RegisteredAddressSpaceError::PageTable(
                            arch::x86_64::paging_build::PageTableBuildError::BackingFrameMismatch,
                        ),
                    )
                    && error.rollback_error().is_none()
                    && !error.mapping_may_be_installed();
                let retained_reference = error.into_reference();
                if !expected_cause || retained_reference.is_some() {
                    let _retained_reference = retained_reference;
                    arch::x86_64::serial::write_str("[FAIL] Mismatched shared-frame map did not roll back its temporary reference.\r\n");
                    debugcon_write_str("[DEBUG] ZYROS_SHARED_FRAME_MAPPING_FAILED\r\n");
                    arch::x86_64::halt_forever();
                }
            }
            Ok(reference) => {
                let _unexpected_reference = reference;
                arch::x86_64::serial::write_str(
                    "[FAIL] Shared-frame map accepted a mismatched backing address.\r\n",
                );
                debugcon_write_str("[DEBUG] ZYROS_SHARED_FRAME_MAPPING_FAILED\r\n");
                arch::x86_64::halt_forever();
            }
        }

        let occupied_shared_mapping = match memory::PageMapping::new(
            shared_virtual_address,
            memory::PhysicalAddress::new(shared_backing_address),
            native_page_size,
            permissions_read_only,
        ) {
            Ok(mapping) => mapping,
            Err(_) => {
                arch::x86_64::serial::write_str(
                    "[FAIL] Occupied shared-frame mapping descriptor was rejected.\r\n",
                );
                debugcon_write_str("[DEBUG] ZYROS_SHARED_FRAME_MAPPING_FAILED\r\n");
                arch::x86_64::halt_forever();
            }
        };

        // A failed mapping at an occupied leaf must release its temporary
        // reference and leave the owner reference count unchanged.
        let failed_shared_map = space_a.map_shared_4k(
            occupied_shared_mapping,
            &mut shared_frame_registry,
            &shared_owner_reference,
            &mut frame_allocator,
        );
        match failed_shared_map {
            Err(error) => {
                let expected_cause = error.cause()
                    == arch::x86_64::address_space::SharedFrameMapCause::AddressSpace(
                        arch::x86_64::address_space::RegisteredAddressSpaceError::PageTable(
                            arch::x86_64::paging_build::PageTableBuildError::EntryAlreadyOccupied,
                        ),
                    )
                    && error.rollback_error().is_none()
                    && !error.mapping_may_be_installed();
                let retained_reference = error.into_reference();
                if !expected_cause || retained_reference.is_some() {
                    let _retained_reference = retained_reference;
                    arch::x86_64::serial::write_str(
                        "[FAIL] Shared-frame failed-map rollback returned an unexpected error.\r\n",
                    );
                    debugcon_write_str("[DEBUG] ZYROS_SHARED_FRAME_MAPPING_FAILED\r\n");
                    arch::x86_64::halt_forever();
                }
            }
            Ok(reference) => {
                let _unexpected_reference = reference;
                arch::x86_64::serial::write_str(
                    "[FAIL] Shared-frame mapping replaced an occupied leaf.\r\n",
                );
                debugcon_write_str("[DEBUG] ZYROS_SHARED_FRAME_MAPPING_FAILED\r\n");
                arch::x86_64::halt_forever();
            }
        }

        if shared_frame_registry
            .info(&shared_owner_reference)
            .map(|info| info.reference_count())
            != Ok(1)
        {
            arch::x86_64::serial::write_str("[FAIL] Failed shared mapping leaked a reference.\r\n");
            debugcon_write_str("[DEBUG] ZYROS_SHARED_FRAME_MAPPING_FAILED\r\n");
            arch::x86_64::halt_forever();
        }

        let shared_mapping_reference_a = match space_a.map_shared_4k(
            shared_mapping,
            &mut shared_frame_registry,
            &shared_owner_reference,
            &mut frame_allocator,
        ) {
            Ok(reference) => reference,
            Err(error) => {
                arch::x86_64::serial::write_str(
                    "[FAIL] Mapping shared frame into address-space A: ",
                );
                arch::x86_64::serial::write_str(error.as_str());
                arch::x86_64::serial::write_str("\r\n");
                let _retained_reference = error.into_reference();
                debugcon_write_str("[DEBUG] ZYROS_SHARED_FRAME_MAPPING_FAILED\r\n");
                arch::x86_64::halt_forever();
            }
        };
        let shared_mapping_reference_b = match space_b.map_shared_4k(
            shared_mapping,
            &mut shared_frame_registry,
            &shared_owner_reference,
            &mut frame_allocator,
        ) {
            Ok(reference) => reference,
            Err(error) => {
                arch::x86_64::serial::write_str(
                    "[FAIL] Mapping shared frame into address-space B: ",
                );
                arch::x86_64::serial::write_str(error.as_str());
                arch::x86_64::serial::write_str("\r\n");
                let _retained_reference = error.into_reference();
                debugcon_write_str("[DEBUG] ZYROS_SHARED_FRAME_MAPPING_FAILED\r\n");
                arch::x86_64::halt_forever();
            }
        };

        let shared_translation_a = match space_a.translate(shared_mapping_virtual) {
            Ok(Some(translation)) => translation,
            _ => {
                arch::x86_64::serial::write_str(
                    "[FAIL] Shared-frame translation missing from address-space A.\r\n",
                );
                debugcon_write_str("[DEBUG] ZYROS_SHARED_FRAME_MAPPING_FAILED\r\n");
                arch::x86_64::halt_forever();
            }
        };
        let shared_translation_b = match space_b.translate(shared_mapping_virtual) {
            Ok(Some(translation)) => translation,
            _ => {
                arch::x86_64::serial::write_str(
                    "[FAIL] Shared-frame translation missing from address-space B.\r\n",
                );
                debugcon_write_str("[DEBUG] ZYROS_SHARED_FRAME_MAPPING_FAILED\r\n");
                arch::x86_64::halt_forever();
            }
        };

        if shared_translation_a.physical_address().value() != shared_backing_address
            || shared_translation_b.physical_address().value() != shared_backing_address
            || shared_frame_registry
                .info(&shared_owner_reference)
                .map(|info| info.reference_count())
                != Ok(3)
            || space_a.mapping_count() != 3
            || space_b.mapping_count() != 3
        {
            arch::x86_64::serial::write_str(
                "[FAIL] Shared-frame aliases or reference count differ between address spaces.\r\n",
            );
            debugcon_write_str("[DEBUG] ZYROS_SHARED_FRAME_MAPPING_FAILED\r\n");
            arch::x86_64::halt_forever();
        }

        // A token cannot be used to remove a different physical mapping. The
        // failed operation returns the token unchanged for the correct unmap.
        let shared_mapping_reference_a = match space_a.unmap_shared_4k(
            shared_virtual_address,
            shared_mapping_reference_a,
            &mut shared_frame_registry,
            &mut frame_allocator,
        ) {
            Err(error)
                if error.cause()
                    == arch::x86_64::address_space::SharedFrameUnmapCause::PhysicalFrameMismatch
                    && !error.mapping_removed() =>
            {
                error.into_reference()
            }
            Err(error) => {
                let _returned_reference = error.into_reference();
                arch::x86_64::serial::write_str(
                    "[FAIL] Shared-frame mismatch guard returned an unexpected error.\r\n",
                );
                debugcon_write_str("[DEBUG] ZYROS_SHARED_FRAME_MAPPING_FAILED\r\n");
                arch::x86_64::halt_forever();
            }
            Ok(_) => {
                arch::x86_64::serial::write_str(
                    "[FAIL] Shared-frame token removed a different physical mapping.\r\n",
                );
                debugcon_write_str("[DEBUG] ZYROS_SHARED_FRAME_MAPPING_FAILED\r\n");
                arch::x86_64::halt_forever();
            }
        };

        if space_a
            .unmap_shared_4k(
                shared_mapping_virtual,
                shared_mapping_reference_a,
                &mut shared_frame_registry,
                &mut frame_allocator,
            )
            .is_err()
            || shared_frame_registry
                .info(&shared_owner_reference)
                .map(|info| info.reference_count())
                != Ok(2)
            || frame_allocator.allocated_frames() != shared_allocated_before + 1
        {
            arch::x86_64::serial::write_str(
                "[FAIL] Removing the first shared alias released a still-shared frame.\r\n",
            );
            debugcon_write_str("[DEBUG] ZYROS_SHARED_FRAME_MAPPING_FAILED\r\n");
            arch::x86_64::halt_forever();
        }

        if space_b
            .unmap_shared_4k(
                shared_mapping_virtual,
                shared_mapping_reference_b,
                &mut shared_frame_registry,
                &mut frame_allocator,
            )
            .is_err()
            || shared_frame_registry
                .info(&shared_owner_reference)
                .map(|info| info.reference_count())
                != Ok(1)
        {
            arch::x86_64::serial::write_str("[FAIL] Removing the second shared alias changed the owner reference incorrectly.\r\n");
            debugcon_write_str("[DEBUG] ZYROS_SHARED_FRAME_MAPPING_FAILED\r\n");
            arch::x86_64::halt_forever();
        }

        match shared_frame_registry.release(shared_owner_reference, &mut frame_allocator) {
            Ok(memory::SharedPhysicalFrameRelease::LastReferenceReleased { physical_address })
                if physical_address == shared_backing_address => {}
            Ok(_) => {
                arch::x86_64::serial::write_str(
                    "[FAIL] Final shared-frame reference did not release the frame.\r\n",
                );
                debugcon_write_str("[DEBUG] ZYROS_SHARED_FRAME_MAPPING_FAILED\r\n");
                arch::x86_64::halt_forever();
            }
            Err(error) => {
                arch::x86_64::serial::write_str("[FAIL] Final shared-frame release failed: ");
                arch::x86_64::serial::write_str(error.reason().as_str());
                arch::x86_64::serial::write_str("\r\n");
                let _returned_reference = error.into_reference();
                debugcon_write_str("[DEBUG] ZYROS_SHARED_FRAME_MAPPING_FAILED\r\n");
                arch::x86_64::halt_forever();
            }
        }

        if !shared_frame_registry.is_empty()
            || frame_allocator.allocated_frames() != shared_allocated_before
            || space_a.mapping_count() != 2
            || space_b.mapping_count() != 2
        {
            arch::x86_64::serial::write_str(
                "[FAIL] Final shared-frame release or address-space accounting failed.\r\n",
            );
            debugcon_write_str("[DEBUG] ZYROS_SHARED_FRAME_MAPPING_FAILED\r\n");
            arch::x86_64::halt_forever();
        }

        arch::x86_64::serial::write_str(
            "[ OK ] Shared physical-frame mapping lifecycle test passed\r\n",
        );
        debugcon_write_str("[DEBUG] ZYROS_SHARED_FRAME_MAPPING_PASSED\r\n");

        // Force the second install to fail at an occupied leaf. The first
        // address space must be rolled back without disturbing the second.
        let rollback_virtual = memory::VirtualAddress::new(shared_kernel_virtual.value() + 0x1000);
        let rollback_existing_backing = native_backing_frames[3].as_ref().unwrap();
        let rollback_existing_mapping = match memory::PageMapping::new(
            rollback_virtual,
            memory::PhysicalAddress::new(rollback_existing_backing.start_address()),
            native_page_size,
            permissions_read_only,
        ) {
            Ok(mapping) => mapping,
            Err(_) => {
                arch::x86_64::serial::write_str(
                    "[FAIL] Shared mapping rollback fixture was rejected.\r\n",
                );
                debugcon_write_str("[DEBUG] ZYROS_SHARED_KERNEL_MAPPING_FAILED\r\n");
                arch::x86_64::halt_forever();
            }
        };
        if space_b
            .map_4k(rollback_existing_mapping, rollback_existing_backing)
            .is_err()
        {
            arch::x86_64::serial::write_str(
                "[FAIL] Could not prepare shared mapping rollback fixture.\r\n",
            );
            debugcon_write_str("[DEBUG] ZYROS_SHARED_KERNEL_MAPPING_FAILED\r\n");
            arch::x86_64::halt_forever();
        }

        let rollback_shared_page = match memory::PageMapping::new(
            rollback_virtual,
            memory::PhysicalAddress::new(shared_kernel_backing.start_address()),
            native_page_size,
            permissions_read_execute,
        ) {
            Ok(mapping) => mapping,
            Err(_) => {
                arch::x86_64::serial::write_str(
                    "[FAIL] Shared mapping rollback descriptor was rejected.\r\n",
                );
                debugcon_write_str("[DEBUG] ZYROS_SHARED_KERNEL_MAPPING_FAILED\r\n");
                arch::x86_64::halt_forever();
            }
        };
        let rollback_shared = match arch::x86_64::kernel_mapping::SharedKernelMapping::new(
            rollback_shared_page,
            page_table_levels,
        ) {
            Ok(mapping) => mapping,
            Err(_) => {
                arch::x86_64::serial::write_str(
                    "[FAIL] Shared mapping rollback contract was rejected.\r\n",
                );
                debugcon_write_str("[DEBUG] ZYROS_SHARED_KERNEL_MAPPING_FAILED\r\n");
                arch::x86_64::halt_forever();
            }
        };

        if rollback_shared.map_into_two(&mut space_a, &mut space_b, shared_kernel_backing)
            != Err(
                arch::x86_64::kernel_mapping::SharedKernelMappingError::SecondAddressSpaceMapFailed(
                    arch::x86_64::address_space::RegisteredAddressSpaceError::PageTable(
                        arch::x86_64::paging_build::PageTableBuildError::EntryAlreadyOccupied,
                    ),
                ),
            )
            || space_a.translate(rollback_virtual) != Ok(None)
            || space_b
                .translate(rollback_virtual)
                .map(|translation| translation.map(|value| value.physical_address().value()))
                != Ok(Some(rollback_existing_backing.start_address()))
            || space_a.mapping_count() != 2
            || space_b.mapping_count() != 3
        {
            arch::x86_64::serial::write_str(
                "[FAIL] Shared kernel mapping rollback was not atomic.\r\n",
            );
            debugcon_write_str("[DEBUG] ZYROS_SHARED_KERNEL_MAPPING_FAILED\r\n");
            arch::x86_64::halt_forever();
        }

        if space_b.unmap_4k(rollback_virtual).is_err() || space_b.mapping_count() != 2 {
            arch::x86_64::serial::write_str(
                "[FAIL] Shared mapping rollback fixture cleanup failed.\r\n",
            );
            debugcon_write_str("[DEBUG] ZYROS_SHARED_KERNEL_MAPPING_FAILED\r\n");
            arch::x86_64::halt_forever();
        }

        if shared_kernel_mapping
            .unmap_from_two(&mut space_a, &mut space_b, shared_kernel_backing)
            .is_err()
            || space_a.translate(shared_kernel_virtual) != Ok(None)
            || space_b.translate(shared_kernel_virtual) != Ok(None)
            || space_a.mapping_count() != 1
            || space_b.mapping_count() != 1
        {
            arch::x86_64::serial::write_str("[FAIL] Shared kernel mapping removal failed.\r\n");
            debugcon_write_str("[DEBUG] ZYROS_SHARED_KERNEL_MAPPING_FAILED\r\n");
            arch::x86_64::halt_forever();
        }

        arch::x86_64::serial::write_str(
            "[ OK ] Shared supervisor kernel mapping and rollback tests passed\r\n",
        );
        debugcon_write_str("[DEBUG] ZYROS_SHARED_KERNEL_MAPPING_PASSED\r\n");
        // Reserve and transactionally map a two-page kernel region into both
        // detached roots. The two backing frames are adjacent allocator-issued
        // frames, and the region manager enforces one permission policy.
        let region_virtual_start =
            memory::VirtualAddress::new(shared_kernel_virtual.value() + 0x2000);
        let region_backing_first = native_backing_frames[4].as_ref().unwrap();
        let region_backing_second = native_backing_frames[5].as_ref().unwrap();
        let region_frames = [region_backing_first, region_backing_second];
        let region = match arch::x86_64::kernel_region::KernelMappingRegion::new(
            region_virtual_start,
            memory::PhysicalAddress::new(region_backing_first.start_address()),
            2,
            permissions_read_execute,
            page_table_levels,
        ) {
            Ok(region) => region,
            Err(error) => {
                arch::x86_64::serial::write_str("[FAIL] Kernel mapping region descriptor: ");
                arch::x86_64::serial::write_str(error.as_str());
                arch::x86_64::serial::write_str("\r\n");
                debugcon_write_str("[DEBUG] ZYROS_KERNEL_MAPPING_REGION_FAILED\r\n");
                arch::x86_64::halt_forever();
            }
        };

        if region.mapping_at(2)
            != Err(arch::x86_64::kernel_region::KernelMappingRegionError::PageIndexOutOfRange)
            || arch::x86_64::kernel_region::KernelMappingRegion::new(
                shared_virtual_address,
                memory::PhysicalAddress::new(region_backing_first.start_address()),
                1,
                permissions_read_execute,
                page_table_levels,
            ) != Err(arch::x86_64::kernel_region::KernelMappingRegionError::NotKernelHalf)
        {
            arch::x86_64::serial::write_str(
                "[FAIL] Kernel region bounds or supervisor-half validation failed.\r\n",
            );
            debugcon_write_str("[DEBUG] ZYROS_KERNEL_MAPPING_REGION_FAILED\r\n");
            arch::x86_64::halt_forever();
        }

        let mut region_slots = [
            arch::x86_64::kernel_region::KernelMappingRegionSlot::EMPTY,
            arch::x86_64::kernel_region::KernelMappingRegionSlot::EMPTY,
        ];
        let mut region_registry =
            arch::x86_64::kernel_region::KernelMappingRegionRegistry::new(&mut region_slots);
        let region_id = match region_registry.reserve(region) {
            Ok(id) => id,
            Err(error) => {
                arch::x86_64::serial::write_str("[FAIL] Kernel mapping region reservation: ");
                arch::x86_64::serial::write_str(error.as_str());
                arch::x86_64::serial::write_str("\r\n");
                debugcon_write_str("[DEBUG] ZYROS_KERNEL_MAPPING_REGION_FAILED\r\n");
                arch::x86_64::halt_forever();
            }
        };

        let overlapping_region = match arch::x86_64::kernel_region::KernelMappingRegion::new(
            memory::VirtualAddress::new(region_virtual_start.value() + 0x1000),
            memory::PhysicalAddress::new(region_backing_first.start_address()),
            2,
            permissions_read_execute,
            page_table_levels,
        ) {
            Ok(region) => region,
            Err(_) => {
                arch::x86_64::serial::write_str(
                    "[FAIL] Overlap test region descriptor was rejected.\r\n",
                );
                debugcon_write_str("[DEBUG] ZYROS_KERNEL_MAPPING_REGION_FAILED\r\n");
                arch::x86_64::halt_forever();
            }
        };
        if region_registry.reserve(overlapping_region)
            != Err(arch::x86_64::kernel_region::KernelMappingRegionError::VirtualOverlap)
        {
            arch::x86_64::serial::write_str(
                "[FAIL] Overlapping kernel virtual region was accepted.\r\n",
            );
            debugcon_write_str("[DEBUG] ZYROS_KERNEL_MAPPING_REGION_FAILED\r\n");
            arch::x86_64::halt_forever();
        }

        let conflicting_alias = match arch::x86_64::kernel_region::KernelMappingRegion::new(
            memory::VirtualAddress::new(region_virtual_start.value() + 0x5000),
            memory::PhysicalAddress::new(region_backing_first.start_address()),
            1,
            permissions_read_only,
            page_table_levels,
        ) {
            Ok(region) => region,
            Err(_) => {
                arch::x86_64::serial::write_str(
                    "[FAIL] Physical-alias test region descriptor was rejected.\r\n",
                );
                debugcon_write_str("[DEBUG] ZYROS_KERNEL_MAPPING_REGION_FAILED\r\n");
                arch::x86_64::halt_forever();
            }
        };
        if region_registry.reserve(conflicting_alias)
            != Err(arch::x86_64::kernel_region::KernelMappingRegionError::PhysicalAliasPermissionConflict)
        {
            arch::x86_64::serial::write_str("[FAIL] Conflicting physical kernel alias was accepted.\r\n");
            debugcon_write_str("[DEBUG] ZYROS_KERNEL_MAPPING_REGION_FAILED\r\n");
            arch::x86_64::halt_forever();
        }

        let adjacent_region = match arch::x86_64::kernel_region::KernelMappingRegion::new(
            memory::VirtualAddress::new(region.virtual_end_exclusive().value()),
            memory::PhysicalAddress::new(region_backing_first.start_address()),
            1,
            permissions_read_execute,
            page_table_levels,
        ) {
            Ok(region) => region,
            Err(_) => {
                arch::x86_64::serial::write_str(
                    "[FAIL] Adjacent kernel region descriptor was rejected.\r\n",
                );
                debugcon_write_str("[DEBUG] ZYROS_KERNEL_MAPPING_REGION_FAILED\r\n");
                arch::x86_64::halt_forever();
            }
        };
        let adjacent_id = match region_registry.reserve(adjacent_region) {
            Ok(id) => id,
            Err(error) => {
                arch::x86_64::serial::write_str("[FAIL] Adjacent kernel region reservation: ");
                arch::x86_64::serial::write_str(error.as_str());
                arch::x86_64::serial::write_str("\r\n");
                debugcon_write_str("[DEBUG] ZYROS_KERNEL_MAPPING_REGION_FAILED\r\n");
                arch::x86_64::halt_forever();
            }
        };
        let extra_region = match arch::x86_64::kernel_region::KernelMappingRegion::new(
            memory::VirtualAddress::new(adjacent_region.virtual_end_exclusive().value() + 0x1000),
            memory::PhysicalAddress::new(region_backing_first.start_address()),
            1,
            permissions_read_execute,
            page_table_levels,
        ) {
            Ok(region) => region,
            Err(_) => {
                arch::x86_64::serial::write_str(
                    "[FAIL] Registry capacity test descriptor was rejected.\r\n",
                );
                debugcon_write_str("[DEBUG] ZYROS_KERNEL_MAPPING_REGION_FAILED\r\n");
                arch::x86_64::halt_forever();
            }
        };
        if region_registry.region_count() != 2
            || region_registry.reserve(extra_region)
                != Err(arch::x86_64::kernel_region::KernelMappingRegionError::WorkspaceFull)
        {
            arch::x86_64::serial::write_str(
                "[FAIL] Bounded kernel region registry capacity test failed.\r\n",
            );
            debugcon_write_str("[DEBUG] ZYROS_KERNEL_MAPPING_REGION_FAILED\r\n");
            arch::x86_64::halt_forever();
        }

        let noncontiguous_frames = [region_backing_first, region_backing_first];
        if region_registry.map_into_two(
            region_id,
            &mut space_a,
            &mut space_b,
            &noncontiguous_frames,
        ) != Err(
            arch::x86_64::kernel_region::KernelMappingRegionError::BackingFramesNotContiguous,
        ) || space_a.mapping_count() != 1
            || space_b.mapping_count() != 1
        {
            arch::x86_64::serial::write_str(
                "[FAIL] Non-contiguous kernel region backing frames were accepted.\r\n",
            );
            debugcon_write_str("[DEBUG] ZYROS_KERNEL_MAPPING_REGION_FAILED\r\n");
            arch::x86_64::halt_forever();
        }

        // Force the second page to collide in address-space B. The batch must
        // remove the first page from both roots before returning the error.
        let region_second_virtual =
            memory::VirtualAddress::new(region_virtual_start.value() + 0x1000);
        let region_conflict_backing = native_backing_frames[3].as_ref().unwrap();
        let region_conflict_mapping = match memory::PageMapping::new(
            region_second_virtual,
            memory::PhysicalAddress::new(region_conflict_backing.start_address()),
            native_page_size,
            permissions_read_only,
        ) {
            Ok(mapping) => mapping,
            Err(_) => {
                arch::x86_64::serial::write_str(
                    "[FAIL] Kernel region rollback fixture descriptor was rejected.\r\n",
                );
                debugcon_write_str("[DEBUG] ZYROS_KERNEL_MAPPING_REGION_FAILED\r\n");
                arch::x86_64::halt_forever();
            }
        };
        if space_b.map_4k(region_conflict_mapping, region_conflict_backing).is_err()
            || region_registry.map_into_two(
                region_id,
                &mut space_a,
                &mut space_b,
                &region_frames,
            ) != Err(arch::x86_64::kernel_region::KernelMappingRegionError::MappingFailed(
                arch::x86_64::kernel_mapping::SharedKernelMappingError::SecondAddressSpaceMapFailed(
                    arch::x86_64::address_space::RegisteredAddressSpaceError::PageTable(
                        arch::x86_64::paging_build::PageTableBuildError::EntryAlreadyOccupied,
                    ),
                ),
            ))
            || space_a.translate(region_virtual_start) != Ok(None)
            || space_b.translate(region_virtual_start) != Ok(None)
            || space_a.mapping_count() != 1
            || space_b.mapping_count() != 2
            || region_registry.info(region_id).map(|info| info.state())
                != Ok(arch::x86_64::kernel_region::KernelMappingRegionState::Reserved)
        {
            arch::x86_64::serial::write_str("[FAIL] Failed kernel region batch was not rolled back.\r\n");
            debugcon_write_str("[DEBUG] ZYROS_KERNEL_MAPPING_REGION_FAILED\r\n");
            arch::x86_64::halt_forever();
        }
        if space_b.unmap_4k(region_second_virtual).is_err() || space_b.mapping_count() != 1 {
            arch::x86_64::serial::write_str(
                "[FAIL] Kernel region rollback fixture cleanup failed.\r\n",
            );
            debugcon_write_str("[DEBUG] ZYROS_KERNEL_MAPPING_REGION_FAILED\r\n");
            arch::x86_64::halt_forever();
        }

        if region_registry
            .map_into_two(region_id, &mut space_a, &mut space_b, &region_frames)
            .is_err()
            || region_registry.info(region_id).map(|info| info.state())
                != Ok(arch::x86_64::kernel_region::KernelMappingRegionState::Mapped)
            || region_registry.release(region_id)
                != Err(arch::x86_64::kernel_region::KernelMappingRegionError::RegionStillMapped)
            || space_a.mapping_count() != 3
            || space_b.mapping_count() != 3
        {
            arch::x86_64::serial::write_str(
                "[FAIL] Kernel region batch mapping or lifecycle accounting failed.\r\n",
            );
            debugcon_write_str("[DEBUG] ZYROS_KERNEL_MAPPING_REGION_FAILED\r\n");
            arch::x86_64::halt_forever();
        }

        for page_index in 0..2usize {
            let mapping = match region.mapping_at(page_index) {
                Ok(mapping) => mapping,
                Err(_) => {
                    arch::x86_64::serial::write_str(
                        "[FAIL] Kernel region page descriptor generation failed.\r\n",
                    );
                    debugcon_write_str("[DEBUG] ZYROS_KERNEL_MAPPING_REGION_FAILED\r\n");
                    arch::x86_64::halt_forever();
                }
            };
            let expected_physical = region_frames[page_index].start_address();
            let translated_a = match space_a.translate(mapping.virtual_start()) {
                Ok(Some(translation)) => translation,
                _ => {
                    arch::x86_64::serial::write_str(
                        "[FAIL] Kernel region page missing from address-space A.\r\n",
                    );
                    debugcon_write_str("[DEBUG] ZYROS_KERNEL_MAPPING_REGION_FAILED\r\n");
                    arch::x86_64::halt_forever();
                }
            };
            let translated_b = match space_b.translate(mapping.virtual_start()) {
                Ok(Some(translation)) => translation,
                _ => {
                    arch::x86_64::serial::write_str(
                        "[FAIL] Kernel region page missing from address-space B.\r\n",
                    );
                    debugcon_write_str("[DEBUG] ZYROS_KERNEL_MAPPING_REGION_FAILED\r\n");
                    arch::x86_64::halt_forever();
                }
            };
            if translated_a.physical_address().value() != expected_physical
                || translated_b.physical_address().value() != expected_physical
                || !translated_a.is_executable()
                || !translated_b.is_executable()
                || translated_a.is_writable()
                || translated_b.is_writable()
                || translated_a.is_user_accessible()
                || translated_b.is_user_accessible()
            {
                arch::x86_64::serial::write_str(
                    "[FAIL] Kernel region page translation or permissions differ.\r\n",
                );
                debugcon_write_str("[DEBUG] ZYROS_KERNEL_MAPPING_REGION_FAILED\r\n");
                arch::x86_64::halt_forever();
            }
        }

        // Make the second page incomplete in B. The region unmap must detect
        // the mismatch during its full preflight and leave all other leaves
        // untouched; restore the test leaf before the successful batch unmap.
        let region_second_mapping = match region.mapping_at(1) {
            Ok(mapping) => mapping,
            Err(_) => {
                arch::x86_64::serial::write_str(
                    "[FAIL] Kernel region preflight descriptor failed.\r\n",
                );
                debugcon_write_str("[DEBUG] ZYROS_KERNEL_MAPPING_REGION_FAILED\r\n");
                arch::x86_64::halt_forever();
            }
        };
        if !matches!(
            space_b.unmap_4k(region_second_mapping.virtual_start()),
            Ok(Some(_))
        ) {
            arch::x86_64::serial::write_str(
                "[FAIL] Could not prepare kernel region unmap preflight fixture.\r\n",
            );
            debugcon_write_str("[DEBUG] ZYROS_KERNEL_MAPPING_REGION_FAILED\r\n");
            arch::x86_64::halt_forever();
        }
        let preflight_result =
            region_registry.unmap_from_two(region_id, &mut space_a, &mut space_b, &region_frames);
        let first_page_present_a = matches!(space_a.translate(region_virtual_start), Ok(Some(_)));
        let first_page_present_b = matches!(space_b.translate(region_virtual_start), Ok(Some(_)));
        let second_page_present_a = matches!(
            space_a.translate(region_second_mapping.virtual_start()),
            Ok(Some(_))
        );
        let second_page_missing_b =
            space_b.translate(region_second_mapping.virtual_start()) == Ok(None);
        if preflight_result
            != Err(arch::x86_64::kernel_region::KernelMappingRegionError::MappingMismatch)
            || !first_page_present_a
            || !first_page_present_b
            || !second_page_present_a
            || !second_page_missing_b
            || space_a.mapping_count() != 3
            || space_b.mapping_count() != 2
            || region_registry.info(region_id).map(|info| info.state())
                != Ok(arch::x86_64::kernel_region::KernelMappingRegionState::Mapped)
        {
            arch::x86_64::serial::write_str(
                "[FAIL] Kernel region unmap preflight changed a partial region.\r\n",
            );
            debugcon_write_str("[DEBUG] ZYROS_KERNEL_MAPPING_REGION_FAILED\r\n");
            arch::x86_64::halt_forever();
        }
        if space_b
            .map_4k(region_second_mapping, region_backing_second)
            .is_err()
            || space_b.mapping_count() != 3
        {
            arch::x86_64::serial::write_str(
                "[FAIL] Kernel region unmap preflight fixture restoration failed.\r\n",
            );
            debugcon_write_str("[DEBUG] ZYROS_KERNEL_MAPPING_REGION_FAILED\r\n");
            arch::x86_64::halt_forever();
        }

        if region_registry
            .unmap_from_two(region_id, &mut space_a, &mut space_b, &region_frames)
            .is_err()
            || region_registry.info(region_id).map(|info| info.state())
                != Ok(arch::x86_64::kernel_region::KernelMappingRegionState::Reserved)
            || space_a.mapping_count() != 1
            || space_b.mapping_count() != 1
        {
            arch::x86_64::serial::write_str("[FAIL] Kernel region transactional unmap failed.\r\n");
            debugcon_write_str("[DEBUG] ZYROS_KERNEL_MAPPING_REGION_FAILED\r\n");
            arch::x86_64::halt_forever();
        }
        for page_index in 0..2usize {
            let mapping = match region.mapping_at(page_index) {
                Ok(mapping) => mapping,
                Err(_) => {
                    arch::x86_64::serial::write_str(
                        "[FAIL] Kernel region cleanup descriptor failed.\r\n",
                    );
                    debugcon_write_str("[DEBUG] ZYROS_KERNEL_MAPPING_REGION_FAILED\r\n");
                    arch::x86_64::halt_forever();
                }
            };
            if space_a.translate(mapping.virtual_start()) != Ok(None)
                || space_b.translate(mapping.virtual_start()) != Ok(None)
            {
                arch::x86_64::serial::write_str(
                    "[FAIL] Kernel region unmap left a stale translation.\r\n",
                );
                debugcon_write_str("[DEBUG] ZYROS_KERNEL_MAPPING_REGION_FAILED\r\n");
                arch::x86_64::halt_forever();
            }
        }
        if region_registry.release(region_id).is_err()
            || region_registry.release(adjacent_id).is_err()
            || region_registry.region_count() != 0
        {
            arch::x86_64::serial::write_str("[FAIL] Kernel region reservation release failed.\r\n");
            debugcon_write_str("[DEBUG] ZYROS_KERNEL_MAPPING_REGION_FAILED\r\n");
            arch::x86_64::halt_forever();
        }
        let reused_region_id = match region_registry.reserve(extra_region) {
            Ok(id) => id,
            Err(_) => {
                arch::x86_64::serial::write_str(
                    "[FAIL] Released kernel region slot was not reusable.\r\n",
                );
                debugcon_write_str("[DEBUG] ZYROS_KERNEL_MAPPING_REGION_FAILED\r\n");
                arch::x86_64::halt_forever();
            }
        };
        if reused_region_id.value() <= adjacent_id.value()
            || region_registry.release(reused_region_id).is_err()
            || region_registry.region_count() != 0
        {
            arch::x86_64::serial::write_str(
                "[FAIL] Kernel region identifiers or slot reuse failed.\r\n",
            );
            debugcon_write_str("[DEBUG] ZYROS_KERNEL_MAPPING_REGION_FAILED\r\n");
            arch::x86_64::halt_forever();
        }

        // A guarded kernel region reserves its leading/trailing guard markers
        // in both detached roots as part of the same lifecycle transaction.
        let guarded_virtual_start =
            memory::VirtualAddress::new(region_virtual_start.value() + 0x8000);
        let guarded_region = match arch::x86_64::kernel_region::KernelMappingRegion::new(
            guarded_virtual_start,
            memory::PhysicalAddress::new(region_backing_first.start_address()),
            2,
            permissions_read_execute,
            page_table_levels,
        )
        .and_then(|region| region.with_guard_pages(true, true))
        {
            Ok(region) => region,
            Err(error) => {
                arch::x86_64::serial::write_str("[FAIL] Guarded kernel region descriptor: ");
                arch::x86_64::serial::write_str(error.as_str());
                arch::x86_64::serial::write_str("\r\n");
                debugcon_write_str("[DEBUG] ZYROS_GUARDED_KERNEL_REGION_FAILED\r\n");
                arch::x86_64::halt_forever();
            }
        };
        let kernel_half_start = if page_table_levels == 4 {
            0xffff_8000_0000_0000
        } else {
            0xff00_0000_0000_0000
        };
        let invalid_leading_guard = arch::x86_64::kernel_region::KernelMappingRegion::new(
            memory::VirtualAddress::new(kernel_half_start),
            memory::PhysicalAddress::new(region_backing_first.start_address()),
            1,
            permissions_read_execute,
            page_table_levels,
        )
        .and_then(|region| region.with_guard_pages(true, false));
        let overflowing_trailing_guard = arch::x86_64::kernel_region::KernelMappingRegion::new(
            memory::VirtualAddress::new(0xffff_ffff_ffff_e000),
            memory::PhysicalAddress::new(region_backing_first.start_address()),
            1,
            permissions_read_execute,
            page_table_levels,
        )
        .and_then(|region| region.with_guard_pages(false, true));
        if invalid_leading_guard
            != Err(arch::x86_64::kernel_region::KernelMappingRegionError::GuardAddressNotCanonical)
            || overflowing_trailing_guard
                != Err(arch::x86_64::kernel_region::KernelMappingRegionError::GuardAddressOverflow)
        {
            arch::x86_64::serial::write_str(
                "[FAIL] Guarded region canonical-boundary validation failed.\r\n",
            );
            debugcon_write_str("[DEBUG] ZYROS_GUARDED_KERNEL_REGION_FAILED\r\n");
            arch::x86_64::halt_forever();
        }

        let leading_guard = match guarded_region.leading_guard_address() {
            Some(address) => address,
            None => {
                arch::x86_64::serial::write_str("[FAIL] Guarded region has no leading guard.\r\n");
                debugcon_write_str("[DEBUG] ZYROS_GUARDED_KERNEL_REGION_FAILED\r\n");
                arch::x86_64::halt_forever();
            }
        };
        let trailing_guard = match guarded_region.trailing_guard_address() {
            Some(address) => address,
            None => {
                arch::x86_64::serial::write_str("[FAIL] Guarded region has no trailing guard.\r\n");
                debugcon_write_str("[DEBUG] ZYROS_GUARDED_KERNEL_REGION_FAILED\r\n");
                arch::x86_64::halt_forever();
            }
        };
        if guarded_region.reserved_virtual_start() != leading_guard
            || guarded_region.reserved_virtual_end().value() != trailing_guard.value() + 0x1000
        {
            arch::x86_64::serial::write_str(
                "[FAIL] Guarded region reservation bounds are inconsistent.\r\n",
            );
            debugcon_write_str("[DEBUG] ZYROS_GUARDED_KERNEL_REGION_FAILED\r\n");
            arch::x86_64::halt_forever();
        }

        let guarded_region_id = match region_registry.reserve(guarded_region) {
            Ok(id) => id,
            Err(error) => {
                arch::x86_64::serial::write_str("[FAIL] Guarded kernel region reservation: ");
                arch::x86_64::serial::write_str(error.as_str());
                arch::x86_64::serial::write_str("\r\n");
                debugcon_write_str("[DEBUG] ZYROS_GUARDED_KERNEL_REGION_FAILED\r\n");
                arch::x86_64::halt_forever();
            }
        };
        let overlap_guard_region = match arch::x86_64::kernel_region::KernelMappingRegion::new(
            leading_guard,
            memory::PhysicalAddress::new(region_backing_first.start_address()),
            1,
            permissions_read_execute,
            page_table_levels,
        ) {
            Ok(region) => region,
            Err(_) => {
                arch::x86_64::serial::write_str(
                    "[FAIL] Guard-overlap fixture descriptor was rejected.\r\n",
                );
                debugcon_write_str("[DEBUG] ZYROS_GUARDED_KERNEL_REGION_FAILED\r\n");
                arch::x86_64::halt_forever();
            }
        };
        if region_registry.reserve(overlap_guard_region)
            != Err(arch::x86_64::kernel_region::KernelMappingRegionError::VirtualOverlap)
        {
            arch::x86_64::serial::write_str("[FAIL] Guard-page interval overlap was accepted.\r\n");
            debugcon_write_str("[DEBUG] ZYROS_GUARDED_KERNEL_REGION_FAILED\r\n");
            arch::x86_64::halt_forever();
        }

        // Force the second mapped page to collide in B. The region operation
        // must roll back the first page and both guard pairs before returning.
        let guarded_second_virtual =
            memory::VirtualAddress::new(guarded_virtual_start.value() + 0x1000);
        let guarded_conflict_mapping = match memory::PageMapping::new(
            guarded_second_virtual,
            memory::PhysicalAddress::new(region_conflict_backing.start_address()),
            native_page_size,
            permissions_read_only,
        ) {
            Ok(mapping) => mapping,
            Err(_) => {
                arch::x86_64::serial::write_str(
                    "[FAIL] Guarded-region rollback fixture was rejected.\r\n",
                );
                debugcon_write_str("[DEBUG] ZYROS_GUARDED_KERNEL_REGION_FAILED\r\n");
                arch::x86_64::halt_forever();
            }
        };
        if space_b.map_4k(guarded_conflict_mapping, region_conflict_backing).is_err()
            || region_registry.map_into_two(
                guarded_region_id,
                &mut space_a,
                &mut space_b,
                &region_frames,
            ) != Err(
                arch::x86_64::kernel_region::KernelMappingRegionError::MappingFailed(
                    arch::x86_64::kernel_mapping::SharedKernelMappingError::SecondAddressSpaceMapFailed(
                        arch::x86_64::address_space::RegisteredAddressSpaceError::PageTable(
                            arch::x86_64::paging_build::PageTableBuildError::EntryAlreadyOccupied,
                        ),
                    ),
                ),
            )
            || space_a.mapping_count() != 1
            || space_b.mapping_count() != 2
            || space_a.guard_count() != 0
            || space_b.guard_count() != 0
            || space_a.translate(guarded_virtual_start) != Ok(None)
            || space_b.translate(guarded_virtual_start) != Ok(None)
            || space_a.translate(leading_guard) != Ok(None)
            || space_b.translate(trailing_guard) != Ok(None)
            || region_registry.info(guarded_region_id).map(|info| info.state())
                != Ok(arch::x86_64::kernel_region::KernelMappingRegionState::Reserved)
            || space_b.unmap_4k(guarded_second_virtual).is_err()
        {
            arch::x86_64::serial::write_str("[FAIL] Guarded-region mapping rollback did not restore both roots.\r\n");
            debugcon_write_str("[DEBUG] ZYROS_GUARDED_KERNEL_REGION_FAILED\r\n");
            arch::x86_64::halt_forever();
        }

        if region_registry
            .map_into_two(
                guarded_region_id,
                &mut space_a,
                &mut space_b,
                &region_frames,
            )
            .is_err()
            || space_a.mapping_count() != 3
            || space_b.mapping_count() != 3
            || space_a.guard_count() != 2
            || space_b.guard_count() != 2
        {
            arch::x86_64::serial::write_str("[FAIL] Guarded kernel region mapping failed.\r\n");
            debugcon_write_str("[DEBUG] ZYROS_GUARDED_KERNEL_REGION_FAILED\r\n");
            arch::x86_64::halt_forever();
        }

        let guard_fault: Result<
            Option<arch::x86_64::paging_build::DetachedPageTranslation>,
            arch::x86_64::address_space::RegisteredAddressSpaceError,
        > = Err(
            arch::x86_64::address_space::RegisteredAddressSpaceError::PageTable(
                arch::x86_64::paging_build::PageTableBuildError::GuardPageEncountered,
            ),
        );
        let guard_mapping = match memory::PageMapping::new(
            leading_guard,
            memory::PhysicalAddress::new(region_backing_first.start_address()),
            native_page_size,
            permissions_read_execute,
        ) {
            Ok(mapping) => mapping,
            Err(_) => {
                arch::x86_64::serial::write_str(
                    "[FAIL] Guard collision mapping descriptor was rejected.\r\n",
                );
                debugcon_write_str("[DEBUG] ZYROS_GUARDED_KERNEL_REGION_FAILED\r\n");
                arch::x86_64::halt_forever();
            }
        };
        if space_a.translate(leading_guard) != guard_fault
            || space_b.translate(trailing_guard) != guard_fault
            || space_a.map_4k(guard_mapping, region_backing_first)
                != Err(
                    arch::x86_64::address_space::RegisteredAddressSpaceError::PageTable(
                        arch::x86_64::paging_build::PageTableBuildError::GuardPageReserved,
                    ),
                )
        {
            arch::x86_64::serial::write_str(
                "[FAIL] Guard markers were not enforced in both address spaces.\r\n",
            );
            debugcon_write_str("[DEBUG] ZYROS_GUARDED_KERNEL_REGION_FAILED\r\n");
            arch::x86_64::halt_forever();
        }

        // A missing guard in either root must stop the whole unmap before any
        // mapped page is removed. Restore the marker and retry the transaction.
        if space_b.release_guard_4k(leading_guard) != Ok(true)
            || region_registry.unmap_from_two(
                guarded_region_id,
                &mut space_a,
                &mut space_b,
                &region_frames,
            ) != Err(arch::x86_64::kernel_region::KernelMappingRegionError::GuardMismatch)
            || space_a
                .translate(guarded_virtual_start)
                .map(|value| value.is_some())
                != Ok(true)
            || space_b
                .translate(guarded_virtual_start)
                .map(|value| value.is_some())
                != Ok(true)
            || space_b.reserve_guard_4k(leading_guard).is_err()
        {
            arch::x86_64::serial::write_str(
                "[FAIL] Guarded region unmap preflight was not fail-closed.\r\n",
            );
            debugcon_write_str("[DEBUG] ZYROS_GUARDED_KERNEL_REGION_FAILED\r\n");
            arch::x86_64::halt_forever();
        }

        if region_registry
            .unmap_from_two(
                guarded_region_id,
                &mut space_a,
                &mut space_b,
                &region_frames,
            )
            .is_err()
            || space_a.mapping_count() != 1
            || space_b.mapping_count() != 1
            || space_a.guard_count() != 0
            || space_b.guard_count() != 0
            || space_a.translate(leading_guard) != Ok(None)
            || space_b.translate(trailing_guard) != Ok(None)
            || space_a.translate(guarded_virtual_start) != Ok(None)
            || space_b.translate(guarded_virtual_start) != Ok(None)
            || region_registry.release(guarded_region_id).is_err()
        {
            arch::x86_64::serial::write_str(
                "[FAIL] Guarded kernel region unmap/release transaction failed.\r\n",
            );
            debugcon_write_str("[DEBUG] ZYROS_GUARDED_KERNEL_REGION_FAILED\r\n");
            arch::x86_64::halt_forever();
        }

        arch::x86_64::serial::write_str(
            "[ OK ] Guarded shared kernel-region transaction tests passed\r\n",
        );
        debugcon_write_str("[DEBUG] ZYROS_GUARDED_KERNEL_REGION_PASSED\r\n");

        arch::x86_64::serial::write_str(
            "[ OK ] Kernel mapping region reservation and batch transaction tests passed\r\n",
        );
        debugcon_write_str("[DEBUG] ZYROS_KERNEL_MAPPING_REGION_PASSED\r\n");

        if space_a.unmap_4k(shared_virtual_address).is_err()
            || space_a.mapping_count() != 0
            || space_a.page_table_branch_count() != 0
            || space_a.info().map(|info| info.page_table_branch_count()) != Ok(0)
            || space_a.translate(shared_virtual_address) != Ok(None)
        {
            arch::x86_64::serial::write_str("[FAIL] Address-space A unmap failed.\r\n");
            debugcon_write_str("[DEBUG] ZYROS_MULTI_ADDRESS_SPACE_FAILED\r\n");
            arch::x86_64::halt_forever();
        }

        // Removing A's mapping must not change B's translation or count.
        let still_mapped_b = match space_b.translate(shared_virtual_address) {
            Ok(Some(translation)) => translation,
            _ => {
                arch::x86_64::serial::write_str(
                    "[FAIL] Address-space A unmap affected address-space B.\r\n",
                );
                debugcon_write_str("[DEBUG] ZYROS_MULTI_ADDRESS_SPACE_FAILED\r\n");
                arch::x86_64::halt_forever();
            }
        };
        let registered_guard_virtual =
            memory::VirtualAddress::new(shared_virtual_address.value() + 0x1000);
        if space_a.reserve_guard_4k(registered_guard_virtual).is_err()
            || space_a.guard_count() != 1
            || space_a.info().map(|info| info.guard_count()) != Ok(1)
            || space_a.info().map(|info| info.mapping_count()) != Ok(0)
            || space_a.info().map(|info| info.page_table_branch_count())
                != Ok(space_a.page_table_branch_count())
            || space_a.retire().err()
                != Some(arch::x86_64::address_space::RegisteredAddressSpaceError::GuardPagesRemain)
            || space_a.translate(registered_guard_virtual).err()
                != Some(
                    arch::x86_64::address_space::RegisteredAddressSpaceError::PageTable(
                        arch::x86_64::paging_build::PageTableBuildError::GuardPageEncountered,
                    ),
                )
            || space_a.release_guard_4k(registered_guard_virtual) != Ok(true)
            || space_a.guard_count() != 0
            || space_a.info().map(|info| info.guard_count()) != Ok(0)
            || space_a.info().map(|info| info.page_table_branch_count())
                != Ok(space_a.page_table_branch_count())
        {
            arch::x86_64::serial::write_str(
                "[FAIL] Registered address-space guard lifecycle failed.\r\n",
            );
            debugcon_write_str("[DEBUG] ZYROS_REGISTERED_GUARD_PAGE_FAILED\r\n");
            arch::x86_64::halt_forever();
        }
        arch::x86_64::serial::write_str(
            "[ OK ] Registered address-space guard lifecycle test passed\r\n",
        );
        debugcon_write_str("[DEBUG] ZYROS_REGISTERED_GUARD_PAGE_PASSED\r\n");

        if still_mapped_b.physical_address().value() != space_b_backing.start_address()
            || space_b.mapping_count() != 1
            || space_b.info().map(|info| info.mapping_count()) != Ok(1)
            || space_a.retire().is_err()
            || space_a.info().map(|info| info.state()) != Ok(memory::AddressSpaceState::Retired)
            || space_a.map_4k(space_a_mapping, space_a_backing)
                != Err(
                    arch::x86_64::address_space::RegisteredAddressSpaceError::AddressSpaceRetired,
                )
            || space_a.protect_4k(shared_virtual_address, permissions_read_write)
                != Err(
                    arch::x86_64::address_space::RegisteredAddressSpaceError::AddressSpaceRetired,
                )
        {
            arch::x86_64::serial::write_str(
                "[FAIL] Address-space isolation or retirement guard failed.\r\n",
            );
            debugcon_write_str("[DEBUG] ZYROS_MULTI_ADDRESS_SPACE_FAILED\r\n");
            arch::x86_64::halt_forever();
        }

        if space_b.unmap_4k(shared_virtual_address).is_err()
            || space_b.mapping_count() != 0
            || space_b.page_table_branch_count() != 0
            || space_b.info().map(|info| info.page_table_branch_count()) != Ok(0)
            || space_b.retire().is_err()
            || space_b.info().map(|info| info.state()) != Ok(memory::AddressSpaceState::Retired)
        {
            arch::x86_64::serial::write_str("[FAIL] Address-space B cleanup failed.\r\n");
            debugcon_write_str("[DEBUG] ZYROS_MULTI_ADDRESS_SPACE_FAILED\r\n");
            arch::x86_64::halt_forever();
        }

        arch::x86_64::serial::write_str(
            "[ OK ] Address-space intermediate page-table branch accounting test passed\r\n",
        );
        debugcon_write_str("[DEBUG] ZYROS_ADDRESS_SPACE_TABLE_BRANCH_ACCOUNTING_PASSED\r\n");
    }

    if registered_registry.info(space_a_id).map(|info| {
        (
            info.state(),
            info.mapping_count(),
            info.guard_count(),
            info.page_table_branch_count(),
        )
    }) != Ok((memory::AddressSpaceState::Retired, 0, 0, 0))
        || registered_registry.info(space_b_id).map(|info| {
            (
                info.state(),
                info.mapping_count(),
                info.guard_count(),
                info.page_table_branch_count(),
            )
        }) != Ok((memory::AddressSpaceState::Retired, 0, 0, 0))
        || registered_registry.destroy(space_a_id).is_err()
        || registered_registry.destroy(space_b_id).is_err()
    {
        arch::x86_64::serial::write_str(
            "[FAIL] Independent address-space record destruction failed.\r\n",
        );
        debugcon_write_str("[DEBUG] ZYROS_MULTI_ADDRESS_SPACE_FAILED\r\n");
        arch::x86_64::halt_forever();
    }

    // Both adapters are gone. Return their table-frame ownership tokens.
    for slot in space_a_table_frames.iter_mut() {
        let frame = match slot.take() {
            Some(frame) => frame,
            None => {
                arch::x86_64::serial::write_str(
                    "[FAIL] Address-space A table-frame token was missing.\r\n",
                );
                debugcon_write_str("[DEBUG] ZYROS_MULTI_ADDRESS_SPACE_FAILED\r\n");
                arch::x86_64::halt_forever();
            }
        };
        if let Err(failure) = frame_allocator.free_frame(frame) {
            arch::x86_64::serial::write_str("[FAIL] Returning address-space A table frame: ");
            arch::x86_64::serial::write_str(failure.reason().as_str());
            arch::x86_64::serial::write_str("\r\n");
            let _returned_frame = failure.into_frame();
            debugcon_write_str("[DEBUG] ZYROS_MULTI_ADDRESS_SPACE_FAILED\r\n");
            arch::x86_64::halt_forever();
        }
    }
    for slot in space_b_table_frames.iter_mut() {
        let frame = match slot.take() {
            Some(frame) => frame,
            None => {
                arch::x86_64::serial::write_str(
                    "[FAIL] Address-space B table-frame token was missing.\r\n",
                );
                debugcon_write_str("[DEBUG] ZYROS_MULTI_ADDRESS_SPACE_FAILED\r\n");
                arch::x86_64::halt_forever();
            }
        };
        if let Err(failure) = frame_allocator.free_frame(frame) {
            arch::x86_64::serial::write_str("[FAIL] Returning address-space B table frame: ");
            arch::x86_64::serial::write_str(failure.reason().as_str());
            arch::x86_64::serial::write_str("\r\n");
            let _returned_frame = failure.into_frame();
            debugcon_write_str("[DEBUG] ZYROS_MULTI_ADDRESS_SPACE_FAILED\r\n");
            arch::x86_64::halt_forever();
        }
    }

    arch::x86_64::serial::write_str(
        "[ OK ] Registered native address-space lifecycle test passed\r\n",
    );
    debugcon_write_str("[DEBUG] ZYROS_REGISTERED_ADDRESS_SPACE_PASSED\r\n");
    arch::x86_64::serial::write_str("[ OK ] Concurrent isolated address-space test passed\r\n");
    debugcon_write_str("[DEBUG] ZYROS_MULTI_ADDRESS_SPACE_PASSED\r\n");

    // Both registered address spaces are destroyed, their page-table frames
    // returned, and all mappings/regions removed. The six native backing tokens
    // are no longer reachable through either detached root.
    if registered_registry.used() != 0
        || space_a_table_frames.iter().any(Option::is_some)
        || space_b_table_frames.iter().any(Option::is_some)
    {
        arch::x86_64::serial::write_str(
            "[FAIL] Registered address-space test still owns records or table-frame tokens.\r\n",
        );
        debugcon_write_str("[DEBUG] ZYROS_PMM_TEST_FIXTURE_RECLAIM_FAILED\r\n");
        arch::x86_64::halt_forever();
    }
    for mapping in native_mappings.iter_mut() {
        *mapping = None;
    }
    let native_backing_allocated_before_release = frame_allocator.allocated_frames();
    let mut native_backing_frames_released = 0usize;
    for slot in native_backing_frames.iter_mut() {
        let Some(frame) = slot.take() else {
            arch::x86_64::serial::write_str(
                "[FAIL] Native backing-frame token was missing at final release.\r\n",
            );
            debugcon_write_str("[DEBUG] ZYROS_PMM_TEST_FIXTURE_RECLAIM_FAILED\r\n");
            arch::x86_64::halt_forever();
        };
        if let Err(failure) = frame_allocator.free_frame(frame) {
            arch::x86_64::serial::write_str("[FAIL] Returning native backing-frame token: ");
            arch::x86_64::serial::write_str(failure.reason().as_str());
            arch::x86_64::serial::write_str("\r\n");
            let _returned_frame = failure.into_frame();
            debugcon_write_str("[DEBUG] ZYROS_PMM_TEST_FIXTURE_RECLAIM_FAILED\r\n");
            arch::x86_64::halt_forever();
        }
        native_backing_frames_released += 1;
    }
    if native_backing_frames_released != NATIVE_BACKING_FRAME_COUNT
        || frame_allocator.allocated_frames() + native_backing_frames_released as u64
            != native_backing_allocated_before_release
    {
        arch::x86_64::serial::write_str(
            "[FAIL] Native backing-frame release accounting is inconsistent.\r\n",
        );
        debugcon_write_str("[DEBUG] ZYROS_PMM_TEST_FIXTURE_RECLAIM_FAILED\r\n");
        arch::x86_64::halt_forever();
    }
    arch::x86_64::serial::write_str(
        "[PMM-TEST-FIXTURE-RELEASE] native_backing_frames=6 returned=6\r\n",
    );
    debugcon_write_str("[DEBUG] ZYROS_NATIVE_BACKING_FRAMES_RECLAIMED\r\n");
    let remaining_test_fixture_tokens = frame_allocator.allocated_frames();
    if remaining_test_fixture_tokens != 0 {
        arch::x86_64::serial::write_str(
            "[FAIL] PMM still owns test-fixture tokens after all 21 known releases: ",
        );
        arch::x86_64::serial::write_dec_u64(remaining_test_fixture_tokens);
        arch::x86_64::serial::write_str("\r\n");
        debugcon_write_str("[DEBUG] ZYROS_PMM_TEST_FIXTURE_RECLAIM_FAILED\r\n");
        arch::x86_64::halt_forever();
    }
    arch::x86_64::serial::write_str(
        "[PMM-TEST-FIXTURES-RECLAIMED] reused=3 native_tables=12 native_backing=6 total=21 allocated_after=0\r\n",
    );
    debugcon_write_str("[DEBUG] ZYROS_PMM_TEST_FIXTURE_FRAMES_RECLAIMED\r\n");

    // Capture the active CPU paging state and prove that an incomplete
    // detached root is rejected before any future CR3 transition is attempted.
    let cpu_paging_state = unsafe { arch::x86_64::activation::PagingCpuState::capture() };
    if let Err(error) = cpu_paging_state.validate() {
        arch::x86_64::serial::write_str("[FAIL] CPU paging-state validation: ");
        arch::x86_64::serial::write_str(error.as_str());
        arch::x86_64::serial::write_str("\r\n");
        debugcon_write_str("[DEBUG] ZYROS_ACTIVATION_PREFLIGHT_FAILED\r\n");
        arch::x86_64::halt_forever();
    }

    if cpu_paging_state.active_root_physical_address()
        != page_table_inspector.root_physical_address()
        || cpu_paging_state.paging_levels() != page_table_inspector.levels()
        || cpu_paging_state.physical_address_bits() != page_table_inspector.physical_address_bits()
        || !cpu_paging_state.write_protect_enabled()
        || !cpu_paging_state.nx_enabled()
    {
        arch::x86_64::serial::write_str(
            "[FAIL] CPU paging-state snapshot differs from active inspector.\r\n",
        );
        debugcon_write_str("[DEBUG] ZYROS_ACTIVATION_PREFLIGHT_FAILED\r\n");
        arch::x86_64::halt_forever();
    }

    if idtr.base() == 0 || idtr.limit() < 31 * 16 || gdtr.base() == 0 || gdtr.limit() < 0x37 {
        arch::x86_64::serial::write_str("[FAIL] Current IDTR/GDTR state is incomplete.\r\n");
        debugcon_write_str("[DEBUG] ZYROS_ACTIVATION_PREFLIGHT_FAILED\r\n");
        arch::x86_64::halt_forever();
    }

    let bootstrap_stack = kernel_image_layout.bootstrap_stack();
    let stack_report = match arch::x86_64::stack::audit_bootstrap_stack(
        bootstrap_stack.start(),
        bootstrap_stack.end(),
    ) {
        Ok(report) => report,
        Err(error) => report_bootstrap_stack_audit_failure("before activation", error),
    };
    let current_stack_pointer = stack_report.current_rsp();
    let previous_stack_byte = match current_stack_pointer.checked_sub(1) {
        Some(address) => address,
        None => {
            arch::x86_64::serial::write_str(
                "[FAIL] Current stack pointer cannot be decremented safely.\r\n",
            );
            debugcon_write_str("[DEBUG] ZYROS_ACTIVATION_PREFLIGHT_FAILED\r\n");
            arch::x86_64::halt_forever();
        }
    };

    let bootstrap_stack_bytes = bootstrap_stack.end() - bootstrap_stack.start();
    if bootstrap_stack_bytes != BOOTSTRAP_STACK_BYTES as u64
        || current_stack_pointer <= bootstrap_stack.start()
        || current_stack_pointer >= bootstrap_stack.end()
        || (bootstrap_stack.start() & 0xfff) != 0
        || (bootstrap_stack.end() & 0xfff) != 0
    {
        arch::x86_64::serial::write_str(
            "[FAIL] Dedicated bootstrap stack bounds or active RSP are invalid.\r\n",
        );
        debugcon_write_str("[DEBUG] ZYROS_BOOTSTRAP_STACK_VALIDATION_FAILED\r\n");
        arch::x86_64::halt_forever();
    }

    arch::x86_64::serial::write_str("[ OK ] Dedicated 64 KiB bootstrap stack bounds validated\r\n");
    arch::x86_64::serial::write_str("[STACK] start=");
    arch::x86_64::serial::write_hex_u64(bootstrap_stack.start());
    arch::x86_64::serial::write_str(" end=");
    arch::x86_64::serial::write_hex_u64(bootstrap_stack.end());
    arch::x86_64::serial::write_str(" current_rsp=");
    arch::x86_64::serial::write_hex_u64(current_stack_pointer);
    arch::x86_64::serial::write_str(" high_water_bytes=");
    arch::x86_64::serial::write_dec_u64(stack_report.high_water_bytes());
    arch::x86_64::serial::write_str(" headroom_bytes=");
    arch::x86_64::serial::write_dec_u64(stack_report.headroom_bytes());
    arch::x86_64::serial::write_str(" canary_bytes=");
    arch::x86_64::serial::write_dec_u64(stack_report.canary_bytes());
    arch::x86_64::serial::write_str("\r\n");
    debugcon_write_str("[DEBUG] ZYROS_BOOTSTRAP_STACK_VALIDATED\r\n");
    debugcon_write_str("[DEBUG] ZYROS_BOOTSTRAP_STACK_WATERMARK_PASSED\r\n");

    let kernel_entry_address = _start as *const () as usize as u64;
    let exception_dispatch_address =
        arch::x86_64::exceptions::zyros_exception_dispatch as *const () as usize as u64;
    // A 2 MiB HHDM leaf requires one Page Directory table per 1 GiB of
    // physical span. A 512-frame bounded workspace supports a broad early
    // hardware range while keeping exhaustion explicit and fail-closed.
    const CRITICAL_TABLE_FRAME_CAPACITY: usize = 512;

    let mut critical_table_frames: [Option<memory::PhysicalFrame<'_>>;
        CRITICAL_TABLE_FRAME_CAPACITY] = core::array::from_fn(|_| None);
    let mut critical_table_frame_active = [false; CRITICAL_TABLE_FRAME_CAPACITY];

    for slot in critical_table_frames.iter_mut() {
        *slot = Some(allocate_frame_or_halt(
            &mut frame_allocator,
            "Complete kernel address-space page-table frame allocation",
            "[DEBUG] ZYROS_COMPLETE_KERNEL_ADDRESS_SPACE_FAILED\r\n",
        ));
    }

    let mut critical_page_table = match unsafe {
        arch::x86_64::paging_build::DetachedPageTable::new(
            &direct_map,
            &mut critical_table_frames,
            &mut critical_table_frame_active,
            page_table_levels,
            page_table_inspector.physical_address_bits(),
        )
    } {
        Ok(table) => table,
        Err(error) => {
            arch::x86_64::serial::write_str(
                "[FAIL] Complete kernel-image detached page-table initialization: ",
            );
            arch::x86_64::serial::write_str(error.as_str());
            arch::x86_64::serial::write_str("\r\n");
            debugcon_write_str("[DEBUG] ZYROS_COMPLETE_KERNEL_IMAGE_MAPPING_FAILED\r\n");
            arch::x86_64::halt_forever();
        }
    };

    let empty_mapping = arch::x86_64::activation::CriticalMapping::new(
        arch::x86_64::activation::CriticalMappingRole::KernelCode,
        memory::VirtualAddress::new(0),
    );
    // SAFETY: the workspace is one kernel-image BSS object and this boot path
    // is its sole user. The slice is bounded by the declared static capacity;
    // it is initialized before any element is read or passed to the builder.
    let mut critical_mapping_workspace = unsafe {
        core::slice::from_raw_parts_mut(
            core::ptr::addr_of_mut!(ZYROS_CRITICAL_MAPPING_WORKSPACE)
                .cast::<arch::x86_64::activation::CriticalMapping>(),
            CRITICAL_MAPPING_CAPACITY,
        )
    };
    critical_mapping_workspace.fill(empty_mapping);
    let mut critical_mapping_count = 0usize;

    // Expand the validated linker layout into one descriptor per image page.
    // This is bounded, allocation-free, and preserves each segment's role.
    for image_page in kernel_image_layout.pages() {
        let role = match image_page.kind() {
            arch::x86_64::kernel_image::KernelImageSegmentKind::Text => {
                arch::x86_64::activation::CriticalMappingRole::KernelCode
            }
            arch::x86_64::kernel_image::KernelImageSegmentKind::BootRequests => {
                arch::x86_64::activation::CriticalMappingRole::KernelBootRequests
            }
            arch::x86_64::kernel_image::KernelImageSegmentKind::ReadOnlyData => {
                arch::x86_64::activation::CriticalMappingRole::KernelReadOnlyData
            }
            arch::x86_64::kernel_image::KernelImageSegmentKind::WritableData => {
                arch::x86_64::activation::CriticalMappingRole::KernelWritableData
            }
            arch::x86_64::kernel_image::KernelImageSegmentKind::BootstrapStack => {
                arch::x86_64::activation::CriticalMappingRole::KernelStack
            }
        };

        if critical_mapping_count >= critical_mapping_workspace.len() {
            arch::x86_64::serial::write_str(
                "[FAIL] Complete kernel-image mapping workspace is too small.\r\n",
            );
            debugcon_write_str("[DEBUG] ZYROS_COMPLETE_KERNEL_IMAGE_MAPPING_FAILED\r\n");
            arch::x86_64::halt_forever();
        }

        critical_mapping_workspace[critical_mapping_count] =
            arch::x86_64::activation::CriticalMapping::new(role, image_page.virtual_address());
        critical_mapping_count += 1;
    }

    let kernel_image_pages_planned = critical_mapping_count as u64;
    if kernel_image_pages_planned != kernel_image_report.total_pages() {
        arch::x86_64::serial::write_str(
            "[FAIL] Kernel-image page iterator disagrees with active audit count.\r\n",
        );
        debugcon_write_str("[DEBUG] ZYROS_COMPLETE_KERNEL_IMAGE_MAPPING_FAILED\r\n");
        arch::x86_64::halt_forever();
    }

    // Add non-image runtime sentinels only when their page is not already
    // represented by a linker-defined image page. The complete bootstrap stack
    // is now a dedicated linker segment with its own KernelStack role.
    let additional_critical_mappings = [
        arch::x86_64::activation::CriticalMapping::new(
            arch::x86_64::activation::CriticalMappingRole::KernelCode,
            memory::VirtualAddress::new(kernel_entry_address),
        ),
        arch::x86_64::activation::CriticalMapping::new(
            arch::x86_64::activation::CriticalMappingRole::KernelCode,
            memory::VirtualAddress::new(exception_dispatch_address),
        ),
        arch::x86_64::activation::CriticalMapping::new(
            arch::x86_64::activation::CriticalMappingRole::KernelStack,
            memory::VirtualAddress::new(previous_stack_byte),
        ),
    ];

    for additional in additional_critical_mappings {
        let page = additional.virtual_address().value() & !0xfff;
        let mut already_covered = false;
        for existing in &critical_mapping_workspace[..critical_mapping_count] {
            if existing.virtual_address().value() & !0xfff == page {
                already_covered = true;
                break;
            }
        }
        if !already_covered {
            if critical_mapping_count >= critical_mapping_workspace.len() {
                arch::x86_64::serial::write_str(
                    "[FAIL] Complete critical mapping workspace is too small.\r\n",
                );
                debugcon_write_str("[DEBUG] ZYROS_COMPLETE_KERNEL_IMAGE_MAPPING_FAILED\r\n");
                arch::x86_64::halt_forever();
            }
            critical_mapping_workspace[critical_mapping_count] = additional;
            critical_mapping_count += 1;
        }
    }

    // The complete active page-table hierarchy may contain frames outside
    // Usable/BootloaderReclaimable RAM. Add every table frame explicitly via
    // its HHDM address; allocatable ranges are also covered by the bulk HHDM
    // builder below, while these entries cover reserved/mapped exceptions.
    for record in active_page_table_records {
        let physical = record.physical_address();
        let covered_by_allocatable_hhdm = boot_memory_regions.iter().any(|region| {
            matches!(
                region.kind,
                memory::MemoryRegionKind::Usable
                    | memory::MemoryRegionKind::BootloaderReclaimable
                    | memory::MemoryRegionKind::ReclaimedBootloader
            ) && region
                .base
                .checked_add(region.length)
                .map(|end| physical >= region.base && physical < end)
                .unwrap_or(false)
        });
        if covered_by_allocatable_hhdm {
            continue;
        }
        let table_hhdm_address = match hhdm_offset.checked_add(physical) {
            Some(address) => address,
            None => {
                arch::x86_64::serial::write_str(
                    "[FAIL] Active page-table HHDM dependency address overflowed.\r\n",
                );
                debugcon_write_str("[DEBUG] ZYROS_COMPLETE_KERNEL_ADDRESS_SPACE_FAILED\r\n");
                arch::x86_64::halt_forever();
            }
        };
        append_critical_range_or_halt(
            &mut critical_mapping_workspace,
            &mut critical_mapping_count,
            arch::x86_64::activation::CriticalMappingRole::ActivePageTable,
            table_hhdm_address,
            4096,
            "active page-table frame HHDM dependency",
        );
    }

    // Include every page touched by descriptor tables and runtime-owned
    // objects. This is intentionally range-based rather than checking only
    // first/last bytes: a future larger IDT, GDT, TSS, or metadata object must
    // not leave an unmapped middle page.
    append_critical_range_or_halt(
        &mut critical_mapping_workspace,
        &mut critical_mapping_count,
        arch::x86_64::activation::CriticalMappingRole::InterruptDescriptorTable,
        idtr.base(),
        idtr.limit() as u64 + 1,
        "IDT dependency range",
    );
    append_critical_range_or_halt(
        &mut critical_mapping_workspace,
        &mut critical_mapping_count,
        arch::x86_64::activation::CriticalMappingRole::GlobalDescriptorTable,
        gdtr.base(),
        gdtr.limit() as u64 + 1,
        "GDT dependency range",
    );
    if let Some((tss_base, tss_length)) = task_state_segment_range {
        append_critical_range_or_halt(
            &mut critical_mapping_workspace,
            &mut critical_mapping_count,
            arch::x86_64::activation::CriticalMappingRole::TaskStateSegment,
            tss_base,
            tss_length as u64,
            "TSS dependency range",
        );
    }
    append_critical_range_or_halt(
        &mut critical_mapping_workspace,
        &mut critical_mapping_count,
        arch::x86_64::activation::CriticalMappingRole::KernelWritableData,
        snapshot_virtual_start,
        snapshot_byte_length,
        "boot snapshot dependency range",
    );
    append_critical_range_or_halt(
        &mut critical_mapping_workspace,
        &mut critical_mapping_count,
        arch::x86_64::activation::CriticalMappingRole::KernelStack,
        allocator_object_virtual_start,
        allocator_object_byte_length,
        "physical allocator object dependency range",
    );
    append_critical_range_or_halt(
        &mut critical_mapping_workspace,
        &mut critical_mapping_count,
        arch::x86_64::activation::CriticalMappingRole::KernelStack,
        free_storage_virtual_start,
        free_storage_byte_length,
        "allocator metadata workspace dependency range",
    );
    append_critical_range_or_halt(
        &mut critical_mapping_workspace,
        &mut critical_mapping_count,
        arch::x86_64::activation::CriticalMappingRole::KernelStack,
        restored_free_storage_virtual_start,
        restored_free_storage_byte_length,
        "restored allocator metadata workspace dependency range",
    );

    let critical_mappings = &critical_mapping_workspace[..critical_mapping_count];

    let hhdm_alias_policy_pages = match arch::x86_64::kernel_address_space::audit_hhdm_alias_policy(
        &page_table_inspector,
        boot_memory_regions,
        critical_mappings,
    ) {
        Ok(count) => count,
        Err(error) => {
            arch::x86_64::serial::write_str("[FAIL] HHDM physical-alias policy audit: ");
            arch::x86_64::serial::write_str(error.as_str());
            arch::x86_64::serial::write_str("\r\n");
            debugcon_write_str("[DEBUG] ZYROS_HHDM_ALIAS_POLICY_FAILED\r\n");
            arch::x86_64::halt_forever();
        }
    };
    arch::x86_64::serial::write_str(
        "[ OK ] HHDM does not create writable aliases of protected code/read-only pages\r\n",
    );
    arch::x86_64::serial::write_str("[HHDM-ALIASES] critical_pages_in_allocatable_ranges=");
    arch::x86_64::serial::write_dec_u64(hhdm_alias_policy_pages);
    arch::x86_64::serial::write_str("\r\n");
    debugcon_write_str("[DEBUG] ZYROS_HHDM_ALIAS_POLICY_PASSED\r\n");

    arch::x86_64::serial::write_str(
        "[ OK ] Complete linker-defined kernel image pages planned\r\n",
    );
    arch::x86_64::serial::write_str("[PAGING] kernel_image_pages=");
    arch::x86_64::serial::write_dec_u64(kernel_image_pages_planned);
    arch::x86_64::serial::write_str(" total_critical_pages=");
    arch::x86_64::serial::write_dec_u64(critical_mappings.len() as u64);
    arch::x86_64::serial::write_str("\r\n");
    debugcon_write_str("[DEBUG] ZYROS_COMPLETE_KERNEL_IMAGE_PLAN_PASSED\r\n");

    if critical_page_table.mapping_count() != 0 {
        arch::x86_64::serial::write_str("[FAIL] Critical mapping candidate was not empty.\r\n");
        debugcon_write_str("[DEBUG] ZYROS_CRITICAL_KERNEL_MAPPING_FAILED\r\n");
        arch::x86_64::halt_forever();
    }

    let mut undersized_critical_workspace: [u64; 0] = [];
    if unsafe {
        arch::x86_64::activation::populate_critical_mappings(
            &page_table_inspector,
            &mut critical_page_table,
            critical_mappings,
            &mut undersized_critical_workspace,
        )
    } != Err(arch::x86_64::activation::CriticalMappingBuildError::WorkspaceTooSmall)
        || critical_page_table.mapping_count() != 0
    {
        arch::x86_64::serial::write_str(
            "[FAIL] Critical mapping builder did not reject an undersized workspace cleanly.\r\n",
        );
        debugcon_write_str("[DEBUG] ZYROS_CRITICAL_KERNEL_MAPPING_FAILED\r\n");
        arch::x86_64::halt_forever();
    }
    arch::x86_64::serial::write_str(
        "[ OK ] Critical mapping builder rejected undersized workspace without writes\r\n",
    );
    debugcon_write_str("[DEBUG] ZYROS_CRITICAL_MAPPING_WORKSPACE_PASSED\r\n");

    // SAFETY: the single BSP owns this zero-initialized BSS workspace for
    // the complete detached-address-space construction transaction.
    let mut critical_page_workspace = unsafe {
        core::slice::from_raw_parts_mut(
            core::ptr::addr_of_mut!(ZYROS_CRITICAL_PAGE_WORKSPACE).cast::<u64>(),
            CRITICAL_MAPPING_CAPACITY,
        )
    };
    let critical_page_count = match unsafe {
        arch::x86_64::activation::populate_critical_mappings(
            &page_table_inspector,
            &mut critical_page_table,
            critical_mappings,
            critical_page_workspace.as_mut(),
        )
    } {
        Ok(count) => count,
        Err(error) => {
            arch::x86_64::serial::write_str("[FAIL] Critical kernel mapping construction: ");
            arch::x86_64::serial::write_str(error.as_str());
            arch::x86_64::serial::write_str("\r\n");
            debugcon_write_str("[DEBUG] ZYROS_CRITICAL_KERNEL_MAPPING_FAILED\r\n");
            arch::x86_64::halt_forever();
        }
    };

    if critical_page_count == 0
        || critical_page_count != critical_page_table.mapping_count()
        || critical_page_count > critical_page_workspace.len()
    {
        arch::x86_64::serial::write_str(
            "[FAIL] Critical kernel mapping count is inconsistent.\r\n",
        );
        debugcon_write_str("[DEBUG] ZYROS_CRITICAL_KERNEL_MAPPING_FAILED\r\n");
        arch::x86_64::halt_forever();
    }

    let direct_map_build_report = match unsafe {
        arch::x86_64::kernel_address_space::populate_allocatable_hhdm(
            &page_table_inspector,
            &mut critical_page_table,
            boot_memory_regions,
            hhdm_offset,
        )
    } {
        Ok(report) => report,
        Err(error) => {
            arch::x86_64::serial::write_str("[FAIL] Complete allocatable HHDM construction: ");
            arch::x86_64::serial::write_str(error.as_str());
            arch::x86_64::serial::write_str("\r\n");
            debugcon_write_str("[DEBUG] ZYROS_COMPLETE_KERNEL_ADDRESS_SPACE_FAILED\r\n");
            arch::x86_64::halt_forever();
        }
    };
    arch::x86_64::serial::write_str(
        "[ OK ] Complete allocatable HHDM ranges mapped into detached root\r\n",
    );
    arch::x86_64::serial::write_str("[HHDM-CANDIDATE] regions=");
    arch::x86_64::serial::write_dec_u64(direct_map_build_report.allocatable_regions());
    arch::x86_64::serial::write_str(" bytes=");
    arch::x86_64::serial::write_dec_u64(direct_map_build_report.bytes_mapped());
    arch::x86_64::serial::write_str(" 2m_mappings=");
    arch::x86_64::serial::write_dec_u64(direct_map_build_report.two_mib_mappings());
    arch::x86_64::serial::write_str(" 4k_mappings=");
    arch::x86_64::serial::write_dec_u64(direct_map_build_report.four_kib_mappings());
    arch::x86_64::serial::write_str(" reused_pages=");
    arch::x86_64::serial::write_dec_u64(direct_map_build_report.reused_pages());
    arch::x86_64::serial::write_str("\r\n");
    debugcon_write_str("[DEBUG] ZYROS_COMPLETE_HHDM_POPULATION_PASSED\r\n");

    if let Err(error) = arch::x86_64::kernel_address_space::verify_2m_mapping_lifecycle(
        &page_table_inspector,
        &mut critical_page_table,
        direct_map_build_report,
    ) {
        arch::x86_64::serial::write_str("[FAIL] Detached 2 MiB page mapping lifecycle: ");
        arch::x86_64::serial::write_str(error.as_str());
        arch::x86_64::serial::write_str("\r\n");
        debugcon_write_str("[DEBUG] ZYROS_2M_PAGE_LIFECYCLE_FAILED\r\n");
        arch::x86_64::halt_forever();
    }
    arch::x86_64::serial::write_str(
        "[ OK ] Detached 2 MiB page mapping unmap/remap lifecycle passed\r\n",
    );
    debugcon_write_str("[DEBUG] ZYROS_2M_PAGE_LIFECYCLE_PASSED\r\n");

    let buddy_hhdm_admission = match arch::x86_64::kernel_address_space::audit_buddy_hhdm_admission(
        &page_table_inspector,
        &mut critical_page_table,
        frame_allocator.memory_map(),
        Some(&reservation_registry),
        frame_size,
        18,
        memory::MemoryZoneClassPolicy::new(
            memory::BuddyZoneClass::new(1),
            memory::BuddyZoneClass::new(2),
        ),
        buddy_zone_summary,
        hhdm_offset,
    ) {
        Ok(report) => report,
        Err(error) => {
            arch::x86_64::serial::write_str("[FAIL] Buddy HHDM admission audit: ");
            arch::x86_64::serial::write_str(error.as_str());
            arch::x86_64::serial::write_str("\r\n");
            debugcon_write_str("[DEBUG] ZYROS_BUDDY_HHDM_ADMISSION_FAILED\r\n");
            arch::x86_64::halt_forever();
        }
    };
    let direct_map_audit_report = buddy_hhdm_admission.hhdm_audit();
    arch::x86_64::serial::write_str(
        "[ OK ] Complete allocatable HHDM coverage and RW/NX/supervisor permissions audited\r\n",
    );
    arch::x86_64::serial::write_str("[HHDM-AUDIT] regions=");
    arch::x86_64::serial::write_dec_u64(direct_map_audit_report.allocatable_regions());
    arch::x86_64::serial::write_str(" pages=");
    arch::x86_64::serial::write_dec_u64(direct_map_audit_report.pages_checked());
    arch::x86_64::serial::write_str(" bytes=");
    arch::x86_64::serial::write_dec_u64(direct_map_audit_report.bytes_checked());
    arch::x86_64::serial::write_str("\r\n");
    debugcon_write_str("[DEBUG] ZYROS_COMPLETE_HHDM_AUDIT_PASSED\r\n");
    arch::x86_64::serial::write_str(
        "[ OK ] Buddy zone inventory admitted by complete active/candidate HHDM audit\r\n",
    );
    arch::x86_64::serial::write_str("[BUDDY-HHDM] zones=");
    arch::x86_64::serial::write_dec_u64(buddy_hhdm_admission.zone_count() as u64);
    arch::x86_64::serial::write_str(" planned_frames=");
    arch::x86_64::serial::write_dec_u64(buddy_hhdm_admission.planned_frames());
    arch::x86_64::serial::write_str(" frame_size=");
    arch::x86_64::serial::write_dec_u64(buddy_hhdm_admission.frame_size_bytes());
    arch::x86_64::serial::write_str(" mapped_pages=");
    arch::x86_64::serial::write_dec_u64(direct_map_audit_report.pages_checked());
    arch::x86_64::serial::write_str("\r\n");
    debugcon_write_str("[DEBUG] ZYROS_BUDDY_HHDM_ADMISSION_PASSED\r\n");

    let candidate_table_audit =
        match arch::x86_64::kernel_address_space::audit_candidate_table_frames(
            &mut critical_page_table,
            hhdm_offset,
        ) {
            Ok(report) => report,
            Err(error) => {
                arch::x86_64::serial::write_str("[FAIL] Candidate page-table HHDM reachability: ");
                arch::x86_64::serial::write_str(error.as_str());
                arch::x86_64::serial::write_str("\r\n");
                debugcon_write_str("[DEBUG] ZYROS_CANDIDATE_TABLE_HHDM_AUDIT_FAILED\r\n");
                arch::x86_64::halt_forever();
            }
        };
    arch::x86_64::serial::write_str(
        "[ OK ] Candidate page-table workspace is reachable through candidate HHDM\r\n",
    );
    arch::x86_64::serial::write_str("[TABLE-HHDM] workspace_frames=");
    arch::x86_64::serial::write_dec_u64(candidate_table_audit.workspace_frames());
    arch::x86_64::serial::write_str(" active_frames=");
    arch::x86_64::serial::write_dec_u64(candidate_table_audit.active_frames());
    arch::x86_64::serial::write_str("\r\n");
    debugcon_write_str("[DEBUG] ZYROS_CANDIDATE_TABLE_HHDM_AUDIT_PASSED\r\n");

    let preflight_report = match arch::x86_64::activation::preflight(
        &cpu_paging_state,
        &page_table_inspector,
        &mut critical_page_table,
        critical_mappings,
    ) {
        Ok(report) => report,
        Err(error) => {
            arch::x86_64::serial::write_str(
                "[FAIL] Populated address-space activation preflight: ",
            );
            arch::x86_64::serial::write_str(error.as_str());
            arch::x86_64::serial::write_str("\r\n");
            debugcon_write_str("[DEBUG] ZYROS_CRITICAL_KERNEL_MAPPING_FAILED\r\n");
            arch::x86_64::halt_forever();
        }
    };

    if preflight_report.critical_mappings_verified() != critical_mappings.len() {
        arch::x86_64::serial::write_str(
            "[FAIL] Activation preflight did not verify every required page.\r\n",
        );
        debugcon_write_str("[DEBUG] ZYROS_CRITICAL_KERNEL_MAPPING_FAILED\r\n");
        arch::x86_64::halt_forever();
    }

    // Rehearse the proposed transition without executing MOV CR3. Capture all
    // architectural state again after the audits and prove that the rehearsal
    // itself left the current CPU and descriptor state unchanged.
    let rehearsal_cpu_after = unsafe { arch::x86_64::activation::PagingCpuState::capture() };
    let rehearsal_rsp_after = unsafe { arch::x86_64::activation::read_current_stack_pointer() };
    let idtr_after = unsafe { arch::x86_64::activation::read_current_idtr() };
    let gdtr_after = unsafe { arch::x86_64::activation::read_current_gdtr() };
    let cs_after = unsafe { arch::x86_64::activation::read_current_cs_selector() };
    let ss_after = unsafe { arch::x86_64::activation::read_current_ss_selector() };
    let tr_after = unsafe { arch::x86_64::activation::read_current_tr_selector() };
    let ldtr_after = unsafe { arch::x86_64::activation::read_current_ldtr_selector() };

    let stack_range = kernel_image_layout.bootstrap_stack();
    let stack_in_range = current_rsp_before_reclaim >= stack_range.start()
        && current_rsp_before_reclaim < stack_range.end()
        && rehearsal_rsp_after >= stack_range.start()
        && rehearsal_rsp_after < stack_range.end();
    const TRANSITION_STACK_HEADROOM: u64 = 2048;
    let stack_headroom = current_rsp_before_reclaim
        .checked_sub(stack_range.start())
        .map(|value| value >= TRANSITION_STACK_HEADROOM)
        .unwrap_or(false)
        && rehearsal_rsp_after
            .checked_sub(stack_range.start())
            .map(|value| value >= TRANSITION_STACK_HEADROOM)
            .unwrap_or(false);

    let transition_stack_mapped = candidate_range_matches_active(
        &page_table_inspector,
        &mut critical_page_table,
        stack_range.start(),
        stack_range.end() - stack_range.start(),
    ) && candidate_range_matches_active(
        &page_table_inspector,
        &mut critical_page_table,
        rehearsal_rsp_after.saturating_sub(TRANSITION_STACK_HEADROOM),
        TRANSITION_STACK_HEADROOM,
    );

    let idt_range_preserved = candidate_range_matches_active(
        &page_table_inspector,
        &mut critical_page_table,
        idtr.base(),
        idtr.limit() as u64 + 1,
    );
    let gdt_range_preserved = candidate_range_matches_active(
        &page_table_inspector,
        &mut critical_page_table,
        gdtr.base(),
        gdtr.limit() as u64 + 1,
    );
    let descriptor_tables_preserved = idtr_after == idtr
        && gdtr_after == gdtr
        && cs_after == cs_selector
        && ss_after == ss_selector
        && tr_after == tr_selector
        && idt_range_preserved
        && gdt_range_preserved;

    let code_segment_audit = unsafe {
        arch::x86_64::activation::audit_kernel_code_segment_descriptor(
            &page_table_inspector,
            gdtr,
            cs_selector,
        )
    };
    let kernel_code_descriptor_valid = code_segment_audit.is_ok();
    if let Err(error) = code_segment_audit {
        arch::x86_64::serial::write_str("[READINESS] GDT code descriptor audit: ");
        arch::x86_64::serial::write_str(error.as_str());
        arch::x86_64::serial::write_str("\r\n");
    }

    let exception_path_report = match arch::x86_64::exceptions::audit_candidate_exception_path(
        &mut critical_page_table,
        idtr.base(),
        idtr.limit(),
        cs_selector,
        kernel_image_layout.segments()[0].start(),
        kernel_image_layout.segments()[0].end(),
    ) {
        Ok(report) => Some(report),
        Err(error) => {
            arch::x86_64::serial::write_str("[READINESS] exception path audit: ");
            arch::x86_64::serial::write_str(error.as_str());
            arch::x86_64::serial::write_str("\r\n");
            None
        }
    };
    let exception_path_complete = exception_path_report.is_some();
    let exception_gate_count = exception_path_report
        .map(|report| report.gate_count())
        .unwrap_or(0);
    let exception_handler_pages = exception_path_report
        .map(|report| report.distinct_handler_pages())
        .unwrap_or(0);
    let ist_gate_count = exception_path_report
        .map(|report| report.ist_gate_count())
        .unwrap_or(u64::MAX);

    let expected_ist_gate_count = if cfg!(feature = "qemu-ist-test") {
        2
    } else {
        1
    };
    let tss_ist_policy_supported = limine_base_revision >= MINIMUM_LIMINE_BASE_REVISION
        && task_state_segment_range.is_some()
        && ist_gate_count == expected_ist_gate_count
        && arch::x86_64::descriptor_tables::active_contract_valid();
    let ldt_inactive = ldtr_selector == 0 && ldtr_after == 0;

    let hhdm_complete = direct_map_audit_report.pages_checked() > 0
        && direct_map_audit_report
            .pages_checked()
            .checked_mul(arch::x86_64::BASE_PAGE_SIZE)
            == Some(direct_map_audit_report.bytes_checked());
    let candidate_table_frames_reachable = candidate_table_audit.workspace_frames()
        == critical_page_table.table_frame_capacity() as u64
        && candidate_table_audit.active_frames() == critical_page_table.used_table_frames() as u64;

    let candidate_root_physical = critical_page_table.root_physical_address();
    let active_root_physical = cpu_paging_state.active_root_physical_address();
    let candidate_root_reachable = candidate_hhdm_frame_is_safe(
        &mut critical_page_table,
        hhdm_offset,
        candidate_root_physical,
    );
    let mut active_page_table_hhdm_reachable = true;
    for record in active_page_table_records {
        if !candidate_hhdm_frame_is_safe(
            &mut critical_page_table,
            hhdm_offset,
            record.physical_address(),
        ) {
            active_page_table_hhdm_reachable = false;
            break;
        }
    }
    let rollback_root_reachable = active_page_table_hhdm_reachable
        && candidate_hhdm_frame_is_safe(
            &mut critical_page_table,
            hhdm_offset,
            active_root_physical,
        );

    let has_role = |role: arch::x86_64::activation::CriticalMappingRole| {
        critical_mappings
            .iter()
            .any(|mapping| mapping.role() == role)
    };
    let allocator_dependencies_preserved =
        has_role(arch::x86_64::activation::CriticalMappingRole::KernelWritableData)
            && has_role(arch::x86_64::activation::CriticalMappingRole::KernelStack)
            && preflight_report.critical_mappings_verified() == critical_mappings.len();

    // No AP startup, scheduler, or cross-CPU TLB protocol exists in this
    // milestone. The current QEMU boot is therefore a single-BSP environment.
    let evidence = arch::x86_64::activation_readiness::ActivationReadinessEvidence {
        cpu_state_unchanged: rehearsal_cpu_after == cpu_paging_state,
        interrupts_disabled: !arch::x86_64::activation::interrupts_enabled(),
        stack_in_bootstrap_range: stack_in_range,
        stack_headroom_sufficient: stack_headroom,
        transition_stack_mapped,
        descriptor_tables_preserved,
        kernel_code_descriptor_valid,
        exception_path_complete,
        tss_ist_policy_supported,
        ldt_inactive,
        allocatable_hhdm_complete: hhdm_complete,
        candidate_table_frames_reachable,
        candidate_root_reachable,
        rollback_root_reachable,
        allocator_dependencies_preserved,
        single_processor: true,
        // Deliberately false in the read-only boot path. The dedicated QEMU
        // transition test exercises the rollback path after this report.
        rollback_mechanism_verified: false,
    };
    let readiness_context = arch::x86_64::activation_readiness::ActivationReadinessContext {
        active_root: active_root_physical,
        candidate_root: candidate_root_physical,
        raw_cr3: cpu_paging_state.raw_cr3(),
        physical_address_bits: cpu_paging_state.physical_address_bits(),
        active_paging_levels: cpu_paging_state.paging_levels(),
        candidate_paging_levels: critical_page_table.levels(),
        pcid_enabled: cpu_paging_state.pcid_enabled(),
        pcid_supported: arch::x86_64::activation::pcid_supported(),
        invpcid_supported: arch::x86_64::activation::invpcid_supported(),
        global_pages_enabled: cpu_paging_state.global_pages_enabled(),
    };
    let readiness_report =
        arch::x86_64::activation_readiness::evaluate(readiness_context, evidence);

    arch::x86_64::serial::write_str("[READINESS] exception_gates=");
    arch::x86_64::serial::write_dec_u64(exception_gate_count);
    arch::x86_64::serial::write_str(" handler_pages=");
    arch::x86_64::serial::write_dec_u64(exception_handler_pages);
    arch::x86_64::serial::write_str(" ist_gates=");
    arch::x86_64::serial::write_dec_u64(ist_gate_count);
    arch::x86_64::serial::write_str(" stack_rsp=");
    arch::x86_64::serial::write_hex_u64(rehearsal_rsp_after);
    arch::x86_64::serial::write_str(" stack_headroom=");
    arch::x86_64::serial::write_dec_u64(rehearsal_rsp_after.saturating_sub(stack_range.start()));
    arch::x86_64::serial::write_str("\r\n");

    arch::x86_64::serial::write_str("[READINESS-CHECKS] cpu_stable=");
    arch::x86_64::serial::write_dec_u64(evidence.cpu_state_unchanged as u64);
    arch::x86_64::serial::write_str(" interrupts_disabled=");
    arch::x86_64::serial::write_dec_u64(evidence.interrupts_disabled as u64);
    arch::x86_64::serial::write_str(" stack_in_range=");
    arch::x86_64::serial::write_dec_u64(evidence.stack_in_bootstrap_range as u64);
    arch::x86_64::serial::write_str(" stack_headroom=");
    arch::x86_64::serial::write_dec_u64(evidence.stack_headroom_sufficient as u64);
    arch::x86_64::serial::write_str(" stack_mapped=");
    arch::x86_64::serial::write_dec_u64(evidence.transition_stack_mapped as u64);
    arch::x86_64::serial::write_str(" descriptors=");
    arch::x86_64::serial::write_dec_u64(evidence.descriptor_tables_preserved as u64);
    arch::x86_64::serial::write_str(" code_segment=");
    arch::x86_64::serial::write_dec_u64(evidence.kernel_code_descriptor_valid as u64);
    arch::x86_64::serial::write_str(" exception_path=");
    arch::x86_64::serial::write_dec_u64(evidence.exception_path_complete as u64);
    arch::x86_64::serial::write_str(" tss_ist=");
    arch::x86_64::serial::write_dec_u64(evidence.tss_ist_policy_supported as u64);
    arch::x86_64::serial::write_str(" ldt_inactive=");
    arch::x86_64::serial::write_dec_u64(evidence.ldt_inactive as u64);
    arch::x86_64::serial::write_str(" hhdm=");
    arch::x86_64::serial::write_dec_u64(evidence.allocatable_hhdm_complete as u64);
    arch::x86_64::serial::write_str(" candidate_tables=");
    arch::x86_64::serial::write_dec_u64(evidence.candidate_table_frames_reachable as u64);
    arch::x86_64::serial::write_str(" candidate_root=");
    arch::x86_64::serial::write_dec_u64(evidence.candidate_root_reachable as u64);
    arch::x86_64::serial::write_str(" rollback_root=");
    arch::x86_64::serial::write_dec_u64(evidence.rollback_root_reachable as u64);
    arch::x86_64::serial::write_str(" allocator=");
    arch::x86_64::serial::write_dec_u64(evidence.allocator_dependencies_preserved as u64);
    arch::x86_64::serial::write_str(" single_bsp=");
    arch::x86_64::serial::write_dec_u64(evidence.single_processor as u64);
    arch::x86_64::serial::write_str("\r\n");

    arch::x86_64::serial::write_str("[ACTIVATION-READINESS] decision=");
    match readiness_report.decision() {
        arch::x86_64::activation_readiness::ActivationDecision::Go => {
            arch::x86_64::serial::write_str("GO");
        }
        arch::x86_64::activation_readiness::ActivationDecision::NoGo => {
            arch::x86_64::serial::write_str("NO-GO");
        }
    }
    arch::x86_64::serial::write_str(" blockers=");
    arch::x86_64::serial::write_dec_u64(readiness_report.blocker_count() as u64);
    arch::x86_64::serial::write_str(" passed_checks=");
    arch::x86_64::serial::write_dec_u64(readiness_report.passed_checks() as u64);
    arch::x86_64::serial::write_str(" active_root=");
    arch::x86_64::serial::write_hex_u64(readiness_report.active_root());
    arch::x86_64::serial::write_str(" candidate_root=");
    arch::x86_64::serial::write_hex_u64(readiness_report.candidate_root());
    arch::x86_64::serial::write_str(" candidate_cr3_proposal=");
    arch::x86_64::serial::write_hex_u64(readiness_report.candidate_cr3_value());
    arch::x86_64::serial::write_str(" paging_levels=");
    arch::x86_64::serial::write_dec_u64(readiness_report.paging_levels() as u64);
    arch::x86_64::serial::write_str(" pcid_enabled=");
    arch::x86_64::serial::write_dec_u64(readiness_report.pcid_enabled() as u64);
    arch::x86_64::serial::write_str(" pcid=");
    arch::x86_64::serial::write_dec_u64(readiness_report.pcid_value() as u64);
    arch::x86_64::serial::write_str(" invpcid_supported=");
    arch::x86_64::serial::write_dec_u64(readiness_report.invpcid_supported() as u64);
    arch::x86_64::serial::write_str(" pge=");
    arch::x86_64::serial::write_dec_u64(readiness_report.global_pages_enabled() as u64);
    arch::x86_64::serial::write_str(" rollback_mechanism_verified=");
    arch::x86_64::serial::write_dec_u64(readiness_report.rollback_mechanism_verified() as u64);
    arch::x86_64::serial::write_str("\r\n");

    for blocker in arch::x86_64::activation_readiness::ActivationBlocker::ALL {
        if readiness_report.has_blocker(blocker) {
            arch::x86_64::serial::write_str("[BLOCKER] ");
            arch::x86_64::serial::write_str(blocker.as_str());
            arch::x86_64::serial::write_str("\r\n");
        }
    }

    let expected_no_go = readiness_report.decision()
        == arch::x86_64::activation_readiness::ActivationDecision::NoGo
        && readiness_report.blocker_count() == 1
        && readiness_report.has_blocker(
            arch::x86_64::activation_readiness::ActivationBlocker::RollbackMechanismNotVerified,
        );
    if !expected_no_go {
        arch::x86_64::serial::write_str(
            "[FAIL] Activation readiness has unexpected blockers or an invalid decision.\r\n",
        );
        debugcon_write_str("[DEBUG] ZYROS_ACTIVATION_READINESS_FAILED\r\n");
        arch::x86_64::halt_forever();
    }

    arch::x86_64::serial::write_str(
        "[ OK ] Read-only activation rehearsal passed; CR3 and CPU paging state unchanged\r\n",
    );
    arch::x86_64::serial::write_str("[TLB-PLAN] non_global=");
    if readiness_report.pcid_enabled() {
        arch::x86_64::serial::write_str("CR3-reload-preserve-PCID-no-flush-clear");
    } else {
        arch::x86_64::serial::write_str("CR3-reload-flush-non-global");
    }
    arch::x86_64::serial::write_str(" global=");
    match readiness_report.global_flush_strategy() {
        arch::x86_64::activation_readiness::GlobalFlushStrategy::NotRequired => {
            arch::x86_64::serial::write_str("not-required");
        }
        arch::x86_64::activation_readiness::GlobalFlushStrategy::InvpcidAllContexts => {
            arch::x86_64::serial::write_str("INVPCID-type-2-all-contexts-including-globals");
        }
        arch::x86_64::activation_readiness::GlobalFlushStrategy::TogglePge => {
            arch::x86_64::serial::write_str("clear-PGE-flush-global-reload-CR3-restore-PGE");
        }
    }
    arch::x86_64::serial::write_str(" invpcid_available=");
    arch::x86_64::serial::write_dec_u64(readiness_report.invpcid_supported() as u64);
    arch::x86_64::serial::write_str("\r\n");
    arch::x86_64::serial::write_str("[NO-GO] Normal boot keeps address-space activation disabled; the rollback probe is test-only and does not prove production switching safety.\r\n");
    debugcon_write_str("[DEBUG] ZYROS_ACTIVATION_REHEARSAL_PASSED\r\n");
    debugcon_write_str("[DEBUG] ZYROS_ACTIVATION_READINESS_NO_GO_EXPECTED\r\n");

    arch::x86_64::serial::write_str("[CPU] CR0=");
    arch::x86_64::serial::write_hex_u64(cpu_paging_state.raw_cr0());
    arch::x86_64::serial::write_str(" CR3=");
    arch::x86_64::serial::write_hex_u64(cpu_paging_state.raw_cr3());
    arch::x86_64::serial::write_str(" CR4=");
    arch::x86_64::serial::write_hex_u64(cpu_paging_state.raw_cr4());
    arch::x86_64::serial::write_str(" EFER=");
    arch::x86_64::serial::write_hex_u64(cpu_paging_state.raw_efer());
    arch::x86_64::serial::write_str("\r\n[CPU] paging_levels=");
    arch::x86_64::serial::write_dec_u64(cpu_paging_state.paging_levels() as u64);
    arch::x86_64::serial::write_str(" physical_bits=");
    arch::x86_64::serial::write_dec_u64(cpu_paging_state.physical_address_bits() as u64);
    arch::x86_64::serial::write_str(" active_root=");
    arch::x86_64::serial::write_hex_u64(cpu_paging_state.active_root_physical_address());
    arch::x86_64::serial::write_str(" PCID=");
    arch::x86_64::serial::write_dec_u64(cpu_paging_state.pcid_enabled() as u64);
    arch::x86_64::serial::write_str(" PGE=");
    arch::x86_64::serial::write_dec_u64(cpu_paging_state.global_pages_enabled() as u64);
    arch::x86_64::serial::write_str(" SMEP=");
    arch::x86_64::serial::write_dec_u64(cpu_paging_state.smep_enabled() as u64);
    arch::x86_64::serial::write_str(" SMAP=");
    arch::x86_64::serial::write_dec_u64(cpu_paging_state.smap_enabled() as u64);
    arch::x86_64::serial::write_str("\r\n");

    arch::x86_64::serial::write_str(
        "[ OK ] Complete independent kernel address-space dependency audit passed\r\n",
    );
    arch::x86_64::serial::write_str("[PAGING] critical_pages_mapped=");
    arch::x86_64::serial::write_dec_u64(critical_page_count as u64);
    arch::x86_64::serial::write_str(" critical_mappings_verified=");
    arch::x86_64::serial::write_dec_u64(preflight_report.critical_mappings_verified() as u64);
    arch::x86_64::serial::write_str("\r\n");
    debugcon_write_str("[DEBUG] ZYROS_COMPLETE_KERNEL_IMAGE_MAPPING_PASSED\r\n");
    debugcon_write_str("[DEBUG] ZYROS_COMPLETE_KERNEL_ADDRESS_SPACE_PASSED\r\n");

    arch::x86_64::serial::write_str("[PAGING] detached_root=");
    arch::x86_64::serial::write_hex_u64(critical_page_table.root_physical_address());
    arch::x86_64::serial::write_str(" levels=");
    arch::x86_64::serial::write_dec_u64(critical_page_table.levels() as u64);
    arch::x86_64::serial::write_str(" physical_bits=");
    arch::x86_64::serial::write_dec_u64(critical_page_table.physical_address_bits() as u64);
    arch::x86_64::serial::write_str(" mappings=");
    arch::x86_64::serial::write_dec_u64(critical_page_table.mapping_count() as u64);
    arch::x86_64::serial::write_str(" table_frames_used=");
    arch::x86_64::serial::write_dec_u64(critical_page_table.used_table_frames() as u64);
    arch::x86_64::serial::write_str(" table_frames_capacity=");
    arch::x86_64::serial::write_dec_u64(critical_page_table.table_frame_capacity() as u64);
    arch::x86_64::serial::write_str(" table_frames_available=");
    arch::x86_64::serial::write_dec_u64(critical_page_table.available_table_frames() as u64);
    arch::x86_64::serial::write_str("\r\n");

    arch::x86_64::serial::write_str(
        "[ OK ] Native detached x86-64 multi-mapping page-table test passed\r\n",
    );
    debugcon_write_str("[DEBUG] ZYROS_MULTI_MAPPING_TEST_PASSED\r\n");
    debugcon_write_str("[DEBUG] ZYROS_NATIVE_PAGING_TEST_PASSED\r\n");

    // Exercise the complete detached page-table frame ownership lifecycle:
    // allocate the root and branch workspace, construct a real hierarchy,
    // remove its only mapping, prove the root is empty, return every table
    // token to the PMM, then allocate the same frames again.
    {
        const TABLE_FRAME_WORKSPACE_CAPACITY: usize = 5;
        let table_frame_count = page_table_levels as usize;
        let mut table_frame_slots: [Option<memory::PhysicalFrame<'_>>;
            TABLE_FRAME_WORKSPACE_CAPACITY] = core::array::from_fn(|_| None);
        let mut original_table_frame_addresses = [0u64; TABLE_FRAME_WORKSPACE_CAPACITY];

        for index in 0..table_frame_count {
            let frame = allocate_frame_or_halt(
                &mut frame_allocator,
                "Owned page-table lifecycle frame allocation",
                "[DEBUG] ZYROS_OWNED_PAGE_TABLE_FRAME_RECLAIM_FAILED\r\n",
            );
            original_table_frame_addresses[index] = frame.start_address();
            table_frame_slots[index] = Some(frame);
        }

        let mut table_frame_activity = [false; TABLE_FRAME_WORKSPACE_CAPACITY];
        let backing_frame = allocate_frame_or_halt(
            &mut frame_allocator,
            "Owned page-table lifecycle backing-frame allocation",
            "[DEBUG] ZYROS_OWNED_PAGE_TABLE_FRAME_RECLAIM_FAILED\r\n",
        );
        let page_size = match memory::PageSize::new(4096) {
            Ok(value) => value,
            Err(_) => {
                arch::x86_64::serial::write_str(
                    "[FAIL] Owned page-table lifecycle page size is invalid.\r\n",
                );
                debugcon_write_str("[DEBUG] ZYROS_OWNED_PAGE_TABLE_FRAME_RECLAIM_FAILED\r\n");
                arch::x86_64::halt_forever();
            }
        };
        let page_permissions = match memory::PagePermissions::new(true, true, false) {
            Ok(value) => value,
            Err(_) => {
                arch::x86_64::serial::write_str(
                    "[FAIL] Owned page-table lifecycle permissions are invalid.\r\n",
                );
                debugcon_write_str("[DEBUG] ZYROS_OWNED_PAGE_TABLE_FRAME_RECLAIM_FAILED\r\n");
                arch::x86_64::halt_forever();
            }
        };
        let table_test_virtual = memory::VirtualAddress::new(0xffff_9000_0000_0000);
        let table_test_mapping = match memory::PageMapping::new(
            table_test_virtual,
            memory::PhysicalAddress::new(backing_frame.start_address()),
            page_size,
            page_permissions,
        ) {
            Ok(value) => value,
            Err(_) => {
                arch::x86_64::serial::write_str(
                    "[FAIL] Owned page-table lifecycle mapping descriptor is invalid.\r\n",
                );
                debugcon_write_str("[DEBUG] ZYROS_OWNED_PAGE_TABLE_FRAME_RECLAIM_FAILED\r\n");
                arch::x86_64::halt_forever();
            }
        };

        let mut ownership_test_table = match unsafe {
            arch::x86_64::paging_build::DetachedPageTable::new(
                &direct_map,
                &mut table_frame_slots[..table_frame_count],
                &mut table_frame_activity[..table_frame_count],
                page_table_levels,
                page_table_inspector.physical_address_bits(),
            )
        } {
            Ok(table) => table,
            Err(error) => {
                arch::x86_64::serial::write_str(
                    "[FAIL] Owned page-table lifecycle initialization: ",
                );
                arch::x86_64::serial::write_str(error.as_str());
                arch::x86_64::serial::write_str("\r\n");
                debugcon_write_str("[DEBUG] ZYROS_OWNED_PAGE_TABLE_FRAME_RECLAIM_FAILED\r\n");
                arch::x86_64::halt_forever();
            }
        };

        if ownership_test_table
            .map_4k(table_test_mapping, &backing_frame)
            .is_err()
            || !matches!(
                ownership_test_table.unmap_4k(table_test_virtual),
                Ok(Some(_))
            )
            || ownership_test_table.mapping_count() != 0
            || ownership_test_table.guard_count() != 0
            || ownership_test_table.used_table_frames() != 1
        {
            arch::x86_64::serial::write_str(
                "[FAIL] Owned page-table lifecycle did not return to an empty root.\r\n",
            );
            debugcon_write_str("[DEBUG] ZYROS_OWNED_PAGE_TABLE_FRAME_RECLAIM_FAILED\r\n");
            arch::x86_64::halt_forever();
        }

        let mut reclaimed_table_frames =
            match unsafe { ownership_test_table.into_reclaimable_frames(&mut frame_allocator) } {
                Ok(frames) => frames,
                Err((error, _table)) => {
                    arch::x86_64::serial::write_str(
                        "[FAIL] Owned page-table frame reclamation preflight: ",
                    );
                    arch::x86_64::serial::write_str(error.as_str());
                    arch::x86_64::serial::write_str("\r\n");
                    debugcon_write_str("[DEBUG] ZYROS_OWNED_PAGE_TABLE_FRAME_RECLAIM_FAILED\r\n");
                    arch::x86_64::halt_forever();
                }
            };

        let released_table_frames = match reclaimed_table_frames.release_all() {
            Ok(count) => count,
            Err(error) => {
                arch::x86_64::serial::write_str(
                    "[FAIL] Returning owned page-table frames to PMM: ",
                );
                arch::x86_64::serial::write_str(error.as_str());
                arch::x86_64::serial::write_str("\r\n");
                debugcon_write_str("[DEBUG] ZYROS_OWNED_PAGE_TABLE_FRAME_RECLAIM_FAILED\r\n");
                arch::x86_64::halt_forever();
            }
        };
        if released_table_frames != table_frame_count
            || reclaimed_table_frames.remaining_frames() != 0
        {
            arch::x86_64::serial::write_str(
                "[FAIL] Owned page-table frame release count is inconsistent.\r\n",
            );
            debugcon_write_str("[DEBUG] ZYROS_OWNED_PAGE_TABLE_FRAME_RECLAIM_FAILED\r\n");
            arch::x86_64::halt_forever();
        }
        drop(reclaimed_table_frames);

        if table_frame_slots[..table_frame_count]
            .iter()
            .any(Option::is_some)
        {
            arch::x86_64::serial::write_str(
                "[FAIL] Released page-table workspace still contains ownership tokens.\r\n",
            );
            debugcon_write_str("[DEBUG] ZYROS_OWNED_PAGE_TABLE_FRAME_RECLAIM_FAILED\r\n");
            arch::x86_64::halt_forever();
        }

        let mut reused_table_frames: [Option<memory::PhysicalFrame<'_>>;
            TABLE_FRAME_WORKSPACE_CAPACITY] = core::array::from_fn(|_| None);
        for index in 0..table_frame_count {
            let frame = allocate_frame_or_halt(
                &mut frame_allocator,
                "Reused page-table lifecycle frame allocation",
                "[DEBUG] ZYROS_OWNED_PAGE_TABLE_FRAME_RECLAIM_FAILED\r\n",
            );
            if !original_table_frame_addresses[..table_frame_count].contains(&frame.start_address())
                || reused_table_frames[..index]
                    .iter()
                    .filter_map(|slot| slot.as_ref())
                    .any(|previous| previous.start_address() == frame.start_address())
            {
                arch::x86_64::serial::write_str(
                    "[FAIL] PMM did not uniquely reuse the reclaimed page-table frames.\r\n",
                );
                debugcon_write_str("[DEBUG] ZYROS_OWNED_PAGE_TABLE_FRAME_RECLAIM_FAILED\r\n");
                arch::x86_64::halt_forever();
            }
            reused_table_frames[index] = Some(frame);
        }

        for slot in reused_table_frames[..table_frame_count].iter_mut() {
            let Some(frame) = slot.take() else {
                arch::x86_64::serial::write_str(
                    "[FAIL] Reused page-table frame token disappeared.\r\n",
                );
                debugcon_write_str("[DEBUG] ZYROS_OWNED_PAGE_TABLE_FRAME_RECLAIM_FAILED\r\n");
                arch::x86_64::halt_forever();
            };
            if let Err(error) = frame_allocator.free_frame(frame) {
                arch::x86_64::serial::write_str("[FAIL] Returning reused page-table frame: ");
                arch::x86_64::serial::write_str(error.reason().as_str());
                arch::x86_64::serial::write_str("\r\n");
                debugcon_write_str("[DEBUG] ZYROS_OWNED_PAGE_TABLE_FRAME_RECLAIM_FAILED\r\n");
                arch::x86_64::halt_forever();
            }
        }

        if let Err(error) = frame_allocator.free_frame(backing_frame) {
            arch::x86_64::serial::write_str(
                "[FAIL] Returning page-table lifecycle backing frame: ",
            );
            arch::x86_64::serial::write_str(error.reason().as_str());
            arch::x86_64::serial::write_str("\r\n");
            debugcon_write_str("[DEBUG] ZYROS_OWNED_PAGE_TABLE_FRAME_RECLAIM_FAILED\r\n");
            arch::x86_64::halt_forever();
        }

        arch::x86_64::serial::write_str("[ OK ] Detached page-table frame ownership, reclamation, and PMM reuse test passed\r\n");
        debugcon_write_str("[DEBUG] ZYROS_OWNED_PAGE_TABLE_FRAME_RECLAIM_PASSED\r\n");
    }

    // Exercise the end-to-end registered address-space destruction transaction.
    {
        const DESTROY_TABLE_FRAME_CAPACITY: usize = 5;
        let allocated_frames_before = frame_allocator.allocated_frames();
        let table_frame_count = page_table_levels as usize;
        if table_frame_count == 0 || table_frame_count > DESTROY_TABLE_FRAME_CAPACITY {
            arch::x86_64::serial::write_str(
                "[FAIL] Registered destruction table-frame capacity is invalid.\r\n",
            );
            debugcon_write_str("[DEBUG] ZYROS_REGISTERED_ADDRESS_SPACE_DESTROY_FAILED\r\n");
            arch::x86_64::halt_forever();
        }

        let mut table_frame_slots: [Option<memory::PhysicalFrame<'_>>;
            DESTROY_TABLE_FRAME_CAPACITY] = core::array::from_fn(|_| None);
        for slot in table_frame_slots[..table_frame_count].iter_mut() {
            *slot = Some(allocate_frame_or_halt(
                &mut frame_allocator,
                "Registered address-space destruction table-frame allocation",
                "[DEBUG] ZYROS_REGISTERED_ADDRESS_SPACE_DESTROY_FAILED\r\n",
            ));
        }
        let mut table_frame_activity = [false; DESTROY_TABLE_FRAME_CAPACITY];
        let mut registry_slots = [memory::AddressSpaceSlot::EMPTY; 1];
        let mut registry = memory::AddressSpaceRegistry::new(&mut registry_slots);
        let address_space_id = match registry.create() {
            Ok(id) => id,
            Err(_) => {
                arch::x86_64::serial::write_str(
                    "[FAIL] Registered destruction record creation failed.\r\n",
                );
                debugcon_write_str("[DEBUG] ZYROS_REGISTERED_ADDRESS_SPACE_DESTROY_FAILED\r\n");
                arch::x86_64::halt_forever();
            }
        };

        let page_table = match unsafe {
            arch::x86_64::paging_build::DetachedPageTable::new(
                &direct_map,
                &mut table_frame_slots[..table_frame_count],
                &mut table_frame_activity[..table_frame_count],
                page_table_levels,
                page_table_inspector.physical_address_bits(),
            )
        } {
            Ok(table) => table,
            Err(error) => {
                arch::x86_64::serial::write_str(
                    "[FAIL] Registered destruction page-table initialization: ",
                );
                arch::x86_64::serial::write_str(error.as_str());
                arch::x86_64::serial::write_str("\r\n");
                debugcon_write_str("[DEBUG] ZYROS_REGISTERED_ADDRESS_SPACE_DESTROY_FAILED\r\n");
                arch::x86_64::halt_forever();
            }
        };

        let mut registered_space = match arch::x86_64::address_space::RegisteredAddressSpace::attach(
            &mut registry,
            address_space_id,
            page_table,
        ) {
            Ok(space) => space,
            Err(error) => {
                arch::x86_64::serial::write_str("[FAIL] Registered destruction adapter attach: ");
                arch::x86_64::serial::write_str(error.as_str());
                arch::x86_64::serial::write_str("\r\n");
                debugcon_write_str("[DEBUG] ZYROS_REGISTERED_ADDRESS_SPACE_DESTROY_FAILED\r\n");
                arch::x86_64::halt_forever();
            }
        };

        let backing_frame = allocate_frame_or_halt(
            &mut frame_allocator,
            "Registered destruction backing-frame allocation",
            "[DEBUG] ZYROS_REGISTERED_ADDRESS_SPACE_DESTROY_FAILED\r\n",
        );
        let destroy_virtual = memory::VirtualAddress::new(0xffff_9100_0000_0000);
        let destroy_page_size = match memory::PageSize::new(4096) {
            Ok(size) => size,
            Err(_) => {
                arch::x86_64::serial::write_str(
                    "[FAIL] Registered destruction page size invalid.\r\n",
                );
                debugcon_write_str("[DEBUG] ZYROS_REGISTERED_ADDRESS_SPACE_DESTROY_FAILED\r\n");
                arch::x86_64::halt_forever();
            }
        };
        let destroy_permissions = match memory::PagePermissions::new(true, true, false) {
            Ok(permissions) => permissions,
            Err(_) => {
                arch::x86_64::serial::write_str(
                    "[FAIL] Registered destruction permissions invalid.\r\n",
                );
                debugcon_write_str("[DEBUG] ZYROS_REGISTERED_ADDRESS_SPACE_DESTROY_FAILED\r\n");
                arch::x86_64::halt_forever();
            }
        };
        let destroy_mapping = match memory::PageMapping::new(
            destroy_virtual,
            memory::PhysicalAddress::new(backing_frame.start_address()),
            destroy_page_size,
            destroy_permissions,
        ) {
            Ok(mapping) => mapping,
            Err(_) => {
                arch::x86_64::serial::write_str(
                    "[FAIL] Registered destruction mapping descriptor invalid.\r\n",
                );
                debugcon_write_str("[DEBUG] ZYROS_REGISTERED_ADDRESS_SPACE_DESTROY_FAILED\r\n");
                arch::x86_64::halt_forever();
            }
        };

        if registered_space
            .map_4k(destroy_mapping, &backing_frame)
            .is_err()
            || registered_space.mark_ready().is_err()
        {
            arch::x86_64::serial::write_str("[FAIL] Registered destruction setup failed.\r\n");
            debugcon_write_str("[DEBUG] ZYROS_REGISTERED_ADDRESS_SPACE_DESTROY_FAILED\r\n");
            arch::x86_64::halt_forever();
        }

        if registered_space.retire()
            != Err(
                arch::x86_64::address_space::RegisteredAddressSpaceError::Registry(
                    memory::AddressSpaceError::MappingsRemain,
                ),
            )
            || registered_space.info().map(|info| info.state())
                != Ok(memory::AddressSpaceState::Ready)
            || registered_space.info().map(|info| info.mapping_count()) != Ok(1)
            || registered_space.unmap_4k(destroy_virtual).is_err()
        {
            arch::x86_64::serial::write_str(
                "[FAIL] Registered destruction did not safely reject a live mapping.\r\n",
            );
            debugcon_write_str("[DEBUG] ZYROS_REGISTERED_ADDRESS_SPACE_DESTROY_FAILED\r\n");
            arch::x86_64::halt_forever();
        }

        if let Err(error) = frame_allocator.free_frame(backing_frame) {
            arch::x86_64::serial::write_str(
                "[FAIL] Returning registered destruction backing frame: ",
            );
            arch::x86_64::serial::write_str(error.reason().as_str());
            arch::x86_64::serial::write_str("\r\n");
            let _returned_frame = error.into_frame();
            debugcon_write_str("[DEBUG] ZYROS_REGISTERED_ADDRESS_SPACE_DESTROY_FAILED\r\n");
            arch::x86_64::halt_forever();
        }

        let mut destruction =
            match unsafe { registered_space.begin_backend_destruction(&mut frame_allocator) } {
                Ok(destruction) => destruction,
                Err((error, _space)) => {
                    arch::x86_64::serial::write_str(
                        "[FAIL] Registered address-space destruction preflight: ",
                    );
                    arch::x86_64::serial::write_str(error.as_str());
                    arch::x86_64::serial::write_str("\r\n");
                    debugcon_write_str("[DEBUG] ZYROS_REGISTERED_ADDRESS_SPACE_DESTROY_FAILED\r\n");
                    arch::x86_64::halt_forever();
                }
            };

        let released_count = match destruction.release_all() {
            Ok(count) => count,
            Err(error) => {
                arch::x86_64::serial::write_str(
                    "[FAIL] Registered address-space resource release: ",
                );
                arch::x86_64::serial::write_str(error.as_str());
                arch::x86_64::serial::write_str("\r\n");
                debugcon_write_str("[DEBUG] ZYROS_REGISTERED_ADDRESS_SPACE_DESTROY_FAILED\r\n");
                arch::x86_64::halt_forever();
            }
        };
        if released_count != table_frame_count
            || destruction.remaining_frames() != 0
            || !destruction.is_destroyed()
            || destruction.id() != address_space_id
            || destruction.release_all() != Ok(0)
        {
            arch::x86_64::serial::write_str(
                "[FAIL] Registered address-space destruction audit failed.\r\n",
            );
            debugcon_write_str("[DEBUG] ZYROS_REGISTERED_ADDRESS_SPACE_DESTROY_FAILED\r\n");
            arch::x86_64::halt_forever();
        }
        drop(destruction);

        if registry.used() != 0
            || registry.info(address_space_id).err()
                != Some(memory::AddressSpaceError::UnknownAddressSpace)
            || table_frame_slots[..table_frame_count]
                .iter()
                .any(Option::is_some)
            || frame_allocator.allocated_frames() != allocated_frames_before
        {
            arch::x86_64::serial::write_str(
                "[FAIL] Registered address-space resources remained after destruction.\r\n",
            );
            debugcon_write_str("[DEBUG] ZYROS_REGISTERED_ADDRESS_SPACE_DESTROY_FAILED\r\n");
            arch::x86_64::halt_forever();
        }

        arch::x86_64::serial::write_str("[ OK ] Registered detached address-space destruction and resource audit test passed\r\n");
        debugcon_write_str("[DEBUG] ZYROS_REGISTERED_ADDRESS_SPACE_DESTROY_PASSED\r\n");
    }

    // Exercise the generic page-table builder with real, domain-claimed Buddy
    // frame tokens. The test uses a dedicated subrange of the KernelImage
    // reservation, so it cannot overlap the normal PMM's allocatable inventory.
    let buddy_page_table_report = match arch::x86_64::buddy_page_table::run(
        &page_table_inspector,
        &direct_map,
        &reservation_registry,
        page_table_levels,
        cpu_paging_state.physical_address_bits(),
    ) {
        Ok(report) => report,
        Err(error) => {
            arch::x86_64::serial::write_str("[FAIL] Buddy-backed detached page-table experiment: ");
            arch::x86_64::serial::write_str(error);
            arch::x86_64::serial::write_str("\r\n");
            debugcon_write_str("[DEBUG] ZYROS_BUDDY_PAGE_TABLE_EXPERIMENT_FAILED\r\n");
            arch::x86_64::halt_forever();
        }
    };
    arch::x86_64::serial::write_str(
        "[ OK ] Buddy-backed detached page-table allocation, map/unmap, and reclamation passed\r\n",
    );
    arch::x86_64::serial::write_str("[BUDDY-PGTABLE] zone_base=");
    arch::x86_64::serial::write_hex_u64(buddy_page_table_report.zone_base());
    arch::x86_64::serial::write_str(" zone_frames=");
    arch::x86_64::serial::write_dec_u64(buddy_page_table_report.zone_frames());
    arch::x86_64::serial::write_str(" table_frames=");
    arch::x86_64::serial::write_dec_u64(buddy_page_table_report.table_frames());
    arch::x86_64::serial::write_str(" backing_frame=");
    arch::x86_64::serial::write_hex_u64(buddy_page_table_report.backing_frame());
    arch::x86_64::serial::write_str(" mapped_va=");
    arch::x86_64::serial::write_hex_u64(buddy_page_table_report.mapping_virtual_address());
    arch::x86_64::serial::write_str(" released_table_frames=");
    arch::x86_64::serial::write_dec_u64(buddy_page_table_report.released_table_frames());
    arch::x86_64::serial::write_str(" final_free_frames=");
    arch::x86_64::serial::write_dec_u64(buddy_page_table_report.final_free_frames());
    arch::x86_64::serial::write_str("\r\n");
    arch::x86_64::serial::write_str("[BUDDY-HHDM-ACTIVE] pages=");
    arch::x86_64::serial::write_dec_u64(buddy_page_table_report.active_hhdm_pages_checked());
    arch::x86_64::serial::write_str(" writable=");
    arch::x86_64::serial::write_dec_u64(buddy_page_table_report.active_hhdm_writable_pages());
    arch::x86_64::serial::write_str(" user=");
    arch::x86_64::serial::write_dec_u64(
        buddy_page_table_report.active_hhdm_user_accessible_pages(),
    );
    arch::x86_64::serial::write_str(" executable=");
    arch::x86_64::serial::write_dec_u64(buddy_page_table_report.active_hhdm_executable_pages());
    arch::x86_64::serial::write_str(" wx=");
    arch::x86_64::serial::write_dec_u64(
        buddy_page_table_report.active_hhdm_writable_executable_pages(),
    );
    arch::x86_64::serial::write_str(" source=limine-inherited scope=reserved-test-zone phase=pre-transition remediation=committed\r\n");
    arch::x86_64::serial::write_str("[BUDDY-HHDM-RANGE] physical_base=");
    arch::x86_64::serial::write_hex_u64(buddy_page_table_report.active_hhdm_physical_base());
    arch::x86_64::serial::write_str(" virtual_base=");
    arch::x86_64::serial::write_hex_u64(buddy_page_table_report.active_hhdm_virtual_base());
    arch::x86_64::serial::write_str(" bytes=");
    arch::x86_64::serial::write_dec_u64(buddy_page_table_report.zone_frames() * 4096);
    arch::x86_64::serial::write_str(" pages=");
    arch::x86_64::serial::write_dec_u64(buddy_page_table_report.active_hhdm_pages_checked());
    arch::x86_64::serial::write_str(" leaf_entries=");
    arch::x86_64::serial::write_dec_u64(buddy_page_table_report.active_hhdm_leaf_entries());
    arch::x86_64::serial::write_str(" min_leaf_bytes=");
    arch::x86_64::serial::write_dec_u64(buddy_page_table_report.active_hhdm_minimum_leaf_bytes());
    arch::x86_64::serial::write_str(" max_leaf_bytes=");
    arch::x86_64::serial::write_dec_u64(buddy_page_table_report.active_hhdm_maximum_leaf_bytes());
    arch::x86_64::serial::write_str("\r\n");
    arch::x86_64::serial::write_str("[BUDDY-HHDM-NX-PREFLIGHT] pages=");
    arch::x86_64::serial::write_dec_u64(buddy_page_table_report.nx_preflight_pages());
    arch::x86_64::serial::write_str(" tlb_plans=");
    arch::x86_64::serial::write_dec_u64(buddy_page_table_report.nx_preflight_tlb_plans());
    arch::x86_64::serial::write_str(" nxe=");
    arch::x86_64::serial::write_dec_u64(buddy_page_table_report.nx_preflight_nxe_enabled() as u64);
    arch::x86_64::serial::write_str(" interrupts_disabled=");
    arch::x86_64::serial::write_dec_u64(
        buddy_page_table_report.nx_preflight_interrupts_disabled() as u64
    );
    arch::x86_64::serial::write_str(" status=passed\r\n");
    if buddy_page_table_report.nx_rollback_test_verified() {
        arch::x86_64::serial::write_str("[BUDDY-HHDM-NX-ROLLBACK-TEST] published_ptes=");
        arch::x86_64::serial::write_dec_u64(
            buddy_page_table_report.nx_rollback_test_published_ptes(),
        );
        arch::x86_64::serial::write_str(" injected_after_tlb_invalidations=");
        arch::x86_64::serial::write_dec_u64(
            buddy_page_table_report.nx_rollback_test_fault_after_invalidations(),
        );
        arch::x86_64::serial::write_str(" restored_ptes=");
        arch::x86_64::serial::write_dec_u64(
            buddy_page_table_report.nx_rollback_test_restored_ptes(),
        );
        arch::x86_64::serial::write_str(" rollback_tlb_invalidations=");
        arch::x86_64::serial::write_dec_u64(
            buddy_page_table_report.nx_rollback_test_tlb_invalidations(),
        );
        arch::x86_64::serial::write_str(" alias_audit_restored=1 status=verified\r\n");
        debugcon_write_str("[DEBUG] ZYROS_BUDDY_HHDM_NX_ROLLBACK_TEST_PASSED\r\n");
    }
    arch::x86_64::serial::write_str("[BUDDY-HHDM-NX-COMMIT] pages=");
    arch::x86_64::serial::write_dec_u64(buddy_page_table_report.nx_transition_pages_updated());
    arch::x86_64::serial::write_str(" ptes_updated=");
    arch::x86_64::serial::write_dec_u64(buddy_page_table_report.nx_transition_pages_updated());
    arch::x86_64::serial::write_str(" tlb_invalidations=");
    arch::x86_64::serial::write_dec_u64(buddy_page_table_report.nx_transition_tlb_invalidations());
    arch::x86_64::serial::write_str(" post_executable_aliases=");
    arch::x86_64::serial::write_dec_u64(buddy_page_table_report.post_alias_executable_entries());
    arch::x86_64::serial::write_str(" post_wx_aliases=");
    arch::x86_64::serial::write_dec_u64(
        buddy_page_table_report.post_alias_writable_executable_entries(),
    );
    arch::x86_64::serial::write_str(" rollback=not-needed status=committed\r\n");
    arch::x86_64::serial::write_str("[BUDDY-PHYSICAL-ALIASES] entries=");
    arch::x86_64::serial::write_dec_u64(buddy_page_table_report.physical_alias_entries());
    arch::x86_64::serial::write_str(" hhdm_pages=");
    arch::x86_64::serial::write_dec_u64(buddy_page_table_report.physical_alias_hhdm_pages());
    arch::x86_64::serial::write_str(" kernel_image_pages=");
    arch::x86_64::serial::write_dec_u64(
        buddy_page_table_report.physical_alias_kernel_image_pages(),
    );
    arch::x86_64::serial::write_str(" executable_entries=");
    arch::x86_64::serial::write_dec_u64(
        buddy_page_table_report.physical_alias_executable_entries(),
    );
    arch::x86_64::serial::write_str(" wx_entries_before=");
    arch::x86_64::serial::write_dec_u64(
        buddy_page_table_report.physical_alias_writable_executable_entries(),
    );
    arch::x86_64::serial::write_str(" writable_table_pages=");
    arch::x86_64::serial::write_dec_u64(
        buddy_page_table_report.physical_alias_writable_table_pages(),
    );
    arch::x86_64::serial::write_str(" mutation=committed\r\n");
    arch::x86_64::serial::write_str("[BUDDY-PHYSICAL-ALIASES-POST] entries=");
    arch::x86_64::serial::write_dec_u64(buddy_page_table_report.post_alias_entries());
    arch::x86_64::serial::write_str(" hhdm_pages=");
    arch::x86_64::serial::write_dec_u64(buddy_page_table_report.post_alias_hhdm_pages());
    arch::x86_64::serial::write_str(" kernel_image_pages=");
    arch::x86_64::serial::write_dec_u64(buddy_page_table_report.post_alias_kernel_image_pages());
    arch::x86_64::serial::write_str(" executable_entries=");
    arch::x86_64::serial::write_dec_u64(buddy_page_table_report.post_alias_executable_entries());
    arch::x86_64::serial::write_str(" wx_entries=");
    arch::x86_64::serial::write_dec_u64(
        buddy_page_table_report.post_alias_writable_executable_entries(),
    );
    arch::x86_64::serial::write_str(" writable_table_pages=");
    arch::x86_64::serial::write_dec_u64(buddy_page_table_report.post_alias_writable_table_pages());
    arch::x86_64::serial::write_str(" status=verified\r\n");
    debugcon_write_str("[DEBUG] ZYROS_BUDDY_ACTIVE_HHDM_PERMISSION_INVENTORY_REPORTED\r\n");
    debugcon_write_str("[DEBUG] ZYROS_BUDDY_HHDM_ALIAS_GEOMETRY_REPORTED\r\n");
    debugcon_write_str("[DEBUG] ZYROS_BUDDY_PHYSICAL_ALIAS_INVENTORY_PASSED\r\n");
    debugcon_write_str("[DEBUG] ZYROS_BUDDY_HHDM_NX_PREFLIGHT_PASSED\r\n");
    debugcon_write_str("[DEBUG] ZYROS_BUDDY_HHDM_NX_COMMIT_PASSED\r\n");
    debugcon_write_str("[DEBUG] ZYROS_BUDDY_PHYSICAL_ALIAS_POST_AUDIT_PASSED\r\n");
    debugcon_write_str("[DEBUG] ZYROS_BUDDY_PAGE_TABLE_EXPERIMENT_PASSED\r\n");

    // Capture candidate workspace geometry before its lifetime ends. In the
    // normal/IST/exception profiles the detached root has never been loaded
    // into CR3, so it can be destroyed and all 512 allocator tokens returned.
    // The CR3 rollback profile intentionally retains this root until the
    // controlled hardware transition, and therefore has a separate test-only
    // accounting expectation rather than pretending PMM is quiescent.
    let candidate_table_capacity = critical_page_table.table_frame_capacity();
    let candidate_table_used = critical_page_table.used_table_frames();
    let candidate_table_available = critical_page_table.available_table_frames();
    #[cfg(feature = "qemu-cr3-rollback-test")]
    let candidate_table_mapping_count = critical_page_table.mapping_count();
    let candidate_root_physical_address = critical_page_table.root_physical_address();

    #[cfg(not(feature = "qemu-cr3-rollback-test"))]
    {
        let current_paging_state = unsafe { arch::x86_64::activation::PagingCpuState::capture() };
        if (current_paging_state.raw_cr3() & !(1u64 << 63))
            != (cpu_paging_state.raw_cr3() & !(1u64 << 63))
            || current_paging_state.active_root_physical_address()
                != cpu_paging_state.active_root_physical_address()
            || current_paging_state.active_root_physical_address()
                == candidate_root_physical_address
        {
            arch::x86_64::serial::write_str(
                "[FAIL] Candidate page-table root is active; refusing to reclaim its frames.\r\n",
            );
            debugcon_write_str("[DEBUG] ZYROS_CRITICAL_TABLE_RECLAIM_FAILED\r\n");
            arch::x86_64::halt_forever();
        }

        let critical_table_allocated_before_release = frame_allocator.allocated_frames();
        drop(critical_page_table);

        // The detached root was never active in these profiles. Zero every
        // page-table page before returning its token, including inactive pool
        // slots, so stale hierarchy contents cannot leak into later users.
        let mut critical_table_frames_returned = 0usize;
        for slot in critical_table_frames.iter_mut() {
            let Some(mut frame) = slot.take() else {
                arch::x86_64::serial::write_str(
                    "[FAIL] Critical page-table frame token was missing during reclamation.\r\n",
                );
                debugcon_write_str("[DEBUG] ZYROS_CRITICAL_TABLE_RECLAIM_FAILED\r\n");
                arch::x86_64::halt_forever();
            };
            {
                let mut window = match unsafe { direct_map.view_frame(&mut frame) } {
                    Ok(window) => window,
                    Err(error) => {
                        arch::x86_64::serial::write_str(
                            "[FAIL] Zeroing detached critical page-table frame: ",
                        );
                        arch::x86_64::serial::write_str(error.as_str());
                        arch::x86_64::serial::write_str("\r\n");
                        *slot = Some(frame);
                        debugcon_write_str("[DEBUG] ZYROS_CRITICAL_TABLE_RECLAIM_FAILED\r\n");
                        arch::x86_64::halt_forever();
                    }
                };
                window.zero_fill();
            }
            if let Err(failure) = frame_allocator.free_frame(frame) {
                arch::x86_64::serial::write_str(
                    "[FAIL] Returning detached critical page-table frame: ",
                );
                arch::x86_64::serial::write_str(failure.reason().as_str());
                arch::x86_64::serial::write_str("\r\n");
                *slot = Some(failure.into_frame());
                debugcon_write_str("[DEBUG] ZYROS_CRITICAL_TABLE_RECLAIM_FAILED\r\n");
                arch::x86_64::halt_forever();
            }
            critical_table_frames_returned += 1;
        }
        critical_table_frame_active.fill(false);
        if critical_table_frames_returned != candidate_table_capacity
            || critical_table_frames.iter().any(Option::is_some)
            || critical_table_frame_active.iter().any(|active| *active)
            || frame_allocator.allocated_frames() + critical_table_frames_returned as u64
                != critical_table_allocated_before_release
        {
            arch::x86_64::serial::write_str(
                "[FAIL] Critical page-table frame reclamation accounting is inconsistent.\r\n",
            );
            debugcon_write_str("[DEBUG] ZYROS_CRITICAL_TABLE_RECLAIM_FAILED\r\n");
            arch::x86_64::halt_forever();
        }
        arch::x86_64::serial::write_str("[PMM-CRITICAL-TABLES-RECLAIMED] capacity=");
        arch::x86_64::serial::write_dec_u64(candidate_table_capacity as u64);
        arch::x86_64::serial::write_str(" used=");
        arch::x86_64::serial::write_dec_u64(candidate_table_used as u64);
        arch::x86_64::serial::write_str(" zeroed=");
        arch::x86_64::serial::write_dec_u64(critical_table_frames_returned as u64);
        arch::x86_64::serial::write_str(" returned=");
        arch::x86_64::serial::write_dec_u64(critical_table_frames_returned as u64);
        arch::x86_64::serial::write_str(" root_never_active=1\r\n");
        debugcon_write_str("[DEBUG] ZYROS_CRITICAL_TABLE_FRAMES_RECLAIMED\r\n");

        // Final PMM token-quiescence checkpoint. This proves allocator-token
        // quiescence only; mappings, aliases, DMA/device users, and CPU clients
        // remain separate unsafe handoff preconditions.
        let late_pmm_accounting = frame_allocator.accounting_snapshot();
        let late_consistent = late_pmm_accounting.is_consistent();
        let late_quiescent = late_pmm_accounting.is_quiescent();
        let late_allocated_frames = late_pmm_accounting.allocated_frames();
        let late_total_frames = late_pmm_accounting.total_frames();
        let late_expected_frames = handoff_summary.frame_count();
        let late_issued_frames = late_pmm_accounting.issued_frames();
        let late_reusable_frames = late_pmm_accounting.reusable_frames();
        let late_buddy_claims_clear = handoff_claim_words
            .iter()
            .all(|word| word.load(core::sync::atomic::Ordering::Acquire) == 0);
        let late_interrupts_disabled = !arch::x86_64::activation::interrupts_enabled();

        let late_failed_mask = (((!late_consistent) as u32) << 0)
            | (((!late_quiescent) as u32) << 1)
            | (((late_allocated_frames != 0) as u32) << 2)
            | (((late_total_frames != late_expected_frames) as u32) << 3)
            | (((!late_buddy_claims_clear) as u32) << 4)
            | (((!late_interrupts_disabled) as u32) << 5);

        arch::x86_64::serial::write_str("[PMM-LATE-CHECK] consistent=");
        arch::x86_64::serial::write_dec_u64(late_consistent as u64);
        arch::x86_64::serial::write_str(" quiescent=");
        arch::x86_64::serial::write_dec_u64(late_quiescent as u64);
        arch::x86_64::serial::write_str(" allocated=");
        arch::x86_64::serial::write_dec_u64(late_allocated_frames);
        arch::x86_64::serial::write_str(" total=");
        arch::x86_64::serial::write_dec_u64(late_total_frames);
        arch::x86_64::serial::write_str(" expected=");
        arch::x86_64::serial::write_dec_u64(late_expected_frames);
        arch::x86_64::serial::write_str(" issued=");
        arch::x86_64::serial::write_dec_u64(late_issued_frames);
        arch::x86_64::serial::write_str(" reusable=");
        arch::x86_64::serial::write_dec_u64(late_reusable_frames as u64);
        arch::x86_64::serial::write_str(" claims_clear=");
        arch::x86_64::serial::write_dec_u64(late_buddy_claims_clear as u64);
        arch::x86_64::serial::write_str(" interrupts_disabled=");
        arch::x86_64::serial::write_dec_u64(late_interrupts_disabled as u64);
        arch::x86_64::serial::write_str(" candidate_table_capacity=");
        arch::x86_64::serial::write_dec_u64(candidate_table_capacity as u64);
        arch::x86_64::serial::write_str(" candidate_table_used=");
        arch::x86_64::serial::write_dec_u64(candidate_table_used as u64);
        arch::x86_64::serial::write_str(" candidate_table_available=");
        arch::x86_64::serial::write_dec_u64(candidate_table_available as u64);
        arch::x86_64::serial::write_str(" failed_mask=");
        arch::x86_64::serial::write_dec_u64(late_failed_mask as u64);
        arch::x86_64::serial::write_str("\r\n");
        debugcon_write_str("[DEBUG] ZYROS_LATE_BOOT_PMM_QUIESCENCE_DIAGNOSTIC\r\n");

        if late_failed_mask != 0 {
            arch::x86_64::serial::write_str(
                "[FAIL] Late-boot PMM quiescence checkpoint failed; ownership handoff remains disabled.\r\n",
            );
            debugcon_write_str("[DEBUG] ZYROS_LATE_BOOT_PMM_QUIESCENCE_FAILED\r\n");
            arch::x86_64::halt_forever();
        }
        arch::x86_64::serial::write_str(
            "[PMM-LATE-QUIESCENCE] consistent=1 quiescent=1 allocated=0 frames=",
        );
        arch::x86_64::serial::write_dec_u64(late_total_frames);
        arch::x86_64::serial::write_str(" issued=");
        arch::x86_64::serial::write_dec_u64(late_issued_frames);
        arch::x86_64::serial::write_str(" reusable=");
        arch::x86_64::serial::write_dec_u64(late_reusable_frames as u64);
        arch::x86_64::serial::write_str(" claims_clear=1 interrupts_disabled=1\r\n");
        arch::x86_64::serial::write_str(
            "[ OK ] Final PMM token quiescence and Buddy claim cleanup verified after all PMM consumers\r\n",
        );
        debugcon_write_str("[DEBUG] ZYROS_LATE_BOOT_PMM_QUIESCENCE_PASSED\r\n");

        // Phase C1: consume the now-quiescent PMM and rebuild the exact
        // source-derived Buddy batch one final time. No PMM token, DMA client,
        // secondary CPU, or interrupt handler is allowed to race this boot-time
        // ownership boundary. The prepared manager performs every fallible
        // validation before commit; after commit the old PMM is never rebuilt.
        let final_handoff_domain = match unsafe { frame_allocator.into_handoff_domain() } {
            Ok(domain) => domain,
            Err(failure) => {
                arch::x86_64::serial::write_str("[FAIL] Final PMM-to-Buddy handoff: ");
                arch::x86_64::serial::write_str(failure.reason().as_str());
                arch::x86_64::serial::write_str("\r\n");
                debugcon_write_str("[DEBUG] ZYROS_BUDDY_OWNERSHIP_COMMIT_FAILED\r\n");
                arch::x86_64::halt_forever();
            }
        };
        if final_handoff_domain.accounting() != late_pmm_accounting
            || !final_handoff_domain.accounting().is_consistent()
            || !final_handoff_domain.accounting().is_quiescent()
            || final_handoff_domain.total_frames() != late_expected_frames
            || final_handoff_domain.frame_size().bytes() != frame_size.bytes()
            || final_handoff_domain.reservation_count() != handoff_reservation_count
        {
            arch::x86_64::serial::write_str(
                "[FAIL] Final handoff domain differs from the audited quiescent PMM inventory.\r\n",
            );
            debugcon_write_str("[DEBUG] ZYROS_BUDDY_OWNERSHIP_COMMIT_FAILED\r\n");
            arch::x86_64::halt_forever();
        }

        let final_summary =
            match final_handoff_domain.validate_zone_plans(18, handoff_classes, handoff_plans) {
                Ok(summary) => summary,
                Err(error) => {
                    arch::x86_64::serial::write_str("[FAIL] Final Buddy source-plan validation: ");
                    arch::x86_64::serial::write_str(error.as_str());
                    arch::x86_64::serial::write_str("\r\n");
                    debugcon_write_str("[DEBUG] ZYROS_BUDDY_OWNERSHIP_COMMIT_FAILED\r\n");
                    arch::x86_64::halt_forever();
                }
            };
        if final_summary != handoff_summary
            || final_summary.zone_count() != handoff_plan_count
            || final_summary.frame_count() != late_expected_frames
            || handoff_claim_words
                .iter()
                .any(|word| word.load(core::sync::atomic::Ordering::Acquire) != 0)
        {
            arch::x86_64::serial::write_str(
                "[FAIL] Final Buddy plan, inventory, or claim workspace differs from preflight.\r\n",
            );
            debugcon_write_str("[DEBUG] ZYROS_BUDDY_OWNERSHIP_COMMIT_FAILED\r\n");
            arch::x86_64::halt_forever();
        }

        let final_claim_set = match final_handoff_domain.claim_zone_plans(
            18,
            handoff_classes,
            handoff_plans,
            &mut handoff_claim_words[..],
        ) {
            Ok(claim_set) => claim_set,
            Err(error) => {
                arch::x86_64::serial::write_str("[FAIL] Final exclusive Buddy claim set: ");
                arch::x86_64::serial::write_str(error.as_str());
                arch::x86_64::serial::write_str("\r\n");
                debugcon_write_str("[DEBUG] ZYROS_BUDDY_OWNERSHIP_COMMIT_FAILED\r\n");
                arch::x86_64::halt_forever();
            }
        };
        if final_claim_set.summary() != final_summary
            || final_claim_set.plan_count() != handoff_plan_count
            || final_claim_set.claimed_count() != 0
        {
            arch::x86_64::serial::write_str(
                "[FAIL] Final Buddy claim set does not match the complete validated plan inventory.\r\n",
            );
            debugcon_write_str("[DEBUG] ZYROS_BUDDY_OWNERSHIP_COMMIT_FAILED\r\n");
            arch::x86_64::halt_forever();
        }

        let (final_prepared_manager, final_report) = match prepare_buddy_batch_preflight(
            &final_claim_set,
            &mut free_blocks_storage[..],
            &mut bitmap_storage[..],
            &mut prepared_descriptor_storage[..],
            &mut committed_descriptor_storage[..],
            true,
        ) {
            Ok((Some(prepared), report)) => (prepared, report),
            Ok((None, _)) => {
                arch::x86_64::serial::write_str(
                        "[FAIL] Final Buddy preparation unexpectedly discarded its prepared manager.\r\n",
                    );
                debugcon_write_str("[DEBUG] ZYROS_BUDDY_OWNERSHIP_COMMIT_FAILED\r\n");
                arch::x86_64::halt_forever();
            }
            Err(error) => {
                arch::x86_64::serial::write_str("[FAIL] Final simultaneous Buddy preparation: ");
                arch::x86_64::serial::write_str(error.as_str());
                arch::x86_64::serial::write_str("\r\n");
                debugcon_write_str("[DEBUG] ZYROS_BUDDY_OWNERSHIP_COMMIT_FAILED\r\n");
                arch::x86_64::halt_forever();
            }
        };
        if final_report.zone_count != handoff_plan_count
            || final_report.total_frames != late_expected_frames
            || final_claim_set.claimed_count() != handoff_plan_count
        {
            arch::x86_64::serial::write_str(
                "[FAIL] Final prepared Buddy batch differs from the audited inventory.\r\n",
            );
            debugcon_write_str("[DEBUG] ZYROS_BUDDY_OWNERSHIP_COMMIT_FAILED\r\n");
            arch::x86_64::halt_forever();
        }

        // This is the one-way boundary. `commit()` is infallible: it moves all
        // already-audited zone allocators into the reserved output prefix and
        // publishes the domain's transferred bit once, after the full prefix
        // has been initialized. No PMM restoration is permitted beyond here.
        let mut boot_buddy_manager = final_prepared_manager.commit();
        arch::x86_64::serial::write_str("[BUDDY-OWNERSHIP-COMMIT] zones=");
        arch::x86_64::serial::write_dec_u64(boot_buddy_manager.zone_count() as u64);
        arch::x86_64::serial::write_str(" frames=");
        arch::x86_64::serial::write_dec_u64(boot_buddy_manager.total_frames().unwrap_or(0));
        arch::x86_64::serial::write_str(" claims=");
        arch::x86_64::serial::write_dec_u64(final_claim_set.claimed_count() as u64);
        arch::x86_64::serial::write_str(" committed=1 pmm_restoration=forbidden\r\n");
        debugcon_write_str("[DEBUG] ZYROS_BUDDY_OWNERSHIP_COMMITTED\r\n");

        let committed_accounting = match boot_buddy_manager.audit() {
            Ok(accounting) => accounting,
            Err(_) => {
                arch::x86_64::serial::write_str(
                    "[FAIL] Post-commit Buddy manager audit failed; ownership remains with Buddy.\r\n",
                );
                debugcon_write_str("[DEBUG] ZYROS_BUDDY_POST_COMMIT_AUDIT_FAILED\r\n");
                arch::x86_64::halt_forever();
            }
        };
        if committed_accounting.zone_count() != handoff_plan_count
            || committed_accounting.total_frames() != late_expected_frames
            || committed_accounting.free_frames() != late_expected_frames
            || committed_accounting.allocated_frames() != 0
            || !committed_accounting.is_quiescent()
        {
            arch::x86_64::serial::write_str(
                "[FAIL] Post-commit Buddy accounting differs from the full free inventory.\r\n",
            );
            debugcon_write_str("[DEBUG] ZYROS_BUDDY_POST_COMMIT_AUDIT_FAILED\r\n");
            arch::x86_64::halt_forever();
        }

        // Exercise the actual multi-zone runtime allocator once. The returned
        // token retains the claim-set lifetime and must be returned to the same
        // manager before the boot-time ownership proof is considered complete.
        let buddy_probe_frame = match boot_buddy_manager.allocate_frame(None) {
            Ok(Some(frame)) => frame,
            Ok(None) => {
                arch::x86_64::serial::write_str(
                    "[FAIL] Committed Buddy manager could not allocate a probe frame.\r\n",
                );
                debugcon_write_str("[DEBUG] ZYROS_BUDDY_RUNTIME_SELFTEST_FAILED\r\n");
                arch::x86_64::halt_forever();
            }
            Err(error) => {
                arch::x86_64::serial::write_str("[FAIL] Committed Buddy allocation: ");
                arch::x86_64::serial::write_str(error.as_str());
                arch::x86_64::serial::write_str("\r\n");
                debugcon_write_str("[DEBUG] ZYROS_BUDDY_RUNTIME_SELFTEST_FAILED\r\n");
                arch::x86_64::halt_forever();
            }
        };
        let buddy_probe_address = buddy_probe_frame.start_address();
        if buddy_probe_address % frame_size.bytes() != 0 {
            arch::x86_64::serial::write_str(
                "[FAIL] Committed Buddy probe frame is not aligned to the domain frame size.\r\n",
            );
            debugcon_write_str("[DEBUG] ZYROS_BUDDY_RUNTIME_SELFTEST_FAILED\r\n");
            arch::x86_64::halt_forever();
        }
        if let Err(failure) = boot_buddy_manager.free_frame(buddy_probe_frame) {
            arch::x86_64::serial::write_str("[FAIL] Committed Buddy probe release: ");
            arch::x86_64::serial::write_str(failure.reason().as_str());
            arch::x86_64::serial::write_str("\r\n");
            let _retained_probe = failure.into_frame();
            debugcon_write_str("[DEBUG] ZYROS_BUDDY_RUNTIME_SELFTEST_FAILED\r\n");
            arch::x86_64::halt_forever();
        }
        let post_probe_accounting = match boot_buddy_manager.audit() {
            Ok(accounting) => accounting,
            Err(_) => {
                arch::x86_64::serial::write_str(
                    "[FAIL] Buddy manager audit failed after probe-frame return.\r\n",
                );
                debugcon_write_str("[DEBUG] ZYROS_BUDDY_RUNTIME_SELFTEST_FAILED\r\n");
                arch::x86_64::halt_forever();
            }
        };
        if post_probe_accounting.total_frames() != late_expected_frames
            || post_probe_accounting.free_frames() != late_expected_frames
            || post_probe_accounting.allocated_frames() != 0
        {
            arch::x86_64::serial::write_str(
                "[FAIL] Buddy probe did not restore the complete free-frame inventory.\r\n",
            );
            debugcon_write_str("[DEBUG] ZYROS_BUDDY_RUNTIME_SELFTEST_FAILED\r\n");
            arch::x86_64::halt_forever();
        }
        arch::x86_64::serial::write_str("[BUDDY-RUNTIME-SELFTEST] allocated=1 freed=1 frame=");
        arch::x86_64::serial::write_hex_u64(buddy_probe_address);
        arch::x86_64::serial::write_str(" free_frames=");
        arch::x86_64::serial::write_dec_u64(post_probe_accounting.free_frames());
        arch::x86_64::serial::write_str(" committed=1\r\n");
        debugcon_write_str("[DEBUG] ZYROS_BUDDY_RUNTIME_SELFTEST_PASSED\r\n");

        // Exercise multi-order allocation across the real 57-zone manager.
        // Tokens remain live simultaneously so overlap, alignment and aggregate
        // accounting are checked before reverse-order release and coalescing.
        let stress_orders = [0u8, 1, 2, 3];
        let mut stress_allocations: [Option<memory::ClaimedBuddyZoneAllocation<'_, '_, '_, '_, _>>;
            4] = [None, None, None, None];
        let stress_frame_size = boot_buddy_manager.frame_size().bytes();
        let mut stress_allocated_frames = 0u64;
        for (index, order) in stress_orders.iter().copied().enumerate() {
            let allocation = match boot_buddy_manager.allocate(order, None) {
                Ok(Some(allocation)) => allocation,
                Ok(None) => {
                    arch::x86_64::serial::write_str(
                        "[FAIL] Buddy stress allocation exhausted at order ",
                    );
                    arch::x86_64::serial::write_dec_u64(order as u64);
                    arch::x86_64::serial::write_str(".\r\n");
                    debugcon_write_str("[DEBUG] ZYROS_BUDDY_RUNTIME_STRESS_FAILED\r\n");
                    arch::x86_64::halt_forever();
                }
                Err(error) => {
                    arch::x86_64::serial::write_str("[FAIL] Buddy stress allocation failed: ");
                    arch::x86_64::serial::write_str(error.as_str());
                    arch::x86_64::serial::write_str("\r\n");
                    debugcon_write_str("[DEBUG] ZYROS_BUDDY_RUNTIME_STRESS_FAILED\r\n");
                    arch::x86_64::halt_forever();
                }
            };
            let expected_frames = 1u64 << order;
            let alignment = match stress_frame_size.checked_mul(expected_frames) {
                Some(alignment) => alignment,
                None => {
                    arch::x86_64::serial::write_str(
                        "[FAIL] Buddy stress alignment overflowed.\r\n",
                    );
                    debugcon_write_str("[DEBUG] ZYROS_BUDDY_RUNTIME_STRESS_FAILED\r\n");
                    arch::x86_64::halt_forever();
                }
            };
            if allocation.order() != order
                || allocation.frame_count() != expected_frames
                || allocation.frame_size_bytes() != stress_frame_size
                || allocation.physical_start() == 0
                || allocation.physical_start() % alignment != 0
            {
                arch::x86_64::serial::write_str(
                    "[FAIL] Buddy stress allocation has invalid order, size, or alignment.\r\n",
                );
                debugcon_write_str("[DEBUG] ZYROS_BUDDY_RUNTIME_STRESS_FAILED\r\n");
                arch::x86_64::halt_forever();
            }
            let allocation_end = match allocation
                .frame_count()
                .checked_mul(stress_frame_size)
                .and_then(|bytes| allocation.physical_start().checked_add(bytes))
            {
                Some(end) => end,
                None => {
                    arch::x86_64::serial::write_str(
                        "[FAIL] Buddy stress allocation range overflowed.\r\n",
                    );
                    debugcon_write_str("[DEBUG] ZYROS_BUDDY_RUNTIME_STRESS_FAILED\r\n");
                    arch::x86_64::halt_forever();
                }
            };
            for previous_index in 0..index {
                let Some(previous) = stress_allocations[previous_index].as_ref() else {
                    arch::x86_64::serial::write_str(
                        "[FAIL] Earlier Buddy stress allocation token is missing.\r\n",
                    );
                    debugcon_write_str("[DEBUG] ZYROS_BUDDY_RUNTIME_STRESS_FAILED\r\n");
                    arch::x86_64::halt_forever();
                };
                let previous_end = match previous
                    .frame_count()
                    .checked_mul(stress_frame_size)
                    .and_then(|bytes| previous.physical_start().checked_add(bytes))
                {
                    Some(end) => end,
                    None => {
                        arch::x86_64::serial::write_str(
                            "[FAIL] Existing Buddy stress allocation range overflowed.\r\n",
                        );
                        debugcon_write_str("[DEBUG] ZYROS_BUDDY_RUNTIME_STRESS_FAILED\r\n");
                        arch::x86_64::halt_forever();
                    }
                };
                if allocation.physical_start() < previous_end
                    && previous.physical_start() < allocation_end
                {
                    arch::x86_64::serial::write_str(
                        "[FAIL] Buddy stress allocations overlap physically.\r\n",
                    );
                    debugcon_write_str("[DEBUG] ZYROS_BUDDY_RUNTIME_STRESS_FAILED\r\n");
                    arch::x86_64::halt_forever();
                }
            }
            stress_allocated_frames = match stress_allocated_frames.checked_add(expected_frames) {
                Some(total) => total,
                None => {
                    arch::x86_64::serial::write_str(
                        "[FAIL] Buddy stress frame total overflowed.\r\n",
                    );
                    debugcon_write_str("[DEBUG] ZYROS_BUDDY_RUNTIME_STRESS_FAILED\r\n");
                    arch::x86_64::halt_forever();
                }
            };
            stress_allocations[index] = Some(allocation);
        }

        let stress_live_accounting = match boot_buddy_manager.audit() {
            Ok(accounting) => accounting,
            Err(_) => {
                arch::x86_64::serial::write_str(
                    "[FAIL] Buddy audit failed with multi-order allocations live.\r\n",
                );
                debugcon_write_str("[DEBUG] ZYROS_BUDDY_RUNTIME_STRESS_FAILED\r\n");
                arch::x86_64::halt_forever();
            }
        };
        if stress_live_accounting.total_frames() != late_expected_frames
            || stress_live_accounting.allocated_frames() != stress_allocated_frames
            || stress_live_accounting.free_frames() + stress_allocated_frames
                != late_expected_frames
            || stress_allocated_frames != 15
        {
            arch::x86_64::serial::write_str(
                "[FAIL] Buddy multi-order live-allocation accounting is inconsistent.\r\n",
            );
            debugcon_write_str("[DEBUG] ZYROS_BUDDY_RUNTIME_STRESS_FAILED\r\n");
            arch::x86_64::halt_forever();
        }

        let mut stress_freed_allocations = 0u64;
        for index in (0..stress_allocations.len()).rev() {
            let Some(allocation) = stress_allocations[index].take() else {
                arch::x86_64::serial::write_str(
                    "[FAIL] Buddy stress allocation token disappeared before release.\r\n",
                );
                debugcon_write_str("[DEBUG] ZYROS_BUDDY_RUNTIME_STRESS_FAILED\r\n");
                arch::x86_64::halt_forever();
            };
            if let Err(failure) = boot_buddy_manager.free(allocation) {
                arch::x86_64::serial::write_str("[FAIL] Buddy stress allocation release: ");
                arch::x86_64::serial::write_str(failure.reason().as_str());
                arch::x86_64::serial::write_str("\r\n");
                let _retained_allocation = failure.into_allocation();
                debugcon_write_str("[DEBUG] ZYROS_BUDDY_RUNTIME_STRESS_FAILED\r\n");
                arch::x86_64::halt_forever();
            }
            stress_freed_allocations += 1;
        }

        let stress_final_accounting = match boot_buddy_manager.audit() {
            Ok(accounting) => accounting,
            Err(_) => {
                arch::x86_64::serial::write_str("[FAIL] Final Buddy stress audit failed.\r\n");
                debugcon_write_str("[DEBUG] ZYROS_BUDDY_RUNTIME_STRESS_FAILED\r\n");
                arch::x86_64::halt_forever();
            }
        };
        if stress_allocations.iter().any(Option::is_some)
            || stress_freed_allocations != 4
            || stress_final_accounting.total_frames() != late_expected_frames
            || stress_final_accounting.free_frames() != late_expected_frames
            || stress_final_accounting.allocated_frames() != 0
            || !stress_final_accounting.is_quiescent()
            || stress_final_accounting.largest_free_order()
                != committed_accounting.largest_free_order()
        {
            arch::x86_64::serial::write_str("[FAIL] Buddy stress release did not restore the original fully coalesced inventory.\r\n");
            debugcon_write_str("[DEBUG] ZYROS_BUDDY_RUNTIME_STRESS_FAILED\r\n");
            arch::x86_64::halt_forever();
        }
        arch::x86_64::serial::write_str("[BUDDY-RUNTIME-STRESS] orders=0,1,2,3 allocations=4 allocated_frames=15 aligned=1 disjoint=1 freed=4 free_frames=");
        arch::x86_64::serial::write_dec_u64(stress_final_accounting.free_frames());
        arch::x86_64::serial::write_str(" coalesced=1 committed=1\r\n");
        debugcon_write_str("[DEBUG] ZYROS_BUDDY_RUNTIME_STRESS_PASSED\r\n");

        // Emit every committed zone's post-stress inventory. The manager audit
        // above proves non-overlap and accounting; these records make physical
        // layout and profile differences directly comparable in CI artifacts.
        for index in 0..boot_buddy_manager.zone_count() {
            let base = boot_buddy_manager.zone_base_address(index).unwrap_or(0);
            let free = boot_buddy_manager
                .zone_free_frames(index)
                .unwrap_or(u64::MAX);
            let allocated = boot_buddy_manager
                .zone_allocated_frames(index)
                .unwrap_or(u64::MAX);
            let class = boot_buddy_manager
                .zone_class(index)
                .map(|value| value.value())
                .unwrap_or(0) as u64;
            if base == 0 || free == u64::MAX || allocated == u64::MAX || allocated != 0 {
                arch::x86_64::serial::write_str(
                    "[FAIL] Committed Buddy zone inventory is incomplete after stress test.\r\n",
                );
                debugcon_write_str("[DEBUG] ZYROS_BUDDY_ZONE_INVENTORY_FAILED\r\n");
                arch::x86_64::halt_forever();
            }
            arch::x86_64::serial::write_str("[BUDDY-COMMITTED-ZONE] index=");
            arch::x86_64::serial::write_dec_u64(index as u64);
            arch::x86_64::serial::write_str(" base=");
            arch::x86_64::serial::write_hex_u64(base);
            arch::x86_64::serial::write_str(" free=");
            arch::x86_64::serial::write_dec_u64(free);
            arch::x86_64::serial::write_str(" allocated=");
            arch::x86_64::serial::write_dec_u64(allocated);
            arch::x86_64::serial::write_str(" class=");
            arch::x86_64::serial::write_dec_u64(class);
            arch::x86_64::serial::write_str("\r\n");
        }
        debugcon_write_str("[DEBUG] ZYROS_BUDDY_COMMITTED_ZONE_INVENTORY_PASSED\r\n");

        // Keep the committed manager, claim set, handoff domain, and all BSS
        // metadata borrows alive on the non-returning kernel bootstrap stack.
        // A later phase will publish a synchronized system-wide allocator API;
        // this phase proves ownership and basic runtime allocation only.
        core::hint::black_box(&boot_buddy_manager);
        core::hint::black_box(&final_handoff_domain);
        core::hint::black_box(&final_claim_set);
    }

    #[cfg(feature = "qemu-cr3-rollback-test")]
    {
        // This test intentionally keeps the complete candidate root alive and
        // loads it into CR3 before provoking #UD. It is not a production PMM
        // handoff profile, so the zero-token quiescence gate is explicitly
        // deferred while all non-candidate fixtures must already be returned.
        let rollback_pmm_accounting = frame_allocator.accounting_snapshot();
        let rollback_claims_clear = handoff_claim_words
            .iter()
            .all(|word| word.load(core::sync::atomic::Ordering::Acquire) == 0);
        let rollback_interrupts_disabled = !arch::x86_64::activation::interrupts_enabled();
        if !rollback_pmm_accounting.is_consistent()
            || rollback_pmm_accounting.allocated_frames() != candidate_table_capacity as u64
            || rollback_pmm_accounting.total_frames() != handoff_summary.frame_count()
            || !rollback_claims_clear
            || !rollback_interrupts_disabled
        {
            arch::x86_64::serial::write_str(
                "[FAIL] CR3 rollback profile has unexpected PMM tokens or invalid claims.\r\n",
            );
            debugcon_write_str("[DEBUG] ZYROS_PMM_QUIESCENCE_CR3_PROFILE_FAILED\r\n");
            arch::x86_64::halt_forever();
        }
        arch::x86_64::serial::write_str(
            "[PMM-LATE-CHECK] mode=cr3-rollback-test consistent=1 allocated=",
        );
        arch::x86_64::serial::write_dec_u64(rollback_pmm_accounting.allocated_frames());
        arch::x86_64::serial::write_str(" candidate_frames=");
        arch::x86_64::serial::write_dec_u64(candidate_table_capacity as u64);
        arch::x86_64::serial::write_str(" candidate_used=");
        arch::x86_64::serial::write_dec_u64(candidate_table_used as u64);
        arch::x86_64::serial::write_str(" candidate_available=");
        arch::x86_64::serial::write_dec_u64(candidate_table_available as u64);
        arch::x86_64::serial::write_str(
            " claims_clear=1 interrupts_disabled=1 quiescence=deferred\r\n",
        );
        arch::x86_64::serial::write_str("[PMM-CR3-ROLLBACK-RETENTION] candidate_frames=");
        arch::x86_64::serial::write_dec_u64(candidate_table_capacity as u64);
        arch::x86_64::serial::write_str(" retained=1 quiescence=deferred\r\n");
        debugcon_write_str("[DEBUG] ZYROS_PMM_QUIESCENCE_SKIPPED_CR3_TEST\r\n");
    }

    #[cfg(feature = "qemu-cr3-rollback-test")]
    {
        if arch::x86_64::activation::interrupts_enabled() {
            arch::x86_64::serial::write_str(
                "[FAIL] CR3 rollback test requires maskable interrupts to remain disabled.\r\n",
            );
            debugcon_write_str("[DEBUG] ZYROS_CR3_ROLLBACK_TEST_FAILED\r\n");
            arch::x86_64::halt_forever();
        }

        // Bit 63 is the write-only CR3 no-flush control when PCID is enabled;
        // keep the saved/logged value in the exact form used by rollback.
        let old_cr3 = cpu_paging_state.raw_cr3() & !(1u64 << 63);
        let candidate_cr3 = readiness_report.candidate_cr3_value();
        if (old_cr3 & !0xfff) != cpu_paging_state.active_root_physical_address()
            || (candidate_cr3 & !0xfff) != candidate_root_physical_address
        {
            arch::x86_64::serial::write_str(
                "[FAIL] CR3 rollback test root values do not match the audited roots.\r\n",
            );
            debugcon_write_str("[DEBUG] ZYROS_CR3_ROLLBACK_TEST_FAILED\r\n");
            arch::x86_64::halt_forever();
        }
        if candidate_cr3 == 0 {
            arch::x86_64::serial::write_str(
                "[FAIL] CR3 rollback test has no valid candidate root.\r\n",
            );
            debugcon_write_str("[DEBUG] ZYROS_CR3_ROLLBACK_TEST_FAILED\r\n");
            arch::x86_64::halt_forever();
        }

        if let Err(error) = unsafe { arch::x86_64::activation::arm_transition_rollback(old_cr3) } {
            arch::x86_64::serial::write_str("[FAIL] Could not arm CR3 rollback: ");
            arch::x86_64::serial::write_str(error);
            arch::x86_64::serial::write_str("\r\n");
            debugcon_write_str("[DEBUG] ZYROS_CR3_ROLLBACK_TEST_FAILED\r\n");
            arch::x86_64::halt_forever();
        }

        arch::x86_64::serial::write_str(
            "[TEST] Loading detached candidate CR3; controlled #UD must roll back to the old root.\r\n",
        );
        arch::x86_64::serial::write_str("[TRANSITION] old_cr3=");
        arch::x86_64::serial::write_hex_u64(old_cr3);
        arch::x86_64::serial::write_str(" candidate_cr3=");
        arch::x86_64::serial::write_hex_u64(candidate_cr3);
        arch::x86_64::serial::write_str("\r\n");

        let rollback_resumed =
            unsafe { arch::x86_64::activation::switch_to_candidate_then_raise_ud(candidate_cr3) };
        let post_rollback_paging_state =
            unsafe { arch::x86_64::activation::PagingCpuState::capture() };
        let old_root_restored = post_rollback_paging_state.active_root_physical_address()
            == (old_cr3 & !0x0fff)
            && (post_rollback_paging_state.raw_cr3() & !(1u64 << 63)) == old_cr3;
        if !rollback_resumed
            || !arch::x86_64::activation::cr3_rollback_probe_recovered()
            || !old_root_restored
            || arch::x86_64::activation::interrupts_enabled()
        {
            arch::x86_64::serial::write_str(
                "[FAIL] CR3 rollback probe did not resume safely on the original root.\r\n",
            );
            debugcon_write_str("[DEBUG] ZYROS_CR3_ROLLBACK_RESUME_FAILED\r\n");
            arch::x86_64::halt_forever();
        }

        // IRETQ returned to the original Rust continuation. Re-audit the
        // detached candidate hierarchy now, rather than relying on the
        // pre-transition PMM snapshot or a hard-coded retention diagnostic.
        // Candidate frames remain intentionally retained until this test
        // profile halts; this is not a reclamation authorization.
        let post_resume_rsp = unsafe { arch::x86_64::activation::read_current_stack_pointer() };
        let post_resume_paging_state =
            unsafe { arch::x86_64::activation::PagingCpuState::capture() };
        let post_resume_pmm_accounting = frame_allocator.accounting_snapshot();
        let post_resume_claims_clear = handoff_claim_words
            .iter()
            .all(|word| word.load(core::sync::atomic::Ordering::Acquire) == 0);
        let post_resume_interrupts_disabled = !arch::x86_64::activation::interrupts_enabled();

        let post_resume_workspace_slots = critical_page_table
            .frame_workspace()
            .iter()
            .filter(|slot| slot.is_some())
            .count();
        let post_resume_active_slots = (0..candidate_table_capacity)
            .filter(|index| critical_page_table.table_frame_is_active(*index) == Some(true))
            .count();
        let mut post_resume_unique_frame_addresses = true;
        let mut post_resume_frame_issue_index = usize::MAX;
        let mut post_resume_frame_issue_kind = 0u64;
        let mut post_resume_frame_issue_address = 0u64;
        for index in 0..candidate_table_capacity {
            let Some(address) = critical_page_table.table_frame_physical_address_at(index) else {
                post_resume_unique_frame_addresses = false;
                post_resume_frame_issue_index = index;
                post_resume_frame_issue_kind = 1; // missing token/address
                break;
            };
            if address == 0 || address & 0x0fff != 0 {
                post_resume_unique_frame_addresses = false;
                post_resume_frame_issue_index = index;
                post_resume_frame_issue_kind = 2; // zero or unaligned address
                post_resume_frame_issue_address = address;
                break;
            }
            for previous in 0..index {
                if critical_page_table.table_frame_physical_address_at(previous) == Some(address) {
                    post_resume_unique_frame_addresses = false;
                    post_resume_frame_issue_index = index;
                    post_resume_frame_issue_kind = 3; // duplicate physical address
                    post_resume_frame_issue_address = address;
                    break;
                }
            }
            if !post_resume_unique_frame_addresses {
                break;
            }
        }
        let post_resume_workspace_root = critical_page_table.root_physical_address();
        let post_resume_root_slot_address = critical_page_table
            .table_frame_physical_address_at(0)
            .unwrap_or(0);
        let post_resume_root_slot_verified =
            post_resume_root_slot_address == candidate_root_physical_address;
        let post_resume_active_root_matches =
            post_resume_paging_state.active_root_physical_address() == (old_cr3 & !0x0fff);
        let post_resume_raw_cr3_matches =
            (post_resume_paging_state.raw_cr3() & !(1u64 << 63)) == old_cr3;
        let post_resume_candidate_root_distinct = candidate_root_physical_address
            != post_resume_paging_state.active_root_physical_address();
        let post_resume_root_verified = post_resume_workspace_root
            == candidate_root_physical_address
            && post_resume_candidate_root_distinct
            && post_resume_active_root_matches
            && post_resume_raw_cr3_matches;

        let post_resume_capacity_matches =
            critical_page_table.table_frame_capacity() == candidate_table_capacity;
        let post_resume_used_matches =
            critical_page_table.used_table_frames() == candidate_table_used;
        let post_resume_available_matches =
            critical_page_table.available_table_frames() == candidate_table_available;
        let post_resume_mapping_count_matches =
            critical_page_table.mapping_count() == candidate_table_mapping_count;
        let post_resume_workspace_slots_match =
            post_resume_workspace_slots == candidate_table_capacity;
        let post_resume_active_slots_match = post_resume_active_slots == candidate_table_used;
        let post_resume_workspace_arithmetic_matches = critical_page_table
            .used_table_frames()
            .checked_add(critical_page_table.available_table_frames())
            == Some(critical_page_table.table_frame_capacity());
        let post_resume_workspace_verified = post_resume_capacity_matches
            && post_resume_used_matches
            && post_resume_available_matches
            && post_resume_mapping_count_matches
            && post_resume_workspace_slots_match
            && post_resume_active_slots_match
            && post_resume_unique_frame_addresses
            && post_resume_root_slot_verified;

        let kernel_virtual_address = memory::VirtualAddress::new(kernel_entry_address);
        let candidate_kernel_translation = critical_page_table.translate(kernel_virtual_address);
        let active_kernel_translation = page_table_inspector.translate(kernel_virtual_address);
        let post_resume_kernel_candidate_present =
            matches!(&candidate_kernel_translation, Ok(Some(_)));
        let post_resume_kernel_active_present = matches!(&active_kernel_translation, Ok(Some(_)));
        let post_resume_kernel_physical_match =
            match (&candidate_kernel_translation, &active_kernel_translation) {
                (Ok(Some(candidate)), Ok(Some(active))) => {
                    candidate.physical_address() == active.physical_address()
                }
                _ => false,
            };
        let post_resume_kernel_candidate_permissions_verified = match &candidate_kernel_translation
        {
            Ok(Some(candidate)) => {
                candidate.is_executable()
                    && !candidate.is_writable()
                    && !candidate.is_user_accessible()
            }
            _ => false,
        };
        let post_resume_kernel_active_permissions_verified = match &active_kernel_translation {
            Ok(Some(active)) => {
                active.permissions().is_executable()
                    && !active.permissions().is_writable()
                    && !active.permissions().is_user_accessible()
            }
            _ => false,
        };
        let post_resume_kernel_translation_verified = post_resume_kernel_candidate_present
            && post_resume_kernel_active_present
            && post_resume_kernel_physical_match
            && post_resume_kernel_candidate_permissions_verified
            && post_resume_kernel_active_permissions_verified;

        let stack_range_after_resume = kernel_image_layout.bootstrap_stack();
        let post_resume_stack_in_range = post_resume_rsp >= stack_range_after_resume.start()
            && post_resume_rsp < stack_range_after_resume.end();
        let stack_virtual_address = memory::VirtualAddress::new(post_resume_rsp);
        let candidate_stack_translation = critical_page_table.translate(stack_virtual_address);
        let active_stack_translation = page_table_inspector.translate(stack_virtual_address);
        let post_resume_stack_candidate_present =
            matches!(&candidate_stack_translation, Ok(Some(_)));
        let post_resume_stack_active_present = matches!(&active_stack_translation, Ok(Some(_)));
        let post_resume_stack_physical_match =
            match (&candidate_stack_translation, &active_stack_translation) {
                (Ok(Some(candidate)), Ok(Some(active))) => {
                    candidate.physical_address() == active.physical_address()
                }
                _ => false,
            };
        let post_resume_stack_candidate_permissions_verified = match &candidate_stack_translation {
            Ok(Some(candidate)) => {
                candidate.is_writable()
                    && !candidate.is_executable()
                    && !candidate.is_user_accessible()
            }
            _ => false,
        };
        let post_resume_stack_active_permissions_verified = match &active_stack_translation {
            Ok(Some(active)) => {
                active.permissions().is_writable()
                    && !active.permissions().is_executable()
                    && !active.permissions().is_user_accessible()
            }
            _ => false,
        };
        let post_resume_stack_translation_verified = post_resume_stack_in_range
            && post_resume_stack_candidate_present
            && post_resume_stack_active_present
            && post_resume_stack_physical_match
            && post_resume_stack_candidate_permissions_verified
            && post_resume_stack_active_permissions_verified;

        let post_resume_pmm_consistent = post_resume_pmm_accounting.is_consistent();
        let post_resume_pmm_allocated_matches =
            post_resume_pmm_accounting.allocated_frames() == candidate_table_capacity as u64;
        let post_resume_pmm_total_matches =
            post_resume_pmm_accounting.total_frames() == handoff_summary.frame_count();
        let post_resume_pmm_verified = post_resume_pmm_consistent
            && post_resume_pmm_allocated_matches
            && post_resume_pmm_total_matches
            && post_resume_claims_clear
            && post_resume_interrupts_disabled;

        // Emit every post-IRETQ predicate before the fail-closed decision. The
        // diagnostic path is observational only: it does not weaken or skip
        // any retention, translation, ownership, or interrupt-state check.
        arch::x86_64::serial::write_str("[CR3-POST-RESUME-ROOT] candidate=");
        arch::x86_64::serial::write_hex_u64(candidate_root_physical_address);
        arch::x86_64::serial::write_str(" workspace_root=");
        arch::x86_64::serial::write_hex_u64(post_resume_workspace_root);
        arch::x86_64::serial::write_str(" root_slot=");
        arch::x86_64::serial::write_hex_u64(post_resume_root_slot_address);
        arch::x86_64::serial::write_str(" active_root=");
        arch::x86_64::serial::write_hex_u64(
            post_resume_paging_state.active_root_physical_address(),
        );
        arch::x86_64::serial::write_str(" expected_old_root=");
        arch::x86_64::serial::write_hex_u64(old_cr3 & !0x0fff);
        arch::x86_64::serial::write_str(" raw_cr3=");
        arch::x86_64::serial::write_hex_u64(post_resume_paging_state.raw_cr3());
        arch::x86_64::serial::write_str(" candidate_distinct=");
        arch::x86_64::serial::write_dec_u64(post_resume_candidate_root_distinct as u64);
        arch::x86_64::serial::write_str(" active_root_matches=");
        arch::x86_64::serial::write_dec_u64(post_resume_active_root_matches as u64);
        arch::x86_64::serial::write_str(" raw_cr3_matches=");
        arch::x86_64::serial::write_dec_u64(post_resume_raw_cr3_matches as u64);
        arch::x86_64::serial::write_str(" root_slot_verified=");
        arch::x86_64::serial::write_dec_u64(post_resume_root_slot_verified as u64);
        arch::x86_64::serial::write_str(" root_verified=");
        arch::x86_64::serial::write_dec_u64(post_resume_root_verified as u64);
        arch::x86_64::serial::write_str("\r\n");

        arch::x86_64::serial::write_str("[CR3-POST-RESUME-WORKSPACE] capacity=");
        arch::x86_64::serial::write_dec_u64(critical_page_table.table_frame_capacity() as u64);
        arch::x86_64::serial::write_str(" expected_capacity=");
        arch::x86_64::serial::write_dec_u64(candidate_table_capacity as u64);
        arch::x86_64::serial::write_str(" used=");
        arch::x86_64::serial::write_dec_u64(critical_page_table.used_table_frames() as u64);
        arch::x86_64::serial::write_str(" expected_used=");
        arch::x86_64::serial::write_dec_u64(candidate_table_used as u64);
        arch::x86_64::serial::write_str(" available=");
        arch::x86_64::serial::write_dec_u64(critical_page_table.available_table_frames() as u64);
        arch::x86_64::serial::write_str(" expected_available=");
        arch::x86_64::serial::write_dec_u64(candidate_table_available as u64);
        arch::x86_64::serial::write_str(" used_plus_available_valid=");
        arch::x86_64::serial::write_dec_u64(post_resume_workspace_arithmetic_matches as u64);
        arch::x86_64::serial::write_str(" mappings=");
        arch::x86_64::serial::write_dec_u64(critical_page_table.mapping_count() as u64);
        arch::x86_64::serial::write_str(" expected_mappings=");
        arch::x86_64::serial::write_dec_u64(candidate_table_mapping_count as u64);
        arch::x86_64::serial::write_str(" slots=");
        arch::x86_64::serial::write_dec_u64(post_resume_workspace_slots as u64);
        arch::x86_64::serial::write_str(" active_slots=");
        arch::x86_64::serial::write_dec_u64(post_resume_active_slots as u64);
        arch::x86_64::serial::write_str(" unique_aligned_frames=");
        arch::x86_64::serial::write_dec_u64(post_resume_unique_frame_addresses as u64);
        arch::x86_64::serial::write_str(" frame_issue_index=");
        arch::x86_64::serial::write_dec_u64(post_resume_frame_issue_index as u64);
        arch::x86_64::serial::write_str(" frame_issue_kind=");
        arch::x86_64::serial::write_dec_u64(post_resume_frame_issue_kind);
        arch::x86_64::serial::write_str(" frame_issue_address=");
        arch::x86_64::serial::write_hex_u64(post_resume_frame_issue_address);
        arch::x86_64::serial::write_str(" capacity_match=");
        arch::x86_64::serial::write_dec_u64(post_resume_capacity_matches as u64);
        arch::x86_64::serial::write_str(" used_match=");
        arch::x86_64::serial::write_dec_u64(post_resume_used_matches as u64);
        arch::x86_64::serial::write_str(" available_match=");
        arch::x86_64::serial::write_dec_u64(post_resume_available_matches as u64);
        arch::x86_64::serial::write_str(" mapping_count_match=");
        arch::x86_64::serial::write_dec_u64(post_resume_mapping_count_matches as u64);
        arch::x86_64::serial::write_str(" slots_match=");
        arch::x86_64::serial::write_dec_u64(post_resume_workspace_slots_match as u64);
        arch::x86_64::serial::write_str(" active_slots_match=");
        arch::x86_64::serial::write_dec_u64(post_resume_active_slots_match as u64);
        arch::x86_64::serial::write_str(" workspace_verified=");
        arch::x86_64::serial::write_dec_u64(post_resume_workspace_verified as u64);
        arch::x86_64::serial::write_str("\r\n");

        let candidate_kernel_physical_address = match &candidate_kernel_translation {
            Ok(Some(translation)) => translation.physical_address().value(),
            _ => 0,
        };
        let active_kernel_physical_address = match &active_kernel_translation {
            Ok(Some(translation)) => translation.physical_address().value(),
            _ => 0,
        };
        let candidate_kernel_page_size = match &candidate_kernel_translation {
            Ok(Some(translation)) => translation.page_size_bytes(),
            _ => 0,
        };
        let active_kernel_page_size = match &active_kernel_translation {
            Ok(Some(translation)) => translation.page_size_bytes(),
            _ => 0,
        };
        let candidate_kernel_writable = match &candidate_kernel_translation {
            Ok(Some(translation)) => translation.is_writable(),
            _ => false,
        };
        let candidate_kernel_executable = match &candidate_kernel_translation {
            Ok(Some(translation)) => translation.is_executable(),
            _ => false,
        };
        let candidate_kernel_user = match &candidate_kernel_translation {
            Ok(Some(translation)) => translation.is_user_accessible(),
            _ => false,
        };
        let active_kernel_writable = match &active_kernel_translation {
            Ok(Some(translation)) => translation.permissions().is_writable(),
            _ => false,
        };
        let active_kernel_executable = match &active_kernel_translation {
            Ok(Some(translation)) => translation.permissions().is_executable(),
            _ => false,
        };
        let active_kernel_user = match &active_kernel_translation {
            Ok(Some(translation)) => translation.permissions().is_user_accessible(),
            _ => false,
        };

        arch::x86_64::serial::write_str("[CR3-POST-RESUME-KERNEL] va=");
        arch::x86_64::serial::write_hex_u64(kernel_entry_address);
        arch::x86_64::serial::write_str(" candidate_status=");
        match &candidate_kernel_translation {
            Ok(Some(_)) => arch::x86_64::serial::write_str("mapped"),
            Ok(None) => arch::x86_64::serial::write_str("missing"),
            Err(error) => {
                arch::x86_64::serial::write_str("error:");
                arch::x86_64::serial::write_str(error.as_str());
            }
        }
        arch::x86_64::serial::write_str(" active_status=");
        match &active_kernel_translation {
            Ok(Some(_)) => arch::x86_64::serial::write_str("mapped"),
            Ok(None) => arch::x86_64::serial::write_str("missing"),
            Err(error) => {
                arch::x86_64::serial::write_str("error:");
                arch::x86_64::serial::write_str(error.as_str());
            }
        }
        arch::x86_64::serial::write_str(" candidate_present=");
        arch::x86_64::serial::write_dec_u64(post_resume_kernel_candidate_present as u64);
        arch::x86_64::serial::write_str(" active_present=");
        arch::x86_64::serial::write_dec_u64(post_resume_kernel_active_present as u64);
        arch::x86_64::serial::write_str(" candidate_pa=");
        arch::x86_64::serial::write_hex_u64(candidate_kernel_physical_address);
        arch::x86_64::serial::write_str(" active_pa=");
        arch::x86_64::serial::write_hex_u64(active_kernel_physical_address);
        arch::x86_64::serial::write_str(" physical_match=");
        arch::x86_64::serial::write_dec_u64(post_resume_kernel_physical_match as u64);
        arch::x86_64::serial::write_str(" candidate_page_bytes=");
        arch::x86_64::serial::write_dec_u64(candidate_kernel_page_size);
        arch::x86_64::serial::write_str(" active_page_bytes=");
        arch::x86_64::serial::write_dec_u64(active_kernel_page_size);
        arch::x86_64::serial::write_str(" candidate_writable=");
        arch::x86_64::serial::write_dec_u64(candidate_kernel_writable as u64);
        arch::x86_64::serial::write_str(" candidate_executable=");
        arch::x86_64::serial::write_dec_u64(candidate_kernel_executable as u64);
        arch::x86_64::serial::write_str(" candidate_user=");
        arch::x86_64::serial::write_dec_u64(candidate_kernel_user as u64);
        arch::x86_64::serial::write_str(" active_writable=");
        arch::x86_64::serial::write_dec_u64(active_kernel_writable as u64);
        arch::x86_64::serial::write_str(" active_executable=");
        arch::x86_64::serial::write_dec_u64(active_kernel_executable as u64);
        arch::x86_64::serial::write_str(" active_user=");
        arch::x86_64::serial::write_dec_u64(active_kernel_user as u64);
        arch::x86_64::serial::write_str(" candidate_permissions_verified=");
        arch::x86_64::serial::write_dec_u64(
            post_resume_kernel_candidate_permissions_verified as u64,
        );
        arch::x86_64::serial::write_str(" active_permissions_verified=");
        arch::x86_64::serial::write_dec_u64(post_resume_kernel_active_permissions_verified as u64);
        arch::x86_64::serial::write_str(" verified=");
        arch::x86_64::serial::write_dec_u64(post_resume_kernel_translation_verified as u64);
        arch::x86_64::serial::write_str("\r\n");

        let candidate_stack_physical_address = match &candidate_stack_translation {
            Ok(Some(translation)) => translation.physical_address().value(),
            _ => 0,
        };
        let active_stack_physical_address = match &active_stack_translation {
            Ok(Some(translation)) => translation.physical_address().value(),
            _ => 0,
        };
        let candidate_stack_page_size = match &candidate_stack_translation {
            Ok(Some(translation)) => translation.page_size_bytes(),
            _ => 0,
        };
        let active_stack_page_size = match &active_stack_translation {
            Ok(Some(translation)) => translation.page_size_bytes(),
            _ => 0,
        };
        let candidate_stack_writable = match &candidate_stack_translation {
            Ok(Some(translation)) => translation.is_writable(),
            _ => false,
        };
        let candidate_stack_executable = match &candidate_stack_translation {
            Ok(Some(translation)) => translation.is_executable(),
            _ => false,
        };
        let candidate_stack_user = match &candidate_stack_translation {
            Ok(Some(translation)) => translation.is_user_accessible(),
            _ => false,
        };
        let active_stack_writable = match &active_stack_translation {
            Ok(Some(translation)) => translation.permissions().is_writable(),
            _ => false,
        };
        let active_stack_executable = match &active_stack_translation {
            Ok(Some(translation)) => translation.permissions().is_executable(),
            _ => false,
        };
        let active_stack_user = match &active_stack_translation {
            Ok(Some(translation)) => translation.permissions().is_user_accessible(),
            _ => false,
        };

        arch::x86_64::serial::write_str("[CR3-POST-RESUME-STACK] rsp=");
        arch::x86_64::serial::write_hex_u64(post_resume_rsp);
        arch::x86_64::serial::write_str(" candidate_status=");
        match &candidate_stack_translation {
            Ok(Some(_)) => arch::x86_64::serial::write_str("mapped"),
            Ok(None) => arch::x86_64::serial::write_str("missing"),
            Err(error) => {
                arch::x86_64::serial::write_str("error:");
                arch::x86_64::serial::write_str(error.as_str());
            }
        }
        arch::x86_64::serial::write_str(" active_status=");
        match &active_stack_translation {
            Ok(Some(_)) => arch::x86_64::serial::write_str("mapped"),
            Ok(None) => arch::x86_64::serial::write_str("missing"),
            Err(error) => {
                arch::x86_64::serial::write_str("error:");
                arch::x86_64::serial::write_str(error.as_str());
            }
        }
        arch::x86_64::serial::write_str(" stack_start=");
        arch::x86_64::serial::write_hex_u64(stack_range_after_resume.start());
        arch::x86_64::serial::write_str(" stack_end=");
        arch::x86_64::serial::write_hex_u64(stack_range_after_resume.end());
        arch::x86_64::serial::write_str(" in_range=");
        arch::x86_64::serial::write_dec_u64(post_resume_stack_in_range as u64);
        arch::x86_64::serial::write_str(" candidate_present=");
        arch::x86_64::serial::write_dec_u64(post_resume_stack_candidate_present as u64);
        arch::x86_64::serial::write_str(" active_present=");
        arch::x86_64::serial::write_dec_u64(post_resume_stack_active_present as u64);
        arch::x86_64::serial::write_str(" candidate_pa=");
        arch::x86_64::serial::write_hex_u64(candidate_stack_physical_address);
        arch::x86_64::serial::write_str(" active_pa=");
        arch::x86_64::serial::write_hex_u64(active_stack_physical_address);
        arch::x86_64::serial::write_str(" physical_match=");
        arch::x86_64::serial::write_dec_u64(post_resume_stack_physical_match as u64);
        arch::x86_64::serial::write_str(" candidate_page_bytes=");
        arch::x86_64::serial::write_dec_u64(candidate_stack_page_size);
        arch::x86_64::serial::write_str(" active_page_bytes=");
        arch::x86_64::serial::write_dec_u64(active_stack_page_size);
        arch::x86_64::serial::write_str(" candidate_writable=");
        arch::x86_64::serial::write_dec_u64(candidate_stack_writable as u64);
        arch::x86_64::serial::write_str(" candidate_executable=");
        arch::x86_64::serial::write_dec_u64(candidate_stack_executable as u64);
        arch::x86_64::serial::write_str(" candidate_user=");
        arch::x86_64::serial::write_dec_u64(candidate_stack_user as u64);
        arch::x86_64::serial::write_str(" active_writable=");
        arch::x86_64::serial::write_dec_u64(active_stack_writable as u64);
        arch::x86_64::serial::write_str(" active_executable=");
        arch::x86_64::serial::write_dec_u64(active_stack_executable as u64);
        arch::x86_64::serial::write_str(" active_user=");
        arch::x86_64::serial::write_dec_u64(active_stack_user as u64);
        arch::x86_64::serial::write_str(" candidate_permissions_verified=");
        arch::x86_64::serial::write_dec_u64(
            post_resume_stack_candidate_permissions_verified as u64,
        );
        arch::x86_64::serial::write_str(" active_permissions_verified=");
        arch::x86_64::serial::write_dec_u64(post_resume_stack_active_permissions_verified as u64);
        arch::x86_64::serial::write_str(" verified=");
        arch::x86_64::serial::write_dec_u64(post_resume_stack_translation_verified as u64);
        arch::x86_64::serial::write_str("\r\n");

        let post_resume_pmm_never_issued = post_resume_pmm_accounting.never_issued_frames();
        arch::x86_64::serial::write_str("[CR3-POST-RESUME-PMM] consistent=");
        arch::x86_64::serial::write_dec_u64(post_resume_pmm_consistent as u64);
        arch::x86_64::serial::write_str(" allocated=");
        arch::x86_64::serial::write_dec_u64(post_resume_pmm_accounting.allocated_frames());
        arch::x86_64::serial::write_str(" expected_allocated=");
        arch::x86_64::serial::write_dec_u64(candidate_table_capacity as u64);
        arch::x86_64::serial::write_str(" total=");
        arch::x86_64::serial::write_dec_u64(post_resume_pmm_accounting.total_frames());
        arch::x86_64::serial::write_str(" expected_total=");
        arch::x86_64::serial::write_dec_u64(handoff_summary.frame_count());
        arch::x86_64::serial::write_str(" issued=");
        arch::x86_64::serial::write_dec_u64(post_resume_pmm_accounting.issued_frames());
        arch::x86_64::serial::write_str(" reusable=");
        arch::x86_64::serial::write_dec_u64(post_resume_pmm_accounting.reusable_frames() as u64);
        arch::x86_64::serial::write_str(" never_issued_present=");
        arch::x86_64::serial::write_dec_u64(post_resume_pmm_never_issued.is_some() as u64);
        arch::x86_64::serial::write_str(" never_issued=");
        arch::x86_64::serial::write_dec_u64(post_resume_pmm_never_issued.unwrap_or(0));
        arch::x86_64::serial::write_str(" allocated_match=");
        arch::x86_64::serial::write_dec_u64(post_resume_pmm_allocated_matches as u64);
        arch::x86_64::serial::write_str(" total_match=");
        arch::x86_64::serial::write_dec_u64(post_resume_pmm_total_matches as u64);
        arch::x86_64::serial::write_str(" claims_clear=");
        arch::x86_64::serial::write_dec_u64(post_resume_claims_clear as u64);
        arch::x86_64::serial::write_str(" interrupts_disabled=");
        arch::x86_64::serial::write_dec_u64(post_resume_interrupts_disabled as u64);
        arch::x86_64::serial::write_str(" verified=");
        arch::x86_64::serial::write_dec_u64(post_resume_pmm_verified as u64);
        arch::x86_64::serial::write_str("\r\n");

        let mut post_resume_failure_mask = 0u64;
        if !post_resume_root_verified {
            post_resume_failure_mask |= 1 << 0;
        }
        if !post_resume_workspace_verified {
            post_resume_failure_mask |= 1 << 1;
        }
        if !post_resume_kernel_translation_verified {
            post_resume_failure_mask |= 1 << 2;
        }
        if !post_resume_stack_in_range {
            post_resume_failure_mask |= 1 << 3;
        }
        if !post_resume_stack_translation_verified {
            post_resume_failure_mask |= 1 << 4;
        }
        if !post_resume_pmm_consistent {
            post_resume_failure_mask |= 1 << 5;
        }
        if !post_resume_pmm_allocated_matches {
            post_resume_failure_mask |= 1 << 6;
        }
        if !post_resume_pmm_total_matches {
            post_resume_failure_mask |= 1 << 7;
        }
        if !post_resume_claims_clear {
            post_resume_failure_mask |= 1 << 8;
        }
        if !post_resume_interrupts_disabled {
            post_resume_failure_mask |= 1 << 9;
        }

        arch::x86_64::serial::write_str("[CR3-POST-RESUME-CHECKS] root=");
        arch::x86_64::serial::write_dec_u64(post_resume_root_verified as u64);
        arch::x86_64::serial::write_str(" workspace=");
        arch::x86_64::serial::write_dec_u64(post_resume_workspace_verified as u64);
        arch::x86_64::serial::write_str(" kernel_translation=");
        arch::x86_64::serial::write_dec_u64(post_resume_kernel_translation_verified as u64);
        arch::x86_64::serial::write_str(" stack_in_range=");
        arch::x86_64::serial::write_dec_u64(post_resume_stack_in_range as u64);
        arch::x86_64::serial::write_str(" stack_translation=");
        arch::x86_64::serial::write_dec_u64(post_resume_stack_translation_verified as u64);
        arch::x86_64::serial::write_str(" pmm=");
        arch::x86_64::serial::write_dec_u64(post_resume_pmm_verified as u64);
        arch::x86_64::serial::write_str(" failure_mask=");
        arch::x86_64::serial::write_hex_u64(post_resume_failure_mask);
        arch::x86_64::serial::write_str("\r\n");
        debugcon_write_str("[DEBUG] ZYROS_CR3_POST_RESUME_RETENTION_DIAGNOSTICS_EMITTED\r\n");

        if !post_resume_root_verified
            || !post_resume_workspace_verified
            || !post_resume_kernel_translation_verified
            || !post_resume_stack_translation_verified
            || !post_resume_pmm_verified
        {
            arch::x86_64::serial::write_str(
                "[FAIL] Post-IRETQ candidate page-table retention audit failed.\r\n",
            );
            debugcon_write_str("[DEBUG] ZYROS_CR3_POST_RESUME_RETENTION_AUDIT_FAILED\r\n");
            debugcon_write_str("[DEBUG] ZYROS_CR3_POST_RESUME_RETENTION_AUDIT_FAILED\r\n");
            arch::x86_64::halt_forever();
        }

        arch::x86_64::serial::write_str("[PMM-CR3-POST-RESUME] consistent=1 allocated=");
        arch::x86_64::serial::write_dec_u64(post_resume_pmm_accounting.allocated_frames());
        arch::x86_64::serial::write_str(" candidate_frames=");
        arch::x86_64::serial::write_dec_u64(candidate_table_capacity as u64);
        arch::x86_64::serial::write_str(" candidate_used=");
        arch::x86_64::serial::write_dec_u64(critical_page_table.used_table_frames() as u64);
        arch::x86_64::serial::write_str(" candidate_available=");
        arch::x86_64::serial::write_dec_u64(critical_page_table.available_table_frames() as u64);
        arch::x86_64::serial::write_str(" workspace_slots=");
        arch::x86_64::serial::write_dec_u64(post_resume_workspace_slots as u64);
        arch::x86_64::serial::write_str(" active_slots=");
        arch::x86_64::serial::write_dec_u64(post_resume_active_slots as u64);
        arch::x86_64::serial::write_str(" unique_frames=1 root_slot_verified=1 mappings=");
        arch::x86_64::serial::write_dec_u64(critical_page_table.mapping_count() as u64);
        arch::x86_64::serial::write_str(" candidate_root=");
        arch::x86_64::serial::write_hex_u64(candidate_root_physical_address);
        arch::x86_64::serial::write_str(" active_root=");
        arch::x86_64::serial::write_hex_u64(
            post_resume_paging_state.active_root_physical_address(),
        );
        arch::x86_64::serial::write_str(
            " root_verified=1 kernel_translation_verified=1 stack_translation_verified=1 claims_clear=1 interrupts_disabled=1 quiescence=deferred status=verified\\r\\n",
        );
        arch::x86_64::serial::write_str(
            "[TRANSITION-ROLLBACK-RESUME] exception_returned=1 old_root_active=1 ",
        );
        arch::x86_64::serial::write_str(
            "interrupts_disabled=1 candidate_frames_retained=1 status=verified\\r\\n",
        );
        debugcon_write_str("[DEBUG] ZYROS_CR3_POST_RESUME_RETENTION_AUDIT_PASSED\r\n");
        debugcon_write_str("[DEBUG] ZYROS_CR3_ROLLBACK_RESUMED\r\n");
    }

    #[cfg(feature = "qemu-ist-test")]
    {
        arch::x86_64::serial::write_str("[TEST] Triggering INT3 through the IST1 test gate...\r\n");
        unsafe {
            asm!("int3");
        }
        arch::x86_64::serial::write_str(
            "[FAIL] IST1 test interrupt returned without exception dispatch.\r\n",
        );
        debugcon_write_str("[DEBUG] ZYROS_IST_STACK_TEST_FAILED\r\n");
    }

    #[cfg(all(
        feature = "qemu-exception-test",
        not(feature = "qemu-cr3-rollback-test")
    ))]
    {
        arch::x86_64::serial::write_str("[TEST] Triggering controlled INT3 breakpoint...\r\n");
        unsafe {
            asm!("int3");
        }
        arch::x86_64::serial::write_str(
            "[FAIL] INT3 returned without reaching the exception handler.\r\n",
        );
    }

    #[cfg(not(any(
        feature = "qemu-exception-test",
        feature = "qemu-cr3-rollback-test",
        feature = "qemu-ist-test"
    )))]
    {
        arch::x86_64::serial::write_str("[ OK ] ZyrOS is alive. CPU halted safely.\r\n");
        debugcon_write_str("[DEBUG] ZYROS_BOOT_MESSAGE_COMPLETE\r\n");
    }

    arch::x86_64::halt_forever();
}

#[panic_handler]
fn panic(_info: &PanicInfo) -> ! {
    debugcon_write_str("[PANIC] ZYROS_KERNEL_PANIC\r\n");
    arch::x86_64::serial::write_str("\r\n[PANIC] ZyrOS kernel halted.\r\n");
    arch::x86_64::halt_forever()
}
