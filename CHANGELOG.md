# Changelog

All notable project changes are recorded here. This file tracks source changes; it does not imply that an experimental candidate is a stable release.

## Unreleased — C1.3.8 repository hygiene and page-table validation candidate

### Candidate fix — pending exact-commit CI
- Allow the x86-64 hardware-managed Accessed bit when validating intermediate entries in detached page-table hierarchies.
- Continue to reject unrelated intermediate-entry flags.
- Add a boot contract test and QEMU gate for the intermediate-entry flag policy.

### Changed
- Consolidate current documentation into maintained status, architecture, roadmap, development, security and licensing documents.
- Make the root Kernel workspace use its committed Cargo lockfile with `--locked`.
- Remove obsolete per-version apply guides, generated source manifests, a one-off migration script and duplicate documentation.

### Added
- Dual MIT OR Apache-2.0 licensing for project-authored materials.
- SPDX identifiers, provenance notice, security policy, code of conduct and repository formatting rules.

### Validation boundary
- The source candidate has passed static metadata, TOML/YAML, Python syntax and shell syntax checks in the preparation environment.
- Rust compilation, ELF validation, ISO creation and QEMU validation of this candidate remain pending exact-commit CI.
- Production CR3 activation remains `NO-GO`.
