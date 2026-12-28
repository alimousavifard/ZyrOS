#!/usr/bin/env python3
# SPDX-License-Identifier: MIT OR Apache-2.0
"""Validate ZyrOS package metadata and canonical documentation layout."""

from pathlib import Path
import re

from repository_inventory import GENERATED_DIRECTORIES, tracked_repository_files

ROOT = Path(__file__).resolve().parents[1]
try:
    REPOSITORY_FILES = tracked_repository_files(ROOT)
except RuntimeError as error:
    raise SystemExit(f"metadata check: could not enumerate tracked repository files: {error}")

def read(relative: str) -> str:
    path = ROOT / relative
    if not path.is_file():
        raise SystemExit(f"metadata check: required file is missing: {relative}")
    return path.read_text(encoding="utf-8")

def require(condition: bool, message: str) -> None:
    if not condition:
        raise SystemExit(f"metadata check: {message}")


inventory_source = read("scripts/repository_inventory.py")
inventory_tests = read("tests/test_repository_inventory.py")
workflow = read(".github/workflows/ci.yml")
require("git ls-files" in inventory_source and "--cached" in inventory_source,
        "repository inventory must use the Git index in a checkout")
require("test_git_metadata_is_not_in_repository_inventory" in inventory_tests
        and "test_committed_generated_directory_remains_visible" in inventory_tests
        and "test_source_archive_fallback_prunes_git_and_build_directories" in inventory_tests,
        "repository inventory regression tests are incomplete")
require("python3 -m unittest discover -s tests -p 'test_*.py' -v" in workflow,
        "CI must run repository inventory regression tests before metadata validation")
format_script = read("scripts/format-rust-workspaces.sh")
require("scripts/format-rust-workspaces.sh --check" in workflow
        and "cargo fmt --all -- --check" in format_script
        and "cargo fmt --manifest-path platform/Cargo.toml --all -- --check" in format_script
        and "cargo fmt --manifest-path userspace/Cargo.toml --all -- --check" in format_script,
        "CI must enforce strict Rust formatting checks in all independent Cargo workspaces")
require("userspace" in read("scripts/check_cargo_licenses.py")
        and (ROOT / "userspace/Cargo.toml").is_file()
        and (ROOT / "userspace/hello/src/main.rs").is_file()
        and (ROOT / "userspace/hello/linker.ld").is_file()
        and (ROOT / "scripts/build-userspace.sh").is_file()
        and "ZYROS_HELLO_ELF" in read("build.rs")
        and "scripts/build-userspace.sh" in read("scripts/build.sh"),
        "AD-07 userspace workspace, build integration or license audit coverage is missing")
require("metadata resolution failed" in read("scripts/check_cargo_licenses.py")
        and "audit started; detailed results pending" in read("scripts/check_cargo_licenses.py"),
        "dependency license audit must preserve diagnostics even when Cargo metadata fails")
require("snapshot_kind" in read("scripts/package_source_zip.py")
        and "working_tree_modified_paths" in read("scripts/package_source_zip.py"),
        "source package manifest must disclose formatted working-tree modifications")
require("scripts/generate-platform-lock.sh" in workflow
        and "cargo test --manifest-path platform/Cargo.toml --workspace --locked" in workflow,
        "CI must bootstrap and use the hosted platform lockfile")
require("scripts/check_cargo_licenses.py" in workflow
        and "zyros-platform-lock-and-license-report" in workflow
        and "scripts/package_source_zip.py" in workflow,
        "CI must audit dependency licenses and publish lock, report and full-source artifacts")
require("cargo clippy" in workflow,
        "CI must run Clippy baseline checks")
require((ROOT / "scripts/resource_footprint.py").is_file()
        and (ROOT / "tests/test_resource_footprint.py").is_file()
        and "Inventory kernel ELF resource footprint" in workflow
        and "zyros-resource-footprint-baseline" in workflow
        and "--feature qemu-buddy-page-table-test" in workflow
        and "zyros-resource-footprint-validation" in workflow
        and "--feature" in read("scripts/resource_workspace_inventory.py")
        and "--Map=target/x86_64-unknown-none/release/zyros-kernel.map" in read(".cargo/config.toml")
        and "file" in workflow
        and "file" in read(".devcontainer/Dockerfile"),
        "R-01A ELF footprint collection, linker map or CI artifact is incomplete")
require("ZYROS_EXPECT_BUDDY_PAGE_TABLE_TEST" in read("scripts/check-elf-segments.sh")
        and "Production ELF excludes the QEMU-only Buddy page-table test pool" in read("scripts/check-elf-segments.sh")
        and 'ZYROS_EXPECT_BUDDY_PAGE_TABLE_TEST=1 bash scripts/check-elf-segments.sh "$ELF"' in workflow,
        "ELF audit must distinguish production and QEMU validation Buddy workspaces")

require((ROOT / "scripts/dev-check.sh").is_file()
        and "bash scripts/dev-check.sh fast" in read("docs/DEVELOPMENT.md")
        and "bash scripts/dev-check.sh host" in read("docs/DEVELOPMENT.md")
        and "bash scripts/dev-check.sh kernel" in read("docs/DEVELOPMENT.md"),
        "focused local development checks are missing or undocumented")

require((ROOT / "scripts/physical_memory_accounting.py").is_file()
        and (ROOT / "tests/test_physical_memory_accounting.py").is_file()
        and (ROOT / "docs/RESOURCE_PHYSICAL_MEMORY_ACCOUNTING.md").is_file()
        and "Account physical memory from normal QEMU diagnostics" in workflow
        and "physical-memory-accounting.json" in read("scripts/physical_memory_accounting.py")
        and "PMM-LATE-QUIESCENCE" in read("scripts/physical_memory_accounting.py")
        and "BUDDY-COMMITTED-ZONE" in read("scripts/physical_memory_accounting.py"),
        "R-01C physical-memory accounting collector, regression tests or CI artifact integration is incomplete")
stack_high_water_profiles = (
    "normal",
    "exception",
    "ist",
    "cr3-rollback",
    "hhdm-nx-rollback",
    "buddy-capacity-free-blocks",
    "buddy-capacity-bitmap",
    "buddy-capacity-prepared-descriptors",
    "buddy-capacity-committed-descriptors",
)
require((ROOT / "scripts/stack_high_water_report.py").is_file()
        and (ROOT / "tests/test_stack_high_water_report.py").is_file()
        and (ROOT / "docs/RESOURCE_STACK_HIGH_WATER.md").is_file()
        and "Report Bootstrap Stack high-water across all QEMU profiles" in workflow
        and all(f"--profile {profile}=build/qemu-{profile}-serial.log" in workflow
                for profile in stack_high_water_profiles)
        and "stack-high-water.json" in read("scripts/stack_high_water_report.py")
        and "check-stack-telemetry.py" in read("scripts/stack_high_water_report.py"),
        "R-01D1 cross-profile Stack high-water report, regression tests or CI integration is incomplete")

runtime_workspace_profiles = stack_high_water_profiles
require((ROOT / "scripts/runtime_workspace_observations.py").is_file()
        and (ROOT / "tests/test_runtime_workspace_observations.py").is_file()
        and (ROOT / "docs/RESOURCE_CROSS_PROFILE_WORKSPACES.md").is_file()
        and "Report cross-profile runtime workspace observations" in workflow
        and all(f"--profile {profile}=build/qemu-{profile}-serial.log" in workflow
                for profile in runtime_workspace_profiles)
        and "runtime-workspace-observations.json" in read("scripts/runtime_workspace_observations.py")
        and "not proven temporal high-water marks" in read("scripts/runtime_workspace_observations.py"),
        "cross-profile workspace observation report, tests or CI integration is incomplete")

runtime_allocator_collector = read("scripts/runtime_allocator_telemetry.py")
runtime_allocator_tests = read("tests/test_runtime_allocator_telemetry.py")
runtime_allocator_docs = read("docs/RESOURCE_RUNTIME_ALLOCATOR_TELEMETRY.md")
runtime_allocator_adr = read("docs/decisions/ADR-041-runtime-allocator-high-water-telemetry.md")
require((ROOT / "scripts/runtime_allocator_telemetry.py").is_file()
        and (ROOT / "tests/test_runtime_allocator_telemetry.py").is_file()
        and (ROOT / "docs/RESOURCE_RUNTIME_ALLOCATOR_TELEMETRY.md").is_file()
        and "Report runtime allocator high-water across QEMU profiles" in workflow
        and "Verify production ELF excludes runtime allocator telemetry" in workflow
        and "Build normal QEMU telemetry kernel" in workflow
        and "Build normal QEMU telemetry ISO" in workflow
        and all(f"--profile {profile}=build/qemu-{profile}-serial.log" in workflow
                for profile in runtime_workspace_profiles)
        and "runtime-allocator-telemetry.json" in runtime_allocator_collector
        and "aggregate frame peak is below a per-zone peak" in runtime_allocator_collector
        and "test_valid_log_preserves_pmm_and_buddy_peaks" in runtime_allocator_tests
        and "test_pmm_high_water_and_event_counts_survive_reconstruction" in runtime_allocator_tests
        and "pmm_runtime_telemetry_tracks_peaks_and_survives_domain_restoration" in read("crates/zyros-memory-core/src/integration_tests.rs")
        and "peak_allocated_frames(), 16" in read("crates/zyros-memory-core/src/integration_tests.rs")
        and "qemu-runtime-memory-telemetry" in read("Cargo.toml")
        and "qemu-runtime-memory-telemetry" in read("crates/zyros-memory-core/Cargo.toml")
        and "QEMU_EXPECT_RUNTIME_ALLOCATOR_TELEMETRY" in read("scripts/test-qemu.sh")
        and "scope=boot_domain" in read("scripts/test-qemu.sh")
        and "buddy_page_table_validation" in runtime_allocator_collector
        and "buddy_page_table_validation" in read("src/arch/x86_64/buddy_page_table.rs")
        and "default production build" in runtime_allocator_docs
        and "default production ELF excludes telemetry symbols/reporters" in runtime_allocator_adr,
        "R-01D5 runtime allocator telemetry, regression tests or CI isolation gates are incomplete")

