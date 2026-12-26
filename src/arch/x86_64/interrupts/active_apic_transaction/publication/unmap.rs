// SPDX-License-Identifier: MIT OR Apache-2.0
//! Verified teardown of the four-level, single-BSP test window only.

use super::*;

#[cfg(feature = "qemu-ioapic-mask-test")]
mod mask;

const FAILED: Error = Error::LiveUnmapFailed;

// WP06-13 gate lifetime adapter: the exceptions module owns the
// IDT slots, handler atomics and the one bounded STI window.
#[cfg(feature = "qemu-lapic-delivery-test")]
struct DeliveryGates;

#[cfg(feature = "qemu-lapic-delivery-test")]
impl super::super::delivery::Gates for DeliveryGates {
    fn install(&mut self) -> bool {
        use crate::arch::x86_64::interrupts::active_apic_mapping::APIC_MMIO_WINDOW_BASE;
        crate::arch::x86_64::exceptions::delivery::install(APIC_MMIO_WINDOW_BASE)
    }
    fn arm(&mut self) -> bool {
        crate::arch::x86_64::exceptions::delivery::arm()
    }
    fn window(
        &mut self,
        pm: &mut dyn FnMut() -> u32,
        budget_pm: u64,
        mask: u32,
    ) -> super::super::delivery::Window {
        let window = crate::arch::x86_64::exceptions::delivery::window(pm, budget_pm, mask);
        super::super::delivery::Window {
            polls: window.polls,
            tick_seen: window.tick_seen,
            if_clear: window.if_clear,
            last_zero_pm: window.last_zero_pm,
            end_pm: window.end_pm,
        }
    }
    fn snapshot(&mut self) -> super::super::delivery::Snapshot {
        let (ticks, eois, spurious, isr_evidence) =
            crate::arch::x86_64::exceptions::delivery::snapshot();
        super::super::delivery::Snapshot {
            ticks,
            eois,
            spurious,
            isr_evidence,
        }
    }
    fn remove(&mut self) -> bool {
        crate::arch::x86_64::exceptions::delivery::remove()
    }
    fn retain(&mut self) {
        crate::arch::x86_64::exceptions::delivery::retain()
    }
}

// TM-01 gate lifetime adapter: the exceptions module owns the IDT
// slots, handler atomics, tick cell and the one bounded STI window.
#[cfg(feature = "qemu-lapic-periodic-test")]
struct PeriodicGates;

#[cfg(feature = "qemu-lapic-periodic-test")]
impl super::super::periodic::Gates for PeriodicGates {
    fn install(&mut self) -> bool {
        use crate::arch::x86_64::interrupts::active_apic_mapping::APIC_MMIO_WINDOW_BASE;
        crate::arch::x86_64::exceptions::periodic::install(APIC_MMIO_WINDOW_BASE)
    }
    fn arm(&mut self) -> bool {
        crate::arch::x86_64::exceptions::periodic::arm()
    }
    fn window(
        &mut self,
        pm: &mut dyn FnMut() -> u32,
        budget_pm: u64,
        mask: u32,
    ) -> super::super::periodic::Window {
        let window = crate::arch::x86_64::exceptions::periodic::window(pm, budget_pm, mask);
        super::super::periodic::Window {
            polls: window.polls,
            ticks_seen: window.ticks_seen,
            if_clear: window.if_clear,
            last_below_pm: window.last_below_pm,
            end_pm: window.end_pm,
            coalesced: window.coalesced,
            max_jump: window.max_jump,
            interval_min_pm: window.interval_min_pm,
            interval_max_pm: window.interval_max_pm,
        }
    }
    fn snapshot(&mut self) -> super::super::periodic::Snapshot {
        let (ticks, eois, spurious, isr_evidence, need_resched) =
            crate::arch::x86_64::exceptions::periodic::snapshot();
        super::super::periodic::Snapshot {
            ticks,
            eois,
            spurious,
            isr_evidence,
            need_resched,
        }
    }
    fn remove(&mut self) -> bool {
        crate::arch::x86_64::exceptions::periodic::remove()
    }
    fn retain(&mut self) {
        crate::arch::x86_64::exceptions::periodic::retain()
    }
}

// KS-01a gate/engine adapter: the exceptions module owns the IDT
// slots and handler atomics; the sched engine owns the dedicated
// Buddy zone, heap TCBs, worker stacks and dispatch loop. The
// buffer physical base was verified against the active tables by
// the caller; zero fails retained inside the engine.
#[cfg(feature = "qemu-kernel-sched-test")]
struct SchedGates {
    hhdm_offset: u64,
    buffer_physical_base: u64,
}

#[cfg(feature = "qemu-kernel-sched-test")]
impl SchedGates {
    fn snapshot_with(engine: crate::sched::EngineSnapshot) -> super::super::sched::Snapshot {
        let (ticks, eois, spurious, isr_evidence, need_resched) =
            crate::arch::x86_64::exceptions::sched::snapshot();
        super::super::sched::Snapshot {
            ticks,
            eois,
            spurious,
            isr_evidence,
            need_resched,
            switches: engine.switches,
            preemptions: engine.preemptions,
            solo_ticks: engine.solo_ticks,
            stop_ticks: engine.stop_ticks,
            exits: engine.exits,
            boot_dispatches: engine.boot_dispatches,
            first_runs: engine.first_runs,
            current: engine.current,
            work_total: engine.work_total,
            preempt_min: engine.preempt_min,
            preempt_max: engine.preempt_max,
            preempts: engine.preempts,
            preempt_sum: engine.preempt_sum,
            run_sum: engine.run_sum,
            results_sum: engine.results_sum,
            pattern_errors: engine.pattern_errors,
            capacity_rejected: engine.capacity_rejected,
            misuse_rejected: engine.misuse_rejected,
            heap_allocs: engine.heap_allocs,
            heap_frees: engine.heap_frees,
            heap_live_blocks: engine.heap_live_blocks,
            heap_live_bytes: engine.heap_live_bytes,
            buddy_free_before: engine.buddy_free_before,
            buddy_free_after: engine.buddy_free_after,
            buddy_alloc_after: engine.buddy_alloc_after,
            max_watermark: engine.max_watermark,
            min_headroom: engine.min_headroom,
            abort: engine.abort,
        }
    }
}

#[cfg(feature = "qemu-kernel-sched-test")]
impl super::super::sched::Gates for SchedGates {
    fn install(&mut self) -> bool {
        use crate::arch::x86_64::interrupts::active_apic_mapping::APIC_MMIO_WINDOW_BASE;
        crate::arch::x86_64::exceptions::sched::install(APIC_MMIO_WINDOW_BASE)
    }
    fn arm(&mut self) -> bool {
        crate::arch::x86_64::exceptions::sched::arm()
    }
    fn execute(
        &mut self,
        arm_timer: &mut dyn FnMut() -> bool,
        close_timer: &mut dyn FnMut() -> bool,
    ) -> super::super::sched::Snapshot {
        let engine = crate::sched::execute(
            self.hhdm_offset,
            self.buffer_physical_base,
            arm_timer,
            close_timer,
        );
        Self::snapshot_with(engine)
    }
    fn snapshot(&mut self) -> super::super::sched::Snapshot {
        Self::snapshot_with(crate::sched::EngineSnapshot::default())
    }
    fn close(&mut self) -> bool {
        crate::arch::x86_64::exceptions::sched::close()
    }
    fn remove(&mut self) -> bool {
        crate::arch::x86_64::exceptions::sched::remove()
    }
    fn retain(&mut self) {
        crate::arch::x86_64::exceptions::sched::retain()
    }
}

