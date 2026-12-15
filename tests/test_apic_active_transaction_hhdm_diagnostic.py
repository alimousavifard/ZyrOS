import pathlib
import unittest

ROOT = pathlib.Path(__file__).resolve().parents[1]


class ApicActiveTransactionHhdmDiagnosticTests(unittest.TestCase):
    def test_executable_table_alias_remains_a_fail_closed_error(self):
        source = (ROOT / "src/arch/x86_64/interrupts/active_apic_transaction.rs").read_text()
        audit = source[source.index("fn audit_active_table_hhdm("):]
        self.assertIn("ActiveTableHhdmExecutable", source)
        self.assertIn("if permissions.is_executable()", audit)
        self.assertIn("return Err(ActiveApicTransactionPlanError::ActiveTableHhdmExecutable", audit)
        self.assertIn("first_leaf_bytes", source)

    def test_qemu_failure_reports_frame_address_and_mapping_granularity(self):
        source = (ROOT / "src/arch/x86_64/buddy_page_table.rs").read_text()
        self.assertIn("[APIC-ACTIVE-TXN-BLOCKER]", source)
        self.assertIn("first_physical=", source)
        self.assertIn("first_hhdm_virtual=", source)
        self.assertIn("first_leaf_bytes=", source)
        self.assertIn("policy=fail_closed apic_pte_writes=0 apic_tlb_invalidations=0", source)


if __name__ == "__main__":
    unittest.main()
