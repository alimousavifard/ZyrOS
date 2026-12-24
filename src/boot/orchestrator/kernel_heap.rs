// SPDX-License-Identifier: MIT OR Apache-2.0
//! KH-01 isolated kernel-heap proof (ADR-073).
//!
//! Claims a fixed 64-frame arena from the committed Buddy runtime, runs a
//! scripted deterministic workload over the size-class heap core, and
//! returns the arena with exact Buddy accounting equality. Any mismatch
//! retains the arena allocation and halts with a classed failure record;
//! there is no retry and no production-boot change.

#[cfg(any(
    feature = "qemu-kernel-threads-test",
    feature = "qemu-lapic-calibration-test",
    feature = "qemu-lapic-prediction-test",
    feature = "qemu-lapic-expiry-test",
    feature = "qemu-lapic-delivery-prep-test",
    feature = "qemu-lapic-delivery-test",
    feature = "qemu-lapic-periodic-test",
    feature = "qemu-kernel-sched-test",
    feature = "qemu-kernel-sched-policy-test",
    feature = "qemu-lapic-countdown-test",
    feature = "qemu-irq-entry-test",
    feature = "qemu-pm-clock-test",
))]
compile_error!("kernel-heap profile is isolated from timer/IRQ profiles");

use crate::arch::x86_64::debugcon::write_str as debugcon_write_str;
use crate::arch::x86_64::serial;
use crate::memory::heap::{HeapError, KernelHeap, SIZE_CLASSES};
use crate::{arch, memory};

const ARENA_ORDER: u8 = 6;
const ARENA_FRAMES: u64 = 1 << ARENA_ORDER;
const ARENA_BYTES: usize = 256 * 1024;
const CLASS_COUNTS: [usize; 9] = [64, 64, 32, 32, 16, 8, 4, 2, 1];
const MAX_LIVE: usize = 512;

fn fail(class: &str, detail: u64) -> ! {
    serial::write_str("[HEAP-FAIL] class=");
    serial::write_str(class);
    serial::write_str(" detail=");
    serial::write_dec_u64(detail);
    serial::write_str(" retained=1\r\n");
    debugcon_write_str("[DEBUG] ZYROS_KERNEL_HEAP_FAILED\r\n");
    arch::x86_64::halt_forever();
}

fn pattern_byte(block: usize, index: usize) -> u8 {
    (block.wrapping_mul(31).wrapping_add(index) & 0xff) as u8
}

