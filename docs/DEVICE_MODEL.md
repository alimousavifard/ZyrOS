# ZyrOS Device and Node Model

- **Status:** Architecture contract; the model crate and native inventory are implemented (D-01, ADR-119, released 0.3.0) and the first bounded agent uses them (AGT-01, ADR-120, local). No production Device Registry, enrollment, or Managed Agent is claimed.
- **Related:** [ARCHITECTURE.md](ARCHITECTURE.md), [PRODUCT_VISION.md](PRODUCT_VISION.md), [SECURITY_MODEL.md](SECURITY_MODEL.md), ADR-014 and proposed ADR-036.

## 1. Purpose

This document defines the vocabulary and conceptual contract for representing Nodes and Devices across ZyrOS Native, Managed and virtualized deployments. It is a design boundary for hosted contracts; it does not authorize Kernel dependencies or claim that discovery, inventory, enrollment or remote management is implemented.

## 2. Core concepts

### 2.1 Node

A **Node** is an independently identified ZyrOS management principal and execution endpoint that participates in coordination. For a Native ZyrOS Node, the Kernel and local System Platform enforce the boundary. For a Managed Agent Node, the identity and authority are limited to the Agent process, its host-OS account/sandbox, the host APIs explicitly granted to it, and any separately verified host-attestation evidence. A Managed Node must never be represented as though ZyrOS owns or secures the host Kernel.

Examples include:

- a physical computer running the ZyrOS kernel;
- a Linux or Windows host running a constrained ZyrOS Managed Agent;
- a virtual machine running either Native ZyrOS or a Managed Agent;
- a supported Edge appliance.

A Node is the primary endpoint for enrollment, trust, policy enforcement, local execution and audit. A remote request is addressed to a Node; the destination Node decides whether and how a requested Device operation may be performed.

### 2.2 Device

A **Device** is a physical or logical resource represented in the inventory of an owning Node. Examples include CPUs, GPUs, storage devices, network interfaces, cameras, sensors, actuators and virtualized resources.

A Device is not automatically a Node and does not automatically possess an independent network identity or authority. A Device may expose one or more capability descriptors through its owning Node.

### 2.3 Relationship

- One Node may manage zero or many Devices.
- A Device has one authoritative owning Node at a time in the initial model.
- A Device may optionally identify a parent Device for nested or composite hardware.
- Shared access to a Device is mediated by the owning Node; it does not create multiple owners.
- A virtual machine may itself be a Node when a Native ZyrOS instance or Managed Agent runs inside it. The same VM may also be represented as a virtualized resource managed by its hypervisor Node. A virtual GPU or virtual disk exposed inside the guest is a Device of the guest Node. A container is a Node only when it has a separately defined identity and isolation boundary; otherwise it is a workload owned by its host Node.

The initial one-owner rule is a simplifying invariant. Shared physical devices and multi-host fabrics require an explicit mediated ownership model rather than silently relaxing this rule.

## 3. Execution mode and deployment environment are orthogonal

Do not model Native, Managed and Virtual as three mutually exclusive values of one enum.

### 3.1 Execution and management mode

- `NativeZyrOS`: ZyrOS owns the kernel and privileged system mechanisms.
- `ManagedAgent`: a constrained Agent runs under an existing host operating system and can access only granted host APIs and permissions.

### 3.2 Deployment environment

- `BareMetal`
- `VirtualMachine`
- `Container`
- `EdgeAppliance`

A Virtual Machine may run either `NativeZyrOS` or `ManagedAgent`. The model must preserve these two independent dimensions. A VM without a ZyrOS endpoint may still be an inventory Device/resource of its hypervisor Node, but it is not automatically a ZyrOS Node.

## 4. Identity model

### 4.1 Node identity

`NodeId` is a stable, opaque identifier for the Node. It is not a public key, password, MAC address, serial number or proof of trust. The Node's cryptographic credentials may rotate without changing its logical identity, subject to an authenticated enrollment and key-rotation procedure.

### 4.2 Device identity

`DeviceId` is a stable, opaque identifier for an inventoried Device within the ZyrOS identity namespace. It is independent of mutable hardware attributes and independent of the Node's cryptographic key. Hardware serials, MAC addresses and firmware identifiers may be recorded as inventory attributes where permitted, but must not be treated as authentication credentials.

### 4.3 Trust is separate from identity

Knowing a `NodeId` or `DeviceId` does not make the entity trusted. Enrollment, trust-anchor resolution, credential rotation, revocation and local authorization remain explicit security operations.

The existing [ADR-014](decisions/ADR-014-device-identity-and-protocol.md) remains the source decision for authenticated Node protocol identity. Its use of “device identifier” should be read as the Node endpoint identity for the protocol; this document reserves `DeviceId` for an inventoried resource. This document complements ADR-014 by defining the Node-to-Device resource relationship.

## 5. Capability model

Two different kinds of capability must remain distinct.

### 5.1 Device capabilities

Device capabilities describe observable or usable resource features, such as:

- compute architecture, instruction features or accelerator support;
- memory capacity and relevant memory characteristics;
- storage type, capacity and supported operations;
- network interface characteristics;
- sensor, camera, audio or actuator functions;
- device-specific or industrial extensions.