# CI performance optimizations must preserve the existing acceptance gates.
require("actions/cache@v6" in workflow
        and "id: cargo_cache" in workflow
        and "steps.cargo_cache.outputs.cache-hit" in workflow
        and "Record CI performance start" in workflow
        and "Finalize CI performance summary" in workflow
        and "~/.cargo/registry" in workflow
        and "~/.cargo/git" in workflow
        and "target" in workflow
        and "platform/target" in workflow
        and "rustc --version" in workflow,
        "CI must use the Node 24 cache action, preserve Cargo cache paths, and report cache/timing telemetry")
qemu_test = read("scripts/test-qemu.sh")
qmp_client = read("scripts/qemu_qmp.py")
qmp_tests = read("tests/test_qemu_qmp.py")
require('-qmp "unix:${QMP_SOCKET},server=on,wait=off"' in qemu_test
        and "scripts/qemu_qmp.py" in qemu_test
        and "QMP_QUIT_SENT" in qemu_test
        and "QEMU_ELAPSED_SECONDS" in qemu_test
        and "QEMU_PROFILE_SUMMARY_FILE" in qemu_test
        and "record_qemu_profile_result" in qemu_test
        and "TIMEOUT_SECONDS" in qemu_test
        and 'if [[ "$QEMU_STATUS" -ne 0 ]]' in qemu_test
        and "[ OK ] ZyrOS is alive. CPU halted safely." in qemu_test
        and "[PANIC] ZyrOS halted after a CPU exception." in qemu_test
        and "[ OK ] Dedicated IST1 stack switch verified" in qemu_test
        and "[DEBUG] ZYROS_CR3_ROLLBACK_RESUMED" in qemu_test,
        "QEMU tests must request deterministic QMP shutdown, preserve all profile markers, and retain a fail-closed watchdog")
require("Test production CR3 gate state machine on the host" in workflow
        and "MODEL=src/gate.rs" in workflow
        and "Replay CR3 gate evidence and verify profile isolation" in workflow
        and "python3 scripts/check_cr3_gate.py --replay-dir build --require-gate" in workflow
        and "[GATE-PENDING]" in qemu_test
        and "ZYROS_CR3_GATE_ACTIVE" in qemu_test
        and "ZYROS_CRITICAL_TABLE_FRAMES_RETAINED" in qemu_test
        and "ZYROS_CRITICAL_TABLE_FRAMES_RECLAIMED" not in qemu_test,
        "GATE-01 host, replay, and QEMU gate evidence checks are incomplete")
qemu_summary_renderer = read("scripts/render-qemu-summary.sh")
require("scripts/render-qemu-summary.sh" in workflow
        and "test_finalizer_renders_recorded_failed_and_unrun_profiles" in read("tests/test_qemu_summary.py")
        and "NOT RUN" in qemu_summary_renderer
        and "## HHDM NX commit Stack checkpoints" in qemu_summary_renderer
        and "## HHDM NX rollback-probe Stack checkpoints" in qemu_summary_renderer
        and "STACK_NX_COMMIT_ENTRY_HEADROOM_BYTES" in qemu_test
        and "STACK_NX_PROBE_ROLLBACK_ALIAS_AUDIT_HEADROOM_BYTES" in qemu_test
        and "Ignoring unknown QEMU profile" in qemu_summary_renderer,
        "QEMU profile and HHDM NX transaction summary gates are incomplete")
require("def request_quit" in qmp_client
        and "qmp_capabilities" in qmp_client
        and 'writer.write(b\'{"execute":"quit"}\\r\\n\')' in qmp_client
        and "test_request_quit_negotiates_qmp_and_sends_quit" in qmp_tests
        and "test_qmp_command_error_is_reported" in qmp_tests,
        "QMP shutdown client and protocol regression tests are incomplete")

# Module registries are part of the source architecture. Keep them unique and
# alphabetically canonical so duplicate declarations are caught before Rustfmt
# or the kernel compiler has to diagnose the same source defect.
for relative, label in (
    ("src/arch/x86_64/mod.rs", "x86-64 architecture"),
    ("src/boot/mod.rs", "boot"),
):
    module_names = re.findall(
        r"(?m)^\\s*(?:pub(?:\\([^)]*\\))?\\s+)?mod\\s+([A-Za-z_][A-Za-z0-9_]*)\\s*;",
        read(relative),
    )
    require(len(module_names) == len(set(module_names)),
            f"{label} module registry contains duplicate declarations")
    require(module_names == sorted(module_names),
            f"{label} module registry must remain alphabetically ordered")

cargo = read("Cargo.toml")
version_match = re.search(r'(?m)^version = "([0-9]+\.[0-9]+\.[0-9]+)"$', cargo)
require(version_match is not None, "could not read kernel package version from Cargo.toml")
version = version_match.group(1)

memory_cargo = read("crates/zyros-memory-core/Cargo.toml")
memory_version = re.search(r'(?m)^version = "([^"]+)"$', memory_cargo)
require(memory_version is not None, "could not read memory-core package version")
require(memory_version.group(1) == version, "kernel and memory-core package versions differ")

# Licensing must be consistent across the two independent Cargo workspaces.
license_expression = 'license = "MIT OR Apache-2.0"'
require(license_expression in cargo, "Kernel package license metadata is missing or inconsistent")
require(license_expression in memory_cargo, "memory-core license metadata is missing or inconsistent")
platform_manifest = read("platform/Cargo.toml")
require(license_expression in platform_manifest, "hosted platform workspace license metadata is missing")
for license_file in ("LICENSE", "LICENSE-MIT", "LICENSE-APACHE", "NOTICE", "docs/LICENSING.md"):
    require((ROOT / license_file).is_file(), f"licensing file is missing: {license_file}")
require("SPDX-License-Identifier: MIT OR Apache-2.0" in read("src/main.rs"),
        "Kernel source SPDX identifier is missing")
require("SPDX-License-Identifier: MIT OR Apache-2.0" in read("crates/zyros-memory-core/src/lib.rs"),
        "memory-core source SPDX identifier is missing")
root_lock = read("Cargo.lock")
require('name = "zyros-kernel"' in root_lock and f'version = "{version}"' in root_lock,
        "root Cargo.lock does not pin the current Kernel package")
require("--locked" in read("scripts/build.sh") and "--locked" in read("scripts/build.ps1"),
        "Kernel build scripts must enforce the committed Cargo.lock")
require("CHANGELOG.md" in read("README.md") and (ROOT / "CHANGELOG.md").is_file(),
        "root changelog is missing from the project entry point")

# The hosted platform workspace must remain separate from the freestanding Kernel.
for crate_name in ("zyros-capabilities", "zyros-device-protocol", "zyros-intelligence-profile", "zyros-model-router"):
    require(crate_name in platform_manifest, f"platform workspace is missing {crate_name}")
require("platform/" not in cargo, "hosted platform workspace must not be a Kernel dependency")
require("cargo generate-lockfile --manifest-path platform/Cargo.toml" in read("scripts/generate-platform-lock.sh"),
        "platform lockfile generation helper is missing")
require("platform/Cargo.lock" in read("platform/README.md")
        and "--locked" in read("platform/README.md")
        and "zyros-platform-lock-and-license-report" in read("platform/README.md"),
        "platform README must document its separate lockfile and CI bootstrap")
require((ROOT / "license-policy.toml").is_file()
        and (ROOT / "scripts/check_cargo_licenses.py").is_file()
        and (ROOT / "scripts/license_policy.py").is_file()
        and (ROOT / "tests/test_license_policy.py").is_file(),
        "dependency license audit policy, implementation or tests are missing")
require("legacy_license_overrides" in read("license-policy.toml")
        and "resolve_package_license" in read("scripts/license_policy.py")
        and "test_legacy_slash_not_accepted_as_global_spdx_alias" in read("tests/test_license_policy.py")
        and (ROOT / "docs/DEPENDENCY_LICENSE_REVIEW.md").is_file()
        and "ADR-033" in read("docs/decisions/README.md"),
        "exact, lockfile-bound legacy license review and regression coverage are missing")
require((ROOT / "docs/decisions/ADR-035-ci-performance-and-qemu-shutdown.md").is_file()
        and "ADR-035" in read("docs/decisions/README.md")
        and "terminal markers separate from test acceptance" in read("docs/decisions/ADR-035-ci-performance-and-qemu-shutdown.md"),
        "CI performance and fail-closed QEMU shutdown decision record is missing")
require((ROOT / "scripts/package_source_zip.py").is_file()
        and (ROOT / "tests/test_source_package.py").is_file()
        and "zyros-c1-3-18-full-source-with-platform-lock" in workflow,
        "complete source ZIP packaging and CI artifact are missing")
require((ROOT / "docs/decisions/ADR-034-x86-interrupt-controller-and-timer.md").is_file()
        and "ADR-034" in read("docs/decisions/README.md")
        and "Uncacheable" in read("docs/decisions/ADR-034-x86-interrupt-controller-and-timer.md")
        and (ROOT / "src/boot/acpi.rs").is_file()
        and "RSDP_REQUEST_ID" in read("src/boot/limine.rs")
        and "test_rsdp_parser_contract" in read("src/boot/acpi.rs")
        and "parse_root_table_bytes" in read("src/boot/acpi.rs")
        and "MAX_ACPI_ROOT_TABLE_ENTRIES" in read("src/boot/acpi.rs")
        and "ZYROS_ACPI_RSDP_PARSER_TEST_PASSED" in read("scripts/test-qemu.sh")
        and "ZYROS_ACPI_ROOT_TABLE_PARSER_TEST_PASSED" in read("scripts/test-qemu.sh")
        and "ZYROS_ACPI_RSDP_SNAPSHOT_VALIDATED" in read("scripts/test-qemu.sh")
        and "ZYROS_ACPI_ROOT_TABLE_SNAPSHOT_VALIDATED" in read("scripts/test-qemu.sh")
        and 'QEMU_EXPECT_ACPI_RSDP: "1"' in workflow
        and 'QEMU_EXPECT_ACPI_ROOT_TABLE: "1"' in workflow,
        "staged x86 interrupt/timer plan or ACPI RSDP/root-table discovery is missing")
