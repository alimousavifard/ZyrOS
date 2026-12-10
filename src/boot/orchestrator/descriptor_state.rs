// SPDX-License-Identifier: MIT OR Apache-2.0
//! Capture the active descriptor-register and TSS state before reservation audit.

use crate::arch;
use crate::arch::x86_64::{
    activation::{DescriptorTableRegister, TaskStateSegment},
    paging_inspect::PageTableInspector,
};

/// Immutable evidence about the descriptor state inherited by the kernel.
pub(super) struct DescriptorStateEvidence {
    pub(super) idtr: DescriptorTableRegister,
    pub(super) gdtr: DescriptorTableRegister,
    pub(super) cs_selector: u16,
    pub(super) ss_selector: u16,
    pub(super) tr_selector: u16,
    pub(super) ldtr_selector: u16,
    pub(super) current_tss: Option<TaskStateSegment>,
}

/// Capture descriptor state once while the active boot environment is stable.
///
/// This phase only reads descriptor registers and validates the active TSS.
/// It does not mutate descriptor tables, page tables, reservations or allocator
/// ownership.
#[inline(never)]
pub(super) fn capture(
    page_table_inspector: &PageTableInspector<'_>,
) -> DescriptorStateEvidence {
    if !arch::x86_64::activation::test_task_state_segment_descriptor_contract() {
        arch::x86_64::serial::write_str(
            "[FAIL] Task State Segment descriptor contract test failed.\r\n",
        );
        arch::x86_64::debugcon::write_str("[DEBUG] ZYROS_TSS_DESCRIPTOR_TEST_FAILED\r\n");
        arch::x86_64::halt_forever();
    }
    arch::x86_64::serial::write_str(
        "[ OK ] Limine entry-state and TSS descriptor decoding contract test passed\r\n",
    );
    arch::x86_64::debugcon::write_str("[DEBUG] ZYROS_TSS_DESCRIPTOR_TEST_PASSED\r\n");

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
        arch::x86_64::debugcon::write_str(
            "[DEBUG] ZYROS_BOOTLOADER_RECLAIM_READINESS_FAILED\r\n",
        );
        arch::x86_64::halt_forever();
    }

    let current_tss = match unsafe {
        arch::x86_64::activation::inspect_active_task_state_segment(page_table_inspector, gdtr)
    } {
        Ok(tss) => tss,
        Err(error) => {
            arch::x86_64::serial::write_str("[FAIL] Active task-state segment inspection: ");
            arch::x86_64::serial::write_str(error.as_str());
            arch::x86_64::serial::write_str("\r\n");
            arch::x86_64::debugcon::write_str(
                "[DEBUG] ZYROS_BOOTLOADER_RECLAIM_READINESS_FAILED\r\n",
            );
            arch::x86_64::halt_forever();
        }
    };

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
        arch::x86_64::debugcon::write_str("[DEBUG] ZYROS_TSS_INSPECTION_FAILED\r\n");
        arch::x86_64::halt_forever();
    }

    DescriptorStateEvidence {
        idtr,
        gdtr,
        cs_selector,
        ss_selector,
        tr_selector,
        ldtr_selector,
        current_tss,
    }
}