/// Run the KH-01 workload. `hhdm_offset` is the audited HHDM offset; the
/// arena frames come from the Buddy manager and are exclusively owned for
/// the whole experiment.
#[inline(never)]
pub(crate) fn run<S: memory::MemoryRegionSource>(
    manager: &mut memory::ClaimedBuddyZoneManager<'_, '_, '_, '_, '_, S>,
    hhdm_offset: u64,
) {
    let baseline = match manager.audit() {
        Ok(accounting) => accounting,
        Err(_) => fail("audit", 0),
    };
    // GATE-01: the committed Buddy baseline carries exactly the
    // retained production table frames as allocated; nothing else.
    if baseline.allocated_frames() > 64 {
        fail("audit", baseline.allocated_frames());
    }
    serial::write_str("[HEAP-BASE] arena_frames=");
    serial::write_dec_u64(ARENA_FRAMES);
    serial::write_str(" arena_bytes=");
    serial::write_dec_u64(ARENA_BYTES as u64);
    serial::write_str(" classes=");
    serial::write_dec_u64(SIZE_CLASSES.len() as u64);
    serial::write_str(" buddy_free_before=");
    serial::write_dec_u64(baseline.free_frames());
    serial::write_str(" buddy_alloc_before=");
    serial::write_dec_u64(baseline.allocated_frames());
    serial::write_str("\r\n");

    let allocation = match manager.allocate(ARENA_ORDER, None) {
        Ok(Some(allocation)) => allocation,
        Ok(None) => fail("arena-claim", 0),
        Err(_) => fail("arena-claim", 1),
    };
    if allocation.frame_count() != ARENA_FRAMES
        || allocation.physical_start() == 0
        || allocation.physical_start() % ARENA_BYTES as u64 != 0
    {
        fail("arena-claim", allocation.physical_start());
    }
    let arena_virtual = match hhdm_offset.checked_add(allocation.physical_start()) {
        Some(address) => address,
        None => fail("arena-claim", 2),
    };
    // SAFETY: the allocation exclusively owns 64 contiguous Buddy frames;
    // the boot HHDM audit proved supervisor-writable coverage of usable
    // frames, and interrupts are disabled on this single BSP. The slice
    // is dropped before the allocation token is returned below.
    let arena = unsafe { core::slice::from_raw_parts_mut(arena_virtual as *mut u8, ARENA_BYTES) };
    arena.fill(0);
    let mut heap = KernelHeap::new(arena);

    // Phase A: allocate every class, pattern-fill, free every other
    // block, realloc the freed sizes, verify survivors, free all.
    let mut offsets = [0usize; MAX_LIVE];
    let mut classes = [0usize; MAX_LIVE];
    let mut live = 0usize;
    for (class, &count) in CLASS_COUNTS.iter().enumerate() {
        for _ in 0..count {
            let offset = match heap.allocate(SIZE_CLASSES[class], 16) {
                Ok(offset) => offset,
                Err(error) => fail("alloc", error as u64),
            };
            if offset % SIZE_CLASSES[class].min(4096) != 0 {
                fail("alignment", offset as u64);
            }
            match heap.payload_mut(offset) {
                Some(payload) => {
                    for (index, byte) in payload.iter_mut().enumerate() {
                        *byte = pattern_byte(live, index);
                    }
                }
                None => fail("pattern", live as u64),
            }
            offsets[live] = offset;
            classes[live] = class;
            live += 1;
        }
    }
    let phase_a_blocks = live;
    for index in (0..live).step_by(2) {
        if heap.free(offsets[index]).is_err() {
            fail("free", index as u64);
        }
    }
    for index in (0..live).step_by(2) {
        let offset = match heap.allocate(SIZE_CLASSES[classes[index]], 16) {
            Ok(offset) => offset,
            Err(error) => fail("alloc", error as u64),
        };
        offsets[index] = offset;
        match heap.payload_mut(offset) {
            Some(payload) => {
                for (byte_index, byte) in payload.iter_mut().enumerate() {
                    *byte = pattern_byte(index, byte_index);
                }
            }
            None => fail("pattern", index as u64),
        }
    }
    for index in 0..live {
        match heap.payload_mut(offsets[index]) {
            Some(payload) => {
                if payload
                    .iter()
                    .enumerate()
                    .any(|(byte_index, &byte)| byte != pattern_byte(index, byte_index))
                {
                    fail("pattern", index as u64);
                }
            }
            None => fail("pattern", index as u64),
        }
    }
    for index in 0..live {
        if heap.free(offsets[index]).is_err() {
            fail("free", index as u64);
        }
    }
    if heap.accounting().live_blocks != 0 || heap.accounting().live_bytes != 0 {
        fail("accounting", heap.accounting().live_blocks);
    }

    // Phase B: exhaust the page class; exhaustion must be a clean error.
    let mut pages = [0usize; 128];
    let mut page_count = 0usize;
    loop {
        match heap.allocate(4096, 4096) {
            Ok(offset) => {
                if offset % 4096 != 0 || page_count >= pages.len() {
                    fail("alignment", offset as u64);
                }
                pages[page_count] = offset;
                page_count += 1;
            }
            Err(HeapError::Exhausted) => break,
            Err(error) => fail("exhaustion", error as u64),
        }
    }
    if page_count == 0 {
        fail("exhaustion", 0);
    }
    for &offset in &pages[..page_count] {
        if heap.free(offset).is_err() {
            fail("free", offset as u64);
        }
    }

    // Phase C: misuse must be rejected without state change.
    let probe = match heap.allocate(64, 16) {
        Ok(offset) => offset,
        Err(error) => fail("alloc", error as u64),
    };
    if heap.free(probe).is_err() {
        fail("free", probe as u64);
    }
    let double_free_rejected = heap.free(probe) == Err(HeapError::DoubleFree);
    let foreign_rejected = matches!(
        heap.free(8192),
        Err(HeapError::ForeignPointer) | Err(HeapError::CorruptHeader)
    );
    let invalid_rejected = heap.allocate(0, 16) == Err(HeapError::InvalidRequest)
        && heap.allocate(8192, 16) == Err(HeapError::InvalidRequest);
    if !double_free_rejected || !foreign_rejected || !invalid_rejected {
        fail("misuse", double_free_rejected as u64);
    }

    let accounting = heap.accounting();
    if accounting.live_blocks != 0
        || accounting.live_bytes != 0
        || accounting.allocations != accounting.frees
    {
        fail("accounting", accounting.live_blocks);
    }
    drop(heap);

    if manager.free(allocation).is_err() {
        fail("arena-return", 0);
    }
    let after = match manager.audit() {
        Ok(accounting) => accounting,
        Err(_) => fail("audit", 1),
    };
    if after.free_frames() != baseline.free_frames()
        || after.allocated_frames() != baseline.allocated_frames()
        || after.largest_free_order() != baseline.largest_free_order()
    {
        fail("buddy-equality", after.free_frames());
    }

    serial::write_str("[HEAP-RESULT] ops=");
    serial::write_dec_u64(accounting.allocations + accounting.frees);
    serial::write_str(" allocs=");
    serial::write_dec_u64(accounting.allocations);
    serial::write_str(" frees=");
    serial::write_dec_u64(accounting.frees);
    serial::write_str(" phase_a_blocks=");
    serial::write_dec_u64(phase_a_blocks as u64);
    serial::write_str(" peak_blocks=");
    serial::write_dec_u64(accounting.peak_blocks);
    serial::write_str(" peak_bytes=");
    serial::write_dec_u64(accounting.peak_bytes);
    serial::write_str(" exhaustion_pages=");
    serial::write_dec_u64(page_count as u64);
    serial::write_str(" exhaustion_rejected=1 double_free_rejected=1 foreign_rejected=1 invalid_rejected=1 accounting_equal=1 arena_returned=1 buddy_free_after=");
    serial::write_dec_u64(after.free_frames());
    serial::write_str("\r\n");
    serial::write_str(
        "[ OK ] Bounded kernel heap workload, exhaustion and misuse rejection passed\r\n",
    );
    debugcon_write_str("[DEBUG] ZYROS_KERNEL_HEAP_PASSED\r\n");
}
