// SPDX-License-Identifier: MIT OR Apache-2.0
//! Read-only boot integration for APIC resource discovery and alias auditing.

use crate::arch::x86_64::{
    self,
    cpu::{CpuFeatures, CpuInfo},
    interrupts::{
        apic_base::{ApicBaseMode, ApicBaseSnapshot},
        ApicAliasAuditSet, ApicResourceRegistry, APIC_ALIAS_RECORD_CAPACITY,
    },
    paging_inspect::{PageTableFrameRecord, PageTableInspector, PageTableLeafRecord},
    pat::PatSnapshot,
};
use crate::boot::BootInfoSnapshot;

/// CPU facts and the bounded MADT-derived resource registry captured on the BSP.
#[derive(Clone, Copy)]
pub(super) struct CandidateResources {
    #[cfg(any(
        feature = "qemu-lapic-calibration-test",
        feature = "qemu-lapic-prediction-test",
        feature = "qemu-lapic-expiry-test",
        feature = "qemu-lapic-delivery-prep-test",
        feature = "qemu-lapic-delivery-test",
        feature = "qemu-lapic-periodic-test",
        feature = "qemu-kernel-sched-test",
        feature = "qemu-kernel-sched-policy-test",
        feature = "qemu-user-preempt-test",
        not(any(
            feature = "qemu-buddy-page-table-test",
            feature = "qemu-irq-entry-test",
            feature = "qemu-pm-clock-test"
        ))
    ))]
    clock: x86_64::pm_clock::Clock,
    registry: ApicResourceRegistry,
    cpu_features: CpuFeatures,
    apic_base: Option<ApicBaseSnapshot>,
}

#[cfg(feature = "qemu-buddy-page-table-test")]
impl CandidateResources {
    /// Retain only the stable BSP/resource facts. The active-root alias and PAT
    /// evidence is deliberately refreshed later, immediately before mapping.
    pub(super) fn mmio_mapping_candidate(
        &self,
    ) -> Option<crate::arch::x86_64::interrupts::apic_mapping::ApicMmioCandidate> {
        let apic_base = self.apic_base?;
        crate::arch::x86_64::interrupts::apic_mapping::ApicMmioCandidate::new(
            apic_base,
            self.registry,
            self.cpu_features,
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
            self.clock,
        )
    }
}

/// GATE-02a production runtime inputs (ADR-084): the reconciled
/// xAPIC page, PM clock and CPU features captured at boot. The
/// runtime re-audits aliases/PAT on the production root before
/// publishing; this is identity evidence, not mapping authority.
#[cfg(not(any(
    feature = "qemu-buddy-page-table-test",
    feature = "qemu-irq-entry-test",
    feature = "qemu-pm-clock-test"
)))]
impl CandidateResources {
    pub(super) fn production_runtime_inputs(
        &self,
    ) -> Option<(u64, x86_64::pm_clock::Clock, CpuFeatures)> {
        let apic_base = self.apic_base?;
        if apic_base.mode() != ApicBaseMode::XApic
            || apic_base.physical_base() != self.registry.local_apic_page().physical_base()
            || apic_base.physical_base() == 0
            || apic_base.physical_base() % 4096 != 0
        {
            return None;
        }
        Some((apic_base.physical_base(), self.clock, self.cpu_features))
    }
}

