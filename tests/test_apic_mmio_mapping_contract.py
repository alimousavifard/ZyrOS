import pathlib
import re
import unittest

ROOT = pathlib.Path(__file__).resolve().parents[1]


class ApicMmioMappingContractTests(unittest.TestCase):
    def test_mapping_module_is_qemu_only_and_requires_enabled_xapic(self):
        interrupts = (ROOT / "src/arch/x86_64/interrupts.rs").read_text()
        source = (ROOT / "src/arch/x86_64/interrupts/apic_mapping.rs").read_text()
        self.assertIn('#[cfg(feature = "qemu-buddy-page-table-test")]', interrupts)
        self.assertIn("pub mod apic_mapping;", interrupts)
        self.assertIn("apic_base.mode() != ApicBaseMode::XApic", source)
        self.assertIn("ApicBaseMode::XApic", source)
        self.assertIn("apic_base.physical_base() != registry.local_apic_page().physical_base()", source)

    def test_nested_mapping_imports_architecture_siblings_from_x86_parent(self):
        source = (ROOT / "src/arch/x86_64/interrupts/apic_mapping.rs").read_text()
        self.assertIn("use super::super::{", source)
        for module in ("cpu::CpuFeatures", "paging_build::", "paging_inspect::", "pat::"):
            self.assertIn(module, source)
        self.assertNotRegex(
            source,
            r"use super::\s*\{[^}]*\b(cpu|paging_build|paging_inspect|pat)::",
        )

    def test_evidence_binds_every_page_to_one_pat_snapshot(self):
        source = (ROOT / "src/arch/x86_64/interrupts/apic_mapping.rs").read_text()
        self.assertIn("audits.io_apic_count() != registry.io_apic_count()", source)
        self.assertIn("audit.matches(page.physical_base())", source)
        self.assertIn("audit.matches_pat_snapshot(pat_snapshot.raw())", source)
        self.assertIn("audit.pat_index() == uc_index", source)
        self.assertIn("let mut alias_storage = [PageTableLeafRecord::EMPTY; APIC_ALIAS_RECORD_CAPACITY];", source)
        self.assertIsNone(re.search(r"^\s*static\s+", source, re.MULTILINE))
        self.assertNotRegex(source, r"\bVec\b|alloc::")
        self.assertIn("pub(crate) fn page_at(", source)

    def test_mapping_uses_real_mmio_api_and_verifies_uc_supervisor_nx(self):
        source = (ROOT / "src/arch/x86_64/interrupts/apic_mapping.rs").read_text()
        self.assertIn("page_table.map_mmio_4k(", source)
        self.assertIn("PagePermissions::new(true, true, false)", source)
        self.assertIn("translation.pat_index() == audit.pat_index().value()", source)
        self.assertIn("translation.is_writable()", source)
        self.assertIn("!translation.is_executable()", source)
        self.assertIn("!translation.is_user_accessible()", source)
        self.assertIn(".unmap_4k(virtual_address)", source)

    def test_duplicate_failure_rolls_back_and_restores_empty_workspace(self):
        source = (ROOT / "src/arch/x86_64/interrupts/apic_mapping.rs").read_text()
        self.assertIn("PageTableBuildError::EntryAlreadyOccupied", source)
        self.assertIn("rollback_mapped_prefix(", source)
        self.assertIn(".validate_empty_workspace()", source)
        self.assertIn("duplicate_rejection_rollback_verified", source)
        self.assertIn("fresh_alias_audit_verified", source)

    def test_detached_root_never_activates_cr3_or_invalidates_tlb(self):
        source = (ROOT / "src/arch/x86_64/interrupts/apic_mapping.rs").read_text()
        self.assertIn("detached_root == active_root_physical_address", source)
        self.assertIn("tlb_invalidations: 0", source)
        self.assertIn("root is never loaded into CR3", source)
        for pattern in (
            r"\bwrmsr\b",
            r"\bwrite_cr3\b",
            r"\bread_cr3\b",
            r"\binvlpg\b",
            r"\bwrite_volatile\b",
            r"\bread_volatile\b",
            r"\bsti\b",
        ):
            self.assertIsNone(re.search(pattern, source, re.IGNORECASE))

    def test_qemu_experiment_consumes_live_boot_evidence_only(self):
        boot = (ROOT / "src/boot/orchestrator/apic_resources.rs").read_text()
        orchestrator = ((ROOT / "src/boot/orchestrator/mod.rs").read_text() + (ROOT / "src/boot/orchestrator/phases.rs").read_text())
        experiment = (ROOT / "src/arch/x86_64/buddy_page_table.rs").read_text()
        self.assertIn("candidate.mmio_mapping_candidate()", orchestrator)
        self.assertIn("apic_mmio_candidate.as_ref()", orchestrator)
        self.assertIn("active_page_table_frames.as_mut()", orchestrator)
        self.assertIn("apic_mmio_candidate: Option<&ApicMmioCandidate>", experiment)
        self.assertIn("active_page_table_frame_storage: &mut [PageTableFrameRecord]", experiment)
        self.assertIn("fresh_alias_audit_verified()", experiment)
        refresh_inventory_at = experiment.index(".inventory_table_frames(active_page_table_frame_storage)")
        mapping_source = (ROOT / "src/arch/x86_64/interrupts/apic_mapping.rs").read_text()
        self.assertIn("candidate.registry.audit_active_aliases(", mapping_source)
        mapping_at = experiment.index("refresh_and_exercise_detached_mapping(")
        active_nx_commit_at = experiment.index(
            "let nx_rollback_test_verified = match commit_hhdm_nx_transition("
        )
        self.assertLess(active_nx_commit_at, refresh_inventory_at)
        self.assertLess(refresh_inventory_at, mapping_at)
        self.assertIn("PatSnapshot::capture(candidate.cpu_features)", mapping_source)
        self.assertNotIn("MmioAliasAudit::qemu_test_fixture", experiment)
        self.assertIn("ApicMmioCandidate::new(", boot)

    def test_wbs_and_adr_define_wp04_without_authorizing_hardware_access(self):
        wbs = (ROOT / "docs/WORK_BREAKDOWN_STRUCTURE.md").read_text()
        adr = (ROOT / "docs/decisions/ADR-047-detached-apic-mmio-mapping.md").read_text()
        self.assertIn("ZYR.02.01.02.001-WP04", wbs)
        self.assertIn("map_mmio_4k", adr)
        self.assertIn("never loaded into CR3", adr)
        self.assertIn("dereference a mapped APIC/IOAPIC virtual address", adr)
        self.assertIn("zero TLB invalidations", adr)
        qemu = (ROOT / "scripts" / "test-qemu.sh").read_text()
        self.assertIn("fresh_alias_audit=1", qemu)


if __name__ == "__main__":
    unittest.main()
