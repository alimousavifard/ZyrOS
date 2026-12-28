import pathlib
import re
import unittest

ROOT = pathlib.Path(__file__).resolve().parents[1]


class ApicAliasInventoryContractTests(unittest.TestCase):
    def test_audit_requires_a_validated_active_table_inventory(self):
        source = (ROOT / "src/arch/x86_64/interrupts.rs").read_text()
        self.assertIn("active_page_table_frames: &[PageTableFrameRecord]", source)
        self.assertIn("MissingActivePageTableInventory", source)
        self.assertIn("ActivePageTableInventoryMismatch", source)
        self.assertIn("root.physical_address() != inspector.root_physical_address()", source)
        self.assertIn("root.level() != inspector.levels()", source)

    def test_each_apic_page_uses_complete_active_alias_collection(self):
        source = (ROOT / "src/arch/x86_64/interrupts.rs").read_text()
        self.assertIn(".collect_physical_aliases(page.physical_base(), page.byte_length(), alias_storage)", source)
        self.assertIn("PageTableInspectError::PhysicalAliasStorageFull", (ROOT / "src/arch/x86_64/paging_inspect.rs").read_text())
        self.assertIn("audit_alias_records(", source)
        self.assertIn("pat_snapshot.audit_mmio_page_aliases(physical_base, aliases)", source)

    def test_fixed_stack_capacity_fails_closed_without_heap_or_bss_workspace(self):
        integration = (ROOT / "src/boot/orchestrator/apic_resources.rs").read_text()
        source = (ROOT / "src/arch/x86_64/interrupts.rs").read_text()
        self.assertIn("pub(crate) const APIC_ALIAS_RECORD_CAPACITY: usize = 32;", source)
        self.assertIn("APIC_ALIAS_RECORD_CAPACITY", integration)
        self.assertIn("[PageTableLeafRecord::EMPTY; APIC_ALIAS_RECORD_CAPACITY]", integration)
        self.assertIn("AliasStorageUnavailable", source)
        self.assertIn("PageTable(error) => error.as_str()", source)
        for pattern in (r"\bVec\s*<", r"\bBox\s*<", r"\balloc\s*::"):
            self.assertIsNone(re.search(pattern, integration + source, re.IGNORECASE))

    def test_pat_bound_tokens_cover_local_apic_and_all_ioapics(self):
        source = (ROOT / "src/arch/x86_64/interrupts.rs").read_text()
        self.assertIn("local_apic: MmioAliasAudit", source)
        self.assertIn("[Option<MmioAliasAudit>; MAX_IO_APICS]", source)
        self.assertIn("pat_snapshot: PatSnapshot", source)
        self.assertIn("audit_one_apic_page(", source)
        self.assertIn("io_apics[index] = Some(audit)", source)
        self.assertIn("PatError::ConflictingAliasMemoryType", (ROOT / "src/arch/x86_64/interrupts/resource_contract.rs").read_text())
        self.assertIn("PatError::ConflictingAliasPermissions", (ROOT / "src/arch/x86_64/interrupts/resource_contract.rs").read_text())

    def test_boot_runs_alias_audit_after_table_inventory_and_keeps_failure_nonfatal(self):
        orchestrator = ((ROOT / "src/boot/orchestrator/mod.rs").read_text() + (ROOT / "src/boot/orchestrator/phases.rs").read_text())
        integration = (ROOT / "src/boot/orchestrator/apic_resources.rs").read_text()
        inventory_at = orchestrator.index("machine_inventory::inventory_active_page_tables(")
        audit_at = orchestrator.index("apic_resources::audit_candidate_aliases(")
        self.assertLess(inventory_at, audit_at)
        self.assertIn("active_page_table_records,", orchestrator)
        self.assertIn("ZYROS_APIC_ALIAS_AUDIT_PASSED", integration)
        self.assertIn("ZYROS_APIC_ALIAS_AUDIT_UNAVAILABLE", integration)
        self.assertIn("interrupts::test_apic_alias_policy_contract()", orchestrator)
        self.assertIn("ZYROS_APIC_ALIAS_POLICY_CONTRACT_PASSED", orchestrator)

    def test_inventory_completeness_is_an_explicit_unsafe_precondition(self):
        source = (ROOT / "src/arch/x86_64/interrupts.rs").read_text()
        integration = (ROOT / "src/boot/orchestrator/apic_resources.rs").read_text()
        orchestrator = ((ROOT / "src/boot/orchestrator/mod.rs").read_text() + (ROOT / "src/boot/orchestrator/phases.rs").read_text())
        self.assertIn("pub(crate) unsafe fn audit_active_aliases", source)
        self.assertIn("pub(super) unsafe fn audit_candidate_aliases", integration)
        self.assertIn("SAFETY: active_page_table_records is the complete validated slice", orchestrator)
        self.assertIn("let (local_apic, local_apic_alias_count)", source)
        self.assertIn("Ok(ApicAliasAuditSet {", source)

    def test_alias_workspace_is_not_a_persistent_static_allocation(self):
        integration = (ROOT / "src/boot/orchestrator/apic_resources.rs").read_text()
        self.assertNotRegex(integration, r"\bstatic\b")
        self.assertIn("let mut alias_storage = [PageTableLeafRecord::EMPTY; APIC_ALIAS_RECORD_CAPACITY];", integration)
        self.assertIn("#[inline(never)]", integration)

    def test_no_device_register_or_interrupt_activation_is_added(self):
        source = (ROOT / "src/arch/x86_64/interrupts.rs").read_text()
        integration = (ROOT / "src/boot/orchestrator/apic_resources.rs").read_text()
        forbidden = (
            r"\bwrmsr\b",
            r"\bwrite_volatile\b",
            r"\bsti\b",
            r"\bcli\b",
            r"\bPortIo\b",
        )
        for pattern in forbidden:
            self.assertIsNone(re.search(pattern, source + integration, re.IGNORECASE))


if __name__ == "__main__":
    unittest.main()