#[inline(never)]
pub(super) fn capture_candidate_registry(
    boot_info: &BootInfoSnapshot,
) -> Option<CandidateResources> {
    // This phase runs on the bootstrap processor after the validated boot-info
    // handoff. Capture immutable CPU identity here instead of widening the
    // long-lived CapturedBootState stack contract.
    let boot_cpu = CpuInfo::detect();
    let cpu_features = boot_cpu.features();

    let Some(madt) = boot_info
        .acpi_discovery()
        .snapshot()
        .and_then(|snapshot| snapshot.platform().madt())
    else {
        x86_64::serial::write_str("[APIC-RESOURCES] available=0 reason=MADT_UNAVAILABLE\r\n");
        x86_64::debugcon::write_str("[DEBUG] ZYROS_APIC_RESOURCE_REGISTRY_UNAVAILABLE\r\n");
        return None;
    };

    match x86_64::interrupts::ApicResourceRegistry::from_madt(
        madt,
        cpu_features.apic(),
        boot_cpu.topology().apic_id(),
        boot_cpu.physical_address_bits(),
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
            x86_64::debugcon::write_str("[DEBUG] ZYROS_APIC_RESOURCE_REGISTRY_CAPTURED\r\n");
            // SAFETY: this runs on the same BSP that supplied the CPUID
            // snapshot. CPUID.APIC is checked before the read-only RDMSR.
            let apic_base = match unsafe {
                ApicBaseSnapshot::capture(
                    cpu_features,
                    boot_cpu.physical_address_bits(),
                    madt.local_apic_address(),
                )
            } {
                Ok(snapshot) => {
                    x86_64::serial::write_str("[APIC-BASE] mode=");
                    x86_64::serial::write_str(snapshot.mode().as_str());
                    x86_64::serial::write_str(" physical_base=");
                    x86_64::serial::write_hex_u64(snapshot.physical_base());
                    x86_64::serial::write_str(" raw=");
                    x86_64::serial::write_hex_u64(snapshot.raw());
                    x86_64::serial::write_str(" bsp=1 madt_reconciliation=match\r\n");
                    x86_64::debugcon::write_str("[DEBUG] ZYROS_APIC_BASE_SNAPSHOT_CAPTURED\r\n");
                    Some(snapshot)
                }
                Err(error) => {
                    x86_64::serial::write_str("[WARN] APIC base snapshot unavailable: ");
                    x86_64::serial::write_str(error.as_str());
                    x86_64::serial::write_str("\r\n");
                    x86_64::debugcon::write_str("[DEBUG] ZYROS_APIC_BASE_SNAPSHOT_UNAVAILABLE\r\n");
                    None
                }
            };
            Some(CandidateResources {
                #[cfg(any(
                    feature = "qemu-lapic-calibration-test",
                    feature = "qemu-lapic-prediction-test",
                    feature = "qemu-lapic-expiry-test",
                    feature = "qemu-lapic-delivery-prep-test",
                    feature = "qemu-lapic-delivery-test",
                    feature = "qemu-lapic-periodic-test",
                    feature = "qemu-kernel-sched-test",
                    feature = "qemu-kernel-sched-policy-test",
                    feature = "qemu-user-preempt-test",
                    not(any(
                        feature = "qemu-buddy-page-table-test",
                        feature = "qemu-irq-entry-test",
                        feature = "qemu-pm-clock-test"
                    ))
                ))]
                clock: x86_64::pm_clock::Clock::from_boot(boot_info)?,
                registry,
                cpu_features,
                apic_base,
            })
        }
        Err(error) => {
            x86_64::serial::write_str("[WARN] APIC resource registry unavailable: ");
            x86_64::serial::write_str(error.as_str());
            x86_64::serial::write_str("\r\n");
            x86_64::debugcon::write_str("[DEBUG] ZYROS_APIC_RESOURCE_REGISTRY_UNAVAILABLE\r\n");
            None
        }
    }
}