// KS-01b gate/engine adapter: same ownership split as KS-01a,
// with the policy engine owning the run queue, idle wait and
// KH-02 locked heap.
#[cfg(all(
    feature = "qemu-kernel-sched-policy-test",
    not(feature = "qemu-unified-sched-test")
))]
struct SchedpolGates {
    hhdm_offset: u64,
    buffer_physical_base: u64,
}

#[cfg(all(
    feature = "qemu-kernel-sched-policy-test",
    not(feature = "qemu-unified-sched-test")
))]
impl SchedpolGates {
    fn snapshot_with(engine: crate::schedpol::EngineSnapshot) -> super::super::schedpol::Snapshot {
        let (ticks, eois, spurious, isr_evidence, need_resched) =
            crate::arch::x86_64::exceptions::schedpol::snapshot();
        super::super::schedpol::Snapshot {
            ticks,
            eois,
            spurious,
            isr_evidence,
            need_resched,
            switches: engine.switches,
            preemptions: engine.preemptions,
            deferred_preemptions: engine.deferred_preemptions,
            quantum_ticks: engine.quantum_ticks,
            solo_ticks: engine.solo_ticks,
            idle_ticks: engine.idle_ticks,
            stop_ticks: engine.stop_ticks,
            yields: engine.yields,
            yield_to_boot: engine.yield_to_boot,
            sleep_switches: engine.sleep_switches,
            sleep_to_boot: engine.sleep_to_boot,
            exits: engine.exits,
            boot_dispatches: engine.boot_dispatches,
            idle_dispatches: engine.idle_dispatches,
            idle_entries: engine.idle_entries,
            first_runs: engine.first_runs,
            current: engine.current,
            work_total: engine.work_total,
            preempt_min: engine.preempt_min,
            preempt_max: engine.preempt_max,
            preempts: engine.preempts,
            preempt_sum: engine.preempt_sum,
            runs: engine.runs,
            run_sum: engine.run_sum,
            yield_sum: engine.yield_sum,
            sleep_sum: engine.sleep_sum,
            wake_sum: engine.wake_sum,
            wake_sequence: engine.wake_sequence,
            sleep_min_slack: engine.sleep_min_slack,
            sleep_max_slack: engine.sleep_max_slack,
            queue_max_len: engine.queue_max_len,
            queue_final_len: engine.queue_final_len,
            lock_acquisitions: engine.lock_acquisitions,
            lock_releases: engine.lock_releases,
            lock_max_depth: engine.lock_max_depth,
            lock_final_depth: engine.lock_final_depth,
            worker_heap_allocs: engine.worker_heap_allocs,
            worker_heap_frees: engine.worker_heap_frees,
            results_sum: engine.results_sum,
            pattern_errors: engine.pattern_errors,
            capacity_rejected: engine.capacity_rejected,
            misuse_rejected: engine.misuse_rejected,
            heap_allocs: engine.heap_allocs,
            heap_frees: engine.heap_frees,
            heap_live_blocks: engine.heap_live_blocks,
            heap_live_bytes: engine.heap_live_bytes,
            buddy_free_before: engine.buddy_free_before,
            buddy_free_after: engine.buddy_free_after,
            buddy_alloc_after: engine.buddy_alloc_after,
            max_watermark: engine.max_watermark,
            min_headroom: engine.min_headroom,
            abort: engine.abort,
            kills: engine.kills,
            victim_preemptions: engine.victim_preemptions,
            victim_runs: engine.victim_runs,
            victim_watermark: engine.victim_watermark,
            victim_headroom: engine.victim_headroom,
            blocker_mask: engine.blocker_mask,
            old_cr3: engine.old_cr3,
            candidate_cr3: engine.candidate_cr3,
            mappings_before: engine.mappings_before,
            mappings_after: engine.mappings_after,
            mappings_final: engine.mappings_final,
            guards_before: engine.guards_before,
            guards_after: engine.guards_after,
            guards_final: engine.guards_final,
            used_before: engine.used_before,
            used_after: engine.used_after,
            used_final: engine.used_final,
            candidate_capacity: engine.candidate_capacity,
            apic_phys: engine.apic_phys,
            apic_aliases: engine.apic_aliases,
            kill_cr2: engine.kill_cr2,
            kill_tick: engine.kill_tick,
            smep_advertised: engine.smep_advertised,
            smap_advertised: engine.smap_advertised,
            smep_enabled: engine.smep_enabled,
            smap_enabled: engine.smap_enabled,
            additions_removed: engine.additions_removed,
            switch_back_verified: engine.switch_back_verified,
        }
    }
}

#[cfg(all(
    feature = "qemu-kernel-sched-policy-test",
    not(feature = "qemu-unified-sched-test")
))]
impl super::super::schedpol::Gates for SchedpolGates {
    fn install(&mut self) -> bool {
        use crate::arch::x86_64::interrupts::active_apic_mapping::APIC_MMIO_WINDOW_BASE;
        crate::arch::x86_64::exceptions::schedpol::install(APIC_MMIO_WINDOW_BASE)
    }
    fn arm(&mut self) -> bool {
        crate::arch::x86_64::exceptions::schedpol::arm()
    }
    fn execute(
        &mut self,
        arm_timer: &mut dyn FnMut() -> bool,
        close_timer: &mut dyn FnMut() -> bool,
    ) -> super::super::schedpol::Snapshot {
        let engine = crate::schedpol::execute(
            self.hhdm_offset,
            self.buffer_physical_base,
            arm_timer,
            close_timer,
        );
        Self::snapshot_with(engine)
    }
    fn snapshot(&mut self) -> super::super::schedpol::Snapshot {
        Self::snapshot_with(crate::schedpol::EngineSnapshot::default())
    }
    fn close(&mut self) -> bool {
        crate::arch::x86_64::exceptions::schedpol::close()
    }
    fn remove(&mut self) -> bool {
        crate::arch::x86_64::exceptions::schedpol::remove()
    }
    fn retain(&mut self) {
        crate::arch::x86_64::exceptions::schedpol::retain()
    }
}

// UM-02b gate/engine adapter: timer ownership in exceptions,
// process engine in orchestrator user_process (context installed
// before the transaction).
#[cfg(all(
    feature = "qemu-user-preempt-test",
    not(feature = "qemu-unified-sched-test")
))]
struct UserPreemptGates;

#[cfg(all(
    feature = "qemu-user-preempt-test",
    not(feature = "qemu-unified-sched-test")
))]
impl UserPreemptGates {
    fn snapshot_with(
        engine: crate::process::PreemptSnapshot,
    ) -> super::super::userpreempt::Snapshot {
        let (ticks, eois, spurious, isr_evidence, need_resched) =
            crate::arch::x86_64::exceptions::userpreempt::snapshot();
        super::super::userpreempt::Snapshot {
            ticks,
            eois,
            spurious,
            isr_evidence,
            need_resched,
            engine,
        }
    }
}

#[cfg(all(
    feature = "qemu-user-preempt-test",
    not(feature = "qemu-unified-sched-test")
))]
impl super::super::userpreempt::Gates for UserPreemptGates {
    fn install(&mut self) -> bool {
        use crate::arch::x86_64::interrupts::active_apic_mapping::APIC_MMIO_WINDOW_BASE;
        crate::arch::x86_64::exceptions::userpreempt::install(APIC_MMIO_WINDOW_BASE)
    }
    fn arm(&mut self) -> bool {
        crate::arch::x86_64::exceptions::userpreempt::arm()
    }
    fn execute(
        &mut self,
        arm_timer: &mut dyn FnMut() -> bool,
        close_timer: &mut dyn FnMut() -> bool,
    ) -> super::super::userpreempt::Snapshot {
        let engine = crate::execution::execute_preempt(arm_timer, close_timer);
        Self::snapshot_with(engine)
    }
    fn snapshot(&mut self) -> super::super::userpreempt::Snapshot {
        Self::snapshot_with(crate::process::PreemptSnapshot::default())
    }
    fn close(&mut self) -> bool {
        crate::arch::x86_64::exceptions::userpreempt::close()
    }
    fn remove(&mut self) -> bool {
        crate::arch::x86_64::exceptions::userpreempt::remove()
    }
    fn retain(&mut self) {
        crate::arch::x86_64::exceptions::userpreempt::retain()
    }
}

