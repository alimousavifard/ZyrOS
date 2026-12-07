# ADR-032: Commercial use and future contribution rights

- **Status:** Accepted by project-owner instruction for the public license; CLA remains a draft
- **Date:** 2026-12-07
- **Scope:** Project-authored ZyrOS source, documentation, hosted platform contracts and future contributions
- **Related:** ADR-030, root LICENSE, docs/COMMERCIAL_USE.md

## Context

The project owner wants a standard license that does not prevent future
commercial products, services, OEM integrations, or additional licensing.
ZyrOS is primarily a Rust project and already uses the conventional
`MIT OR Apache-2.0` SPDX expression.

## Decision

Retain `MIT OR Apache-2.0` for project-authored ZyrOS materials. Both options
are permissive and allow commercial use, modification, redistribution and
sale, subject to notice conditions. Do not switch to a copyleft license as a
default project license.

The public license is non-exclusive. Other recipients may also commercialize
covered code. The project rights-holder may separately offer services, OEM
arrangements, support, or additional commercial terms for rights it controls.

Contributions must be provenance-certified using DCO sign-off. The included
CLA template is not active. If the project later intends to offer proprietary
relicensing that includes community contributions, it must first identify the
rights-holder, obtain legal review, adopt a CLA or assignment process, and
obtain the required contributor grants. A DCO alone is not sufficient.

## Consequences

- Cargo metadata and Rust SPDX headers remain `MIT OR Apache-2.0`.
- MIT and Apache-2.0 license texts remain unmodified canonical texts.
- Commercial use and third-party rights are explained in `docs/COMMERCIAL_USE.md`.
- Trademarks and project branding are not granted by the software license.
- Third-party dependencies and RHELMA-derived source remain subject to their
  own provenance and notice boundaries. Commercial distribution of the
  RHELMA-derived adaptations requires written permission broad enough to cover
  commercial redistribution and sublicensing under the selected public license.
- This ADR does not claim exclusive commercial rights over code already
  distributed under MIT or Apache-2.0.
