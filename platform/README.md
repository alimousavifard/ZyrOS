# Hosted ZyrOS platform workspace

This directory is a separate Cargo workspace for hosted/user-space Rust contracts. It is intentionally not a member or dependency of the freestanding Kernel workspace.

## Crates

| Crate | Responsibility |
|---|---|
| `zyros-capabilities` | Versioned service manifests, action schemas and capability registry |
| `zyros-device-protocol` | Signed envelopes, trusted-key verification, classification, replay-guard contract and work receipts |
| `zyros-intelligence-profile` | Signed, versioned per-Node intelligence profiles |
| `zyros-model-router` | Placement- and classification-aware model/provider selection |

These crates define contracts and algorithms. They do not constitute a complete Intelligence Core runtime, persistent Device Fabric, System API or privileged execution broker.

## Dependency and test workflow

This workspace currently has no committed `Cargo.lock`. Its semver ranges are
therefore resolved at test time and are not yet reproducible. Generate and
review the lockfile before release:

```bash
bash scripts/generate-platform-lock.sh
cargo test --manifest-path platform/Cargo.toml --workspace --locked --target x86_64-unknown-linux-gnu
```

The platform workspace must remain independent of the root freestanding
Kernel workspace. Do not add a `platform/*` dependency to the Kernel.

See [Architecture](../docs/ARCHITECTURE.md), [Development](../docs/DEVELOPMENT.md), and [Licensing](../docs/LICENSING.md).
