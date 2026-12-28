// SPDX-License-Identifier: MIT OR Apache-2.0
//! Single-BSP kernel boot orchestration.
//!
//! This module owns the top-level boot lifecycle. Hardware entry ABI and
//! panic handling stay in the crate root; staged boot mechanisms remain in
//! their dedicated sibling modules.

mod activation_readiness;
mod apic_resources;
mod buddy_capacity_fallback;
mod buddy_commit;
#[cfg(feature = "qemu-buddy-page-table-test")]
mod buddy_experiment;
mod buddy_planning;
mod buddy_rehearsal;
mod candidate_hhdm;
mod candidate_page_table;
#[cfg(not(feature = "qemu-cr3-rollback-test"))]
mod cr3_gate;
#[cfg(feature = "qemu-cr3-rollback-test")]
mod cr3_retention_audit;
#[cfg(feature = "qemu-cr3-rollback-test")]
mod cr3_rollback;
#[cfg(feature = "qemu-cr3-sustained-test")]
mod cr3_sustained;
mod critical_mapping_inventory;
mod descriptor_state;
mod detached_lifecycle;
mod final_allocator_handoff;
mod frame_smoke_test;
#[cfg(feature = "qemu-kernel-heap-test")]
mod kernel_heap;
#[cfg(feature = "qemu-kernel-threads-test")]
mod kernel_threads;
mod machine_inventory;
mod phases;
mod pmm_preparation;
mod reservation_build;
mod reservation_state;
/// GATE-02a (ADR-084): live production runtime, normal profile
/// only. Every isolated QEMU test feature implies one of the
/// three excluded features (tests/test_runtime_gate.py asserts
/// the implication closure over Cargo.toml), while the
/// telemetry-only normal boot still runs the runtime.
#[cfg(zyros_runtime)]
mod runtime;
mod terminal_checks;
#[cfg(feature = "qemu-user-mode-test")]
pub(crate) mod user_mode;
#[cfg(any(
    feature = "qemu-user-process-test",
    feature = "qemu-user-preempt-test",
    zyros_runtime
))]
use crate::execution as user_process;
pub(crate) use activation_readiness::ActivationReadinessPhaseEvidence;

use self::buddy_rehearsal::BuddyBatchOutcome;
use crate::arch::x86_64::debugcon::write_str as debugcon_write_str;
use crate::arch::x86_64::entry::BOOTSTRAP_STACK_BYTES;
use crate::boot::allocator::allocate_frame_or_halt;
use crate::boot::buddy_handoff::{prepare_buddy_batch_preflight, BuddyBatchPreflightError};
use crate::boot::diagnostics::{
    report_bootstrap_stack_audit_failure, report_bootstrap_stack_checkpoint,
};
use crate::boot::workspaces::{BootWorkspaces, BUDDY_DESCRIPTOR_STORAGE_WORDS};
use crate::{arch, boot, memory};

// The validated handoff between early boot discovery and the post-BootInfo
// orchestration phase. Keep this value compact: BootInfoSnapshot borrows the
// reserved BSS snapshot, and BootWorkspaces contains borrowed static storage.
pub(super) struct CapturedBootState {
    pub(super) workspaces: BootWorkspaces,
    pub(super) boot_info: boot::BootInfoSnapshot,
    pub(super) early_stack_start: u64,
    pub(super) early_stack_end: u64,
    pub(super) limine_base_revision: u64,
}

// One-shot authority for the machine's single boot-time physical-memory domain.
static ZYROS_PHYSICAL_MEMORY_DOMAIN_OWNER: memory::PhysicalMemoryDomainOwner =
    memory::PhysicalMemoryDomainOwner::new();

