import pathlib
import re
import unittest

ROOT = pathlib.Path(__file__).resolve().parents[1]


class ApicBaseSnapshotContractTests(unittest.TestCase):
    def test_module_is_registered_and_read_only(self):
        interrupts = (ROOT / "src/arch/x86_64/interrupts.rs").read_text()
        source = (ROOT / "src/arch/x86_64/interrupts/apic_base.rs").read_text()
        self.assertIn("pub mod apic_base;", interrupts)
        self.assertIn("use super::super::cpu::CpuFeatures;", source)
        self.assertIn("const IA32_APIC_BASE_MSR: u32 = 0x001b;", source)
        self.assertIn('"rdmsr"', source)
        self.assertNotRegex(source, r"\bwrmsr\b")
        self.assertNotRegex(source, r"\bunsafe\s*\{\s*asm!\(\s*\"wrmsr\"")
        self.assertIn("if !features.apic()", source)
        self.assertLess(source.index("if !features.apic()"), source.index("read_ia32_apic_base()"))

    def test_mode_and_reserved_bit_contracts_are_explicit(self):
        source = (ROOT / "src/arch/x86_64/interrupts/apic_base.rs").read_text()
        contract = (ROOT / "src/arch/x86_64/interrupts/apic_base/contract.rs").read_text()
        for required in (
            "ApicBaseMode::Disabled",
            "ApicBaseMode::XApic",
            "ApicBaseMode::X2Apic",
            "InvalidModeCombination",
            "CpuX2ApicUnsupported",
            "ReservedBitsSet",
            "CurrentProcessorNotBootstrapProcessor",
            "MadtAddressMismatch",
            "InvalidPhysicalAddressWidth",
        ):
            self.assertIn(required, source)
        self.assertIn("X2APIC_ENABLE", source)
        self.assertIn("APIC_GLOBAL_ENABLE", source)
        self.assertIn("const APIC_BASE_ADDRESS_MASK: u64 = 0x0000_000f_ffff_f000;", source)
        self.assertIn("APIC_BASE_ADDRESS_MASK | BSP_FLAG", source)
        self.assertIn("1 << 36", contract)
        self.assertIn("1 << 51", contract)
        self.assertIn("1u64 << 35", contract)
        self.assertIn("madt_local_apic_address", source)
        self.assertIn("BASE | BSP | ENABLE | X2APIC", contract)
        self.assertIn("1 << 60", contract)
        self.assertIn("CurrentProcessorNotBootstrapProcessor", contract)

    def test_boot_path_keeps_snapshot_optional_and_does_not_write_hardware(self):
        integration = (ROOT / "src/boot/orchestrator/apic_resources.rs").read_text()
        orchestrator = ((ROOT / "src/boot/orchestrator/mod.rs").read_text() + (ROOT / "src/boot/orchestrator/phases.rs").read_text())
        self.assertIn("apic_base: Option<ApicBaseSnapshot>", integration)
        self.assertIn("ApicBaseSnapshot::capture(", integration)
        self.assertIn("ZYROS_APIC_BASE_SNAPSHOT_CAPTURED", integration)
        self.assertIn("ZYROS_APIC_BASE_SNAPSHOT_UNAVAILABLE", integration)
        self.assertIn("ApicBaseMode::Disabled", integration)
        self.assertIn("ZYROS_APIC_BASE_CONTRACT_PASSED", orchestrator)
        self.assertNotRegex(integration + source_text(), r"\bwrmsr\b")

    def test_wbs_and_decision_record_track_wp03(self):
        wbs = (ROOT / "docs/WORK_BREAKDOWN_STRUCTURE.md").read_text()
        status = (ROOT / "docs/STATUS.md").read_text()
        adr = (ROOT / "docs/decisions/ADR-046-apic-base-mode-snapshot.md").read_text()
        self.assertIn("ZYR.02.01.02.001-WP03", wbs)
        self.assertIn("B2.1 WP03", status)
        self.assertIn("IA32_APIC_BASE", adr)
        self.assertIn("read-only", adr.lower())


def source_text():
    return (ROOT / "src/arch/x86_64/interrupts/apic_base.rs").read_text()


if __name__ == "__main__":
    unittest.main()
