# ADR-013: RHELMA and ZyrOS Product Boundary

- **Status:** Proposed for approval
- **Date:** 2026-12-06

## Context

RHELMA is an existing owner-controlled distributed intelligent-network platform. ZyrOS is an independent operating-system and AI-native computing platform. A direct repository or Kernel merge would couple boot, hardware and local system operation to a higher-level network product.

## Decision

Keep RHELMA and ZyrOS as independently useful products with a defined integration boundary. ZyrOS owns the Kernel, local System API, local security and Device Fabric. RHELMA owns its human/workspace identity, Realm/Workstation services, network Agent services, registry, federation and RHELMA-specific work/value services.

RHELMA may run as optional user-space software on ZyrOS and may continue to run on other supported hosts.

## Consequences

- ZyrOS boots and operates locally without RHELMA.
- RHELMA can integrate with ZyrOS through versioned contracts.
- Each platform independently enforces its own authority boundary.
- Shared code must be extracted into explicit platform contracts, not imported into the Kernel.