// NV-01a gate/engine adapter: UM-02b timer ownership in
// exceptions, unified engine in orchestrator user_process
// (context installed before the transaction, schedpol buffer
// verified by the adapter caller).
#[cfg(feature = "qemu-unified-sched-test")]
struct UnifiedGates {
    buffer_physical_base: u64,
}

#[cfg(feature = "qemu-unified-sched-test")]
impl UnifiedGates {
    fn snapshot_with(engine: crate::unified::UnifiedSnapshot) -> super::super::unified::Snapshot {
        let (ticks, eois, spurious, isr_evidence, need_resched) =
            crate::arch::x86_64::exceptions::userpreempt::snapshot();
        super::super::unified::Snapshot {
            ticks,
            eois,
            spurious,
            isr_evidence,
            need_resched,
            engine,
        }
    }
}

#[cfg(feature = "qemu-unified-sched-test")]
impl super::super::unified::Gates for UnifiedGates {
    fn install(&mut self) -> bool {
        use crate::arch::x86_64::interrupts::active_apic_mapping::APIC_MMIO_WINDOW_BASE;
        crate::arch::x86_64::exceptions::userpreempt::install(APIC_MMIO_WINDOW_BASE)
    }
    fn arm(&mut self) -> bool {
        crate::arch::x86_64::exceptions::userpreempt::arm()
    }
    fn execute(
        &mut self,
        arm_timer: &mut dyn FnMut() -> bool,
        close_timer: &mut dyn FnMut() -> bool,
    ) -> super::super::unified::Snapshot {
        let engine =
            crate::execution::execute_unified(self.buffer_physical_base, arm_timer, close_timer);
        Self::snapshot_with(engine)
    }
    fn snapshot(&mut self) -> super::super::unified::Snapshot {
        Self::snapshot_with(crate::unified::UnifiedSnapshot::default())
    }
    fn close(&mut self) -> bool {
        crate::arch::x86_64::exceptions::userpreempt::close()
    }
    fn remove(&mut self) -> bool {
        crate::arch::x86_64::exceptions::userpreempt::remove()
    }
    fn retain(&mut self) {
        crate::arch::x86_64::exceptions::userpreempt::retain()
    }
}

// The ordinary path permits only a sticky Accessed transition. The
// one written leaf of an isolated device probe requires exact A+D.
#[inline(never)]
fn clear_word(word: &AtomicU64, expected: u64) -> Result<u8, Error> {
    if expected & (PRESENT | DIRTY) != PRESENT {
        return Err(FAILED);
    }
    let retries = match word.compare_exchange(expected, 0, Ordering::AcqRel, Ordering::Acquire) {
        Ok(_) => 0,
        Err(value) if expected & ACCESSED == 0 && value == expected | ACCESSED => {
            word.compare_exchange(value, 0, Ordering::AcqRel, Ordering::Acquire)
                .map_err(|_| FAILED)?;
            1
        }
        Err(_) => return Err(FAILED),
    };
    if word.load(Ordering::Acquire) != 0 {
        return Err(FAILED);
    }
    Ok(retries)
}

// The only callers below use a verified, privately owned path or its
// unique root entry. No pointer or reference escapes this operation.
fn clear(
    reader: &AuditedPathReader<'_>,
    table: u64,
    level: u8,
    index: usize,
    expected: u64,
) -> Result<u8, Error> {
    let observed = reader.load(table, level, index)?;
    if observed & !ACCESSED != expected {
        return Err(FAILED);
    }
    // SAFETY: load verified level, bounds and alignment in the current
    // audited inventory. The zone retains even already detached tables.
    let page = unsafe { reader.direct_map.mapped_page_entries(table) }.map_err(|_| FAILED)?;
    // SAFETY: same aligned writable word. IF is clear on the only BSP.
    let word = unsafe { AtomicU64::from_ptr(page.as_ptr().add(index)) };
    // Once observed set, Accessed must never regress to zero before CAS.
    clear_word(word, observed)
}

// Inventory deduplicates frames. Count the actual edges before changing
// anything so a second path cannot lose a shared mapping.
fn audit_edges(
    reader: &AuditedPathReader<'_>,
    frames: &[u64],
    root: u64,
    base: u64,
    mask: u64,
    linked: usize,
) -> Result<(), Error> {
    let mut seen = 0u8;
    for record in reader.tables {
        let level = record.level();
        if level == 1 {
            continue;
        }
        let table = record.physical_address();
        // SAFETY: fresh inventory with RW/S/NX HHDM audit, no live borrows.
        let entries =
            unsafe { reader.direct_map.mapped_page_entries(table) }.map_err(|_| FAILED)?;
        for slot in 0..PAGE_TABLE_ENTRY_COUNT {
            // SAFETY: the complete in-bounds page remains mapped throughout.
            let entry = unsafe { load_table_word(entries, slot) }?;
            if entry & (PRESENT | HUGE_PAGE) != PRESENT {
                continue;
            }
            let Some(i) = frames.iter().position(|&pa| pa == entry & mask) else {
                continue;
            };
            let source = if i == 0 { root } else { frames[i - 1] };
            if level as usize != 4 - i
                || source != table
                || slot != page_table_index(base, level)
                || seen & (1 << i) != 0
                || entry & !ACCESSED != frames[i] | PRESENT | WRITABLE | NX_BIT
            {
                return Err(FAILED);
            }
            seen |= 1 << i;
        }
    }
    if seen != (1 << linked) - 1 {
        return Err(FAILED);
    }
    Ok(())
}

// The three interior flush cuts also exercise a later teardown pause.
// The two endpoint cancellations and one clean control drain in one pass.
const PAUSE_AFTER: usize = if cfg!(feature = "qemu-exception-test") {
    1
} else if cfg!(feature = "qemu-ist-test") {
    2
} else if cfg!(feature = "qemu-cr3-rollback-test") {
    3
} else if cfg!(feature = "qemu-hhdm-nx-rollback-test") {
    4
} else if cfg!(feature = "qemu-buddy-capacity-free-blocks-test") {
    5
} else {
    0
};

fn leaf_word(fresh: &PreparedActiveApicTransaction, i: usize) -> Result<u64, Error> {
    let (page, token) = fresh.evidence.page_at(i).ok_or(FAILED)?;
    Ok(page.physical_base() | PRESENT | WRITABLE | NX_BIT | token.pat_index().leaf_flags_4k())
}

