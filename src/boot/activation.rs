// SPDX-License-Identifier: MIT OR Apache-2.0
//! Boot-time validation helpers for detached address-space activation.

use crate::arch::x86_64::debugcon;
use crate::{arch, memory};

pub(crate) fn candidate_range_matches_active(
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

pub(crate) fn candidate_hhdm_frame_is_safe(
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

pub(crate) fn append_critical_range_or_halt(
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
        debugcon::write_str("[DEBUG] ZYROS_COMPLETE_KERNEL_ADDRESS_SPACE_FAILED\r\n");
        arch::x86_64::halt_forever();
    }
}
