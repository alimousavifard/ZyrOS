# ADR-016: RHELMA Code Reuse and Shared Contracts

- **Status:** Accepted; licensing clause superseded by ADR-030
- **Date:** 2026-12-06

## Context

RHELMA contains mature design work and reusable Rust components for capability manifests, Node protocols, intelligence profiles, adaptive routing, useful-work orchestration and sandboxed remediation. Not every component is production-ready for the ZyrOS environment, and several RHELMA services depend on databases, Tokio and network infrastructure unavailable to the current Kernel.

## Decision

Reuse and adapt owner-authorized RHELMA code in a separate hosted `platform/` Cargo workspace. The first integration baseline contains:

- `zyros-capabilities`;
- `zyros-device-protocol`;
- `zyros-intelligence-profile`;
- `zyros-model-router`.

Do not add these crates to the root Kernel workspace. Do not copy pilot-only or incomplete services as production components. Work orchestration, durable registry, generic workload sandbox and hardware attestation are deferred until their persistence and enforcement gaps are resolved.

## Consequences

- Shared logic can be tested without changing the freestanding Kernel build.
- The Kernel remains AI-, network- and RHELMA-independent.
- Code provenance is documented in the repository-root `NOTICE` file.
- The original unlicensed state was superseded by ADR-030: project-authored ZyrOS code is dual-licensed under MIT OR Apache-2.0; third-party dependencies retain their upstream licenses.