// ADR-058. Discovery writes only IOREGSEL. Never take
// a reference to MMIO or expose either pointer outside this transaction.
#[cfg(feature = "qemu-ioapic-discovery-test")]
unsafe fn sample_ioapic() -> Result<(Option<(u32, u32)>, u32), Error> {
    use crate::arch::x86_64::interrupts::active_apic_mapping::APIC_MMIO_WINDOW_BASE;
    use core::ptr::{read_volatile, without_provenance, without_provenance_mut, write_volatile};

    const IO: usize = (APIC_MMIO_WINDOW_BASE + PAGE_BYTES) as usize;
    let selector = without_provenance_mut::<u32>(IO);
    let data = without_provenance::<u32>(IO + 0x10);
    // SAFETY: the caller has proved the unique UC q35 page and exclusive
    // BSP access. IOREGSEL and IOWIN are aligned 32-bit registers outside
    // Rust allocations. The selector is readable and contains eight bits.
    let saved = unsafe { read_volatile(selector) };
    if saved > 0xff {
        return Err(FAILED);
    }
    // SAFETY: same mapping and ownership. No early exit after a write
    // until we have attempted restoration. Never read a stale selection.
    let (result, restored) = unsafe {
        write_volatile(selector, 0);
        let result = if read_volatile(selector) == 0 {
            let id = read_volatile(data);
            write_volatile(selector, 1);
            if read_volatile(selector) == 1 {
                Some((id, read_volatile(data)))
            } else {
                None
            }
        } else {
            None
        };
        write_volatile(selector, saved);
        (result, read_volatile(selector))
    };
    if restored != saved {
        return Err(FAILED);
    }
    if let Some((id, version)) = result {
        serial::write_str("[APIC-LIVE-IOAPIC-READ] saved=");
        serial::write_dec_u64(saved as u64);
        serial::write_str(" id_raw=");
        serial::write_hex_u64(id as u64);
        serial::write_str(" version_raw=");
        serial::write_hex_u64(version as u64);
        serial::write_str(" restored=");
        serial::write_dec_u64(restored as u64);
        serial::write_str(" selector_writes=3 data_reads=2 data_writes=0\r\n");
    }
    Ok((result, saved))
}

#[cfg(any(
    feature = "qemu-ioapic-discovery-test",
    feature = "qemu-lapic-restore-test",
    feature = "qemu-lapic-countdown-test",
    feature = "qemu-lapic-calibration-test",
    feature = "qemu-lapic-prediction-test",
    feature = "qemu-lapic-expiry-test",
    feature = "qemu-lapic-delivery-prep-test",
    feature = "qemu-lapic-delivery-test",
    feature = "qemu-lapic-periodic-test",
    feature = "qemu-kernel-sched-test",
    feature = "qemu-kernel-sched-policy-test",
    feature = "qemu-user-preempt-test"
))]
fn clear_written_leaf(
    reader: &AuditedPathReader<'_>,
    table: u64,
    fresh: &PreparedActiveApicTransaction,
) -> Result<u8, Error> {
    // This constant is fixed at compile time. The device images are mutually exclusive.
    const SLOT: usize = if cfg!(any(
        feature = "qemu-lapic-restore-test",
        feature = "qemu-lapic-countdown-test",
        feature = "qemu-lapic-calibration-test",
        feature = "qemu-lapic-prediction-test",
        feature = "qemu-lapic-expiry-test",
        feature = "qemu-lapic-delivery-prep-test",
        feature = "qemu-lapic-delivery-test",
        feature = "qemu-lapic-periodic-test",
        feature = "qemu-kernel-sched-test",
        feature = "qemu-kernel-sched-policy-test",
        feature = "qemu-user-preempt-test"
    )) {
        0
    } else {
        1
    };
    let expected = leaf_word(fresh, SLOT)? | ACCESSED | DIRTY;
    if reader.load(table, 1, SLOT)? != expected {
        return Err(FAILED);
    }
    // SAFETY: load proved the level, slot and alignment in the audited
    // held table. The sole BSP retains the same writable HHDM mapping.
    let page = unsafe { reader.direct_map.mapped_page_entries(table) }.map_err(|_| FAILED)?;
    // SAFETY: the previous borrow ended, and the checked slot is in bounds.
    let word = unsafe { AtomicU64::from_ptr(page.as_ptr().add(SLOT)) };
    word.compare_exchange(expected, 0, Ordering::AcqRel, Ordering::Acquire)
        .map_err(|_| FAILED)?;
    if word.load(Ordering::Acquire) != 0 {
        return Err(FAILED);
    }
    Ok(0)
}

// The cursor is private to this owner and stack. Only a successful CAS
// followed by an exact zero readback advances it. Never infer it from RAM.
#[derive(Default)]
struct Progress {
    #[cfg(feature = "qemu-ioapic-discovery-test")]
    selector_written: bool,
    #[cfg(any(
        feature = "qemu-lapic-restore-test",
        feature = "qemu-lapic-countdown-test",
        feature = "qemu-lapic-calibration-test",
        feature = "qemu-lapic-prediction-test",
        feature = "qemu-lapic-expiry-test",
        feature = "qemu-lapic-delivery-prep-test",
        feature = "qemu-lapic-delivery-test",
        feature = "qemu-lapic-periodic-test",
        feature = "qemu-kernel-sched-test",
        feature = "qemu-kernel-sched-policy-test",
        feature = "qemu-user-preempt-test"
    ))]
    timer_written: bool,
    cleared: usize,
    retries: u8,
}

enum Drain {
    Paused,
    Complete,
}

#[inline(never)]
fn drain(
    reader: &AuditedPathReader<'_>,
    fresh: &PreparedActiveApicTransaction,
    frames: &[u64],
    parent: PageTableParentSlot,
    progress: &mut Progress,
    pause_after: usize,
) -> Result<Drain, Error> {
    let leaves = fresh.window.page_count();
    while progress.cleared < leaves + frames.len() {
        let step = progress.cleared;
        let retries = if step < leaves {
            #[cfg(feature = "qemu-ioapic-discovery-test")]
            let written = step == 1 && progress.selector_written;
            #[cfg(any(
                feature = "qemu-lapic-restore-test",
                feature = "qemu-lapic-countdown-test",
                feature = "qemu-lapic-calibration-test",
                feature = "qemu-lapic-prediction-test",
                feature = "qemu-lapic-expiry-test",
                feature = "qemu-lapic-delivery-prep-test",
                feature = "qemu-lapic-delivery-test",
                feature = "qemu-lapic-periodic-test",
                feature = "qemu-kernel-sched-test",
                feature = "qemu-kernel-sched-policy-test",
                feature = "qemu-user-preempt-test"
            ))]
            let written = step == 0 && progress.timer_written;
            #[cfg(any(
                feature = "qemu-ioapic-discovery-test",
                feature = "qemu-lapic-restore-test",
                feature = "qemu-lapic-countdown-test",
                feature = "qemu-lapic-calibration-test",
                feature = "qemu-lapic-prediction-test",
                feature = "qemu-lapic-expiry-test",
                feature = "qemu-lapic-delivery-prep-test",
                feature = "qemu-lapic-delivery-test",
                feature = "qemu-lapic-periodic-test",
                feature = "qemu-kernel-sched-test",
                feature = "qemu-kernel-sched-policy-test",
                feature = "qemu-user-preempt-test"
            ))]
            if written {
                clear_written_leaf(reader, frames[2], fresh)?
            } else {
                clear(reader, frames[2], 1, step, leaf_word(fresh, step)?)?
            }
            #[cfg(not(any(
                feature = "qemu-ioapic-discovery-test",
                feature = "qemu-lapic-restore-test",
                feature = "qemu-lapic-countdown-test",
                feature = "qemu-lapic-calibration-test",
                feature = "qemu-lapic-prediction-test",
                feature = "qemu-lapic-expiry-test",
                feature = "qemu-lapic-delivery-prep-test",
                feature = "qemu-lapic-delivery-test",
                feature = "qemu-lapic-periodic-test",
                feature = "qemu-kernel-sched-test",
                feature = "qemu-kernel-sched-policy-test",
                feature = "qemu-user-preempt-test"
            )))]
            clear(reader, frames[2], 1, step, leaf_word(fresh, step)?)?
        } else {
            // Never unlink a table until its entire page reads zero.
            let i = leaves + frames.len() - step - 1;
            let level = (3 - i) as u8;
            for index in 0..PAGE_TABLE_ENTRY_COUNT {
                if reader.load(frames[i], level, index)? != 0 {
                    return Err(FAILED);
                }
            }
            let source = if i == 0 {
                parent.table_physical_address
            } else {
                frames[i - 1]
            };
            let index = page_table_index(fresh.window.base().value(), level + 1);
            clear(
                reader,
                source,
                level + 1,
                index,
                frames[i] | PRESENT | WRITABLE | NX_BIT,
            )?
        };
        progress.retries += retries;
        progress.cleared += 1;
        if progress.cleared == pause_after {
            return Ok(Drain::Paused);
        }
    }
    Ok(Drain::Complete)
}