require("MIT OR Apache-2.0" in read("docs/COMMERCIAL_USE.md")
        and "commercial" in read("docs/COMMERCIAL_USE.md").lower()
        and "non-exclusive" in read("docs/COMMERCIAL_USE.md"),
        "commercial-use policy must document permissive rights and non-exclusivity")
require((ROOT / "DCO").is_file()
        and (ROOT / "CONTRIBUTOR_LICENSE_AGREEMENT_TEMPLATE.md").is_file(),
        "DCO or future relicensing CLA template is missing")
require("verify_and_claim" in read("platform/crates/zyros-device-protocol/src/envelope.rs"),
        "device protocol is missing replay-guarded trusted verification")
require("verify_with_trusted_key" in read("platform/crates/zyros-device-protocol/src/envelope.rs"),
        "device protocol must verify against an external trust anchor")
require("verify_with_authority" in read("platform/crates/zyros-intelligence-profile/src/lib.rs"),
        "intelligence profiles must verify against a trusted authority")
router_source = re.sub(r"\s+", "", read("platform/crates/zyros-model-router/src/lib.rs"))
require("max_classification.can_handle" in router_source,
        "model router is missing provider classification-ceiling enforcement")
require("placement_allows" in read("platform/crates/zyros-model-router/src/lib.rs"),
        "model router is missing placement-policy enforcement")
require("RHELMA" in read("NOTICE"), "root provenance notice is missing")
require(not (ROOT / "platform/NOTICE.md").exists(), "duplicate platform provenance notice remains")
require("rand_core.workspace = true" not in read("platform/crates/zyros-device-protocol/Cargo.toml"),
        "unused direct rand_core dependency remains in device protocol")
require('features = ["serde", "v4", "v7"]' not in platform_manifest,
        "unused UUID v7 feature remains in platform workspace")
profile_manifest = read("platform/crates/zyros-intelligence-profile/Cargo.toml")
require("serde_json.workspace = true" not in profile_manifest
        and "sha2.workspace = true" not in profile_manifest
        and "chrono.workspace = true" not in profile_manifest.split("[dev-dependencies]")[0]
        and "chrono.workspace = true" in profile_manifest.split("[dev-dependencies]")[-1],
        "intelligence-profile dependencies must be limited to runtime use, with chrono test-only")

readme = read("README.md")
status = read("docs/STATUS.md")
architecture = read("docs/ARCHITECTURE.md")
development = read("docs/DEVELOPMENT.md")
roadmap = read("docs/ROADMAP.md")
security_model = read("docs/SECURITY_MODEL.md")
resource_policy = read("docs/RESOURCE_EFFICIENCY.md")
resource_adr = read("docs/decisions/ADR-038-resource-efficiency-and-adaptive-budgets.md")
history = read("docs/REFERENCE/PROJECT_HISTORY.md")
# Historical CI evidence lives in the canonical status/history records,
# not the concise README (docs standardization, 2026-12-25).
evidence = (status + read("CHANGELOG.md") + history
            + read("docs/decisions/ADR-031-hardware-accessed-bit-in-page-tables.md"))
require(f"**Kernel package version:** `{version}`" in readme,
        "README.md does not identify the Cargo kernel version")
require(f"**Kernel package version:** `{version}`" in status,
        "STATUS.md kernel package version does not match Cargo")
require("GitHub Actions #153" in evidence
        and "f92488b53e6ae694016f3d5a63d529f8b6240402" in evidence
        and "GitHub Actions #152" in evidence
        and "28d1daf118f310ebd8a9751f6d7e1582cdd02d20" in evidence
        and "CI #147" in evidence
        and "905044332dfa15ea3229cb32557a98ed7707a985" in evidence
        and "GitHub Actions #143" in evidence
        and "ac547545deb0b1fef24d89cb12c3f9948b89c112" in evidence
        and "GitHub Actions #142" in evidence
        and "7dbbc59905425c8023a5eddeacb41aae2714578e" in evidence,
        "Canonical evidence docs must identify CI #153/#152, the accepted CI #147/#143 chain and the prior CI #142 failure")
require("failure_mask=0x0000000000000014" in status
        and "failure_mask=0x0000000000000000" in status
        and "kernel_translation=1" in status
        and "stack_translation=1" in status,
        "STATUS.md must preserve the CI #142 failure and document the CI #143 zero-mask resolution")
require("hardware-managed Accessed bit" in status
        and "Production CR3 activation" in status
        and "GATE-01" in status
        and any(token in status for token in ("`GO`", "**GO**", "GATE-GO", "decision=GO")),
        "STATUS.md is missing the Accessed-bit diagnosis or GATE-01 production activation boundary")
require("## 6. RHELMA relationship and ownership boundary" in architecture
        and "platform/" in architecture,
        "ARCHITECTURE.md is missing the RHELMA boundary or hosted workspace split")
require("## 4. Tests" in development and "scripts/test-qemu.sh" in development,
        "DEVELOPMENT.md is missing build/test workflow")
require("## Release gates" in roadmap,
        "ROADMAP.md is missing explicit acceptance gates")
require("test-only CR3 rollback probe" in security_model
        and ("GATE-01" in security_model
             or "production CR3" in security_model.lower()),
        "SECURITY_MODEL.md is missing the test-only CR3 or GATE-01 production safety boundary")
require("RESOURCE_EFFICIENCY.md" in read("docs/README.md")
        and "RESOURCE_EFFICIENCY.md" in read("docs/README.md")
        and "resource efficiency" in architecture.lower()
        and "ADR-038" in read("docs/decisions/README.md")
        and "measurement" in resource_policy.lower()
        and "zero-before-exposure" in resource_policy
        and "minimum-RAM" in resource_adr,
        "cross-cutting resource-efficiency policy or its security guardrails are missing")
require("### 4.1 Resource Budget Contract" in resource_policy
        and "### 4.2 Adaptive policy stability" in resource_policy
        and "### 8.1 Resource pressure and exhaustion" in resource_policy
        and "### 8.2 Fairness, priority and anti-starvation" in resource_policy
        and "### 8.3 Intelligence authority boundary" in resource_policy
        and "### 8.4 Compute, I/O, power and latency" in resource_policy
        and "Resource Budget Contract" in resource_adr
        and "strict priority order" in resource_policy
        and "not by one score" in resource_adr
        and "hysteresis" in resource_adr.lower()
        and "advisory" in resource_adr.lower()
        and "R-07" in resource_adr
        and "R-07" in roadmap
        and "### R-01" in read("docs/IMPLEMENTATION_COMMIT_PLAN.md")
        and "### R-02" in read("docs/IMPLEMENTATION_COMMIT_PLAN.md")
        and "### R-07" in read("docs/IMPLEMENTATION_COMMIT_PLAN.md")
        and all(f"R-01{suffix}" in read("docs/IMPLEMENTATION_COMMIT_PLAN.md")
                for suffix in ("A", "B", "C", "D", "E"))
        and "RESOURCE_BUDGET_CONTRACT_TEMPLATE.md" in read("docs/README.md")
        and "RESOURCE_BUDGET_CONTRACT_TEMPLATE.md" in read("docs/README.md")
        and "not a runtime configuration" in read("docs/RESOURCE_BUDGET_CONTRACT_TEMPLATE.md"),
        "resource-efficiency budget, pressure, fairness, AI-boundary, device-validation policy/plan or contract template is incomplete")

# Preserve historical milestone evidence without treating it as current status.
require("0.0.80 accepted — atomic multi-zone Buddy manager contract" in history,
        "historical archive is missing the accepted atomic multi-zone Buddy manager milestone")
require("GitHub Actions #107" in history and "5225d4a32b457ca4b16ae5efc66355d70cf1ac8e" in history,
        "historical archive does not preserve the 0.0.78 exact-commit CI result")
require("GitHub Actions #105" in history and "0.0.77 accepted" in history,
        "historical archive does not preserve the 0.0.77 exact-commit CI result")
require("Buddy-backed detached page-table experiment" in history,
        "historical archive is missing the Buddy page-table experiment notes")
require("GitHub Actions #103" in history and "0.0.76 accepted" in history,
        "historical archive does not preserve the 0.0.76 exact-commit CI result")
require("Buddy HHDM admission audit" in history,
        "historical archive is missing the Buddy HHDM admission notes")
require("GitHub Actions #99" in history and "GitHub Actions #98" in history and "GitHub Actions #97" in history,
        "historical archive does not preserve the accepted 0.0.75, 0.0.74 and 0.0.73 milestones")

zone_planner = read("crates/zyros-memory-core/src/zone_planner.rs")
require("required_bitmap_words" in zone_planner
        and "full_capacity_free_block_slots" in zone_planner
        and "required_claim_words" in zone_planner
        and "full_capacity_metadata_bytes" in zone_planner,
        "Buddy zone planner is missing aggregate metadata workspace requirements")
require("summary_reports_complete_multi_zone_metadata_requirements" in zone_planner,
        "Buddy metadata summary is missing multi-zone host coverage")
require("claim_workspace_requirement_rounds_up_at_atomic_word_boundary" in zone_planner,
        "Buddy metadata summary is missing atomic claim-word boundary coverage")
require("audit_buddy_hhdm_admission" in read("src/arch/x86_64/kernel_address_space.rs"),
        "Buddy HHDM admission audit API is missing")
buddy_page_table = read("src/arch/x86_64/buddy_page_table.rs")
require("BUDDY_PAGE_TABLE_TEST_MEMORY" in buddy_page_table and "verify_kernel_image_reservation" in buddy_page_table,
        "dedicated, kernel-reserved Buddy page-table test pool is missing")
require("BuddyPageTableExperimentReport" in buddy_page_table and "into_empty_frame_workspace" in buddy_page_table,
        "Buddy-backed detached page-table lifecycle/reclamation experiment is incomplete")
require('#[cfg(feature = "qemu-buddy-page-table-test")]\npub mod buddy_page_table;'
        in read("src/arch/x86_64/mod.rs"),
        "Buddy page-table experiment module is not isolated behind its QEMU validation feature")