/// Audit complete active-root aliases for every candidate APIC page.
///
/// The bounded alias buffer lives in this non-inlined stack frame rather than
/// permanent BSS. If the collector exceeds capacity, no token is returned and
/// normal boot continues with APIC mapping unavailable.
///
/// # Safety
/// `active_page_table_frames` must be the complete validated inventory returned
/// by `machine_inventory::inventory_active_page_tables` for `inspector`. Normal
/// boot remains on the single BSP with interrupts disabled and no page-table or
/// PAT mutation between inventory and completion of this audit.
#[inline(never)]
pub(super) unsafe fn audit_candidate_aliases(
    candidate: &CandidateResources,
    inspector: &PageTableInspector<'_>,
    active_page_table_frames: &[PageTableFrameRecord],
) -> Option<ApicAliasAuditSet> {
    let Some(apic_base) = candidate.apic_base else {
        x86_64::debugcon::write_str("[DEBUG] ZYROS_APIC_ALIAS_AUDIT_UNAVAILABLE\r\n");
        return None;
    };
    if apic_base.mode() == ApicBaseMode::Disabled {
        x86_64::serial::write_str("[APIC-ALIAS] skipped reason=APIC_DISABLED\r\n");
        x86_64::debugcon::write_str("[DEBUG] ZYROS_APIC_ALIAS_AUDIT_UNAVAILABLE\r\n");
        return None;
    }

    // SAFETY: this runs on the same BSP that supplied the CPUID feature
    // snapshot, at CPL 0, and capture() gates RDMSR on CPUID.PAT.
    let pat_snapshot = match unsafe { PatSnapshot::capture(candidate.cpu_features) } {
        Ok(snapshot) => snapshot,
        Err(error) => {
            x86_64::serial::write_str("[WARN] APIC PAT snapshot unavailable: ");
            x86_64::serial::write_str(error.as_str());
            x86_64::serial::write_str("\r\n");
            x86_64::debugcon::write_str("[DEBUG] ZYROS_APIC_ALIAS_AUDIT_UNAVAILABLE\r\n");
            return None;
        }
    };

    let mut alias_storage = [PageTableLeafRecord::EMPTY; APIC_ALIAS_RECORD_CAPACITY];
    let storage_bytes = core::mem::size_of_val(&alias_storage);

    // SAFETY: the caller supplies the complete validated active-table
    // inventory; this boot phase is single-BSP and does not mutate page tables
    // or IA32_PAT while the audit runs.
    let audits = match unsafe {
        candidate.registry.audit_active_aliases(
            inspector,
            active_page_table_frames,
            pat_snapshot,
            &mut alias_storage,
        )
    } {
        Ok(audits) => audits,
        Err(error) => {
            x86_64::serial::write_str("[WARN] APIC active-alias audit unavailable: ");
            x86_64::serial::write_str(error.as_str());
            x86_64::serial::write_str("\r\n");
            x86_64::debugcon::write_str("[DEBUG] ZYROS_APIC_ALIAS_AUDIT_UNAVAILABLE\r\n");
            return None;
        }
    };

    x86_64::serial::write_str("[APIC-ALIAS] local_apic page=");
    x86_64::serial::write_hex_u64(audits.local_apic_audit().physical_start());
    x86_64::serial::write_str(" aliases=");
    x86_64::serial::write_dec_u64(audits.local_apic_alias_count() as u64);
    x86_64::serial::write_str(" pat_uc_index=");
    x86_64::serial::write_dec_u64(audits.local_apic_audit().pat_index().value() as u64);
    x86_64::serial::write_str(" audit=passed\r\n");

    for index in 0..audits.io_apic_count() {
        if let (Some(resource), Some(audit), Some(alias_count)) = (
            candidate.registry.io_apic(index),
            audits.io_apic_audit(index),
            audits.io_apic_alias_count(index),
        ) {
            x86_64::serial::write_str("[APIC-ALIAS] io_apic id=");
            x86_64::serial::write_dec_u64(resource.id() as u64);
            x86_64::serial::write_str(" page=");
            x86_64::serial::write_hex_u64(audit.physical_start());
            x86_64::serial::write_str(" aliases=");
            x86_64::serial::write_dec_u64(alias_count as u64);
            x86_64::serial::write_str(" pat_uc_index=");
            x86_64::serial::write_dec_u64(audit.pat_index().value() as u64);
            x86_64::serial::write_str(" audit=passed\r\n");
        }
    }

    x86_64::serial::write_str("[APIC-ALIAS] inventory_capacity_per_page=");
    x86_64::serial::write_dec_u64(APIC_ALIAS_RECORD_CAPACITY as u64);
    x86_64::serial::write_str(" record_bytes=");
    x86_64::serial::write_dec_u64(core::mem::size_of::<PageTableLeafRecord>() as u64);
    x86_64::serial::write_str(" stack_storage_bytes=");
    x86_64::serial::write_dec_u64(storage_bytes as u64);
    x86_64::serial::write_str(" status=complete\r\n");

    x86_64::debugcon::write_str("[DEBUG] ZYROS_APIC_ALIAS_AUDIT_PASSED\r\n");
    Some(audits)
}