// Recheck the *whole* prefix and suffix, including tables no longer in
// the active inventory. Acquiring a second alias or a stray entry, even
// outside the target slots, must prevent any further CAS or reclamation.
#[inline(never)]
fn audit_partial(
    reader: &AuditedPathReader<'_>,
    active: &PageTableInspector<'_>,
    fresh: &PreparedActiveApicTransaction,
    frames: &[u64],
    cleared: usize,
    linked: usize,
) -> Result<(), Error> {
    let window = fresh.window;
    for guard in [window.leading_guard(), window.trailing_guard()] {
        if active.translate(guard).map_err(|_| FAILED)?.is_some() {
            return Err(FAILED);
        }
    }
    for i in 0..window.page_count() {
        let va = window.page_at(i).ok_or(FAILED)?;
        let pa = fresh.evidence.page_at(i).ok_or(FAILED)?.0.physical_base();
        let mut aliases = [PageTableLeafRecord::EMPTY; 1];
        let n = active
            .collect_physical_aliases(pa, PAGE_BYTES, &mut aliases)
            .map_err(|_| FAILED)?;
        if i < cleared {
            if n != 0 || active.translate(va).map_err(|_| FAILED)?.is_some() {
                return Err(FAILED);
            }
        } else if n != 1
            || aliases[0].virtual_base() != va.value()
            || aliases[0].table_physical_address() != frames[2]
            || aliases[0].entry_index() != i
            || aliases[0].raw_entry() & !ACCESSED != leaf_word(fresh, i)?
        {
            return Err(FAILED);
        }
    }
    audit_words(reader, fresh, frames, cleared, linked)
}

// Check all retained pages both on cancellation (zero clears) and when
// resuming a partial teardown. An absent entry must be exactly zero.
#[inline(never)]
pub(super) fn audit_words(
    reader: &AuditedPathReader<'_>,
    fresh: &PreparedActiveApicTransaction,
    frames: &[u64],
    cleared: usize,
    linked: usize,
) -> Result<(), Error> {
    let window = fresh.window;
    for (i, &pa) in frames.iter().enumerate() {
        let level = (3 - i) as u8;
        if reader
            .tables
            .iter()
            .any(|t| t.physical_address() == pa && t.level() == level)
            != (i < linked)
        {
            return Err(FAILED);
        }
        // SAFETY: zone ownership and both WB aliases were just verified
        // even for detached frames. No writer runs during this audit.
        let entries = unsafe { reader.direct_map.mapped_page_entries(pa) }.map_err(|_| FAILED)?;
        for slot in 0..PAGE_TABLE_ENTRY_COUNT {
            let expected = if level == 1 && slot >= cleared && slot < window.page_count() {
                leaf_word(fresh, slot)?
            } else if i + 1 < linked && slot == page_table_index(window.base().value(), level) {
                frames[i + 1] | PRESENT | WRITABLE | NX_BIT
            } else {
                0
            };
            // SAFETY: aligned, bounded loads from the same retained page.
            let word = unsafe { load_table_word(entries, slot) }?;
            if word != expected && (expected == 0 || word != expected | ACCESSED) {
                return Err(FAILED);
            }
        }
    }
    Ok(())
}

// Take the transaction by value. No error, even after a partial leaf
// removal, can propagate through the normal Buddy release path.
#[inline(never)]
pub(in super::super) fn cycle<
    'frames,
    'plans,
    T: PhysicalFrameToken,
    B: PhysicalFrameBackend<FrameToken = T>,
>(
    mut owner: UnpublishedApicTransaction<'frames, 'plans, T, B>,
    candidate: ApicMmioCandidate,
    active: &PageTableInspector<'_>,
    direct: &DirectMapView,
    storage: &mut [PageTableFrameRecord],
    zone: (u64, u64),
    access: &ParentAccess,
    checkpoint: impl FnOnce(),
) -> UnpublishedApicTransaction<'frames, 'plans, T, B> {
    if let Err(error) = try_cycle(
        &mut owner, candidate, active, direct, storage, zone, access, checkpoint,
    ) {
        owner.halt_retained(error);
    }
    owner
}

