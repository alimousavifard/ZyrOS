# Dependency license review — C1.3.13

**Review date:** 2026-12-07
**Scope:** Exact packages reported as `REVIEW/DENY` by CI #149
**Policy:** Unknown or non-SPDX declarations remain denied unless a package-specific, lockfile-bound review exists.

## Why CI #149 failed

Cargo metadata reported two legacy declarations as `MIT/Apache-2.0`:

| Package | Version | Cargo.lock SHA-256 |
|---|---:|---|
| `curve25519-dalek-derive` | `0.1.1` | `f46882e17999c6cc590af592290432be3bce0428cb0d5f8b6715e4dc7b383eb3` |
| `version_check` | `0.9.5` | `0b928f33d975fc6ad9f86c8f283853ad26bdd5b10b7f1542aa2fa15e2289105a` |

`MIT/Apache-2.0` is a legacy Cargo declaration, not an SPDX expression. Cargo's manifest documentation specifies SPDX 2.3 expressions and uses `MIT OR Apache-2.0` as the canonical dual-license form.

## Evidence reviewed

### `curve25519-dalek-derive` 0.1.1

The exact docs.rs source archive lists both `LICENSE-MIT` and `LICENSE-APACHE` files. The reviewed declaration is therefore normalized for policy evaluation to `MIT OR Apache-2.0`, without changing upstream files or terms.

- Package source and license-file inventory: https://docs.rs/crate/curve25519-dalek-derive/0.1.1/source/
- Upstream repository: https://github.com/dalek-cryptography/curve25519-dalek
- MIT text: https://docs.rs/crate/curve25519-dalek-derive/0.1.1/source/LICENSE-MIT
- Apache text: https://docs.rs/crate/curve25519-dalek-derive/0.1.1/source/LICENSE-APACHE

### `version_check` 0.9.5

The exact-version docs.rs documentation states that the package is available under either Apache-2.0 or MIT. The upstream `v0.9.5` source tree contains `LICENSE-APACHE` and `LICENSE-MIT`.

- Exact-version documentation: https://docs.rs/crate/version_check/0.9.5
- Upstream `v0.9.5` source tree and license files: https://chromium.googlesource.com/external/github.com/SergioBenitez/version_check/+/refs/tags/upstream/v0.9.5/

## Enforcement model

The policy does **not** globally interpret slash as `OR`.

Each exception is bound to all of the following:

1. Exact package name.
2. Exact package version.
3. Exact crates.io registry source.
4. Exact original `license` string (`MIT/Apache-2.0`).
5. Exact Cargo.lock archive checksum.
6. A reviewed evidence URL and the two upstream license filenames.

The auditor first attempts strict SPDX parsing. It consults a legacy override only if the declaration is not parseable SPDX and every identity/checksum field matches. It then validates the normalized `MIT OR Apache-2.0` expression against the normal allowlist. A changed version, source, declaration, checksum, missing lock entry, or unknown package remains `REVIEW/DENY`.

This is a metadata interpretation for these two exact upstream releases; it is not a relicensing of either dependency and does not modify their upstream Cargo manifests.

## Distribution obligations

The dependency audit report is not a substitute for third-party notices. A release process must retain the upstream MIT and Apache license texts and relevant copyright notices for every redistributed dependency. The current source snapshot records the exact packages and evidence above; a release bundle must include the applicable upstream license texts when distributing binaries or source that incorporates these crates.

## Validation boundary

CI #149 generated the platform lockfile and failed the dependency audit on
these two exact legacy declarations. C1.3.13 added lockfile-bound review
records and regression tests. The remediation was accepted by exact-commit
CI #152 (`28d1daf118f310ebd8a9751f6d7e1582cdd02d20`): 86 packages inspected,
zero policy failures, and both exact override checksum matches verified.

The CI #152 report prints the exact registry source and Cargo.lock checksum
alongside each applied legacy override, plus both evidence URLs. This approval
is limited to the reviewed locked dependency set and is not a global SPDX
shorthand conversion.