# Canonical documentation is consolidated under docs/. Per-run and generated
# repair material must never be committed into the source repository.
for relative in ("docs/STATUS.md", "docs/ARCHITECTURE.md", "docs/ROADMAP.md",
                 "docs/DEVELOPMENT.md", "docs/SECURITY_MODEL.md",
                 "docs/RESOURCE_EFFICIENCY.md", "docs/LICENSING.md",
                 "docs/decisions/README.md",
                 "docs/decisions/ADR-038-resource-efficiency-and-adaptive-budgets.md",
                 "docs/REFERENCE/PROJECT_HISTORY.md"):
    require((ROOT / relative).is_file(), f"canonical documentation is missing: {relative}")
obsolete_docs = (
    "docs/PROJECT_MANUAL.md",
    "docs/architecture/MASTER_ARCHITECTURE.md",
    "docs/architecture/ZYROS_0.0.81-GLOBAL-BUDDY-RUNTIME-INTEGRATION.md",
    "docs/integration/RHELMA_INTEGRATION.md",
    "docs/ZIP_APPLY_GUIDE.md",
    "docs/history/C1.3.6_APPLY_GUIDE.md",
    "C1.3.7_APPLY_GUIDE.md",
    "C1.3.7_SOURCE_MANIFEST.sha256",
    "apply_zyros_0_0_81_phase_b.py",
)
for relative in obsolete_docs:
    require(not (ROOT / relative).exists(), f"obsolete or one-off repository file remains: {relative}")
require(not list(ROOT.glob("ZyrOS_*.patch")),
        "generated/version-specific patch file remains in repository root")
require(not list(ROOT.glob("ZyrOS_*_APPLY_INSTRUCTIONS.txt")),
        "per-version apply instructions remain in repository root")
require(not list(ROOT.glob("ZyrOS_*_CHANGE_SUMMARY.txt")),
        "per-version change summaries remain in repository root")
require(not list(ROOT.glob("ZyrOS_*_README.txt")),
        "one-off version repair notes remain in repository root")
for obsolete in ("PACKAGE-INFO.txt", "PATCH-README.md", "README-WINDOWS.txt", "COMPILE-FIX-0.0.32.md"):
    require(not (ROOT / obsolete).exists(), f"obsolete root documentation remains: {obsolete}")

for relative in ("README.md", "CONTRIBUTING.md", "docs/STATUS.md",
                 "docs/ARCHITECTURE.md", "docs/ROADMAP.md", "docs/DEVELOPMENT.md",
                 "docs/SECURITY_MODEL.md", "docs/RESOURCE_EFFICIENCY.md",
                 "docs/LICENSING.md", "NOTICE"):
    for line_number, line in enumerate(read(relative).splitlines(), start=1):
        require(line == line.rstrip(" \t"),
                f"trailing whitespace in {relative}:{line_number}")

# Preserve the existing boot contract test wiring checks.
contract_tests = read("src/boot/contract_tests.rs")
# REF-01 (ADR-128): module gates live in mod.rs,
# phase call sites in phases.rs; check both as one.
main = read("src/boot/orchestrator/mod.rs") + read("src/boot/orchestrator/phases.rs")
cr3_gate = read("src/boot/orchestrator/cr3_gate.rs")
final_allocator_handoff = read("src/boot/orchestrator/final_allocator_handoff.rs")
frame_smoke_test = read("src/boot/orchestrator/frame_smoke_test.rs")
pmm_preparation = read("src/boot/orchestrator/pmm_preparation.rs")
kernel_entry = read("src/main.rs")
boot_mod = read("src/boot/mod.rs")
diagnostics = read("src/boot/diagnostics.rs")
workspaces = read("src/boot/workspaces.rs")
buddy_handoff = read("src/boot/buddy_handoff.rs")
buddy_rehearsal = read("src/boot/orchestrator/buddy_rehearsal.rs")
buddy_experiment = read("src/boot/orchestrator/buddy_experiment.rs")
buddy_commit = read("src/boot/orchestrator/buddy_commit.rs")
buddy_capacity_fallback = read("src/boot/orchestrator/buddy_capacity_fallback.rs")
detached_lifecycle = read("src/boot/orchestrator/detached_lifecycle.rs")
candidate_hhdm = read("src/boot/orchestrator/candidate_hhdm.rs")
activation_readiness = read("src/boot/orchestrator/activation_readiness.rs")
terminal_checks = read("src/boot/orchestrator/terminal_checks.rs")
cr3_retention_audit = read("src/boot/orchestrator/cr3_retention_audit.rs")
cr3_rollback = read("src/boot/orchestrator/cr3_rollback.rs")
reservations = read("src/boot/reservations.rs")
activation_helpers = read("src/boot/activation.rs")
cpu_init = read("src/boot/cpu_init.rs")
boot_capture = read("src/boot/capture.rs")
limine_adapter = read("src/boot/limine.rs")
require("candidate_hhdm::prepare(" in main
        and "audit_buddy_hhdm_admission(" in candidate_hhdm
        and "ZYROS_BUDDY_HHDM_ADMISSION_PASSED" in candidate_hhdm,
        "normal QEMU boot path does not exercise the Buddy HHDM admission audit")
require("activation_readiness::prepare(" in main
        and "audit_candidate_exception_path(" in activation_readiness
        and "candidate_hhdm_frame_is_safe(" in activation_readiness
        and "RollbackMechanismNotVerified" in activation_readiness
        and "pub(super) fn expected_no_go" in activation_readiness
        and "readiness.expected_no_go()" in main
        and not any(token in activation_readiness.lower() for token in (
            "write_cr3", "invlpg", "tlb::", "free_frame(", "commit_buddy",
            "vec<", "box<", "alloc::", "std::", "asm!(",
        )),
        "read-only activation readiness must be a typed phase with an explicit pre-gate NO-GO boundary")
buddy_experiment_call = buddy_experiment.find("buddy_page_table::run(")
buddy_experiment_module_gate = main.find(
    '#[cfg(feature = "qemu-buddy-page-table-test")]\nmod buddy_experiment;'
)
buddy_experiment_call_site = main.find("buddy_experiment::run(")
buddy_experiment_call_gate = main.rfind(
    '#[cfg(feature = "qemu-buddy-page-table-test")]', 0, buddy_experiment_call_site
)
require(buddy_experiment_call >= 0 and buddy_experiment_module_gate >= 0
        and buddy_experiment_call_site > buddy_experiment_call_gate >= 0
        and "ZYROS_BUDDY_PAGE_TABLE_EXPERIMENT_PASSED" in buddy_experiment
        and "qemu-buddy-page-table-test = [\"qemu-runtime-memory-telemetry\"]" in read("Cargo.toml")
        and "qemu-runtime-memory-telemetry = [\"zyros-memory-core/qemu-runtime-memory-telemetry\"]" in read("Cargo.toml"),
        "Buddy-backed page-table experiment must be explicitly gated to QEMU validation builds")
for feature in (
    "qemu-exception-test",
    "qemu-cr3-rollback-test",
    "qemu-ist-test",
    "qemu-hhdm-nx-rollback-test",
    "qemu-buddy-capacity-free-blocks-test",
    "qemu-buddy-capacity-bitmap-test",
    "qemu-buddy-capacity-prepared-descriptors-test",
    "qemu-buddy-capacity-committed-descriptors-test",
):
    require(f'{feature} = ["qemu-buddy-page-table-test"]' in read("Cargo.toml"),
            f"{feature} must include the Buddy validation experiment in its QEMU build")
qemu_test = read("scripts/test-qemu.sh")
require("ZYROS_BUDDY_HHDM_ADMISSION_PASSED" in qemu_test and "BUDDY-HHDM" in qemu_test,
        "QEMU test does not require the Buddy HHDM admission result")
require("ZYROS_BUDDY_PAGE_TABLE_EXPERIMENT_PASSED" in qemu_test
        and "BUDDY-PGTABLE" in qemu_test
        and 'EXPECT_BUDDY_PAGE_TABLE_TEST="${QEMU_EXPECT_BUDDY_PAGE_TABLE_TEST:-0}"' in qemu_test
        and 'if [[ "$EXPECT_BUDDY_PAGE_TABLE_TEST" == "1" ]]' in qemu_test,
        "QEMU test must conditionally require the Buddy experiment only in validation profiles")
require("ZYROS_BUDDY_METADATA_PREFLIGHT_PASSED" in main
        and "[BUDDY-METADATA]" in main and "raw_bytes=" in main,
        "kernel boot path is missing the Buddy metadata preflight diagnostic")
require("into_handoff_domain()" in main
        and "claim_zone_plans(" in main
        and ("into_domain_parts()" in main
             or "final_handoff_domain.into_domain_parts()" in buddy_capacity_fallback)
        and "ZYROS_PMM_BUDDY_HANDOFF_REHEARSAL_PASSED" in main,
        "kernel boot path is missing the reversible PMM-to-Buddy handoff rehearsal")
require("reserve_virtual_range" in reservations
        and "reserve_runtime_object_range" in reservations,
        "boot-time physical reservation translation must remain in its dedicated module")
require("candidate_range_matches_active" in activation_helpers
        and "candidate_hhdm_frame_is_safe" in activation_helpers,
        "detached address-space candidate checks must remain in their dedicated module")
require("CpuInfo::detect()" in cpu_init
        and "descriptor_tables::initialize()" in cpu_init
        and "CpuBootstrapState" in cpu_init
        and "boot::cpu_init::initialize(early_stack_start, early_stack_end)" in main
        and "CpuInfo::detect()" not in main,
        "CPU discovery and descriptor-table bootstrap must remain a typed boot stage")
require("capture_and_validate" in boot_capture
        and "AcpiDiscovery" in boot_capture
        and "BootInfoSnapshot::capture_from_limine" in boot_capture
        and "boot::capture::capture_and_validate" in main
        and "BootInfoSnapshot::capture_from_limine" not in main,
        "Limine boot-info capture and ACPI contract validation must remain a dedicated boot stage")
require("LIMINE_REQUESTS_START" in limine_adapter
        and "LIMINE_REQUESTS_END" in limine_adapter
        and "loaded_base_revision" in limine_adapter
        and "MINIMUM_LIMINE_BASE_REVISION" in limine_adapter,
        "Limine request markers and base-revision validation must be owned by the Limine adapter")
