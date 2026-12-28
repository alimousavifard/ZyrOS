import pathlib
import re
import unittest

ROOT = pathlib.Path(__file__).resolve().parents[1]


class ApicResourceRegistrySourceContractTests(unittest.TestCase):
    def test_registry_is_registered_and_consumes_validated_madt(self):
        module = (ROOT / "src/arch/x86_64/mod.rs").read_text()
        source = (ROOT / "src/arch/x86_64/interrupts.rs").read_text()
        self.assertIn("pub mod interrupts;", module)
        self.assertIn("pub fn from_madt(", source)
        self.assertIn(".processors()", source)
        self.assertIn(".io_apics()", source)
        self.assertIn("processor.apic_id() == boot_apic_id", source)
        self.assertIn("processor.is_enabled()", source)

    def test_registry_fails_closed_on_unsafe_resource_descriptions(self):
        source = (ROOT / "src/arch/x86_64/interrupts.rs").read_text()
        for required in (
            "CpuApicUnsupported",
            "BootProcessorMissingFromMadt",
            "InvalidPhysicalAddressWidth",
            "InvalidMmioAddress",
            "AddressOutsidePhysicalWidth",
            "DuplicateIoApicId",
            "DuplicateGsiBase",
            "DuplicateOrOverlappingIoApicAddress",
            "OverlappingApicResources",
            "InvalidMemoryMap",
            "ResourceOverlapsNonReservedMemory",
        ):
            self.assertIn(required, source)
        self.assertIn("MemoryRegionKind::Reserved", source)
        self.assertIn(".checked_add(PAGE_BYTES)", source)

    def test_registry_is_bounded_and_candidate_only(self):
        source = (ROOT / "src/arch/x86_64/interrupts.rs").read_text()
        contract = (ROOT / "src/arch/x86_64/interrupts/resource_contract.rs").read_text()
        integration = (ROOT / "src/boot/orchestrator/apic_resources.rs").read_text()
        self.assertIn("const MAX_IO_APICS: usize = 8;", source)
        self.assertIn("[IoApicResource; MAX_IO_APICS]", source)
        self.assertIn("pub const fn is_candidate_only(&self) -> bool", source)
        self.assertIn("pub(crate) fn test_resource_registry_contract()", source)
        self.assertIn("TooManyIoApics", contract)
        self.assertIn("OVERLAPPING_MEMORY_REGIONS", contract)
        forbidden_patterns = (
            r"\basm!\s*\(",
            r"\bread_volatile\b",
            r"\bwrite_volatile\b",
            r"\bwrmsr\b",
            r"\bsti\b",
            r"\bcli\b",
            r"\bVec\s*<",
            r"\bBox\s*<",
        )
        for pattern in forbidden_patterns:
            self.assertIsNone(re.search(pattern, source + contract + integration, re.IGNORECASE))

    def test_boot_path_uses_cpu_identity_and_memory_map_without_widening_handoff(self):
        cpu = (ROOT / "src/boot/cpu_init.rs").read_text()
        orchestrator = ((ROOT / "src/boot/orchestrator/mod.rs").read_text() + (ROOT / "src/boot/orchestrator/phases.rs").read_text())
        integration = (ROOT / "src/boot/orchestrator/apic_resources.rs").read_text()
        self.assertIn("let boot_cpu = CpuInfo::detect();", integration)
        self.assertIn("let cpu_features = boot_cpu.features();", integration)
        self.assertIn("cpu_features.apic()", integration)
        self.assertIn("boot_cpu.topology().apic_id()", integration)
        self.assertIn("boot_cpu.physical_address_bits()", integration)
        self.assertIn("mod apic_resources;", orchestrator)
        module_names = [
            line.removeprefix("mod ").removesuffix(";")
            for line in orchestrator.splitlines()
            if line.startswith("mod ") and line.endswith(";")
        ]
        self.assertEqual(module_names, sorted(module_names))
        self.assertIn("apic_resources::capture_candidate_registry(&boot_info)", orchestrator)
        self.assertIn("ApicResourceRegistry::from_madt(", integration)
        self.assertIn("boot_info.memory_regions()", integration)
        self.assertIn("candidate_only=1", integration)
        self.assertIn("ZYROS_APIC_RESOURCE_REGISTRY_CAPTURED", integration)
        self.assertIn("ZYROS_APIC_RESOURCE_REGISTRY_UNAVAILABLE", integration)
        # Keep the original compact CPU/boot handoff contracts intact.
        self.assertIn("pub(crate) struct CpuBootstrapState {\n    pub(crate) limine_base_revision: u64,\n}", cpu)
        self.assertNotIn("boot_apic_id: u32", cpu)
        self.assertNotIn("cpu_features:", orchestrator)

    def test_runtime_contract_test_is_wired_into_boot(self):
        orchestrator = ((ROOT / "src/boot/orchestrator/mod.rs").read_text() + (ROOT / "src/boot/orchestrator/phases.rs").read_text())
        self.assertIn("interrupts::test_resource_registry_contract()", orchestrator)
        self.assertIn("ZYROS_APIC_RESOURCE_REGISTRY_CONTRACT_PASSED", orchestrator)
        self.assertIn("ZYROS_APIC_RESOURCE_REGISTRY_CONTRACT_FAILED", orchestrator)


if __name__ == "__main__":
    unittest.main()
