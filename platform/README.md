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

The hosted workspace has a separate `platform/Cargo.lock`; it is independent
from the root Kernel lockfile. CI uses `cargo metadata --locked`, tests and
Clippy with `--locked` when the lockfile is present. If it is absent, CI
generates it and uploads it with the dependency report and complete source
artifact for review.

CI #152's full-source and governance artifacts include `platform/Cargo.lock`,
and its report inspected 86 packages with zero policy failures. Artifact
inclusion does not by itself prove that the lockfile is tracked in Git. Before
calling the workspace fully reproducible, verify this in the repository:

```bash
git ls-files --error-unmatch platform/Cargo.lock
git diff --exit-code -- platform/Cargo.lock
```

The dependency lock/report artifact is named
`zyros-platform-lock-and-license-report`. The complete source artifact for
the next documentation candidate is named
`zyros-c1-3-15-full-source-with-platform-lock`.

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

The repository CI audits the resolved packages in both the freestanding
Kernel and Hosted Platform workspaces. The dependency policy accepts valid
SPDX expressions only. Exact legacy Cargo declarations are documented in
`docs/DEPENDENCY_LICENSE_REVIEW.md` and normalized only when package identity
and lockfile checksum match the reviewed record. Do not add a global shorthand
conversion.
