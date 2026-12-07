# Hosted ZyrOS platform workspace

This directory is a separate Cargo workspace for hosted/user-space Rust
contracts. It is intentionally not a member or dependency of the freestanding
Kernel workspace.

## Crates

| Crate | Responsibility |
|---|---|
| `zyros-capabilities` | Versioned service manifests, action schemas and capability registry |
| `zyros-device-protocol` | Signed envelopes, trusted-key verification, classification, replay-guard contract and work receipts |
| `zyros-intelligence-profile` | Signed, versioned per-Node intelligence profiles |
| `zyros-model-router` | Placement- and classification-aware model/provider selection |

These crates define contracts and algorithms. They do not constitute a
complete Intelligence Core runtime, persistent Device Fabric, System API or
privileged execution broker.

## Dependency and test workflow

The hosted workspace uses its own `platform/Cargo.lock`, separate from the
Kernel lockfile. If the lockfile is absent, the CI bootstrap step generates it,
uses it for `--locked` tests, and uploads both the lockfile and a complete source ZIP as CI artifacts so
they can be reviewed and committed without copying individual files. The lock
and report artifact is named `zyros-platform-lock-and-license-report`; the
complete source artifact is named
`zyros-c1-3-14-full-source-with-platform-lock`. Do not claim the workspace is
fully reproducible until the generated lockfile is committed to the repository.

Local generation and validation:

```bash
bash scripts/generate-platform-lock.sh
cargo metadata --manifest-path platform/Cargo.toml --locked --format-version 1
cargo test --manifest-path platform/Cargo.toml --workspace --locked --target x86_64-unknown-linux-gnu
cargo clippy --manifest-path platform/Cargo.toml --workspace --all-targets --locked --target x86_64-unknown-linux-gnu
```

The workspace must remain independent of the freestanding Kernel. Do not add
`platform/*` dependencies to the Kernel. See [Architecture](../docs/ARCHITECTURE.md),
[Development](../docs/DEVELOPMENT.md), [Licensing](../docs/LICENSING.md), and
[Commercial Use](../docs/COMMERCIAL_USE.md).


## Reproducibility and dependency licensing

This workspace has its own committed `Cargo.lock` and is tested with
`--locked`. The repository CI audits the resolved packages in both the
freestanding Kernel and Hosted Platform workspaces.

The dependency policy accepts valid SPDX expressions only. Exact legacy
Cargo declarations are documented in `docs/DEPENDENCY_LICENSE_REVIEW.md`
and are normalized only when package identity and the lockfile checksum
match the reviewed record. Do not add a global shorthand conversion.