#[inline(never)]
fn try_cycle<T: PhysicalFrameToken, B: PhysicalFrameBackend<FrameToken = T>>(
    owner: &mut UnpublishedApicTransaction<'_, '_, T, B>,
    candidate: ApicMmioCandidate,
    active: &PageTableInspector<'_>,
    direct: &DirectMapView,
    storage: &mut [PageTableFrameRecord],
    zone: (u64, u64),
    access: &ParentAccess,
    checkpoint: impl FnOnce(),
) -> Result<(), Error> {
    // Finish the private probe first. Reuse its buffers, never its plans.
    owner.verify_detached(access, candidate, active, direct, storage)?;
    let base = &owner.retained.baseline;
    let held = &owner.held[..owner.retained.frames.len()];
    let frames = &owner.retained.frame_addresses[..held.len()];
    owner.pre.fill_with(|| None);
    let fresh = prepare_active_transaction(candidate, active, direct, storage, owner.pre)?;
    if fresh.baseline() != *base || fresh.window.page_count() != 2 || frames.len() != 3 {
        return Err(FAILED);
    }
    let checked = audit_offline_entries(&fresh, held, &owner.retained.frame_addresses, direct)?;
    owner.post.fill_with(|| None);
    build_window_plans(owner.post, base.window, base.tlb_state)?;
    if !covers_window(owner.post, base.window, base.tlb_state) {
        return Err(FAILED);
    }
    let pre = invalidate_private_window(candidate, base, owner.pre)?;
    let live = publish(
        owner,
        candidate,
        active,
        direct,
        storage,
        &fresh,
        zone,
        checked.entries,
        pre,
        checkpoint,
    )?;
    let reader = AuditedPathReader {
        direct_map: direct,
        tables: &storage[..live.tables],
    };
    let parent = base.target_path.first_missing_parent().ok_or(FAILED)?;
    if live.access != *access
        || reader.parent_alias(active, base)? != live.access
        || live.installed != frames[0] | PRESENT | WRITABLE | NX_BIT
    {
        return Err(FAILED);
    }
    let mask = ((1u64 << active.physical_address_bits()) - 1) & !(PAGE_BYTES - 1);
    audit_edges(
        &reader,
        frames,
        active.root_physical_address(),
        base.window.base().value(),
        mask,
        frames.len(),
    )?;
    owner.audit_zone()?;
    verify_cpu_state(candidate, base.pat, base.paging_state, base.tlb_state)?;
    owner.pre.fill_with(|| None);
    let count = build_window_plans(owner.pre, base.window, base.tlb_state)?;
    if count != pre || !covers_window(owner.pre, base.window, base.tlb_state) {
        return Err(FAILED);
    }
    #[cfg(feature = "qemu-lapic-version-test")]
    {
        use crate::arch::x86_64::interrupts::active_apic_mapping::APIC_MMIO_WINDOW_BASE;

        // ADR-057. Page zero must still describe the q35 Local APIC.
        // Only the scalar may survive unmap. Never retry a device read.
        let (local, _) = fresh.evidence.page_at(0).ok_or(FAILED)?;
        if CANCEL_AFTER.is_some()
            || PAUSE_AFTER != 0
            || owner.lapic_version.is_some()
            || fresh.window.base().value() != APIC_MMIO_WINDOW_BASE
            || local.physical_base() != 0xfee0_0000
        {
            return Err(FAILED);
        }
        verify_cpu_state(candidate, base.pat, base.paging_state, base.tlb_state)?;
        const VERSION: usize = APIC_MMIO_WINDOW_BASE as usize + 0x30;
        // SAFETY: publish audited this exact UC alias and both guards,
        // then completed the live proof. The BSP has IF clear and retains
        // every table. q35 implements this aligned read-only u32 register
        // outside Rust allocations. No reference or device handle escapes.
        let raw =
            unsafe { core::ptr::read_volatile(core::ptr::without_provenance::<u32>(VERSION)) };
        owner.lapic_version = Some(raw);
        verify_cpu_state(candidate, base.pat, base.paging_state, base.tlb_state)?;
        serial::write_str("[APIC-LIVE-VERSION-READ] offset=0x30 bytes=4 reads=1 writes=0 raw=");
        serial::write_hex_u64(raw as u64);
        serial::write_str("\r\n");
    }
    let mut progress = Progress::default();
    #[cfg(feature = "qemu-lapic-isr-test")]
    {
        use crate::arch::x86_64::interrupts::{
            active_apic_mapping::APIC_MMIO_WINDOW_BASE,
            active_apic_transaction::{
                isr::{InService, OFFSETS},
                timer,
            },
            apic_discovery::LocalApicVersion,
        };

        // ADR-062. B.1 just verified this page and the uninterrupted owner.
        // An unsupported version skips the reads and follows normal teardown.
        if LocalApicVersion::decode(owner.lapic_version.ok_or(FAILED)?).is_ok() {
            if owner.lapic_isr.is_some() || !owner.frame_tokens_complete() {
                return Err(FAILED);
            }
            verify_cpu_state(candidate, base.pat, base.paging_state, base.tlb_state)?;
            let words = OFFSETS.map(|offset| {
                let address = APIC_MMIO_WINDOW_BASE as usize + offset;
                // SAFETY: these eight aligned u32 ISR registers lie inside
                // the live UC page. Only the BSP runs, with IF clear. No
                // pointer escapes this read. No device register is written.
                unsafe { core::ptr::read_volatile(core::ptr::without_provenance::<u32>(address)) }
            });
            verify_cpu_state(candidate, base.pat, base.paging_state, base.tlb_state)?;
            owner.lapic_isr = Some(InService::decode(&words));
            for (offset, word) in OFFSETS.into_iter().zip(words) {
                serial::write_str("[APIC-LIVE-ISR-READ] offset=");
                serial::write_hex_u64(offset as u64);
                serial::write_str(" bytes=4 reads=1 writes=0 raw=");
                serial::write_hex_u64(word as u64);
                serial::write_str("\r\n");
            }

            // ADR-063. Reuse the live window only for an idle ISR. Defer
            // rejection of device data until ordinary cleanup has finished.
            if owner.lapic_isr == Some(InService::Idle) {
                if owner.lapic_timer.is_some() || !owner.frame_tokens_complete() {
                    return Err(FAILED);
                }
                verify_cpu_state(candidate, base.pat, base.paging_state, base.tlb_state)?;
                let sample = timer::OFFSETS.map(|offset| {
                    let address = APIC_MMIO_WINDOW_BASE as usize + offset;
                    // SAFETY: fixed, aligned 32-bit timer and IRR registers
                    // on the same audited UC page. IF is clear on the only
                    // BSP and the mapping owner retains every frame.
                    unsafe {
                        core::ptr::read_volatile(core::ptr::without_provenance::<u32>(address))
                    }
                });
                verify_cpu_state(candidate, base.pat, base.paging_state, base.tlb_state)?;
                owner.lapic_timer = Some(timer::decode(&sample));
                #[cfg(feature = "qemu-lapic-restore-test")]
                {
                    use crate::arch::x86_64::interrupts::active_apic_transaction::masked_restore;
                    use core::ptr::{
                        read_volatile, without_provenance, without_provenance_mut, write_volatile,
                    };
                    const BASE: usize = APIC_MMIO_WINDOW_BASE as usize;
                    // SAFETY: the same live UC page and held frames cover all offsets.
                    // Only LVTT can be written. Both values keep delivery masked.
                    // Any failed readback halts with the mapping and tokens retained.
                    if !masked_restore::probe(
                        &sample,
                        &words,
                        |offset| unsafe { read_volatile(without_provenance::<u32>(BASE + offset)) },
                        |value| unsafe {
                            write_volatile(without_provenance_mut::<u32>(BASE + 0x320), value)
                        },
                    ) {
                        return Err(FAILED);
                    }
                    progress.timer_written = true;
                    verify_cpu_state(candidate, base.pat, base.paging_state, base.tlb_state)?;
                }
                #[cfg(any(
                    feature = "qemu-lapic-countdown-test",
                    feature = "qemu-lapic-calibration-test",
                    feature = "qemu-lapic-prediction-test",
                    feature = "qemu-lapic-expiry-test",
                    feature = "qemu-lapic-delivery-prep-test",
                    feature = "qemu-lapic-delivery-test",
                    feature = "qemu-lapic-periodic-test",
                    feature = "qemu-kernel-sched-test",
                    feature = "qemu-kernel-sched-policy-test",
                    feature = "qemu-user-preempt-test"
                ))]
                let measured = {
                    #[cfg(feature = "qemu-lapic-calibration-test")]
                    use crate::arch::x86_64::interrupts::active_apic_transaction::calibration as probe;
                    #[cfg(feature = "qemu-lapic-delivery-test")]
                    use crate::arch::x86_64::interrupts::active_apic_transaction::delivery as probe;
                    #[cfg(feature = "qemu-lapic-delivery-prep-test")]
                    use crate::arch::x86_64::interrupts::active_apic_transaction::delivery_prep as probe;
                    #[cfg(feature = "qemu-lapic-expiry-test")]
                    use crate::arch::x86_64::interrupts::active_apic_transaction::expiry as probe;
                    #[cfg(feature = "qemu-lapic-countdown-test")]
                    use crate::arch::x86_64::interrupts::active_apic_transaction::masked_countdown as probe;
                    #[cfg(feature = "qemu-lapic-periodic-test")]
                    use crate::arch::x86_64::interrupts::active_apic_transaction::periodic as probe;
                    #[cfg(feature = "qemu-lapic-prediction-test")]
                    use crate::arch::x86_64::interrupts::active_apic_transaction::prediction as probe;
                    #[cfg(feature = "qemu-kernel-sched-test")]
                    use crate::arch::x86_64::interrupts::active_apic_transaction::sched as probe;
                    #[cfg(all(
                        feature = "qemu-kernel-sched-policy-test",
                        not(feature = "qemu-unified-sched-test")
                    ))]
                    use crate::arch::x86_64::interrupts::active_apic_transaction::schedpol as probe;
                    #[cfg(feature = "qemu-unified-sched-test")]
                    use crate::arch::x86_64::interrupts::active_apic_transaction::unified as probe;
                    #[cfg(all(
                        feature = "qemu-user-preempt-test",
                        not(feature = "qemu-unified-sched-test")
                    ))]
                    use crate::arch::x86_64::interrupts::active_apic_transaction::userpreempt as probe;
                    use core::ptr::{
                        read_volatile, without_provenance, without_provenance_mut, write_volatile,
                    };
                    const BASE: usize = APIC_MMIO_WINDOW_BASE as usize;
                    // SAFETY: same audited UC mapping, held tokens, IF clear and sole BSP.
                    // The private probe reads aligned registers and its only write
                    // capabilities are the initial count and, for expiry, LVTT
                    // values that both keep the mask set. Delivery (WP06-13)
                    // periodic (TM-01), sched (KS-01a) and sched-policy (KS-01b) additionally
                    // write SVR/LVT/LVTT
                    // inside their armed windows and restore every value
                    // before returning.
                    let result = probe::probe(
                        #[cfg(any(
                            feature = "qemu-lapic-calibration-test",
                            feature = "qemu-lapic-prediction-test",
                            feature = "qemu-lapic-expiry-test",
                            feature = "qemu-lapic-delivery-prep-test",
                            feature = "qemu-lapic-delivery-test",
                            feature = "qemu-lapic-periodic-test",
                            feature = "qemu-kernel-sched-test",
                            feature = "qemu-kernel-sched-policy-test",
                            feature = "qemu-user-preempt-test"
                        ))]
                        candidate.clock,
                        #[cfg(any(
                            feature = "qemu-lapic-calibration-test",
                            feature = "qemu-lapic-prediction-test",
                            feature = "qemu-lapic-expiry-test",
                            feature = "qemu-lapic-delivery-prep-test",
                            feature = "qemu-lapic-delivery-test",
                            feature = "qemu-lapic-periodic-test",
                            feature = "qemu-kernel-sched-test",
                            feature = "qemu-kernel-sched-policy-test",
                            feature = "qemu-user-preempt-test"
                        ))]
                        crate::arch::x86_64::pm_clock::Clock::read_port,
                        &sample,
                        &words,
                        |offset| unsafe { read_volatile(without_provenance::<u32>(BASE + offset)) },
                        #[cfg(not(any(
                            feature = "qemu-lapic-delivery-test",
                            feature = "qemu-lapic-periodic-test",
                            feature = "qemu-kernel-sched-test",
                            feature = "qemu-kernel-sched-policy-test",
                            feature = "qemu-user-preempt-test"
                        )))]
                        |value| unsafe {
                            write_volatile(without_provenance_mut::<u32>(BASE + 0x380), value)
                        },
                        #[cfg(any(
                            feature = "qemu-lapic-delivery-test",
                            feature = "qemu-lapic-periodic-test",
                            feature = "qemu-kernel-sched-test",
                            feature = "qemu-kernel-sched-policy-test",
                            feature = "qemu-user-preempt-test"
                        ))]
                        |offset, value| unsafe {
                            write_volatile(without_provenance_mut::<u32>(BASE + offset), value)
                        },
                        #[cfg(feature = "qemu-lapic-expiry-test")]
                        |value| unsafe {
                            write_volatile(without_provenance_mut::<u32>(BASE + 0x320), value)
                        },
                        #[cfg(feature = "qemu-lapic-delivery-prep-test")]
                        crate::arch::x86_64::exceptions::probe_delivery_gates,
                        #[cfg(feature = "qemu-lapic-delivery-test")]
                        &mut DeliveryGates,
                        #[cfg(feature = "qemu-lapic-periodic-test")]
                        &mut PeriodicGates,
                        #[cfg(feature = "qemu-kernel-sched-test")]
                        &mut SchedGates {
                            hhdm_offset: direct.offset(),
                            buffer_physical_base: crate::sched::verify_buffer(
                                active,
                                direct.offset(),
                            )
                            .unwrap_or(0),
                        },
                        #[cfg(all(
                            feature = "qemu-kernel-sched-policy-test",
                            not(feature = "qemu-unified-sched-test")
                        ))]
                        &mut SchedpolGates {
                            hhdm_offset: direct.offset(),
                            buffer_physical_base: crate::schedpol::verify_buffer(
                                active,
                                direct.offset(),
                            )
                            .unwrap_or(0),
                        },
                        #[cfg(all(
                            feature = "qemu-user-preempt-test",
                            not(feature = "qemu-unified-sched-test")
                        ))]
                        &mut UserPreemptGates,
                        #[cfg(feature = "qemu-unified-sched-test")]
                        &mut UnifiedGates {
                            buffer_physical_base: crate::schedpol::verify_buffer(
                                active,
                                direct.offset(),
                            )
                            .unwrap_or(0),
                        },
                    );
                    #[cfg(any(
                        feature = "qemu-lapic-delivery-test",
                        feature = "qemu-lapic-periodic-test",
                        feature = "qemu-kernel-sched-test",
                        feature = "qemu-kernel-sched-policy-test",
                        feature = "qemu-user-preempt-test"
                    ))]
                    let result = result.map_err(|failure| {
                        failure.report();
                        FAILED
                    })?;
                    #[cfg(not(any(
                        feature = "qemu-lapic-delivery-test",
                        feature = "qemu-lapic-periodic-test",
                        feature = "qemu-kernel-sched-test",
                        feature = "qemu-kernel-sched-policy-test",
                        feature = "qemu-user-preempt-test"
                    )))]
                    #[cfg(not(feature = "qemu-lapic-expiry-test"))]
                    let result = result.ok_or(FAILED)?;
                    #[cfg(feature = "qemu-lapic-expiry-test")]
                    let result = result.ok_or(Error::MaskedExpiryFailed)?;
                    progress.timer_written = true;
                    verify_cpu_state(candidate, base.pat, base.paging_state, base.tlb_state)?;
                    result
                };
                for (offset, raw) in timer::OFFSETS.into_iter().zip(sample) {
                    serial::write_str("[APIC-LIVE-TIMER-READ] offset=");
                    serial::write_hex_u64(offset as u64);
                    serial::write_str(" bytes=4 reads=1 writes=0 raw=");
                    serial::write_hex_u64(raw as u64);
                    serial::write_str("\r\n");
                }
                #[cfg(any(
                    feature = "qemu-lapic-calibration-test",
                    feature = "qemu-lapic-prediction-test",
                    feature = "qemu-lapic-expiry-test",
                    feature = "qemu-lapic-delivery-prep-test",
                    feature = "qemu-lapic-delivery-test",
                    feature = "qemu-lapic-periodic-test",
                    feature = "qemu-kernel-sched-test",
                    feature = "qemu-kernel-sched-policy-test",
                    feature = "qemu-user-preempt-test"
                ))]
                measured.report();
                #[cfg(feature = "qemu-lapic-countdown-test")]
                {
                    serial::write_str("[APIC-LIVE-COUNTDOWN] masked=1 initial=2147483647 first=");
                    serial::write_dec_u64(measured.first as u64);
                    serial::write_str(" last=");
                    serial::write_dec_u64(measured.last as u64);
                    serial::write_str(" samples=");
                    serial::write_dec_u64(measured.samples as u64);
                    serial::write_str(" writes=2 stopped=1 restored=1 hardware_eoi=0\r\n");
                }
            }
        }
    }
    #[cfg(any(
        feature = "qemu-lapic-countdown-test",
        feature = "qemu-lapic-calibration-test",
        feature = "qemu-lapic-prediction-test",
        feature = "qemu-lapic-expiry-test",
        feature = "qemu-lapic-delivery-prep-test",
        feature = "qemu-lapic-delivery-test",
        feature = "qemu-lapic-periodic-test",
        feature = "qemu-kernel-sched-test",
        feature = "qemu-kernel-sched-policy-test",
        feature = "qemu-user-preempt-test"
    ))]
    if !progress.timer_written {
        return Err(FAILED);
    }
    #[cfg(feature = "qemu-lapic-restore-test")]
    {
        if !progress.timer_written {
            return Err(FAILED);
        }
        serial::write_str("[APIC-LIVE-RESTORE] lvtt=0x10040 restored=0x10000 writes=2 readbacks=21 armed=0 hardware_eoi=0\r\n");
    }
    #[cfg(feature = "qemu-ioapic-discovery-test")]
    {
        use crate::arch::x86_64::interrupts::apic_discovery::LocalApicVersion;

        // Reject a bad B.1 result after normal cleanup without touching
        // the IOAPIC. Only the uninterrupted profile can reach this site.
        if LocalApicVersion::decode(owner.lapic_version.ok_or(FAILED)?).is_ok() {
            let registry = candidate.registry();
            let resource = registry.io_apic(0).ok_or(FAILED)?;
            if registry.io_apic_count() != 1
                || resource.page().physical_base() != 0xfec0_0000
                || resource.id() > 15
                || fresh.evidence.page_at(1).ok_or(FAILED)?.0 != resource.page()
                || reader.load(frames[2], 1, 1)? & !ACCESSED != leaf_word(&fresh, 1)?
                || owner.ioapic_sample.is_some()
            {
                return Err(FAILED);
            }
            verify_cpu_state(candidate, base.pat, base.paging_state, base.tlb_state)?;
            // SAFETY: page one is the unique audited IOAPIC. The fixed
            // window and guards are live, IF is clear, no AP is online,
            // and the owner still holds all three frames. No other code
            // touches this selector between the save and restore.
            let (sample, _saved) = unsafe { sample_ioapic() }?;
            owner.ioapic_sample = sample;
            progress.selector_written = true;
            verify_cpu_state(candidate, base.pat, base.paging_state, base.tlb_state)?;
            #[cfg(feature = "qemu-ioapic-mask-test")]
            if let Some(raw) = sample {
                // SAFETY: the same verified UC alias and owner remain live.
                // IOREGSEL was restored and no other CPU or IRQ can intervene.
                unsafe { mask::run(registry, raw, _saved) }?;
                verify_cpu_state(candidate, base.pat, base.paging_state, base.tlb_state)?;
            }
        }
    }
    if let Drain::Paused = drain(&reader, &fresh, frames, parent, &mut progress, PAUSE_AFTER)? {
        // Only the explicit pause is resumable. Any error here or in the
        // second pass goes directly to halt_retained with all tokens.
        let cleared = progress.cleared;
        if !(1..=5).contains(&cleared) || cleared != PAUSE_AFTER {
            return Err(FAILED);
        }
        let linked = frames.len() - cleared.saturating_sub(fresh.window.page_count());
        owner.check_unlinked()?;
        owner.audit_zone()?;
        verify_cpu_state(candidate, base.pat, base.paging_state, base.tlb_state)?;
        let n = active.inventory_table_frames(storage).map_err(|_| FAILED)?;
        if n != live.tables - frames.len() + linked {
            return Err(FAILED);
        }
        let tables = &storage[..n];
        audit_active_table_hhdm(active, direct, tables)?;
        audit_table_aliases(active, direct, base.pat, zone, frames)?;
        let refreshed = AuditedPathReader {
            direct_map: direct,
            tables,
        };
        let root = active.root_physical_address();
        if refreshed.parent_alias(active, base)? != live.access {
            return Err(FAILED);
        }
        let entry = refreshed.load(root, 4, parent.entry_index as usize)?;
        if (linked == 0 && entry != 0) || (linked != 0 && entry & !ACCESSED != live.installed) {
            return Err(FAILED);
        }
        audit_edges(
            &refreshed,
            frames,
            root,
            base.window.base().value(),
            mask,
            linked,
        )?;
        audit_partial(&refreshed, active, &fresh, frames, cleared, linked)?;
        owner.pre.fill_with(|| None);
        if build_window_plans(owner.pre, base.window, base.tlb_state)? != count
            || !covers_window(owner.pre, base.window, base.tlb_state)
        {
            return Err(FAILED);
        }
        verify_cpu_state(candidate, base.pat, base.paging_state, base.tlb_state)?;
        if !matches!(
            drain(&refreshed, &fresh, frames, parent, &mut progress, 0)?,
            Drain::Complete
        ) {
            return Err(FAILED);
        }
        serial::write_str("[APIC-LIVE-RESUMED] cleared=");
        serial::write_dec_u64(cleared as u64);
        serial::write_str(" remaining=");
        serial::write_dec_u64((progress.cleared - cleared) as u64);
        serial::write_str(" active_tables=");
        serial::write_dec_u64(n as u64);
        serial::write_str(" checked_words=1536 held_tokens=3 attempts=1\r\n");
    }
    if progress.cleared != 5 {
        return Err(FAILED);
    }
    // A zero root does not retire cached translations. Always start a
    // fresh batch after the fifth clear and retain the owner through the
    // independent absence checks below. Offset the two test cuts so that
    // reusing the post-install cursor cannot accidentally pass a profile.
    let invalidated = if let Some(install_cut) = CANCEL_AFTER {
        if count != 4 || install_cut > count {
            return Err(FAILED);
        }
        let cut = (install_cut + 2) % (count + 1);
        let batch = invalidation::Batch::new(candidate, base, owner.pre).advance(cut)?;
        let prefix = batch.completed();
        if prefix != cut {
            return Err(FAILED);
        }
        serial::write_str("[APIC-LIVE-UNMAP-PAUSED] cleared=5 prefix=");
        serial::write_dec_u64(prefix as u64);
        serial::write_str(" held_tokens=3\r\n");

        // Walk RAM only. An absent software mapping is evidence for
        // continuing invalidation, never permission to return frames.
        owner.verify_detached(access, candidate, active, direct, storage)?;
        audit_table_aliases(active, direct, base.pat, zone, frames)?;
        let detached = AuditedPathReader {
            direct_map: direct,
            tables: &storage[..base.report.active_table_frame_count() as usize],
        };
        audit_partial(&detached, active, &fresh, frames, progress.cleared, 0)?;
        let total = batch.finish()?;
        if total != count {
            return Err(FAILED);
        }
        serial::write_str("[APIC-LIVE-UNMAP-FLUSH] prefix=");
        serial::write_dec_u64(prefix as u64);
        serial::write_str(" suffix=");
        serial::write_dec_u64((total - prefix) as u64);
        serial::write_str(" total=4 root_zero=1 zero_entries=1536 held_tokens=3\r\n");
        total
    } else {
        invalidate_private_window(candidate, base, owner.pre)?
    };
    if invalidated != count {
        return Err(FAILED);
    }
    // Reacquire the entire mapping plan, including the registry's physical
    // alias audit, while the zone and all frame tokens are still borrowed.
    owner.post.fill_with(|| None);
    let restored = prepare_active_transaction(candidate, active, direct, storage, owner.post)?;
    if restored.baseline() != *base || restored.report.alias_record_count() != 0 {
        return Err(FAILED);
    }
    audit_table_aliases(active, direct, base.pat, zone, frames)?;
    owner.verify_detached(access, candidate, active, direct, storage)?;
    serial::write_str("[APIC-LIVE-UNMAPPED] leaves=2 parents=3 zero_entries=1536 retries=");
    serial::write_dec_u64(progress.retries as u64);
    serial::write_str(" unmap_invlpg=");
    serial::write_dec_u64(invalidated as u64);
    serial::write_str(" tables_restored=");
    serial::write_dec_u64(restored.report.active_table_frame_count() as u64);
    serial::write_str(" target_aliases=0 guards=2 held_tokens=3 root_zero=1 cpu_unchanged=1\r\n");
    Ok(())
}
