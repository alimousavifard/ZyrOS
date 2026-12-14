// SPDX-License-Identifier: MIT OR Apache-2.0
//! Read-only CPU discovery and early descriptor-table bring-up.

use crate::arch;
use crate::arch::x86_64::debugcon;
use crate::boot::diagnostics::report_bootstrap_stack_checkpoint;

#[derive(Clone, Copy)]
pub(crate) struct CpuBootstrapState {
    pub(crate) features: arch::x86_64::cpu::CpuFeatures,
    pub(crate) boot_apic_id: u32,
    pub(crate) physical_address_bits: u8,
    pub(crate) limine_base_revision: u64,
}

/// Initialize serial output, capture CPU capabilities, and install the
/// bootstrap descriptor tables/IST1 before memory ownership is established.
pub(crate) fn initialize(stack_start: u64, stack_end: u64) -> CpuBootstrapState {
    arch::x86_64::serial::initialize();
    debugcon::write_str("[DEBUG] COM1_INITIALIZED\r\n");

    report_bootstrap_stack_checkpoint("post_cpu_serial_init", stack_start, stack_end);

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
    report_bootstrap_stack_checkpoint("post_cpu_discovery", stack_start, stack_end);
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
    arch::x86_64::serial::write_str(" pat=");
    arch::x86_64::serial::write_dec_u64(cpu_features.pat() as u64);
    arch::x86_64::serial::write_str(" physical_bits=");
    arch::x86_64::serial::write_dec_u64(boot_cpu.physical_address_bits() as u64);
    arch::x86_64::serial::write_str(" linear_bits=");
    arch::x86_64::serial::write_dec_u64(boot_cpu.linear_address_bits() as u64);
    arch::x86_64::serial::write_str("\r\n");
    debugcon::write_str("[DEBUG] ZYROS_CPU_DISCOVERY_CAPTURED\r\n");

    if cpu_features.pat() {
        // SAFETY: the bootstrap kernel runs at CPL 0 on the same logical
        // processor from which the CPUID feature snapshot was captured.
        match unsafe { arch::x86_64::pat::PatSnapshot::capture(cpu_features) } {
            Ok(snapshot) => {
                arch::x86_64::serial::write_str("[CPU-PAT] available=1 raw=");
                arch::x86_64::serial::write_hex_u64(snapshot.raw());
                arch::x86_64::serial::write_str(" uc_index=");
                match snapshot.uncacheable_index() {
                    Some(index) => {
                        arch::x86_64::serial::write_dec_u64(index.value() as u64);
                    }
                    None => arch::x86_64::serial::write_str("none"),
                }
                arch::x86_64::serial::write_str("\r\n");
                debugcon::write_str("[DEBUG] ZYROS_PAT_MSR_CAPTURED\r\n");
            }
            Err(error) => {
                arch::x86_64::serial::write_str("[WARN] PAT discovery failed: ");
                arch::x86_64::serial::write_str(error.as_str());
                arch::x86_64::serial::write_str("\r\n");
                debugcon::write_str("[DEBUG] ZYROS_PAT_MSR_UNAVAILABLE\r\n");
            }
        }
    } else {
        arch::x86_64::serial::write_str("[CPU-PAT] available=0\r\n");
        debugcon::write_str("[DEBUG] ZYROS_PAT_UNSUPPORTED\r\n");
    }

    if !arch::x86_64::activation_readiness::test_contract() {
        arch::x86_64::serial::write_str(
            "[FAIL] Activation-readiness decision contract test failed.\r\n",
        );
        debugcon::write_str("[DEBUG] ZYROS_ACTIVATION_READINESS_CONTRACT_FAILED\r\n");
        arch::x86_64::halt_forever();
    }
    arch::x86_64::serial::write_str(
        "[ OK ] Activation-readiness decision and CR3 encoding contract test passed\r\n",
    );
    debugcon::write_str("[DEBUG] ZYROS_ACTIVATION_READINESS_CONTRACT_PASSED\r\n");

    if !arch::x86_64::descriptor_tables::test_descriptor_contract() {
        arch::x86_64::serial::write_str(
            "[FAIL] Kernel GDT/TSS descriptor encoding contract test failed.\r\n",
        );
        debugcon::write_str("[DEBUG] ZYROS_DESCRIPTOR_TABLE_CONTRACT_FAILED\r\n");
        arch::x86_64::halt_forever();
    }
    arch::x86_64::serial::write_str(
        "[ OK ] Kernel GDT/TSS descriptor encoding contract test passed\r\n",
    );
    debugcon::write_str("[DEBUG] ZYROS_DESCRIPTOR_TABLE_CONTRACT_PASSED\r\n");

    report_bootstrap_stack_checkpoint("post_cpu_contract_tests", stack_start, stack_end);

    let limine_base_revision = match super::limine::loaded_base_revision() {
        Some(revision) => revision,
        None => {
            arch::x86_64::serial::write_str(
                "[FAIL] Limine base revision 5 or newer was not acknowledged by the bootloader.\r\n",
            );
            debugcon::write_str("[DEBUG] ZYROS_LIMINE_BASE_REVISION_FAILED\r\n");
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
        debugcon::write_str("[DEBUG] ZYROS_DESCRIPTOR_TABLES_FAILED\r\n");
        arch::x86_64::halt_forever();
    }
    arch::x86_64::serial::write_str("[ OK ] ZyrOS-owned GDT installed and TSS loaded\r\n");
    debugcon::write_str("[DEBUG] ZYROS_DESCRIPTOR_TABLES_INSTALLED\r\n");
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
    debugcon::write_str("[DEBUG] ZYROS_DOUBLE_FAULT_IST1_CONFIGURED\r\n");

    report_bootstrap_stack_checkpoint("post_cpu_descriptor_setup", stack_start, stack_end);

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

    CpuBootstrapState {
        features: cpu_features,
        boot_apic_id: boot_cpu.topology().apic_id(),
        physical_address_bits: boot_cpu.physical_address_bits(),
        limine_base_revision,
    }
}
