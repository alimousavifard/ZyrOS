# ZyrOS security model

## 1. Security objectives

ZyrOS aims to preserve local user authority, isolate privileged mechanisms, minimize the kernel attack surface, and prevent probabilistic components from directly authorizing system side effects.

## 2. Trust boundaries

The proposed Node/Device vocabulary and the distinction between identity, trust, health, availability and lifecycle are defined in [DEVICE_MODEL.md](DEVICE_MODEL.md). An identifier or discovered capability is not an authorization grant.

### Kernel boundary

The kernel owns CPU privilege state, memory mappings, frame ownership, interrupt state, process isolation and privileged device access. Kernel mechanisms must be deterministic and must not depend on AI, network connectivity or a remote control plane.

### Intelligence boundary

Models and Agents may interpret intent, produce plans and request capabilities. They are not security principals by themselves and do not receive ambient kernel authority.

Every side effect must pass through a local policy and execution boundary that checks principal identity, capability, scope, data classification, user consent and current system state.

### RHELMA boundary

RHELMA may authenticate a global/workspace principal and issue a signed request. The destination ZyrOS Node independently authenticates the service identity and applies local authorization. Remote authority cannot silently widen local authority.

### Device Fabric boundary

A signed message is not automatically trusted. Node identity is the authenticated execution-boundary identity; Device identity identifies an inventoried resource and does not independently grant network or execution authority. Verification must use an externally resolved trust anchor, expected signer, audience, time bounds and a persistent atomic replay claim before side effects. The current in-memory replay guard is a test/development adapter, not a production implementation.

## 3. Memory and page-table rules

- A physical frame is accessed only through an owned token or an explicitly borrowed, validated mapping.
- A frame is not reclaimed while a mapping, CPU, device or other consumer may still reference it.
- Active page-table mutation requires complete alias inventory, exact-entry revalidation, TLB invalidation and rollback.
- Active PTE updates that can race hardware-managed Accessed/Dirty changes use aligned atomic compare-exchange/retry and preserve the latest A/D bits. A volatile software read/modify/write is not an accepted update mechanism.
- The Accessed bit is hardware-maintained and may change when a page-table hierarchy is used. Only architecturally mutable A/D bits may be ignored for the active leaf transaction; unrelated flags remain rejected.
- Candidate Address Spaces remain detached unless a separately reviewed transition protocol explicitly activates them.
- A test-only CR3 rollback probe is not evidence of production activation. GATE-01 (ADR-083, candidate pending CI) instead re-verifies rollback with the production mechanism in the normal boot on every boot, re-evaluates readiness to Go (blocker mask 0), then commits permanently to the candidate root with IF=0; there is no post-commit rollback, the old root is retained, and the retained live table frames (used=9 of capacity 512; 503 unused returned) are excluded from Buddy (reserve-exact) and fallback-PMM allocation.
- Resource optimization must preserve memory ownership, zero-before-exposure, W^X, isolation, TLB correctness, rollback, authorization and audit; see [RESOURCE_EFFICIENCY.md](RESOURCE_EFFICIENCY.md).
- Local TLB invalidation does not provide an SMP shootdown protocol.

### Resource exhaustion and adaptive control

- Resource limits are part of the security boundary: untrusted workloads and
  Agents must not monopolize RAM, CPU, storage, network or accelerator capacity.
- Quotas are hierarchical; child processes and delegated Agents cannot bypass
  an aggregate parent limit by multiplying identities or work items.
- Admission control and enforcement must be local and deterministic. Remote
  telemetry, model output and discovered hardware capabilities are advisory
  until validated.
- AI may propose bounded resource changes but cannot modify Kernel allocator
  state, page tables, reservations, emergency reserves, authorization or
  security policy.
- Resource-pressure recovery must not reclaim live, pinned, DMA-visible or
  ambiguously owned memory. Privileged transitions fail closed on exhaustion.
- Telemetry must be minimized, access-controlled and bounded; resource
  prediction does not justify collecting secrets, prompts or unrelated user
  content.

See [RESOURCE_EFFICIENCY.md](RESOURCE_EFFICIENCY.md) for budget contracts,
pressure states, fairness and recovery requirements.

## 4. W^X and NX

The project has tested a transactional NX update and forced rollback for a reserved 64 KiB test zone. This is scoped evidence only. It does not establish whole-system W^X compliance, complete HHDM alias safety, large-page splitting, global TLB correctness or SMP safety.

## 5. Current security non-claims

The current source does not provide:

- accepted production CR3 activation (GATE-01 is a candidate pending exact-commit CI, ADR-083);
- user/kernel privilege separation;
- process isolation;
- SMP or remote TLB shootdown;
- a production interrupt-controller or driver framework;
- a production sandbox;
- production persistent replay protection;
- an AI execution broker connected to privileged operations.

The production activation decision was `NO-GO` through UM-02b; GATE-01 (ADR-083) is the candidate that closes the gate and remains unaccepted until exact-commit CI passes with all 33 profiles.

## 6. Vulnerability reporting

Do not publish exploitable vulnerability details in a public issue. Use GitHub Security Advisories for private vulnerability reporting where the repository settings permit it. Include the affected commit, reproduction steps, impact and any relevant QEMU diagnostics. Do not include private keys, credentials or unrelated personal data.
