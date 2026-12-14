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
        self.assertIn("const MAX_IO_APICS: usize = 8;", source)
        self.assertIn("[IoApicResource; MAX_IO_APICS]", source)
        self.assertIn("pub const fn is_candidate_only(&self) -> bool", source)
        self.assertIn("pub(crate) fn test_resource_registry_contract()", source)
        contract = (ROOT / "src/arch/x86_64/interrupts/resource_contract.rs").read_text()
        self.assertIn("TooManyIoApics", contract)
        self.assertIn("OVERLAPPING_MEMORY_REGIONS", contract)
        forbidden_patterns = (
            r"\bunsafe\b",
            r"\basm!\s*\(",
            r"\bread_volatile\b",
            r"\bwrite_volatile\b",
            r"\bwrmsr\b",
            r"\brdmsr\b",
            r"\bsti\b",
            r"\bcli\b",
            r"\bVec\s*<",
            r"\bBox\s*<",
        )
        contract = (ROOT / "src/arch/x86_64/interrupts/resource_contract.rs").read_text()
        integration = (ROOT / "src/boot/orchestrator/apic_resources.rs").read_text()
        for pattern in forbidden_patterns:
            self.assertIsNone(re.search(pattern, source + contract + integration, re.IGNORECASE))

    def test_boot_path_uses_cpu_identity_and_memory_map(self):
        cpu = (ROOT / "src/boot/cpu_init.rs").read_text()
        orchestrator = (ROOT / "src/boot/orchestrator/mod.rs").read_text()
        self.assertIn("boot_apic_id: u32", cpu)
        self.assertIn("physical_address_bits: u8", cpu)
        self.assertIn("boot_apic_id: cpu_bootstrap.boot_apic_id", orchestrator)
        self.assertIn("physical_address_bits: cpu_bootstrap.physical_address_bits", orchestrator)
        integration = (ROOT / "src/boot/orchestrator/apic_resources.rs").read_text()
        self.assertIn("mod apic_resources;", orchestrator)
        self.assertIn("apic_resources::report_candidate_registry(", orchestrator)
        self.assertIn("ApicResourceRegistry::from_madt(", integration)
        self.assertIn("boot_info.memory_regions()", integration)
        self.assertIn("candidate_only=1", integration)
        self.assertIn("ZYROS_APIC_RESOURCE_REGISTRY_CAPTURED", integration)
        self.assertIn("ZYROS_APIC_RESOURCE_REGISTRY_UNAVAILABLE", integration)

    def test_runtime_contract_test_is_wired_into_boot(self):
        orchestrator = (ROOT / "src/boot/orchestrator/mod.rs").read_text()
        self.assertIn("interrupts::test_resource_registry_contract()", orchestrator)
        self.assertIn("ZYROS_APIC_RESOURCE_REGISTRY_CONTRACT_PASSED", orchestrator)
        self.assertIn("ZYROS_APIC_RESOURCE_REGISTRY_CONTRACT_FAILED", orchestrator)


if __name__ == "__main__":
    unittest.main()
