# ZyrOS Platform Workspace

This workspace contains **hosted/user-space platform contracts and services**. It is deliberately separate from the freestanding kernel workspace at the repository root.

The separation is intentional:

- the root Cargo workspace builds the `no_std` x86-64 kernel and memory core;
- this workspace builds `std`-based user-space contracts, protocol types, intelligence profiles, and routing policy;
- no platform crate is a kernel dependency;
- the kernel must continue to boot without networking, AI, RHELMA, a database, or a cloud service.

## Build and test

From the repository root:

```bash
cargo test --manifest-path platform/Cargo.toml --workspace
cargo fmt --manifest-path platform/Cargo.toml --all -- --check
```

## Initial crates

| Crate | Responsibility | Origin |
|---|---|---|
| `zyros-capabilities` | Versioned service/action manifests, schema validation, risk and confirmation metadata | Adapted from RHELMA capability contracts |
| `zyros-device-protocol` | Data classification, placement, signed semantic envelopes and verifiable work receipts | Adapted from RHELMA Node Protocol; trusted-key verification strengthened |
| `zyros-intelligence-profile` | Signed, digest-addressed per-Node intelligence configuration | Adapted from RHELMA Native Intelligence profile contracts |
| `zyros-model-router` | Deterministic model/provider eligibility and adaptive routing | Extracted and generalized from RHELMA AI orchestrator routing logic |

These crates are **foundational contracts and host-side libraries**, not a claim that ZyrOS already has a production user-space, Agent runtime, distributed Node service, or persistent work scheduler.

## Production boundaries

- A capability manifest describes an action; it does not itself authorize or execute it.
- A signed message is not trusted merely because it carries its own public key. Consumers must resolve the signer key from a trusted identity source.
- Replay protection requires an atomic `ReplayGuard` implementation backed by persistent state in production.
- Intelligence profile signatures must be verified against an externally trusted authority key.
- Provider routing is a recommendation. The receiving Node must independently enforce its local policy.
- In-memory/test adapters are not production persistence.