A Device need not implement every category. The model must support optional, namespaced and versioned descriptors rather than requiring every Device to populate a fixed universal structure.

### 5.2 Service and action capabilities

Service/action capabilities describe operations exposed by a local service. The existing `zyros-capabilities` crate owns service manifests, action schemas and risk/confirmation metadata. It must not be overloaded as the hardware inventory schema.

### 5.3 Advertisement is not authorization

A capability descriptor is an assertion about what a Device or service can expose. It is not a grant of permission. The destination Node independently checks principal identity, requested capability, scope, data classification, local policy, user consent and current safety state before an operation.

## 6. State dimensions must remain independent

Do not collapse health, availability, trust and lifecycle into one status enum.

| Dimension | Example values | Meaning |
|---|---|---|
| Health | `Unknown`, `Healthy`, `Degraded`, `Unhealthy` | Observed operational condition |
| Availability | `Unknown`, `Online`, `Offline`, `Intermittent`, `Maintenance` | Reachability or service availability |
| Trust | `Unenrolled`, `Pending`, `Trusted`, `Quarantined`, `Revoked` | Security and enrollment state |
| Lifecycle | `Discovered`, `Provisioned`, `Active`, `Decommissioned` | Administrative lifecycle |

A Node may be trusted but offline. A Device may be healthy while its owning Node is unreachable. A degraded Device is not automatically untrusted. Revocation must not be represented as a health condition. Trust assurance must also record the basis of trust: a Native Node and a restricted host Agent do not provide equivalent assurance merely because both are enrolled.

## 7. Inventory and observations

Separate relatively stable descriptors from changing observations.

- **Descriptor:** identity, type, vendor/model where known, owning Node, parent relationship, static attributes and advertised capability descriptors.
- **Observation:** sampled resource values, health signals, availability, timestamp, source and freshness.
- **Event:** lifecycle transition, enrollment/revocation, capability change, fault or administrative action.

Every observation must carry enough metadata to identify its source and freshness. Stale telemetry must not be presented as current. Resource values must use explicit units and bounded/validated representations.

The initial inventory model should not assume that a remote Node's reported CPU, memory or health data is independently verified. Trust and measurement provenance must be represented separately.

## 8. Security and operation flow

1. Authenticate the requesting principal and resolve its trust anchor.
2. Authenticate the destination Node and bind the request to its intended audience.
3. Validate message version, expiry, classification and replay protection.
4. Resolve the target Device and advertised capability from the destination's current inventory.
5. Apply destination-side policy, scope, consent and safety constraints.
6. Execute only through an approved local service or execution broker.
7. Record the request, decision, execution result and verification evidence in the audit trail.

A signed message proves possession of a trusted key; it does not override local policy. A model or Agent cannot elevate its own authority. High-risk physical actions require independent safety interlocks and must not rely solely on AI output or a remote approval token.

## 9. Schema and protocol evolution

- Node and Device identifiers are opaque and stable across compatible schema upgrades.
- Inventory and capability schemas are explicitly versioned.
- Capability identifiers are namespaced and versioned; unknown optional extensions may be preserved or safely ignored according to the schema contract.
- Breaking changes require a new schema/protocol version and compatibility tests.
- Wire-envelope versioning remains owned by `zyros-device-protocol`; this document does not redefine its signature or replay semantics.
- Do not serialize Rust implementation details as a permanent wire contract without explicit compatibility tests.

## 10. Mapping to the current repository

| Existing component | Current responsibility | Boundary to preserve |
|---|---|---|
| `zyros-device-protocol` | Signed semantic envelopes, provenance, classification, placement, replay-guard contract and work receipts | Wire protocol and trust verification; not the canonical hardware inventory model |
| `zyros-capabilities` | Service capability manifests and Agent action schemas | Service/action exposure; not hardware capability inventory or authorization itself |
| `zyros-intelligence-profile` | Per-Node intelligence profiles and tool-capability configuration | Intelligence configuration; not Node enrollment or hardware identity authority |
| `zyros-model-router` | Policy-aware model/provider candidate selection | Model placement; not general device/workload scheduling |

The canonical `zyros-device-model` crate now exists (`crates/zyros-device-model`, D-01/ADR-119): shared Node/Device identifiers, descriptors, capability descriptors and state vocabulary, native inventory from live state, and the AGT-01 agent decision logic (ADR-120). There is still no production Device Registry or production Managed Agent.

No crate under `platform/` may become a dependency of the freestanding Kernel. Kernel-to-platform integration must use a versioned local System API after that API exists.

## 11. Initial contract acceptance criteria

The Device Model design is ready for implementation only when:

- Node and Device semantics and ownership are unambiguous.
- Execution mode and deployment environment are separate fields.
- Identity, trust, health, availability and lifecycle are independent.
- Hardware capability descriptors are distinct from service/action capabilities.
- Schema versioning and unknown-extension behavior are specified.
- The model does not grant authority based on discovery or advertisement.
- Existing protocol and intelligence-profile contracts have a migration/compatibility plan.
- Hosted tests cover serialization, validation, compatibility and malformed input.
- The Kernel dependency boundary is enforced by workspace and CI checks.

Discovery, production transport, persistent registry, Managed Agent and distributed scheduling are separate milestones and are not accepted by this document alone.