#[cfg(any(
    all(
        feature = "qemu-buddy-capacity-free-blocks-test",
        feature = "qemu-buddy-capacity-bitmap-test",
    ),
    all(
        feature = "qemu-buddy-capacity-free-blocks-test",
        feature = "qemu-buddy-capacity-prepared-descriptors-test",
    ),
    all(
        feature = "qemu-buddy-capacity-free-blocks-test",
        feature = "qemu-buddy-capacity-committed-descriptors-test",
    ),
    all(
        feature = "qemu-buddy-capacity-bitmap-test",
        feature = "qemu-buddy-capacity-prepared-descriptors-test",
    ),
    all(
        feature = "qemu-buddy-capacity-bitmap-test",
        feature = "qemu-buddy-capacity-committed-descriptors-test",
    ),
    all(
        feature = "qemu-buddy-capacity-prepared-descriptors-test",
        feature = "qemu-buddy-capacity-committed-descriptors-test",
    ),
))]
compile_error!("select at most one Buddy capacity fault-injection feature");

#[cfg(feature = "qemu-buddy-capacity-free-blocks-test")]
const BUDDY_CAPACITY_FAULT_WORKSPACE: Option<&str> = Some("free-blocks");
#[cfg(feature = "qemu-buddy-capacity-bitmap-test")]
const BUDDY_CAPACITY_FAULT_WORKSPACE: Option<&str> = Some("bitmap");
#[cfg(feature = "qemu-buddy-capacity-prepared-descriptors-test")]
const BUDDY_CAPACITY_FAULT_WORKSPACE: Option<&str> = Some("prepared-descriptors");
#[cfg(feature = "qemu-buddy-capacity-committed-descriptors-test")]
const BUDDY_CAPACITY_FAULT_WORKSPACE: Option<&str> = Some("committed-descriptors");
#[cfg(not(any(
    feature = "qemu-buddy-capacity-free-blocks-test",
    feature = "qemu-buddy-capacity-bitmap-test",
    feature = "qemu-buddy-capacity-prepared-descriptors-test",
    feature = "qemu-buddy-capacity-committed-descriptors-test",
)))]
const BUDDY_CAPACITY_FAULT_WORKSPACE: Option<&str> = None;

/// Run the complete single-BSP kernel bootstrap sequence.
///
/// This remains a non-returning, fail-closed orchestration boundary. The real-PMM
/// frame smoke-test phase is delegated to a typed child module; other phases are
/// extracted incrementally without obscuring ownership or rollback boundaries.
pub(crate) fn run() -> ! {
    let boot_workspaces = match BootWorkspaces::acquire() {
        Ok(workspaces) => workspaces,
        Err(error) => {
            arch::x86_64::serial::write_str("[FAIL] Boot workspace acquisition: ");
            arch::x86_64::serial::write_str(error.as_str());
            arch::x86_64::serial::write_str("\r\n");
            debugcon_write_str("[DEBUG] ZYROS_BOOT_WORKSPACES_ACQUIRE_FAILED\r\n");
            arch::x86_64::halt_forever();
        }
    };
    debugcon_write_str("[DEBUG] ZYROS_KERNEL_ENTRY\r\n");

    // SAFETY: the linker script defines both dedicated bootstrap-stack symbols.
    // Reading these linker bounds does not depend on serial or descriptor setup.
    let (early_stack_start, early_stack_end) =
        unsafe { arch::x86_64::kernel_image::bootstrap_stack_bounds() };

    let limine_base_revision =
        boot::cpu_init::initialize(early_stack_start, early_stack_end).limine_base_revision;
    report_bootstrap_stack_checkpoint("post_cpu_init", early_stack_start, early_stack_end);

    let boot_info = boot::capture::capture_and_validate(
        limine_base_revision,
        early_stack_start,
        early_stack_end,
    );
    report_bootstrap_stack_checkpoint("post_boot_info_capture", early_stack_start, early_stack_end);

    let captured_boot_state = CapturedBootState {
        workspaces: boot_workspaces,
        boot_info,
        early_stack_start,
        early_stack_end,
        limine_base_revision,
    };
    phases::run_after_boot_info(captured_boot_state)
}
