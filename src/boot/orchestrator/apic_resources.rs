// SPDX-License-Identifier: MIT OR Apache-2.0
//! Read-only boot integration for the candidate APIC resource registry.

use crate::arch::x86_64;
use crate::boot::BootInfoSnapshot;

#[inline(never)]
pub(super) fn report_candidate_registry(boot_info: &BootInfoSnapshot) {
    // This phase runs on the bootstrap processor after the validated boot-info
    // handoff. Capture immutable CPU identity here instead of widening the
    // long-lived CapturedBootState stack contract.
    let boot_cpu = x86_64::cpu::CpuInfo::detect();
    let cpu_features = boot_cpu.features();
    let boot_apic_id = boot_cpu.topology().apic_id();
    let physical_address_bits = boot_cpu.physical_address_bits();

    let Some(madt) = boot_info
        .acpi_discovery()
        .snapshot()
        .and_then(|snapshot| snapshot.platform().madt())
    else {
        x86_64::serial::write_str(
            "[APIC-RESOURCES] available=0 reason=MADT_UNAVAILABLE\r\n",
        );
        x86_64::debugcon::write_str(
            "[DEBUG] ZYROS_APIC_RESOURCE_REGISTRY_UNAVAILABLE\r\n",
        );
        return;
    };

    match x86_64::interrupts::ApicResourceRegistry::from_madt(
        madt,
        cpu_features.apic(),
        boot_apic_id,
        physical_address_bits,
        boot_info.memory_regions(),
    ) {
        Ok(registry) => {
            x86_64::serial::write_str(
                "[APIC-RESOURCES] available=1 candidate_only=1 local_apic_page=",
            );
            x86_64::serial::write_hex_u64(registry.local_apic_page().physical_base());
            x86_64::serial::write_str(" io_apics=");
            x86_64::serial::write_dec_u64(registry.io_apic_count() as u64);
            x86_64::serial::write_str("\r\n");

            for index in 0..registry.io_apic_count() {
                if let Some(io_apic) = registry.io_apic(index) {
                    x86_64::serial::write_str("[APIC-IOAPIC] index=");
                    x86_64::serial::write_dec_u64(index as u64);
                    x86_64::serial::write_str(" id=");
                    x86_64::serial::write_dec_u64(io_apic.id() as u64);
                    x86_64::serial::write_str(" page=");
                    x86_64::serial::write_hex_u64(io_apic.page().physical_base());
                    x86_64::serial::write_str(" gsi_base=");
                    x86_64::serial::write_dec_u64(io_apic.gsi_base() as u64);
                    x86_64::serial::write_str("\r\n");
                }
            }
            x86_64::debugcon::write_str(
                "[DEBUG] ZYROS_APIC_RESOURCE_REGISTRY_CAPTURED\r\n",
            );
        }
        Err(error) => {
            x86_64::serial::write_str("[WARN] APIC resource registry unavailable: ");
            x86_64::serial::write_str(error.as_str());
            x86_64::serial::write_str("\r\n");
            x86_64::debugcon::write_str(
                "[DEBUG] ZYROS_APIC_RESOURCE_REGISTRY_UNAVAILABLE\r\n",
            );
        }
    }
}
