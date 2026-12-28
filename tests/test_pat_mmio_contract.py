#!/usr/bin/env python3
# SPDX-License-Identifier: MIT OR Apache-2.0
"""Source-level guards for PAT discovery and detached UC MMIO mapping."""

from __future__ import annotations

import unittest
from pathlib import Path

ROOT = Path(__file__).resolve().parents[1]
X86 = ROOT / "src" / "arch" / "x86_64"
PAT = X86 / "pat.rs"
CPU = X86 / "cpu.rs"
PAGING_BUILD = X86 / "paging_build.rs"
PAGING_INSPECT = X86 / "paging_inspect.rs"
CPU_INIT = ROOT / "src" / "boot" / "cpu_init.rs"
ORCHESTRATOR = ROOT / "src" / "boot" / "orchestrator" / "mod.rs"
PHASES = ROOT / "src" / "boot" / "orchestrator" / "phases.rs"  # REF-01 ADR-128
ARCH_MOD = X86 / "mod.rs"


class PatMmioContractTests(unittest.TestCase):
    def test_pat_module_is_registered_and_independent(self) -> None:
        self.assertIn("pub mod pat;", ARCH_MOD.read_text(encoding="utf-8"))
        self.assertTrue(PAT.is_file())
        source = PAT.read_text(encoding="utf-8")
        for forbidden in ("Vec<", "Box<", "alloc::", "extern crate alloc"):
            self.assertNotIn(forbidden, source)

    def test_cpu_pat_feature_uses_cpuid_leaf_one_edx_bit_sixteen(self) -> None:
        source = CPU.read_text(encoding="utf-8")
        self.assertIn("pat: bool", source)
        self.assertIn("self.leaf1.edx & (1 << 16) != 0", source)
        self.assertIn("pub const fn pat(self)", source)
        self.assertIn("(1 << 16)", source[source.index("pub fn test_contract"):])

    def test_pat_capture_checks_feature_before_reading_ia32_pat(self) -> None:
        source = PAT.read_text(encoding="utf-8")
        capture = source[source.index("pub unsafe fn capture"):source.index("pub const fn raw")]
        self.assertIn("IA32_PAT_MSR: u32 = 0x0277", source)
        self.assertLess(capture.index("if !features.pat()"), capture.index('"rdmsr"'))
        self.assertNotIn('"wrmsr"', source.lower())

    def test_pat_decoder_handles_architectural_types_and_reserved_encodings(self) -> None:
        source = PAT.read_text(encoding="utf-8")
        for expected in (
            "Uncacheable",
            "WriteCombining",
            "WriteThrough",
            "WriteProtected",
            "WriteBack",
            "UncacheableMinus",
            "Reserved(u8)",
        ):
            self.assertIn(expected, source)
        self.assertIn("0x0007_0406_0007_0406", source)
        self.assertIn("NoUncacheablePatEntry", source)

    def test_pat_index_encodes_all_three_selector_bits_for_both_leaf_sizes(self) -> None:
        source = PAT.read_text(encoding="utf-8")
        self.assertIn("leaf_flags_4k", source)
        self.assertIn("leaf_flags_large", source)
        self.assertIn("decode_leaf_pat_index", source)
        self.assertIn("<< 7", source)
        self.assertIn("<< 12", source)

    def test_pat_alias_audit_requires_complete_inventory_and_exact_uc(self) -> None:
        source = PAT.read_text(encoding="utf-8")
        self.assertIn("audit_mmio_page_aliases", source)
        self.assertIn("complete result", source)
        self.assertIn("ConflictingAliasMemoryType", source)
        self.assertIn("ConflictingAliasPermissions", source)
        self.assertIn("PageTableLeafRecord", source)
        self.assertIn("contract_fixture", source)

    def test_active_page_table_inspector_reports_pat_index(self) -> None:
        source = PAGING_INSPECT.read_text(encoding="utf-8")
        self.assertIn("pub const fn pat_index(self) -> u8", source)
        self.assertIn("decode_leaf_pat_index(entry, true)", source)
        self.assertIn("decode_leaf_pat_index(entry, false)", source)
        self.assertIn("pat_index: decode_leaf_pat_index(entry, level > 1 && huge_page)", source)

    def test_detached_page_table_translation_preserves_pat_index(self) -> None:
        source = PAGING_BUILD.read_text(encoding="utf-8")
        self.assertIn("pub const fn pat_index(self) -> u8", source)
        self.assertIn("pat_index: decode_leaf_pat_index(leaf_entry, false)", source)
        self.assertIn("pat_index: decode_leaf_pat_index(entry, true)", source)
        self.assertIn("pat_index: decode_leaf_pat_index(entry, false)", source)

    def test_mmio_mapping_is_detached_uc_supervisor_nx_and_audit_bound(self) -> None:
        source = PAGING_BUILD.read_text(encoding="utf-8")
        method = source[source.index("/// Install one supervisor-only, non-executable 4 KiB MMIO mapping"):source.index("/// Install one borrowed 2 MiB")]
        self.assertIn("MmioAliasAudit", method)
        self.assertIn("alias_audit.matches(mapping.physical_start().value())", method)
        self.assertIn("alias_audit.matches_pat_snapshot(pat_snapshot.raw())", method)
        self.assertIn("MmioPatSnapshotMismatch", method)
        self.assertIn("mapping.permissions().is_executable()", method)
        self.assertIn("MmioExecutableMapping", method)
        self.assertIn("leaf_flags_4k()", method)
        self.assertIn("does not activate CR3", method)

    def test_existing_borrowed_ram_mapping_remains_explicitly_not_mmio(self) -> None:
        source = PAGING_BUILD.read_text(encoding="utf-8")
        method = source[source.index("/// Install one 4 KiB leaf mapping backed by a borrowed active physical page"):source.index("/// Install one supervisor-only, non-executable 4 KiB MMIO mapping")]
        self.assertIn("must not be used for MMIO or device memory", method)
        self.assertIn("does not preserve PAT/PCD/PWT", method)

    def test_boot_reports_pat_without_writing_or_changing_hardware_state(self) -> None:
        source = CPU_INIT.read_text(encoding="utf-8")
        self.assertIn("cpu_features.pat()", source)
        self.assertIn("PatSnapshot::capture", source)
        self.assertIn("ZYROS_PAT_MSR_CAPTURED", source)
        self.assertNotIn("wrmsr", source.lower())

    def test_detached_translation_treats_leaf_bit_seven_as_pat_not_ps(self) -> None:
        source = PAGING_BUILD.read_text(encoding="utf-8")
        self.assertIn("if !is_leaf && entry & HUGE_PAGE != 0", source)
        self.assertNotIn("if old_entry & PRESENT == 0 || old_entry & HUGE_PAGE != 0", source)

    def test_qemu_buddy_experiment_uses_live_apic_tokens_for_detached_uc_mapping(self) -> None:
        experiment = (X86 / "buddy_page_table.rs").read_text(encoding="utf-8")
        report = (ROOT / "src" / "boot" / "orchestrator" / "buddy_experiment.rs").read_text(encoding="utf-8")
        mapping = (X86 / "interrupts" / "apic_mapping.rs").read_text(encoding="utf-8")
        qemu = (ROOT / "scripts" / "test-qemu.sh").read_text(encoding="utf-8")
        self.assertIn("ApicMmioCandidate", experiment)
        self.assertIn("refresh_and_exercise_detached_mapping(", experiment)
        self.assertNotIn("MmioAliasAudit::qemu_test_fixture", experiment)
        self.assertIn("page_table.map_mmio_4k(", mapping)
        self.assertIn("translation.pat_index()", mapping)
        self.assertIn(".unmap_4k(virtual_address)", mapping)
        self.assertIn("ZYROS_APIC_MMIO_DETACHED_MAPPING_PASSED", experiment)
        self.assertIn("ZYROS_APIC_MMIO_DETACHED_MAPPING_PASSED", qemu)
        self.assertIn("[APIC-MMIO-DETACHED]", report)
        self.assertIn("tlb_invalidations=", report)

    def test_pat_contract_runs_in_boot_regression_path(self) -> None:
        source = (ORCHESTRATOR.read_text(encoding="utf-8") + PHASES.read_text(encoding="utf-8"))
        qemu = (ROOT / "scripts" / "test-qemu.sh").read_text(encoding="utf-8")
        self.assertIn("arch::x86_64::pat::test_contract()", source)
        self.assertIn("ZYROS_PAT_POLICY_CONTRACT_PASSED", source)
        self.assertIn("ZYROS_PAT_POLICY_CONTRACT_PASSED", qemu)


if __name__ == "__main__":
    unittest.main()
