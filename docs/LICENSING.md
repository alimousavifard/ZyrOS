# Licensing and provenance

## 1. Project license

Project-authored ZyrOS source and documentation are dual-licensed, at the
recipient's option, under:

- [MIT License](../LICENSE-MIT); or
- [Apache License, Version 2.0](../LICENSE-APACHE).

The SPDX expression is `MIT OR Apache-2.0`. This is a permissive, commercial-
friendly license choice commonly used by Rust projects. It permits commercial
use, modification, redistribution, and sale, subject to the selected license's
notice and attribution conditions. It does not impose a general copyleft
requirement to publish modifications merely because they are used in a paid
product.

The root [LICENSE](../LICENSE) summarizes the choice. The canonical license
texts are the complete `LICENSE-MIT` and `LICENSE-APACHE` files. Cargo package
metadata and Rust source SPDX headers use the same expression.

## 2. Commercial use and future licensing

See [COMMERCIAL_USE.md](COMMERCIAL_USE.md) for the commercial-use policy and
its limits. The project rights-holder may separately offer support, OEM,
enterprise, hosted, integration, or additional commercial licensing for
rights it controls. Existing MIT/Apache grants remain valid for recipients who
received the code under those terms.

The public dual license is non-exclusive: third parties can also commercially
use and redistribute covered code. If the project later wants to relicense
community contributions under proprietary terms, it needs additional rights
from those contributors. The included
[CLA template](../CONTRIBUTOR_LICENSE_AGREEMENT_TEMPLATE.md) is not active
until formally adopted. DCO sign-off records contributor certification but
does not transfer copyright or grant extra relicensing rights.

MIT and Apache-2.0 do not grant ZyrOS trademark or endorsement rights.

## 3. Scope and exclusions

The project license applies only to project-authored ZyrOS materials and the
specific RHELMA-derived adaptations for which the project records owner-
authorized reuse. It does not relicense third-party dependencies, bootloader
binaries, toolchains, firmware, fonts, trademarks, logos, or separately
identified external materials. Those remain subject to their respective
licenses and terms.

## 4. RHELMA provenance

The initial hosted ZyrOS contracts were adapted with the project owner's
authorization from the supplied RHELMA source snapshot:

- Branch: `p2-implementation`
- Recorded source HEAD: `14ccc4501752f67cc37908177de32c9e413c1fe2`
- Supplied review bundle: `rhelma-review-bundle-20260914T065623Z.tar.gz`

The adapted areas are listed in the root [NOTICE](../NOTICE). The adaptations
are renamed, narrowed, and modified for ZyrOS. Retain the written authorization
and source snapshot evidence for any public or commercial distribution. Before
commercial distribution, verify that the written permission expressly covers
commercial use, redistribution, and sublicensing under the selected MIT or
Apache-2.0 terms. If it does not, obtain expanded permission or replace the
adapted material before release. This notice does not grant rights to the
RHELMA name, unrelated RHELMA code, or future RHELMA versions.

## 5. Dependency compliance

Before adding or distributing a dependency:

1. Review its SPDX license expression and transitive dependencies.
2. Confirm compatibility with the project's permissive distribution model.
3. Preserve required license texts, copyright notices, and attributions.
4. Record non-standard notices in `NOTICE` or a dedicated third-party notice.
5. Do not copy source code merely because it is publicly accessible.

The Cargo manifests and committed lockfiles define the dependency graph. The
CI license audit uses `license-policy.toml` and emits a report for both Cargo
workspaces. A missing or unrecognized license is a release blocker requiring
manual review; it is not silently treated as permissive.


## 6. Legacy Cargo declarations

Cargo metadata occasionally exposes legacy license strings that are not valid
SPDX expressions. The dependency audit does not globally reinterpret such
strings. Any exception must be documented for an exact package name, version,
registry source, original declaration and lockfile checksum, with upstream
license-file evidence. See
[Dependency License Review](DEPENDENCY_LICENSE_REVIEW.md). Unknown or changed
packages remain blocked pending review.
