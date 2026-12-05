# RHELMA and ZyrOS Integration Plan

**Status:** Initial code integration baseline
**RHELMA source snapshot:** branch `p2-implementation`, HEAD recorded as `14ccc4501752f67cc37908177de32c9e413c1fe2`
**Input bundle:** `rhelma-review-bundle-20260914T065623Z.tar.gz`

## 1. Integration decision

RHELMA is owned by the ZyrOS project owner. Its code and engineering experience may be reused and modified for ZyrOS. The chosen architecture is **complementary products with shared contracts**, not a monolithic repository merge and not a Kernel dependency.

ZyrOS must boot and provide local system operation without RHELMA. RHELMA may run as an optional user-space network/product platform on ZyrOS and may continue to run on Linux or other supported hosts.

## 2. Ownership boundary

| Capability | Owner |
|---|---|
| Kernel, memory, scheduling, process isolation, drivers | ZyrOS |
| Local System API and local system authorization | ZyrOS |
| Local system Agent and execution broker | ZyrOS |
| Device Fabric and device-level identity | ZyrOS |
| Global human/workspace identity | RHELMA |
| Workstation, Realm and community services | RHELMA |
| RHELMA Agent services and RHELMA-specific governance | RHELMA |
| RHELMA Node Registry and federation | RHELMA |
| RHELMA Useful Work and value/economy services | RHELMA |

When a RHELMA Agent requests a local OS operation, RHELMA's authority is necessary but not sufficient. ZyrOS must independently authorize the operation under the local user's policy and the Node's security state.

## 3. Code adapted into `platform/`

### 3.1 `rhelma-capabilities` → `zyros-capabilities`

Reused ideas and implementation patterns:

- versioned service capability manifests;
- action definitions and canonical identifiers;
- input-schema validation;
- risk levels and confirmation metadata;
- dry-run request/response contracts;
- registry resolution and alias conflict detection.

ZyrOS adaptation:

- removed RHELMA-specific Social, Profile and Wallet built-in manifests and entitlement vocabulary;
- added a small generic System manifest for health, service status/restart, process listing/termination, storage health and network status;
- made unknown fields reject by default;
- added integer/number schema types;
- validated that action-required permissions are declared by the service;
- kept manifest resolution separate from actual authorization and execution.

### 3.2 `rhelma-node-protocol` → `zyros-device-protocol`

Reused:

- canonical data-classification vocabulary;
- placement-policy vocabulary;
- signed semantic-envelope pattern;
- Ed25519 signatures and SHA-256 digests;
- signed work receipts.

ZyrOS hardening:

- an embedded public key is never treated as a trust anchor;
- envelope verification requires an externally resolved trusted key and expected signer ID;
- audience, protocol version, issue time, expiry and maximum TTL are checked;
- `verify_and_claim` requires an atomic replay-guard contract before side effects;
- receipts bind provider identity to the externally trusted key and bind work ID, requester, capability and input/output digests.

The included `InMemoryReplayGuard` is a test/development adapter only. Production Device Fabric must implement persistent atomic replay claims shared across receiver instances.

### 3.3 `rhelma-native-intelligence` → `zyros-intelligence-profile`

Reused:

- per-Node intelligence profile model;
- digest-addressed lexicon and knowledge references;
- capability-to-tool mapping;
- local/external/specialized/hybrid model-provider configuration;
- profile version and lineage metadata;
- profile-to-envelope binding.

ZyrOS hardening:

- profile signatures are verified against an externally trusted authority ID and key;
- no RHELMA-specific fixed capability list is embedded; admission is supplied by the ZyrOS capability registry;
- tool-map keys must match their declared capability;
- external model endpoints require HTTPS;
- nested hybrid provider definitions are rejected.

Profile persistence, rollback manager and deployment lifecycle are intentionally not included yet. The RHELMA manager uses an in-memory history and its original `verify()` trusts the key embedded in provenance; those are insufficient as production ZyrOS trust and persistence boundaries.

### 3.4 RHELMA AI router → `zyros-model-router`

Reused:

- EWMA latency measurement;
- smoothed reliability score;
- circuit-breaker state;
- cost/latency/reliability weighted scoring;
- context-window eligibility;
- deterministic provider-ID tie-breaking;
- bounded fallback chain.

ZyrOS hardening:

- strict placement filtering (`LocalOnly`, `TrustedNodeOnly`, `VerifiedNode`, `PublicWorker`);
- provider maximum data-classification ceiling is enforced;
- public workers are rejected for private/high-sensitivity data by default;
- unknown context capacity fails closed by default;
- all-open circuits fail closed;
- model routing is only a selection recommendation; the target Node rechecks local policy.

## 4. RHELMA components intentionally not copied yet

| Source area | Reason for deferral |
|---|---|
| `crates/rhelma-work` | Useful state machine, but current directory adapter ignores the requested data classification; it does not distinguish local from requester-trusted providers; the included store is in-memory; submit checks idempotency before requester authorization; receipt checks need complete requester/capability binding. Rebuild after these are fixed and persistent transactional storage exists. |
| `apps/node-registry` in-memory pilot paths | Registry authority and durable state must be defined before importing into Device Fabric. |
| `apps/agent-service/src/agent_os` | Its own module documentation describes these modules as compatibility/intent envelopes; they do not own persistence, routing or execution. Reuse contracts only, not as a completed Agent OS runtime. |
| `crates/rhelma-sandbox-runner` | Primarily a controlled patch/build runner. It is not a general-purpose application sandbox or a replacement for ZyrOS process isolation. |
| TPM/SGX attestation adapters | Supplied source includes stub/example backends. No production hardware attestation claim is carried into ZyrOS. |
| Native Intelligence `ProfileManager` | In-memory history and self-asserted signature verification need a trusted authority store and durable rollback design. |

## 5. Two-sided authority flow

1. A human/workspace principal requests a task through RHELMA.
2. RHELMA authenticates the principal and checks RHELMA-specific permissions and entitlements.
3. RHELMA issues a bounded, signed request to the target ZyrOS Node.
4. The Node authenticates the RHELMA service/Agent identity against its local trust configuration.
5. ZyrOS resolves the requested action through `zyros-capabilities`.
6. ZyrOS independently checks local user consent, action permissions, data classification, placement and current system policy.
7. ZyrOS executes only through an approved System API/Execution Broker.
8. The Node verifies the result, emits an audit record and returns a signed receipt.
9. RHELMA verifies the receipt against the enrolled Node identity and records the network-level outcome.

Neither platform may silently widen the other's authority.

## 6. Build and test boundaries

The new crates live in a separate Cargo workspace at `platform/Cargo.toml`.

- Root Cargo workspace: freestanding Kernel and `no_std` memory core only.
- Platform workspace: hosted/user-space Rust contracts and algorithms.
- No `platform/*` crate is a Kernel dependency.
- CI runs Kernel/QEMU validation and platform host tests as separate checks.

## 7. Next integration milestone

The next RHELMA-derived component should be a hardened `zyros-work-coordinator`, not a blind copy of the current pilot. It must have:

- an atomic, persistent WorkStore contract;
- requester authorization before idempotency lookup and record disclosure;
- classification and placement enforcement in both discovery and assignment;
- explicit local/trusted/verified provider attributes;
- complete receipt binding to requester, work, provider, capability and digests;
- crash-safe transitions and retry semantics;
- tests for concurrent duplicate submissions, replay, cancellation and recovery.

Only after those conditions pass should distributed work execution be connected to Device Fabric.
