// SPDX-License-Identifier: MIT OR Apache-2.0
//! Capture and validate the immutable Limine boot-information snapshot.

use super::{acpi, diagnostics, info, BootInfoSnapshot};
use crate::arch;
use crate::arch::x86_64::debugcon;
use crate::boot::diagnostics::report_bootstrap_stack_checkpoint;

/// Capture Limine responses into ZyrOS-owned storage and validate the
/// normalized memory-map, ACPI, and snapshot-copy contracts.
pub(crate) fn capture_and_validate(
    limine_base_revision: u64,
    stack_start: u64,
    stack_end: u64,
) -> BootInfoSnapshot {
    report_bootstrap_stack_checkpoint("boot_info_capture_entry", stack_start, stack_end);
    let boot_info = match unsafe {
        BootInfoSnapshot::capture_from_limine(limine_base_revision, stack_start, stack_end)
    } {
        Ok(snapshot) => snapshot,
        Err(error) => {
            arch::x86_64::serial::write_str("[FAIL] Boot information capture: ");
            arch::x86_64::serial::write_str(error.as_str());
            arch::x86_64::serial::write_str("\r\n");
            debugcon::write_str("[DEBUG] ZYROS_BOOT_INFO_CAPTURE_FAILED\r\n");
            arch::x86_64::halt_forever();
        }
    };

    let hhdm_offset = boot_info.hhdm_offset();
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
    debugcon::write_str("[DEBUG] ZYROS_BOOT_INFO_SNAPSHOT_CAPTURED\r\n");

    match boot_info.acpi_discovery() {
        acpi::AcpiDiscovery::Available(snapshot) => {
            arch::x86_64::serial::write_str("[ACPI-RSDP] available=1 revision=");
            arch::x86_64::serial::write_dec_u64(snapshot.revision() as u64);
            arch::x86_64::serial::write_str(" physical=");
            arch::x86_64::serial::write_hex_u64(snapshot.physical_address());
            arch::x86_64::serial::write_str(" root_kind=");
            arch::x86_64::serial::write_str(snapshot.root_kind().as_str());
            arch::x86_64::serial::write_str(" root_physical=");
            arch::x86_64::serial::write_hex_u64(snapshot.root_physical_address());
            arch::x86_64::serial::write_str("\r\n");
            debugcon::write_str("[DEBUG] ZYROS_ACPI_RSDP_SNAPSHOT_VALIDATED\r\n");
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
            debugcon::write_str("[DEBUG] ZYROS_ACPI_ROOT_TABLE_SNAPSHOT_VALIDATED\r\n");

            let platform = snapshot.platform();
            match platform.madt() {
                Some(madt) => {
                    arch::x86_64::serial::write_str("[ACPI-MADT] available=1 physical=");
                    arch::x86_64::serial::write_hex_u64(madt.physical_address());
                    arch::x86_64::serial::write_str(" revision=");
                    arch::x86_64::serial::write_dec_u64(madt.revision() as u64);
                    arch::x86_64::serial::write_str(" processors=");
                    arch::x86_64::serial::write_dec_u64(madt.processors().len() as u64);
                    arch::x86_64::serial::write_str(" io_apics=");
                    arch::x86_64::serial::write_dec_u64(madt.io_apics().len() as u64);
                    arch::x86_64::serial::write_str(" overrides=");
                    arch::x86_64::serial::write_dec_u64(
                        madt.interrupt_source_overrides().len() as u64,
                    );
                    arch::x86_64::serial::write_str(" unknown_entries=");
                    arch::x86_64::serial::write_dec_u64(madt.unknown_entry_count() as u64);
                    arch::x86_64::serial::write_str(" local_apic=");
                    arch::x86_64::serial::write_hex_u64(madt.local_apic_address());
                    arch::x86_64::serial::write_str(" checksum=valid\r\n");
                    debugcon::write_str("[DEBUG] ZYROS_ACPI_MADT_SNAPSHOT_VALIDATED\r\n");
                }
                None => {
                    arch::x86_64::serial::write_str(
                        "[WARN] ACPI MADT unavailable; APIC and hardware IRQ setup remain disabled\r\n",
                    );
                    debugcon::write_str("[DEBUG] ZYROS_ACPI_MADT_UNAVAILABLE\r\n");
                }
            }
            match platform.fadt() {
                Some(fadt) => {
                    arch::x86_64::serial::write_str("[ACPI-FADT] available=1 physical=");
                    arch::x86_64::serial::write_hex_u64(fadt.physical_address());
                    arch::x86_64::serial::write_str(" revision=");
                    arch::x86_64::serial::write_dec_u64(fadt.revision() as u64);
                    arch::x86_64::serial::write_str(" length=");
                    arch::x86_64::serial::write_dec_u64(fadt.length() as u64);
                    arch::x86_64::serial::write_str(" pm_timer_width=");
                    arch::x86_64::serial::write_dec_u64(fadt.pm_timer_width_bits() as u64);
                    arch::x86_64::serial::write_str(" pm_timer_available=");
                    arch::x86_64::serial::write_dec_u64(
                        fadt.preferred_pm_timer().is_some() as u64,
                    );
                    arch::x86_64::serial::write_str(" hw_reduced=");
                    arch::x86_64::serial::write_dec_u64(
                        fadt.hardware_reduced_acpi() as u64,
                    );
                    arch::x86_64::serial::write_str(" checksum=valid\r\n");
                    debugcon::write_str("[DEBUG] ZYROS_ACPI_FADT_SNAPSHOT_VALIDATED\r\n");
                }
                None => {
                    arch::x86_64::serial::write_str(
                        "[WARN] ACPI FADT unavailable; ACPI PM timer reference is unavailable\r\n",
                    );
                    debugcon::write_str("[DEBUG] ZYROS_ACPI_FADT_UNAVAILABLE\r\n");
                }
            }
        }
        acpi::AcpiDiscovery::Unavailable(error) => {
            arch::x86_64::serial::write_str("[WARN] ACPI discovery unavailable: ");
            arch::x86_64::serial::write_str(error.as_str());
            arch::x86_64::serial::write_str("; APIC and IRQ setup remain disabled\r\n");
            debugcon::write_str("[DEBUG] ZYROS_ACPI_RSDP_UNAVAILABLE\r\n");
        }
    }

    if !acpi::test_rsdp_parser_contract() {
        arch::x86_64::serial::write_str("[FAIL] ACPI RSDP parser contract test failed.\r\n");
        debugcon::write_str("[DEBUG] ZYROS_ACPI_RSDP_PARSER_TEST_FAILED\r\n");
        arch::x86_64::halt_forever();
    }
    arch::x86_64::serial::write_str(
        "[ OK ] ACPI RSDP/root-table parser and ACPI memory-map contract tests passed\r\n",
    );
    debugcon::write_str("[DEBUG] ZYROS_ACPI_RSDP_PARSER_TEST_PASSED\r\n");
    debugcon::write_str("[DEBUG] ZYROS_ACPI_ROOT_TABLE_PARSER_TEST_PASSED\r\n");

    if !acpi::test_platform_table_parser_contract() {
        arch::x86_64::serial::write_str("[FAIL] ACPI MADT/FADT parser contract test failed.\r\n");
        debugcon::write_str("[DEBUG] ZYROS_ACPI_PLATFORM_TABLE_PARSER_TEST_FAILED\r\n");
        arch::x86_64::halt_forever();
    }
    arch::x86_64::serial::write_str(
        "[ OK ] ACPI MADT/FADT bounded parser contract tests passed\r\n",
    );
    debugcon::write_str("[DEBUG] ZYROS_ACPI_PLATFORM_TABLE_PARSER_TEST_PASSED\r\n");

    if !info::test_snapshot_copy_contract() {
        arch::x86_64::serial::write_str("[FAIL] Boot snapshot copy contract test failed.\r\n");
        debugcon::write_str("[DEBUG] ZYROS_BOOT_SNAPSHOT_COPY_TEST_FAILED\r\n");
        arch::x86_64::halt_forever();
    }
    arch::x86_64::serial::write_str("[ OK ] Boot snapshot copy contract test passed\r\n");
    debugcon::write_str("[DEBUG] ZYROS_BOOT_SNAPSHOT_COPY_TEST_PASSED\r\n");

    if !diagnostics::report_memory_map(&boot_info) {
        arch::x86_64::serial::write_str(
            "[FAIL] Could not read a ZyrOS-owned memory-region entry.\r\n",
        );
        debugcon::write_str("[DEBUG] ZYROS_BOOT_SNAPSHOT_READ_FAILED\r\n");
        arch::x86_64::halt_forever();
    }

    boot_info
}