require("pub(crate) mod workspaces;" in boot_mod
        and "pub(crate) mod orchestrator;" in boot_mod
        and "pub(crate) fn run() -> !" in main
        and "boot::orchestrator::run()" in kernel_entry
        and 'pub extern "C" fn zyros_kernel_main() -> !' in kernel_entry
        and "BootWorkspaces::acquire()" not in kernel_entry
        and "zyros_kernel_main" not in main
        and "pub mod entry;" in read("src/arch/x86_64/mod.rs")
        and "pub mod debugcon;" in read("src/arch/x86_64/mod.rs"),
        "crate-root entry and boot-orchestrator module boundaries are missing")
require("mod pmm_preparation;" in main
        and "pmm_preparation::prepare_reclaim_map(" in main
        and "pmm_preparation::initialize_allocator(" in main
        and "BootloaderReclaimMap::prepare(" in pmm_preparation
        and "PhysicalMemoryDomain::claim_exclusive(" in pmm_preparation
        and "PhysicalFrameAllocator::new_with_reservations(" in pmm_preparation
        and "ZYROS_BOOTLOADER_RECLAIM_PMM_FAILED" in pmm_preparation,
        "typed PMM preparation must own reclaim-map and initial allocator construction")
require("mod frame_smoke_test;" in main
        and "frame_smoke_test::run(&direct_map, &mut frame_allocator)" in main
        and "pub(super) fn run<'allocator, S: memory::MemoryRegionSource>" in frame_smoke_test
        and "-> [Option<memory::PhysicalFrame<'allocator>>; 3]" in frame_smoke_test
        and "ZYROS_FRAME_ALLOCATION_TEST_FAILED" in frame_smoke_test
        and "ZYROS_DIRECT_MAP_TEST_PASSED" in frame_smoke_test,
        "real-PMM frame smoke-test phase must retain typed token ownership and diagnostics")
entry_module = read("src/arch/x86_64/entry.rs")
require("pub fn kernel_entry_address() -> u64" in entry_module
        and "_start as *const () as usize as u64" in entry_module
        and main.count("arch::x86_64::entry::kernel_entry_address()") == 3
        and not re.search(r"\b_start\b", main),
        "assembly entry symbol must remain encapsulated behind the x86-64 entry module API")
require(main.count('core::arch::asm!("int3");')
        + terminal_checks.count('core::arch::asm!("int3");') == 2
        and not re.search(r"(?<!::)\basm!\(", main + terminal_checks),
        "feature-gated x86-64 breakpoint probes must use the explicit core::arch::asm! path")
frame_core = read("crates/zyros-memory-core/src/frame.rs")
integration_tests = read("crates/zyros-memory-core/src/integration_tests.rs")
require("prepare_buddy_allocator" in frame_core
        and "PreparedClaimedBuddyAllocator" in frame_core
        and "pub(crate) fn commit(self)" in frame_core,
        "memory core is missing the prepare/commit split for claimed Buddy allocators")
require("all_planned_buddy_zones_can_be_prepared_and_audited_before_domain_commit" in integration_tests,
        "memory core is missing the reversible all-zone prepared-construction host test")
require("PreparedClaimedBuddyZoneManager" in frame_core
        and "PreparedClaimedBuddyZoneManagerError" in frame_core
        and "commit_for_batch" in frame_core
        and "transferred" in frame_core,
        "memory core is missing the two-phase atomic multi-zone Buddy manager contract")
require("prepared_claimed_buddy_manager_commits_all_zones_after_complete_preflight" in integration_tests
        and "incomplete_prepared_buddy_batch_is_rejected_before_commit_and_allows_pmm_rollback" in integration_tests,
        "memory core is missing success and rollback tests for atomic Buddy batch preparation")
require("PreparedClaimedBuddyZoneManager" in read("crates/zyros-memory-core/src/lib.rs")
        and "PreparedClaimedBuddyZoneManager" in read("src/memory/mod.rs"),
        "prepared multi-zone Buddy manager is not re-exported through both memory facades")
require((ROOT / "docs/decisions/ADR-018-atomic-buddy-zone-manager-commit.md").is_file(),
        "atomic multi-zone Buddy manager decision record is missing")
require((ROOT / "docs/decisions/ADR-020-buddy-runtime-hardening-c1.1.md").is_file(),
        "Buddy runtime hardening C1.1 decision record is missing")
require("claimed_buddy_zone_manager_metadata_exhaustion_is_atomic_and_recoverable" in integration_tests
        and "BuddyAllocatorError::MetadataFull" in integration_tests
        and "largest_free_order(), Some(5)" in integration_tests,
        "claimed Buddy manager must test atomic metadata exhaustion and full recovery")
require("attempt_double_release" in frame_core
        and "```compile_fail" in frame_core,
        "claimed Buddy allocation token must document safe-Rust double-release prevention")
require((ROOT / "docs/decisions/ADR-021-buddy-c1.2-failure-semantics.md").is_file(),
        "Buddy C1.2 failure-semantics decision record is missing")
require("physical-domain transferred flag exactly once" in read("docs/decisions/ADR-018-atomic-buddy-zone-manager-commit.md"),
        "ADR-018 does not record the one-shot domain ownership publication boundary")
require("ZYROS_BUDDY_PREPARED_DESCRIPTOR_STORAGE" in workspaces
        and "ZYROS_BUDDY_COMMITTED_DESCRIPTOR_STORAGE" in workspaces,
        "late-boot Buddy descriptor arenas are missing from KernelImage BSS")
require("ZYROS_BUDDY_ZONE_PLAN_STORAGE" in workspaces
        and "ZYROS_BUDDY_ZONE_CLAIM_STORAGE" in workspaces,
        "Buddy plan/claim workspaces are not reserved in KernelImage BSS")
require("align(4096)" in workspaces and "BuddyDescriptorStorage" in workspaces,
        "Buddy descriptor storage is not explicitly page-aligned")
require("ZYROS_LATE_BOOT_PMM_QUIESCENCE_PASSED" in final_allocator_handoff
        and "[PMM-LATE-QUIESCENCE]" in final_allocator_handoff
        and "final_allocator_handoff::audit_late_pmm_quiescence(" in main
        and "allocator.accounting_snapshot()" in final_allocator_handoff
        and "accounting.is_quiescent()" in final_allocator_handoff,
        "kernel boot path is missing the typed final late-boot PMM token-quiescence checkpoint")
require("ZYROS_PMM_TEST_FIXTURE_FRAMES_RECLAIMED" in main
        and "native_tables=12 native_backing=6 total=21" in main
        and "allocated_after=0" in main
        and "remaining_test_fixture_tokens != 0" in main
        and "ZYROS_CRITICAL_TABLE_FRAMES_RETAINED" in cr3_gate
        and "ZYROS_CRITICAL_TABLE_FRAMES_RECLAIMED" not in main
        and "cr3_gate::run_and_retain(" in main
        and "critical_page_table.into_detached_frame_workspaces()" in cr3_gate
        and "let (mut critical_table_frames, critical_table_frame_active)" in cr3_gate
        and "frame_allocator.retire_frame(frame)" in cr3_gate
        and "critical_table_frames_retained != candidate_table_used" in cr3_gate
        and "critical_table_frames_returned + critical_table_frames_retained" in cr3_gate
        and "window.zero_fill()" in cr3_gate
        and "into_reclaimable_frames(&mut frame_allocator)" in main,
        "PMM-backed paging test fixtures are not reclaimed or GATE-01 live table frames are not retained")
require("ZYROS_PMM_QUIESCENCE_SKIPPED_CR3_TEST" in cr3_rollback
        and "mode=cr3-rollback-test" in cr3_rollback
        and "candidate_frames=" in cr3_rollback
        and "quiescence=deferred" in cr3_rollback,
        "test-only CR3 rollback profile does not explicitly separate candidate retention from PMM handoff quiescence")
require("[PMM-LATE-CHECK]" in final_allocator_handoff
        and "failed_mask=" in final_allocator_handoff
        and "ZYROS_LATE_BOOT_PMM_QUIESCENCE_DIAGNOSTIC" in final_allocator_handoff
        and "candidate_table_capacity=" in final_allocator_handoff,
        "late PMM quiescence gate is missing per-condition diagnostics")
require("ZYROS_LATE_BOOT_PMM_QUIESCENCE_PASSED" in qemu_test
        and "PMM-LATE-QUIESCENCE" in qemu_test
        and "ZYROS_PMM_QUIESCENCE_SKIPPED_CR3_TEST" in qemu_test
        and "ZYROS_PMM_TEST_FIXTURE_FRAMES_RECLAIMED" in qemu_test,
        "QEMU test does not enforce normal PMM quiescence and the explicit CR3-test retention exception")
require("prepare_buddy_batch_preflight" in buddy_handoff
        and "PreparedClaimedBuddyZoneManager::new" in buddy_handoff
        and "BUDDY-BATCH-PREFLIGHT" in main
        and "manager_preflight=1 committed=0 restored=1" in main,
        "kernel boot path is missing modular all-zone Buddy batch preparation and manager validation")
require("buddy_commit::commit_and_validate_runtime(" in main
        and "prepared_manager.commit()" in buddy_commit
        and "ZYROS_BUDDY_OWNERSHIP_COMMITTED" in buddy_commit
        and "ZYROS_BUDDY_RUNTIME_SELFTEST_PASSED" in buddy_commit
        and "pmm_restoration=forbidden" in buddy_commit
        and "boot_buddy_manager.allocate_frame(None)" in buddy_commit
        and "boot_buddy_manager.free_frame(buddy_probe_frame)" in buddy_commit,
        "normal boot path does not delegate the one-way Buddy commit and live allocate/free proof to its typed phase")
buddy_preflight_body = buddy_handoff[buddy_handoff.find("pub(crate) fn prepare_buddy_batch_preflight"):]
require("pub(crate) fn prepare_buddy_batch_preflight" in buddy_handoff
        and ".commit()" not in buddy_preflight_body,
        "Buddy Phase B must validate and drop the prepared batch without committing ownership")
