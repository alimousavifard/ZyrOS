import pathlib
import re
import unittest

ROOT = pathlib.Path(__file__).resolve().parents[1]


class ApicDiscoveryContractTests(unittest.TestCase):
    def test_module_and_runtime_contract_are_validation_feature_only(self):
        interrupts = (ROOT / "src/arch/x86_64/interrupts.rs").read_text()
        orchestrator = ((ROOT / "src/boot/orchestrator/mod.rs").read_text() + (ROOT / "src/boot/orchestrator/phases.rs").read_text())
        self.assertRegex(
            interrupts,
            r'#\[cfg\(feature = "qemu-buddy-page-table-test"\)\]\s*pub mod apic_discovery;',
        )
        self.assertRegex(
            orchestrator,
            r'#\[cfg\(feature = "qemu-buddy-page-table-test"\)\]\s*if !arch::x86_64::interrupts::test_apic_discovery_contract\(\)',
        )
        self.assertIn("ZYROS_APIC_DISCOVERY_CONTRACT_PASSED", orchestrator)

    def test_decoder_module_has_no_hardware_or_heap_access(self):
        source = (ROOT / "src/arch/x86_64/interrupts/apic_discovery.rs").read_text()
        contract = (ROOT / "src/arch/x86_64/interrupts/apic_discovery/contract.rs").read_text()
        combined = source + "\n" + contract
        for pattern in (
            r"\bunsafe\b",
            r"\basm!\s*\(",
            r"\bread_volatile\b",
            r"\bwrite_volatile\b",
            r"\brdmsr\b",
            r"\bwrmsr\b",
            r"\bVec\b",
            r"alloc::",
        ):
            self.assertIsNone(re.search(pattern, combined, re.IGNORECASE))

    def test_local_apic_version_fields_and_supported_range_are_explicit(self):
        source = (ROOT / "src/arch/x86_64/interrupts/apic_discovery.rs").read_text()
        self.assertIn("LOCAL_APIC_VERSION_ALLOWED_MASK: u32 = 0x01ff_00ff", source)
        self.assertIn("raw & !LOCAL_APIC_VERSION_ALLOWED_MASK", source)
        self.assertIn("version < 0x10 || version > 0x15", source)
        self.assertIn("((raw >> 16) & 0xff) as u8", source)
        self.assertIn("1 << 24", source)

    def test_local_apic_max_lvt_field_includes_bit_23(self):
        source = (ROOT / "src/arch/x86_64/interrupts/apic_discovery.rs").read_text()
        contract = (ROOT / "src/arch/x86_64/interrupts/apic_discovery/contract.rs").read_text()
        self.assertIn("0x01ff_00ff", source)
        self.assertIn("((raw >> 16) & 0xff) as u8", source)
        self.assertIn("LocalApicVersion::decode(0x0080_0010)", contract)
        self.assertIn("bit_23_lvt.max_lvt_entry() != 128", contract)
        self.assertIn("maximum_lvt.max_lvt_entry() != 255", contract)
        self.assertIn("maximum_lvt.lvt_entry_count() != 256", contract)
        self.assertIn("(8u32..=15).chain(25u32..=31)", contract)

    def test_ioapic_fields_versions_and_selector_limit_fail_closed(self):
        source = (ROOT / "src/arch/x86_64/interrupts/apic_discovery.rs").read_text()
        self.assertIn("IO_APIC_ID_82093AA_ALLOWED_MASK: u32 = 0x0f00_0000", source)
        self.assertIn("IO_APIC_ID_PCH_ALLOWED_MASK: u32 = 0x0f00_8000", source)
        self.assertIn("IO_APIC_VERSION_82093AA_ALLOWED_MASK: u32 = 0x00ff_00ff", source)
        self.assertIn("IO_APIC_VERSION_PCH_ALLOWED_MASK: u32 = 0x00ff_80ff", source)
        self.assertIn("0x11 => IO_APIC_VERSION_82093AA_ALLOWED_MASK", source)
        self.assertIn("0x20 => IO_APIC_VERSION_PCH_ALLOWED_MASK", source)
        self.assertIn("MAX_SUPPORTED_IO_APIC_REDIRECTION_ENTRY: u8 = 119", source)
        self.assertIn("max_redirection_entry > MAX_SUPPORTED_IO_APIC_REDIRECTION_ENTRY", source)
        self.assertIn("version == 0x11 && max_redirection_entry != 23", source)

    def test_gsi_ranges_use_checked_inclusive_arithmetic_and_overlap_rejection(self):
        source = (ROOT / "src/arch/x86_64/interrupts/apic_discovery.rs").read_text()
        self.assertIn(".checked_add(snapshot.version().max_redirection_entry() as u32)", source)
        self.assertIn("self.first <= other.last_inclusive && other.first <= self.last_inclusive", source)
        self.assertIn("snapshots.len() != count", source)
        self.assertIn("snapshot.id() != resource.id()", source)
        self.assertIn("GsiRangeOverflow", source)
        self.assertIn("OverlappingGsiRanges", source)

    def test_contract_covers_reserved_versions_identity_overlap_and_overflow(self):
        contract = (ROOT / "src/arch/x86_64/interrupts/apic_discovery/contract.rs").read_text()
        for expected in (
            "test_local_apic_version_decoder",
            "test_io_apic_id_decoder",
            "test_io_apic_version_decoder",
            "test_gsi_range_derivation",
            "0x0077_0020",
            "0x0077_8020",
            "for maximum in 0u32..=119",
            "for maximum in 120u32..=0xff",
            "u32::MAX - 10",
            "u32::MAX - 119",
            "OverlappingGsiRanges",
            "IoApicIdMismatch",
            "IoApicCountMismatch",
            "pch_scratchpad_flag",
            "pch_pin_assertion_register_flag",
        ):
            self.assertIn(expected, contract)

    def test_adr_and_wbs_preserve_gate_boundaries(self):
        adr = (ROOT / "docs/decisions/ADR-048-xapic-ioapic-discovery-safe-initialization.md").read_text()
        wbs = (ROOT / "docs/WORK_BREAKDOWN_STRUCTURE.md").read_text()
        self.assertIn("Gate A.1", adr)
        self.assertIn("Gate A.2", adr)
        self.assertIn("Gate B", adr)
        self.assertIn("first volatile access", adr)
        self.assertIn("ZYR.02.01.02.001-WP05-T001", wbs)
        self.assertIn("ZYR.02.01.02.001-WP05-T008", wbs)


if __name__ == "__main__":
    unittest.main()
