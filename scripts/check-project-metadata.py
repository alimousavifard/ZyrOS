#!/usr/bin/env python3
"""Fail CI when the ZyrOS package version and project status documents drift."""

from pathlib import Path
import re

ROOT = Path(__file__).resolve().parents[1]

def read(relative: str) -> str:
    path = ROOT / relative
    if not path.is_file():
        raise SystemExit(f"metadata check: required file is missing: {relative}")
    return path.read_text(encoding="utf-8")


def require(condition: bool, message: str) -> None:
    if not condition:
        raise SystemExit(f"metadata check: {message}")


cargo = read("Cargo.toml")
version_match = re.search(r'(?m)^version = "([0-9]+\.[0-9]+\.[0-9]+)"$', cargo)
require(version_match is not None, "could not read the kernel package version from Cargo.toml")
version = version_match.group(1)

memory_cargo = read("crates/zyros-memory-core/Cargo.toml")
memory_version = re.search(r'(?m)^version = "([^"]+)"$', memory_cargo)
require(memory_version is not None, "could not read the memory-core package version")
require(memory_version.group(1) == version, "kernel and memory-core package versions differ")

release_notes = f"docs/RELEASE_NOTES_{version}.md"
notes = read(release_notes)
readme = read("README.md")
status = read("docs/DEVELOPMENT_STATUS.md")
architecture = read("docs/ARCHITECTURE.md")
roadmap = read("docs/ROADMAP.md")
strategy = read("docs/PRODUCT_STRATEGY.md")

require(f"**Development candidate:** {version} " in readme,
        "README.md does not identify the Cargo version as its development candidate")
require(f"**Current development candidate:** {version} " in status,
        "DEVELOPMENT_STATUS.md does not identify the Cargo version as its current candidate")
require(f"Architecture Notes ({version} candidate)" in architecture,
        "ARCHITECTURE.md heading does not match the Cargo version")
require(f"## {version} —" in roadmap,
        "ROADMAP.md has no section for the current candidate")
require(f"# ZyrOS {version} —" in notes,
        "release notes heading does not match the Cargo version")
require(f"development line is {version}" in strategy,
        "PRODUCT_STRATEGY.md current development line is stale")

contract_tests = read("src/boot/contract_tests.rs")
main = read("src/main.rs")
boot_mod = read("src/boot/mod.rs")
diagnostics = read("src/boot/diagnostics.rs")
test_names = (
    "test_bounded_reuse_workspace",
    "test_allocator_identity_is_unique",
    "test_shared_physical_frame_reference_management",
    "test_memory_reservation_contract",
    "test_claimed_multi_zone_buddy_audit",
    "test_virtual_memory_contract",
    "test_address_space_lifecycle",
    "test_kernel_image_layout_contract",
)
call_positions = []
for name in test_names:
    require(f"pub(crate) fn {name}() -> bool" in contract_tests,
            f"contract-test module is missing {name}")
    call = f"boot::contract_tests::{name}()"
    require(call in main, f"kernel entry no longer invokes {name}")
    call_positions.append(main.index(call))
require(call_positions == sorted(call_positions),
        "kernel contract-test call order changed")
require(not any(f"fn {name}() -> bool" in main for name in test_names),
        "a moved contract-test function is still defined in main.rs")
require("pub(crate) mod contract_tests;" in boot_mod,
        "boot contract-test module is not declared")
require("pub mod diagnostics;" in boot_mod,
        "boot diagnostics module is not declared")
require("pub(crate) fn report_memory_map" in diagnostics,
        "boot memory-map diagnostic function is missing")
require("boot::diagnostics::report_memory_map(&boot_info)" in main,
        "kernel entry does not use the boot diagnostics module")
require("pub(crate) fn test_kernel_frame_provider_contract<'allocator, S: MemoryRegionSource>(" in contract_tests,
        "kernel frame-provider contract test is missing")
require("boot::contract_tests::test_kernel_frame_provider_contract(&direct_map, &mut frame_allocator)" in main,
        "kernel entry does not invoke the frame-provider contract test")
require("generic_page_table_backend_compile_probe" in contract_tests,
        "generic page-table backend compile probe is missing")
require("pub unsafe fn into_empty_frame_workspace" in read("src/arch/x86_64/paging_build.rs"),
        "backend-neutral page-table workspace handoff is missing")
require("pub fn free_frame_workspace" in read("src/arch/x86_64/frame_provider.rs"),
        "generic frame-provider workspace release is missing")

print(f"ZyrOS metadata check passed for development candidate {version}.")
