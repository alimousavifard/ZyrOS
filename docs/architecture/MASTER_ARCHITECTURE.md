# ZyrOS Master Architecture

**Status:** Proposed architecture baseline, 7 December 2026
**Kernel candidate:** 0.0.80, accepted source commit `34c7265` (CI #133); C1.3.2 physical-alias inventory candidate pending validation
**Platform workspace:** 0.1.0, host-side contracts; not a production user-space yet

## 1. Product definition

ZyrOS is an **AI-Native Computing Platform**. Its user-facing experience is an **Intelligent Operating Environment**. These are complementary definitions: the former describes the complete technology platform; the latter describes how people interact with it.

ZyrOS combines an independent operating-system foundation, a modular system platform, controlled intelligence services, portable workloads and secure coordination across devices.

The user should be able to express an objective, while ZyrOS discovers the relevant context and capabilities, plans an operation, checks authority, executes through structured interfaces and verifies the result. The user remains the owner of data, permissions and autonomous-execution policies.

## 2. Non-negotiable principles

1. **Independent Core:** boot and fundamental local operation do not depend on AI, Internet, Cloud or RHELMA.
2. **Local-first:** sensitive processing remains local unless policy explicitly permits another location.
3. **Model independence:** models and providers are replaceable adapters.
4. **User sovereignty:** the model is never the authority for its own permissions.
5. **Capability security:** each process, service and Agent receives only explicit capabilities.
6. **Verified execution:** state-changing operations have defined inputs, authorization, audit and result verification.
7. **Graceful degradation:** loss of a model, provider, service or remote Node does not unnecessarily disable independent local operation.
8. **Incremental engineering:** preserve the existing Kernel and add abstractions only when supported by concrete requirements.

## 3. System planes

### 3.1 Experience Plane

- Command Center
- AI Companion
- Live System View
- Workspace
- Device Network
- Automation Studio
- Knowledge Space

The Experience Plane must use public, versioned APIs. It must not bypass authorization or call Kernel internals directly.

### 3.2 Intelligence Plane

Two cooperating but separately governed areas:

**Control & Governance:** Agent identity, authorization, policy, delegation, approvals, audit and consent.

**Runtime & Coordination:** model gateway/router, context, memory, planning, orchestration, Agent lifecycle, tool registry, workflows, execution broker and verification.

The user's experience may appear to be one assistant, but execution is distributed. Each Node may host a local Intelligence Runtime; higher-level coordination is optional and must not be a boot dependency.

### 3.3 System Platform Plane

- Versioned System API
- Service supervisor
- Device model
- Storage and filesystem services
- Networking
- Identity and local authorization
- Resource accounting
- Observability
- Updates and recovery

System API contracts must be distinct from Kernel-private interfaces. Higher-level requests are validated by System Services before reaching privileged Kernel operations.

### 3.4 Workload Platform Plane

Support multiple workload types:

- Native processes for performance-critical and system workloads.
- Sandboxed WebAssembly components for portable extensions and tools where appropriate.
- Other isolated workload backends only when justified by requirements.

WASM is an option, not a requirement for all applications. Drivers and hardware-critical code remain native and controlled by the OS.

### 3.5 Kernel & Hardware Plane

The current Rust `no_std` Kernel remains the foundation. Its responsibilities are memory, execution, address-space isolation, interrupts, scheduling, IPC, capabilities and architecture-specific hardware control as those features are implemented and validated.

Do not rewrite the current Kernel into a pure Microkernel merely to match a label. Keep a small modular Kernel with explicit privilege and capability boundaries; move complex services to user space when the execution model supports it.

## 4. Cross-cutting Device Fabric

ZyrOS Device Fabric connects independently operating Nodes. Its responsibilities include:

- device identity and secure enrollment;
- authenticated discovery;
- capability advertisement;
- encrypted communication;
- task delegation and receipts;
- placement and data-classification enforcement;
- replay protection;
- offline operation and reconnection;
- failure isolation.

A Node must enforce its own local policy even when a remote coordinator requests work. Device Fabric is not a single central intelligence server.

## 5. Intelligence and execution security

The model proposes; deterministic policy decides. Every Agent has an identity and task-scoped authority. Delegated authority cannot exceed the delegator's authority. Untrusted content, tool output, websites and model output cannot grant permissions.

Initial autonomy levels:

| Level | Meaning |
|---|---|
| L0 | Read and analyze |
| L1 | Recommend actions |
| L2 | Execute after explicit approval |
| L3 | Execute automatically within previously approved policies |

Unrestricted autonomy is not an initial product goal.

State-changing operations should follow: intent → context → plan → capability resolution → local authorization → approval if required → execution → verification → audit/recovery.

## 6. RHELMA relationship

RHELMA is an independently useful, owner-controlled intelligent network platform. It is not the ZyrOS Kernel and must not become a mandatory boot or local-administration dependency.

ZyrOS owns hardware, Kernel, local system APIs, local system security, local Agent execution and Device Fabric. RHELMA owns its human/workspace identity, community/workstation services, RHELMA Agent governance, network registry, federation and RHELMA-specific work/value services.

RHELMA may run as an optional user-space platform on ZyrOS. It may also continue running on supported non-ZyrOS hosts. See [RHELMA Integration](../integration/RHELMA_INTEGRATION.md).

## 7. Current host-side platform workspace

The separate `platform/` Cargo workspace contains initial contracts adapted from RHELMA:

- `zyros-capabilities`: action manifests, risk metadata and schema validation;
- `zyros-device-protocol`: classification, placement, signed envelopes and work receipts;
- `zyros-intelligence-profile`: signed per-Node intelligence configuration;
- `zyros-model-router`: eligibility filters and adaptive provider scoring.

This workspace is deliberately excluded from the root Kernel workspace. It is host-side Rust code and does not imply that ZyrOS has a production user-space, scheduler, Agent runtime, persistent work coordinator or native AI inference.

## 8. Product strategy

**First native product:** ZyrOS Node, a deliberately narrow installable and manageable machine profile.

**Early experience prototype:** ZyrOS Command Center on Linux/Windows to validate the Intelligence Core without waiting for the Kernel to provide a desktop environment. It must use host adapters and must not be represented as native ZyrOS functionality.

Future profiles/products include Gateway, Edge, Vault, Cloud, AI Node, Desktop, Mobile and Robotics. Each is gated on the underlying hardware, security, runtime and recovery capabilities actually being implemented.

## 9. Parallel engineering tracks

- **Kernel Track:** memory foundation → virtual memory → interrupts/time → scheduler/processes → user mode/IPC/capabilities → selected drivers and system services.
- **Intelligence Track:** model gateway → memory/context → capability registry → governance → execution broker → verification/audit → first end-to-end operational workflow.
- **Product/Integration Track:** host prototype → System API integration → Intelligent Node → Device Fabric → wider profiles.

The tracks may proceed in parallel only where interfaces and dependencies are explicit. The first end-to-end vertical slice should be a real system-health assessment with read-only data collection, diagnosis, permissioned remediation and result verification.

## 10. Quality gates

A feature is complete only when source implementation, tests, integration behavior, security boundaries and reproducible evidence exist. Track separately:

- Kernel correctness and memory safety;
- system-service reliability and recovery;
- Agent task completion and tool-selection accuracy;
- unauthorized-action rate and permission enforcement;
- verification and rollback success;
- offline capability, latency and resource cost;
- cross-Node identity, replay and data-placement guarantees.

A compiling type or passing unit test is not proof of a production subsystem.