require("const PMM_FREE_STORAGE_CAPACITY: usize = 640" in workspaces
        and "const PMM_RESTORED_FREE_STORAGE_CAPACITY: usize = 640" in workspaces
        and "static mut ZYROS_PMM_FREE_STORAGE" in workspaces
        and "static mut ZYROS_PMM_RESTORED_FREE_STORAGE" in workspaces
        and "static mut ZYROS_ACTIVE_PAGE_TABLE_FRAME_STORAGE" in workspaces
        and "static mut ZYROS_CRITICAL_PAGE_WORKSPACE" in workspaces
        and "pub(crate) fn acquire() -> Result<Self, BootWorkspaceAcquireError>" in workspaces
        and "BOOT_WORKSPACES_ACQUIRED" in workspaces
        and ".compare_exchange(false, true" in workspaces
        and "BootWorkspaces::acquire()" in main
        and "audit_writable_kernel_image_object" in main
        and "restored_free_workspace_audit" in main
        and "let mut free_storage = [0u64; PMM_FREE_STORAGE_CAPACITY]" not in main
        and "let mut restored_free_storage = [0u64; PMM_RESTORED_FREE_STORAGE_CAPACITY]" not in main,
        "PMM and rollback workspaces must be acquired as one BSS-backed owner bundle and RW/NX-audited")
require(".required_claim_words()" in read("crates/zyros-memory-core/src/frame.rs"),
        "PMM-to-domain handoff does not reuse the planner's checked claim-workspace requirement")
require("ZYROS_BUDDY_METADATA_PREFLIGHT_PASSED" in qemu_test
        and "BUDDY-METADATA" in qemu_test and "raw_bytes=" in qemu_test,
        "QEMU test does not require the Buddy metadata preflight result")
require("ZYROS_PMM_BUDDY_HANDOFF_REHEARSAL_PASSED" in qemu_test
        and "PMM-BUDDY-HANDOFF" in qemu_test,
        "QEMU test does not require the reversible PMM-to-Buddy handoff rehearsal")
require("ZYROS_BUDDY_BATCH_PREFLIGHT_PASSED" in qemu_test
        and "BUDDY-BATCH-PREFLIGHT" in qemu_test
        and "prepared_required_bytes" in qemu_test
        and "committed_required_bytes" in qemu_test
        and "manager_preflight=1 committed=0 restored=1" in qemu_test,
        "QEMU test does not require simultaneous Buddy batch preparation, descriptor sizing, and reversible cleanup")
require("buddy_commit::commit_and_validate_runtime(" in main
        and "final_prepared_manager.commit()" not in main
        and "prepared_manager.commit()" in buddy_commit
        and "pmm_restoration=forbidden" in buddy_commit,
        "one-way Buddy ownership commit is not isolated behind its dedicated typed phase")
require("ZYROS_BUDDY_OWNERSHIP_COMMITTED" in qemu_test
        and "ZYROS_BUDDY_RUNTIME_SELFTEST_PASSED" in qemu_test
        and "BUDDY-OWNERSHIP-COMMIT" in qemu_test
        and "BUDDY-RUNTIME-SELFTEST" in qemu_test
        and 'if [[ "$EXPECT_CR3_ROLLBACK_TEST" != "1" && -z "$EXPECT_BUDDY_CAPACITY_FALLBACK" ]]' in qemu_test
        and 'elif [[ -n "$EXPECT_BUDDY_CAPACITY_FALLBACK" ]]' in qemu_test
        and "capacity-fallback profile unexpectedly committed Buddy ownership" in qemu_test,
        "QEMU test does not distinguish final Buddy ownership commit from capacity-only PMM fallback")
require("buddy_commit::commit_and_validate_runtime(" in main
        and "prepared_manager.commit()" in buddy_commit
        and "stress_orders = [0u8, 1, 2, 3]" in buddy_commit
        and "ZYROS_BUDDY_RUNTIME_STRESS_PASSED" in buddy_commit
        and "stress_final_accounting.largest_free_order()" in buddy_commit
        and "handoff_summary.max_order().map_or(true, |order| order < 3)" in buddy_rehearsal
        and "ZYROS_BUDDY_COMMITTED_ZONE_INVENTORY_PASSED" in buddy_commit,
        "committed Buddy phase is missing its one-way commit, multi-order alignment, overlap, coalescing, or zone-inventory stress validation")
capacity_fallback_start = main.find(
    "Err(BuddyBatchPreflightError::WorkspaceCapacity) =>"
)
capacity_fallback_end = main.find(
    "Err(error) => {\n                // Corruption, invalid plans/layout, ownership failures, and",
    capacity_fallback_start,
)
capacity_fallback_branch = (
    main[capacity_fallback_start:capacity_fallback_end]
    if capacity_fallback_start >= 0 and capacity_fallback_end > capacity_fallback_start
    else ""
)
require("mod buddy_capacity_fallback;" in main
        and "buddy_capacity_fallback::release_and_audit_claim_set(" in capacity_fallback_branch
        and "buddy_capacity_fallback::audit_released_claim_words_or_halt(" in capacity_fallback_branch
        and "buddy_capacity_fallback::restore_pmm_after_capacity_failure(" in capacity_fallback_branch
        and capacity_fallback_branch.find("release_and_audit_claim_set(")
            < capacity_fallback_branch.find("audit_released_claim_words_or_halt(")
        and capacity_fallback_branch.find("audit_released_claim_words_or_halt(")
            < capacity_fallback_branch.find("restore_pmm_after_capacity_failure(")
        and "drop(final_claim_set)" in buddy_capacity_fallback
        and "word.load(Ordering::Acquire) != 0" in buddy_capacity_fallback
        and "final_claim_set: memory::frame::BuddyZonePlanClaimSet<'_, '_, S>,\n)" in buddy_capacity_fallback
        and "claim_words: &[AtomicUsize]" in buddy_capacity_fallback
        and "final_handoff_domain.into_domain_parts()" in buddy_capacity_fallback
        and "PhysicalFrameAllocator::new_with_reservations(" in buddy_capacity_fallback
        and "restored_pmm.allocate_frame()" in buddy_capacity_fallback
        and "restored_pmm.free_frame(pmm_probe_frame)" in buddy_capacity_fallback
        and "committed=0 restored=1" in buddy_capacity_fallback
        and "prepared_manager.commit()" not in buddy_capacity_fallback
        and "write_cr3" not in buddy_capacity_fallback,
        "capacity-only PMM recovery is not isolated behind its typed fail-closed phase")

require("mod terminal_checks;" in main
        and '#[cfg(feature = "qemu-cr3-rollback-test")]\nmod cr3_rollback;' in main
        and "cr3_rollback::run_test(" in main
        and "terminal_checks::finalize_bootstrap(" in main
        and "#[inline(never)]" in terminal_checks
        and "audit_bootstrap_stack(" in terminal_checks
        and re.search(
            r"pub\(crate\)\s+fn\s+finalize_bootstrap\s*\(\s*stack_start:\s*u64\s*,\s*stack_end:\s*u64\s*\)\s*->\s*!",
            terminal_checks,
        ) is not None
        and "ZYROS_BOOTSTRAP_STACK_FINAL_WATERMARK_PASSED" in terminal_checks
        and "ZYROS_CR3_ROLLBACK_RESUMED" in terminal_checks
        and "ZYROS_BOOT_MESSAGE_COMPLETE" in terminal_checks
        and "arch::x86_64::halt_forever()" in terminal_checks
        and "write_cr3" not in terminal_checks
        and "restore_pmm_after_capacity_failure" not in terminal_checks,
        "K-04F1 terminal Stack audit and profile dispatch are not isolated behind the terminal phase")
require("pub(super) struct Cr3RollbackInputs" in cr3_rollback
        and "#[inline(never)]" in cr3_rollback
        and "pub(super) fn run_test" in cr3_rollback
        and "candidate_table_mapping_count" in cr3_rollback
        and "audit_after_resume(" in cr3_rollback
        and '#[cfg(feature = "qemu-cr3-rollback-test")]\nmod cr3_retention_audit;' in main
        and "pub(super) struct Cr3PostResumeRetentionInputs" in cr3_retention_audit
        and "#[inline(never)]" in cr3_retention_audit
        and "post_resume_failure_mask" in cr3_retention_audit
        and "ZYROS_CR3_POST_RESUME_RETENTION_AUDIT_PASSED" in cr3_retention_audit
        and "candidate_frames_retained=1" in cr3_retention_audit
        and "quiescence=deferred" in cr3_retention_audit
        and "write_cr3" not in (cr3_rollback + cr3_retention_audit)
        and "restore_pmm_after_capacity_failure" not in (cr3_rollback + cr3_retention_audit)
        and "free_frame(" not in cr3_retention_audit,
        "K-04F2/F3 test-only CR3 transition and read-only retention audit are not isolated behind typed, non-reclaiming phases")
require("writable_executable_pages" in read("src/arch/x86_64/buddy_page_table.rs")
        and "active_hhdm_writable_executable_pages" in buddy_experiment
        and 'write_str(" source=limine-inherited scope=reserved-test-zone ")' in buddy_experiment
        and 'write_str("phase=pre-transition remediation=committed\\r\\n")' in buddy_experiment
        and "ZYROS_BUDDY_ACTIVE_HHDM_PERMISSION_INVENTORY_REPORTED" in buddy_experiment
        and "ZYROS_BUDDY_ACTIVE_HHDM_PERMISSION_INVENTORY_REPORTED" in qemu_test,
        "active inherited HHDM W+X permissions are not counted and labeled separately from candidate NX policy")
require("BUDDY-ZONE-INVENTORY" in buddy_rehearsal
        and "BUDDY-ZONE-PLAN" in buddy_rehearsal
        and "ZYROS_BUDDY_ZONE_INVENTORY_REPORTED" in buddy_rehearsal
        and "ZONE_PLAN_COUNT" in qemu_test
        and "ZONE_PLAN_FRAMES" in qemu_test
        and "COMMITTED_ZONE_COUNT" in qemu_test
        and "COMMITTED_ZONE_FRAMES" in qemu_test
        and "COMMITTED_ZONE_ALLOCATED" in qemu_test,
        "exact per-zone source-derived and committed inventory is not emitted and checked against batch preflight")
