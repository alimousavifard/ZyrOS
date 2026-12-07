# ADR-030: Dual licensing for project-authored ZyrOS materials

- **Status:** Accepted by project-owner instruction
- **Date:** 2026-12-07
- **Scope:** Root Kernel workspace, memory core, hosted platform workspace and project-authored documentation
- **Supersedes:** The provisional `UNLICENSED` status recorded in ADR-016

## Context

The repository previously marked its Cargo packages `UNLICENSED` and had no complete root license set. The project owner has now explicitly requested a standard open-source license and a repository-wide licensing baseline.

The repository is primarily Rust. The hosted `platform/` workspace also contains owner-authorized adaptations from the RHELMA source snapshot identified in the root `NOTICE`.

## Decision

Project-authored ZyrOS source and documentation are dual-licensed, at the recipient's option, under:

- MIT; or
- Apache License, Version 2.0.

The SPDX expression is `MIT OR Apache-2.0`.

The repository includes `LICENSE-MIT`, `LICENSE-APACHE`, a root `LICENSE` selection notice, SPDX identifiers in Rust source files, Cargo license metadata, and a root `NOTICE` recording RHELMA provenance.

## Scope and exclusions

- The project license applies only to project-authored ZyrOS materials and the RHELMA-derived adaptations that the project owner authorized for reuse in ZyrOS.
- Third-party crates, bootloader binaries, toolchains, firmware, trademarks, logos and separately identified external materials retain their own terms.
- This decision does not grant rights to RHELMA as a separate product beyond the specific owner-authorized source reuse recorded in `NOTICE`.
- New third-party source imports require a separate license and provenance review.

## Consequences

- Cargo packages use `MIT OR Apache-2.0`.
- The `platform/` workspace remains separate from the freestanding Kernel workspace.
- Third-party dependency licenses must be reviewed before each release.
- The old statement that the workspace is `UNLICENSED` is historical and no longer current.


## Commercial interpretation

Both selected licenses permit commercial use, sale, modification and
redistribution subject to their respective notice conditions. The choice is
non-exclusive: recipients may also commercialize covered source. The project
rights-holder may offer separate services, OEM terms or additional commercial
licenses for rights it controls. A proprietary relicensing path for community
contributions requires additional contributor rights; see
`CONTRIBUTOR_LICENSE_AGREEMENT_TEMPLATE.md`. DCO sign-off alone does not grant
those rights.
