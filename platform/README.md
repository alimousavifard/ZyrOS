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

## Test

```bash
cargo test --manifest-path platform/Cargo.toml --workspace --target x86_64-unknown-linux-gnu
```

See [Architecture](../docs/ARCHITECTURE.md), [Development](../docs/DEVELOPMENT.md), and [Licensing](../docs/LICENSING.md).
