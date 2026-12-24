import pathlib
import re
import unittest

ROOT = pathlib.Path(__file__).resolve().parents[1]


class ApicActiveWindowPreflightTests(unittest.TestCase):
    def test_module_and_runtime_preflight_are_validation_feature_only(self):
        interrupts = (ROOT / "src/arch/x86_64/interrupts.rs").read_text()
        buddy = (ROOT / "src/boot/orchestrator/buddy_experiment.rs").read_text()
        # GATE-02a: compiled in normal boot for the window
        # constant; the preflight itself stays Buddy-experiment
        # only (asserted via buddy_experiment below).
        self.assertIn("pub mod active_apic_mapping;", interrupts)
        runtime = (ROOT / "src/boot/orchestrator/runtime.rs").read_text()
        self.assertNotIn("preflight_window", runtime)
        self.assertIn("active_apic_mapping::preflight_window", buddy)
        self.assertIn("ZYROS_APIC_ACTIVE_WINDOW_PREFLIGHT_PASSED", buddy)

    def test_window_is_fixed_canonical_high_half_and_bounded(self):
        source = (ROOT / "src/arch/x86_64/interrupts/active_apic_mapping.rs").read_text()
        self.assertIn("APIC_MMIO_WINDOW_BASE: u64 = 0xffff_fe00_0000_0000", source)
        self.assertIn("MAX_APIC_MMIO_PAGES: usize = 1 + super::MAX_IO_APICS", source)
        self.assertIn("LARGE_PAGE_BYTES: u64 = 2 * 1024 * 1024", source)
        self.assertIn("WindowCrossesLargePageBoundary", source)
        self.assertIn("leading_guard", source)
        self.assertIn("trailing_guard", source)

    def test_preflight_revalidates_cpu_state_without_software_pte_writes(self):
        source = (ROOT / "src/arch/x86_64/interrupts/active_apic_mapping.rs").read_text()
        self.assertIn("TlbCpuState::capture()", source)
        self.assertIn("activation::interrupts_enabled()", source)
        self.assertIn("active.root_physical_address()", source)
        self.assertIn("WindowAlreadyMapped", source)
        self.assertIn("software_pte_writes=0", (ROOT / "src/boot/orchestrator/buddy_experiment.rs").read_text())
        self.assertIn("software_pte_writes=0", (ROOT / "scripts/test-qemu.sh").read_text())
        self.assertNotIn("page_table_mutations=0", (ROOT / "src/boot/orchestrator/buddy_experiment.rs").read_text())
        for forbidden in (
            r"write_volatile", r"read_volatile", r"execute_local",
            r"plan_invalidation", r"map_mmio_4k", r"rdmsr", r"wrmsr",
            r"asm!\s*\(", r"\bVec\b", r"alloc::",
        ):
            self.assertIsNone(re.search(forbidden, source, re.IGNORECASE))

    def test_tlb_snapshot_does_not_read_msr(self):
        tlb = (ROOT / "src/arch/x86_64/tlb.rs").read_text()
        start = tlb.index("pub unsafe fn capture() -> Self {")
        end = tlb.index("    /// Construct a deterministic snapshot", start)
        capture = tlb[start:end]
        self.assertIn('"mov {value}, cr3"', capture)
        self.assertIn('"mov {value}, cr4"', capture)
        self.assertIn("activation::pcid_supported()", capture)
        self.assertIn("activation::invpcid_supported()", capture)
        self.assertNotIn("PagingCpuState::capture", capture)
        self.assertNotIn("rdmsr", capture.lower())

    def test_geometry_contract_covers_levels_guards_and_bounds(self):
        source = (ROOT / "src/arch/x86_64/interrupts/active_apic_mapping.rs").read_text()
        for expected in (
            "ApicMmioWindow::new(base, 1, 4)",
            "ApicMmioWindow::new(base, MAX_APIC_MMIO_PAGES, 5)",
            "ApicMmioWindow::new(base, 0, 4).is_err()",
            "MAX_APIC_MMIO_PAGES + 1",
            "ApicMmioWindow::new(base, 1, 3).is_err()",
            "WindowCrossesLargePageBoundary",
        ):
            self.assertIn(expected, source)

    def test_qemu_script_requires_apic_contracts_in_specialized_profiles(self):
        script = (ROOT / "scripts/test-qemu.sh").read_text()
        for marker in (
            "ZYROS_APIC_DISCOVERY_CONTRACT_PASSED",
            "ZYROS_APIC_ACTIVE_WINDOW_CONTRACT_PASSED",
            "ZYROS_APIC_MMIO_DETACHED_MAPPING_PASSED",
            "ZYROS_APIC_ACTIVE_WINDOW_PREFLIGHT_PASSED",
        ):
            self.assertIn(marker, script)
        self.assertIn("Production QEMU profile unexpectedly included", script)

    def test_adr_and_wbs_keep_active_mapping_separate_from_volatile_access(self):
        adr = (ROOT / "docs/decisions/ADR-049-wp05-active-root-apic-window-preflight.md").read_text()
        self.assertIn("Gate A.2.1", adr)
        self.assertIn("No volatile MMIO", adr)
        self.assertIn("Gate A.2.2", adr)
        self.assertIn("Gate B", adr)


if __name__ == "__main__":
    unittest.main()
