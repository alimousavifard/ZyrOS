# ADR-033: Exact review of legacy Cargo dual-license declarations

- **Status:** Accepted after exact-commit CI #152
- **Date:** 2026-12-07
- **Scope:** Dependency-license audit for the Kernel and Hosted Platform Cargo workspaces
- **Related:** ADR-030, ADR-032, `license-policy.toml`, `docs/DEPENDENCY_LICENSE_REVIEW.md`

## Context

CI #149 resolved 86 packages and failed the fail-closed dependency-license audit on two exact packages:

- `curve25519-dalek-derive` 0.1.1
- `version_check` 0.9.5

Both package manifests report the legacy string `MIT/Apache-2.0`. That string is not a valid SPDX expression. Cargo's manifest documentation describes SPDX 2.3 expressions and uses `MIT OR Apache-2.0` to express an optional choice between the two licenses.

The exact-version upstream evidence reviewed for these crates identifies both MIT and Apache-2.0 license texts. The evidence URLs, package checksums and filenames are recorded in `docs/DEPENDENCY_LICENSE_REVIEW.md` and `license-policy.toml`.

## Decision

Do not weaken the SPDX parser and do not globally convert `/` to `OR`.

Add two exact legacy-declaration records, each bound to package name, version, crates.io source, original declaration, and the SHA-256 archive checksum recorded in `platform/Cargo.lock`. The audit may normalize only these exact records to `MIT OR Apache-2.0` for allowlist evaluation.

A mismatch in any bound field, a missing lockfile checksum, a new package version, or any other slash-form declaration remains denied and requires a fresh review.

## Acceptance evidence

CI #152 (`28d1daf118f310ebd8a9751f6d7e1582cdd02d20`) inspected 86 resolved
packages and reported zero policy failures. Both exact legacy records matched
their package identity, version, crates.io source, original declaration and
Cargo.lock checksum. The report retained both upstream evidence URLs and
license-file names. This acceptance applies only to the exact reviewed locked
dependency set; any change to a bound field requires renewed review.

## Consequences

- The upstream dependencies are not modified or relicensed by ZyrOS.
- The project allowlist remains fail-closed.
- Audit output explicitly records the original declaration, normalized SPDX expression, lockfile checksum match, license filenames, and evidence URL.
- The two upstream license texts and applicable notices must be included in any release bundle that redistributes the dependencies.
- CI #149 remains a failed validation run; this ADR remains proposed until the next exact-commit CI passes.