test_names = (
    "test_bounded_reuse_workspace",
    "test_allocator_identity_is_unique",
    "test_shared_physical_frame_reference_management",
    "test_memory_reservation_contract",
    "test_claimed_multi_zone_buddy_audit",
    "test_virtual_memory_contract",
    "test_address_space_lifecycle",
    "test_kernel_image_layout_contract",
    "test_intermediate_page_table_accessed_bit_policy",
)
call_positions = []
for name in test_names:
    require(f"pub(crate) fn {name}() -> bool" in contract_tests,
            f"contract-test module is missing {name}")
    call = f"boot::contract_tests::{name}()"
    require(call in main, f"kernel entry no longer invokes {name}")
    call_positions.append(main.index(call))
require(call_positions == sorted(call_positions), "kernel contract-test call order changed")
require(not any(f"fn {name}() -> bool" in main for name in test_names),
        "a moved contract-test function is still defined in the boot orchestrator")
require("pub(crate) mod contract_tests;" in boot_mod, "boot contract-test module is not declared")
require("pub mod diagnostics;" in boot_mod, "boot diagnostics module is not declared")
require("pub(crate) fn report_memory_map" in diagnostics, "boot memory-map diagnostic function is missing")
require("diagnostics::report_memory_map(&boot_info)" in boot_capture,
        "boot snapshot capture does not use the boot diagnostics module")
require("pub(crate) fn test_kernel_frame_provider_contract<'allocator, S: MemoryRegionSource>(" in contract_tests,
        "kernel frame-provider contract test is missing")
require("boot::contract_tests::test_kernel_frame_provider_contract(direct_map, frame_allocator)" in frame_smoke_test,
        "extracted PMM smoke-test phase does not invoke the frame-provider contract test")
require("generic_page_table_backend_compile_probe" in contract_tests,
        "generic page-table backend compile probe is missing")
require("pub unsafe fn into_empty_frame_workspace" in read("src/arch/x86_64/paging_build.rs"),
        "backend-neutral page-table workspace handoff is missing")
require("pub fn free_frame_workspace" in read("src/arch/x86_64/frame_provider.rs"),
        "generic frame-provider workspace release is missing")
require("pub struct RegisteredAddressSpace" in read("src/arch/x86_64/address_space.rs")
        and "T = PhysicalFrame<'allocator>" in read("src/arch/x86_64/address_space.rs"),
        "registered address-space token generic or PMM compatibility default is missing")
require("pub unsafe fn begin_backend_destruction" in read("src/arch/x86_64/address_space.rs")
        and "pub struct BackendReclaimedRegisteredAddressSpace" in read("src/arch/x86_64/address_space.rs"),
        "backend-neutral registered address-space destruction API is missing")
require("has_release_capacity" in read("crates/zyros-memory-core/src/backend.rs")
        and "has_release_capacity_for_frames" in read("crates/zyros-memory-core/src/frame.rs")
        and "BackendReleaseCapacityInsufficient" in read("src/arch/x86_64/address_space.rs"),
        "backend release-capacity preflight is missing")
require("generic_registered_address_space_backend_compile_probe" in contract_tests,
        "generic registered-address-space compile probe is missing")
require("begin_backend_destruction(frame_allocator)" in detached_lifecycle,
        "QEMU registered-address-space destruction test does not exercise the generic backend path")

buddy_commit_compact = re.sub(r"\s+", "", buddy_commit)
stress_workspace_matches = re.search(
    r"letmutstress_allocations:\[Option<memory::ClaimedBuddyZoneAllocation<'_,'_,'_,'_,_>,?>;4\]",
    buddy_commit_compact,
) is not None
require(stress_workspace_matches
        and "let mut stress_allocations:" in buddy_commit
        and "ClaimedBuddyZoneAllocation" in read("src/memory/mod.rs"),
        "Buddy stress workspace must use the claimed-zone allocation token returned by the boot manager")


require("active_hhdm_leaf_entries" in read("src/arch/x86_64/buddy_page_table.rs")
        and "active_hhdm_minimum_leaf_bytes" in read("src/arch/x86_64/buddy_page_table.rs")
        and "[BUDDY-HHDM-RANGE]" in buddy_experiment,
        "C1.3 must report exact active HHDM alias geometry")
require("ADR-022-hhdm-alias-wx-remediation.md" in "\n".join(
            str(path.relative_to(ROOT)) for path in (ROOT / "docs/decisions").glob("*.md")),
        "HHDM alias W^X remediation decision record is missing")
require("GitHub Actions #153" in evidence
        and "f92488b53e6ae694016f3d5a63d529f8b6240402" in evidence
        and "GitHub Actions #152" in evidence
        and "28d1daf118f310ebd8a9751f6d7e1582cdd02d20" in evidence
        and "CI #147" in evidence
        and "905044332dfa15ea3229cb32557a98ed7707a985" in evidence
        and "GitHub Actions #143" in evidence
        and "ac547545deb0b1fef24d89cb12c3f9948b89c112" in evidence
        and "GitHub Actions #142" in evidence
        and "7dbbc59905425c8023a5eddeacb41aae2714578e" in evidence
        and "hardware-managed Accessed bit" in evidence
        and "remediation remains" in " ".join(read("docs/decisions/ADR-022-hhdm-alias-wx-remediation.md").split()),
        "Canonical evidence docs must record CI #153/#152, the prior kernel validation chain and bounded security status")


require("preflight_hhdm_nx_transition" in read("src/arch/x86_64/buddy_page_table.rs")
        and "TlbInvalidationStrategy::InvlpgCurrentPage" in read("src/arch/x86_64/buddy_page_table.rs")
        and "nx_preflight_tlb_plans" in read("src/arch/x86_64/buddy_page_table.rs"),
        "C1.3.1 must validate NXE and local TLB preflight")
require("collect_physical_aliases" in read("src/arch/x86_64/paging_inspect.rs")
        and "PageTableLeafRecord" in read("src/arch/x86_64/paging_inspect.rs")
        and "audit_physical_aliases" in read("src/arch/x86_64/buddy_page_table.rs")
        and "writable_table_pages" in read("src/arch/x86_64/buddy_page_table.rs")
        and "BUDDY_PHYSICAL_ALIAS_STORAGE" in read("src/arch/x86_64/buddy_page_table.rs"),
        "C1.3.2 must inventory every active physical alias and prove writable page-table access before mutation")
require("[BUDDY-PHYSICAL-ALIASES]" in buddy_experiment
        and "ZYROS_BUDDY_PHYSICAL_ALIAS_INVENTORY_PASSED" in buddy_experiment
        and "ZYROS_BUDDY_PHYSICAL_ALIAS_INVENTORY_PASSED" in qemu_test
        and "mutation=committed" in qemu_test
        and "BUDDY-PHYSICAL-ALIASES-POST" in buddy_experiment
        and "ZYROS_BUDDY_PHYSICAL_ALIAS_POST_AUDIT_PASSED" in qemu_test,
        "C1.3.3 must report, commit and gate the complete physical-alias W^X audit")
require("commit_hhdm_nx_transition" in read("src/arch/x86_64/buddy_page_table.rs")
        and "rollback_and_verify_hhdm_nx_transaction" in read("src/arch/x86_64/buddy_page_table.rs")
        and "tlb::execute_local(plan)" in read("src/arch/x86_64/buddy_page_table.rs")
        and "[BUDDY-HHDM-NX-COMMIT]" in buddy_experiment
        and "ZYROS_BUDDY_HHDM_NX_COMMIT_PASSED" in qemu_test,
        "C1.3.3 must implement, roll back and verify the active HHDM NX transaction")
require("[BUDDY-HHDM-NX-PREFLIGHT]" in buddy_experiment
        and "status=passed" in buddy_experiment,
        "C1.3.3 must retain the NXE, interrupt and TLB preflight evidence")
stack_telemetry_parser = read("scripts/check-stack-telemetry.py")
require("buddy_nx_commit_snapshots_collected" in buddy_page_table
        and "buddy_nx_commit_plans_built" in buddy_page_table
        and "buddy_nx_commit_ptes_published" in buddy_page_table
        and "buddy_nx_commit_alias_audit_complete" in buddy_page_table
        and "buddy_nx_probe_fault_injected" in buddy_page_table
        and "buddy_nx_probe_rollback_alias_audit_verified" in buddy_page_table
        and "NX_PROBE_PHASES" in stack_telemetry_parser
        and "buddy_nx_commit_complete" in stack_telemetry_parser,
        "HHDM NX transaction stack checkpoints and parser acceptance gates are incomplete")
require("ADR-023-hhdm-nx-transition-preflight.md" in "\n".join(
            str(path.relative_to(ROOT)) for path in (ROOT / "docs/decisions").glob("*.md")),
        "HHDM NX preflight decision record is missing")
require("ADR-024-hhdm-physical-alias-inventory.md" in "\n".join(
            str(path.relative_to(ROOT)) for path in (ROOT / "docs/decisions").glob("*.md")),
        "complete active physical-alias inventory decision record is missing")
require("ADR-025-hhdm-nx-active-transaction.md" in "\n".join(
            str(path.relative_to(ROOT)) for path in (ROOT / "docs/decisions").glob("*.md"))
        and "rollback_hhdm_nx_transaction" in read("src/arch/x86_64/buddy_page_table.rs"),
        "C1.3.3 active HHDM NX transaction decision record or rollback implementation is missing")
