# ADR-036: Separate Node identity from Device resource identity

- **Status:** Proposed for review
- **Date:** 2026-12-08
- **Related:** ADR-013, ADR-014, ADR-015, ADR-034, `PRODUCT_VISION.md`, `DEVICE_MODEL.md`

## Context

ZyrOS is intended to operate both as a native operating system and as a platform for managing hosts that run another operating system. The existing hosted workspace already contains authenticated Node protocol, service/action capability, per-Node intelligence-profile and model-routing contracts. It does not yet define one canonical hardware/logical Device inventory model or a production Device Registry.

Treating a Node and a Device as the same entity would make it difficult to represent a server Node containing multiple GPUs, storage devices, network interfaces and sensors. Treating Native, Managed and Virtual as mutually exclusive values would also be incorrect: a VM can run Native ZyrOS or a Managed Agent.

## Decision proposed

1. A **Node** is an independently identified execution and security boundary. It is the endpoint for enrollment, local policy enforcement, operation brokering and audit.
2. A **Device** is a physical or logical resource inventoried by an owning Node. A Node may manage many Devices; a Device has one authoritative owning Node in the initial model.
3. Node execution/management mode (`NativeZyrOS` or `ManagedAgent`) is separate from deployment environment (`BareMetal`, `VirtualMachine`, `Container` or `EdgeAppliance`).
4. `NodeId` and `DeviceId` are stable opaque identifiers. Neither identifier is itself a credential or proof of trust. Cryptographic keys may rotate independently through authenticated enrollment procedures.
5. Hardware/device capability descriptors are separate from service/action capability manifests. The existing `zyros-capabilities` crate remains responsible for service/action contracts.
6. Health, availability, trust and lifecycle are independent state dimensions.
7. Capability advertisement and discovery do not grant permission. The destination Node applies local authorization and safety policy before every side effect.
8. Shared contracts live in the hosted `platform/` workspace. No hosted crate becomes a Kernel dependency.

## Consequences

- The proposed `DEVICE_MODEL.md` becomes the vocabulary and schema-design reference.
- A future `zyros-device-model` crate may hold Node/Device IDs, descriptors, capability descriptors and state vocabulary after this ADR is accepted.
- `zyros-device-protocol` continues to own wire envelopes, signature verification, classification, replay-guard contract and receipts.
- `zyros-intelligence-profile` remains an intelligence configuration contract; it is not an enrollment or hardware identity authority.
- Existing string-based Node identifiers require a compatibility plan before any wire or serialized type migration.
- Discovery, persistent registry, Managed Agent, remote operations and distributed scheduling remain separate implementation milestones.

## Acceptance evidence required

Before acceptance, review the proposed schema against the existing hosted crates and ADR-014, add compatibility/serialization tests for any implementation, verify that `platform/` remains independent of the Kernel workspace, and document trust, ownership, lifecycle and schema-evolution behavior.
