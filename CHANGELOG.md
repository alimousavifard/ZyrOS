# Changelog

All notable project changes are recorded here. This file tracks source changes
and validation evidence; it does not imply that an experimental candidate is
a stable release.

## Unreleased — C1.3.11 commercial licensing and platform governance

### Added
- Explicit commercial-use policy for the existing permissive `MIT OR Apache-2.0` dual license.
- Contributor DCO and a non-active CLA template to preserve a future proprietary relicensing option when contributor rights are obtained.
- Fail-closed SPDX expression audit for resolved packages in both Cargo workspaces.
- CI formatting checks, Clippy baseline runs, hosted platform lockfile bootstrap, and dependency governance artifacts.

### Changed
- Hosted platform tests now use `--locked` after CI bootstrap generates or validates `platform/Cargo.lock`.
- Documentation and repository status now identify exact-commit CI #147 (`9050443`) as the latest passing workflow.
- Commercial, trademark, RHELMA provenance, and third-party dependency boundaries are documented separately.

### Validation boundary
- This source package is based on the C1.3.10 full-source snapshot corresponding to the changes accepted by CI #147.
- CI #147 passed on `905044332dfa15ea3229cb32557a98ed7707a985` in 3m 42s and produced a 1.46 MB ISO and 40.5 KB diagnostics artifact.
- The C1.3.11 changes have not yet run on GitHub Actions. Rust formatting, Clippy, Cargo dependency resolution, license audit, Kernel build and QEMU remain pending exact-commit CI.
- `platform/Cargo.lock` is generated during CI and uploaded as an artifact; it must be reviewed and committed before declaring the hosted workspace fully reproducible.

## C1.3.10 — Git-index metadata inventory

- Enumerate repository content from `git ls-files --cached -z` in a Git checkout.
- Exclude Git's internal `.git` directory by construction while continuing to reject tracked generated files.
- Add regression tests for Git metadata, tracked generated paths, untracked artifacts and source-ZIP fallback.

## C1.3.8 baseline — validated by exact-commit CI #143 and retained by CI #147

- Accept only the x86-64 hardware-managed Accessed bit when validating intermediate page-table entries.
- Preserve rejection of unrelated flags and pass the post-`IRETQ` retention audit with a zero failure mask.
- Preserve the test-only CR3 rollback boundary and keep production CR3 activation at `NO-GO`.
- Establish canonical docs, `MIT OR Apache-2.0` licensing, SPDX identifiers and RHELMA provenance notice.

## Unreleased — C1.3.12 CI bootstrap

- Added a one-time Rust formatting bootstrap for the independent Kernel and Hosted Platform workspaces. CI formats, verifies, tests, and packages the resulting working-tree snapshot.
- Made dependency-license auditing preserve a report even when Cargo metadata resolution fails; failures are isolated and labeled by workspace.
- Source package manifests now disclose tracked working-tree modifications captured after formatting.
- Added regression tests for license-audit diagnostics.