require("default = []" in cargo
        and 'qemu-hhdm-nx-rollback-test = ["qemu-buddy-page-table-test"]' in cargo
        and "HHDM_NX_ROLLBACK_TEST_FAULT_AFTER_INVALIDATIONS: u64 = 5" in buddy_page_table
        and "fault_after_tlb_invalidations == Some(tlb_invalidations)" in buddy_page_table
        and "HHDM_NX_ROLLBACK_TEST_RECOVERED" in buddy_page_table
        and "nx_rollback_test_verified" in buddy_page_table
        and "nx_rollback_test_published_ptes" in buddy_page_table
        and "[BUDDY-HHDM-NX-ROLLBACK-TEST]" in buddy_experiment
        and "ZYROS_BUDDY_HHDM_NX_ROLLBACK_TEST_PASSED" in buddy_experiment
        and "QEMU_EXPECT_HHDM_NX_ROLLBACK_TEST" in qemu_test
        and "ZYROS_BUDDY_HHDM_NX_ROLLBACK_TEST_PASSED" in qemu_test
        and "python3 scripts/build_qemu_profiles.py" in workflow
        and '"hhdm-nx-rollback"' in read("scripts/build_qemu_profiles.py")
        and 'f"qemu-{profile}-test"' in read("scripts/build_qemu_profiles.py")
        and "KERNEL_PATH: build/qemu-kernels/hhdm-nx-rollback" in workflow
        and 'QEMU_EXPECT_HHDM_NX_ROLLBACK_TEST: "1"' in workflow
        and "ADR-026-hhdm-nx-rollback-fault-injection.md" in "\n".join(
            str(path.relative_to(ROOT)) for path in (ROOT / "docs/decisions").glob("*.md")),
        "C1.3.4 must inject a partial NX-commit failure, verify rollback, and gate a dedicated QEMU profile")

exceptions = read("src/arch/x86_64/exceptions.rs")
activation = read("src/arch/x86_64/activation.rs")
adr_files = "\n".join(str(path.relative_to(ROOT)) for path in (ROOT / "docs/decisions").glob("*.md"))
require('pub extern "C" fn zyros_exception_dispatch(frame_ptr: *const ExceptionFrame) -> u64' in exceptions
        and "mov r12, rsp" in exceptions
        and "iretq" in exceptions
        and "[TRANSITION-ROLLBACK-IRETQ]" in exceptions
        and "opcode == 0x0b0f" in exceptions
        and "authorize_cr3_rollback_probe_resume" in activation
        and "is_cr3_rollback_probe_rip" in activation
        and "TRANSITION_ROLLBACK_PROBE_CANDIDATE_CR3" in activation
        and "zyros_cr3_rollback_ud2_probe" in activation
        and "cr3_rollback_probe_recovered" in activation
        and "cr3_rollback::run_test(" in main
        and "switch_to_candidate_then_raise_ud(candidate_cr3)" in cr3_rollback
        and "[TRANSITION-ROLLBACK-RESUME]" in cr3_retention_audit
        and "ZYROS_CR3_ROLLBACK_RESUMED" in (cr3_rollback + terminal_checks)
        and "[TRANSITION-ROLLBACK-IRETQ]" in qemu_test
        and "[TRANSITION-ROLLBACK-RESUME]" in qemu_test
        and "ZYROS_CR3_ROLLBACK_RESUMED" in qemu_test
        and "ADR-027-resumable-cr3-rollback-probe.md" in adr_files,
        "C1.3.5 must resume only the verified test UD2 after restoring the old CR3 and gate the continuation in QEMU")
require("candidate_table_mapping_count" in cr3_retention_audit
        and "frame_workspace()" in cr3_retention_audit
        and "post_resume_active_slots" in cr3_retention_audit
        and "post_resume_unique_frame_addresses" in cr3_retention_audit
        and "post_resume_root_slot_verified" in cr3_retention_audit
        and "post_resume_kernel_translation_verified" in cr3_retention_audit
        and "post_resume_stack_translation_verified" in cr3_retention_audit
        and "[PMM-CR3-POST-RESUME]" in cr3_retention_audit
        and "ZYROS_CR3_POST_RESUME_RETENTION_AUDIT_PASSED" in cr3_retention_audit
        and "[PMM-CR3-POST-RESUME]" in qemu_test
        and "ZYROS_CR3_POST_RESUME_RETENTION_AUDIT_PASSED" in qemu_test
        and "quiescence=deferred" in qemu_test
        and "ADR-028-post-resume-candidate-retention-audit.md" in adr_files,
        "C1.3.6 post-resume candidate retention audit baseline is missing")

require(all(marker in cr3_retention_audit for marker in (
            "[CR3-POST-RESUME-ROOT]",
            "[CR3-POST-RESUME-WORKSPACE]",
            "[CR3-POST-RESUME-KERNEL]",
            "[CR3-POST-RESUME-STACK]",
            "[CR3-POST-RESUME-PMM]",
            "[CR3-POST-RESUME-CHECKS]",
            "post_resume_failure_mask",
            "post_resume_frame_issue_kind",
            "frame_issue_index=",
            "candidate_status=",
            "error.as_str()",
            "ZYROS_CR3_POST_RESUME_RETENTION_DIAGNOSTICS_EMITTED",
            "ZYROS_CR3_POST_RESUME_RETENTION_AUDIT_FAILED",
        ))
        and all(marker in qemu_test for marker in (
            "ZYROS_CR3_POST_RESUME_RETENTION_DIAGNOSTICS_EMITTED",
            "[CR3-POST-RESUME-CHECKS]",
            "Per-condition diagnostics follow",
        ))
        and "ADR-029-post-resume-retention-diagnostics.md" in adr_files,
        "C1.3.7 must emit per-condition post-IRETQ retention diagnostics without weakening the audit")


paging_build = read("src/arch/x86_64/paging_build.rs")
require("const ACCESSED: u64 = 1 << 5" in paging_build
        and "is_valid_intermediate_entry" in paging_build
        and "is_valid_user_intermediate_entry" in paging_build
        and "is_valid_any_intermediate_entry" in paging_build
        and "(entry & !ACCESSED) == (child_physical_address | PRESENT | WRITABLE)"
            in paging_build
        and "(entry & !ACCESSED) == (child_physical_address | PRESENT | WRITABLE | USER_ACCESSIBLE)"
            in paging_build
        and paging_build.count("is_valid_intermediate_entry(entry, child_physical_address)")
            + paging_build.count(
                "is_valid_any_intermediate_entry(entry, child_physical_address)") >= 7
        and "entry != (child_physical_address | PRESENT | WRITABLE)" not in paging_build,
        "intermediate page-table validation must accept only the hardware Accessed bit")
require("test_intermediate_page_table_accessed_bit_policy" in contract_tests
        and "ZYROS_INTERMEDIATE_PAGING_ACCESSED_POLICY_PASSED" in main
        and "ZYROS_INTERMEDIATE_PAGING_ACCESSED_POLICY_PASSED" in qemu_test
        and "ADR-031-hardware-accessed-bit-in-page-tables.md" in adr_files,
        "Accessed-bit policy must have a boot contract test, QEMU gate and ADR")

require("ADR-030-project-dual-license.md" in adr_files
        and "MIT OR Apache-2.0" in read("docs/decisions/ADR-030-project-dual-license.md"),
        "dual-license decision record is missing")
require("ADR-032-commercial-use-and-contribution-rights.md" in adr_files
        and "non-exclusive" in read("docs/decisions/ADR-032-commercial-use-and-contribution-rights.md"),
        "commercial-use and future contribution-rights ADR is missing")

# Inspect only files known to the repository. In CI this is the Git index
# (`git ls-files --cached`), not a recursive walk through Git's internal `.git`
# directory or arbitrary local build output. Source-only ZIPs use a pruned
# filesystem fallback implemented by repository_inventory.py.
for relative in REPOSITORY_FILES:
    if relative.suffix != ".rs":
        continue
    source = ROOT / relative
    if not source.is_file():
        continue
    first_lines = "\n".join(source.read_text(encoding="utf-8").splitlines()[:4])
    require("SPDX-License-Identifier: MIT OR Apache-2.0" in first_lines,
            f"SPDX header missing from Rust source: {relative.as_posix()}")

# Fail on broken repository-local Markdown links, including the archived records.
for relative in REPOSITORY_FILES:
    if relative.suffix.lower() != ".md":
        continue
    markdown = ROOT / relative
    if not markdown.is_file():
        continue
    body = markdown.read_text(encoding="utf-8")
    for match in re.finditer(r"\]\(([^)]+)\)", body):
        destination = match.group(1).split("#", 1)[0].strip()
        if not destination or re.match(r"^[a-zA-Z][a-zA-Z0-9+.-]*:", destination):
            continue
        target = (markdown.parent / destination).resolve()
        require(target.exists(),
                f"broken Markdown link in {relative.as_posix()}: {destination}")

# Current accepted decisions must agree with the exact passing CI evidence.
for adr_path in (
    "docs/decisions/ADR-028-post-resume-candidate-retention-audit.md",
    "docs/decisions/ADR-029-post-resume-retention-diagnostics.md",
    "docs/decisions/ADR-031-hardware-accessed-bit-in-page-tables.md",
):
    adr = read(adr_path)
    require("Accepted after exact-commit CI #143" in adr
            and "ac547545deb0b1fef24d89cb12c3f9948b89c112" in adr,
            f"{adr_path} does not record its CI #143 acceptance evidence")
require("Accepted after CI #143" in read("docs/decisions/README.md"),
        "ADR index does not reflect the accepted post-resume and Accessed-bit decisions")
require("GitHub Actions #153" in read("docs/STATUS.md")
        and "f92488b53e6ae694016f3d5a63d529f8b6240402" in read("docs/STATUS.md")
        and "GitHub Actions #152" in read("docs/STATUS.md")
        and "28d1daf118f310ebd8a9751f6d7e1582cdd02d20" in read("docs/STATUS.md")
        and "failure_mask=0x0000000000000000" in read("docs/STATUS.md")
        and "decision=NO-GO" in read("docs/STATUS.md"),
        "STATUS.md must reflect CI #153 while preserving the historical pre-gate NO-GO evidence")

# Generated run artifacts and per-version handoff bundles do not belong in source control.
generated_suffixes = {".patch", ".zip", ".iso", ".log", ".qcow2", ".img", ".dmp", ".pyc", ".pyo"}
for relative in REPOSITORY_FILES:
    require(not any(part in GENERATED_DIRECTORIES for part in relative.parts),
            f"generated/local directory must not be committed: {relative.as_posix()}")
    path = ROOT / relative
    if not path.is_file():
        continue
    require(path.suffix.lower() not in generated_suffixes,
            f"generated artifact must not be committed: {relative.as_posix()}")
    require(not path.name.endswith("_APPLY_GUIDE.md"),
            f"per-version apply guide must not be committed: {relative.as_posix()}")

print(f"ZyrOS metadata check passed for repository baseline {version}.")
