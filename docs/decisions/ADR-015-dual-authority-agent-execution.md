# ADR-015: Dual-Authority Agent Execution

- **Status:** Proposed for approval
- **Date:** 2026-12-06

## Context

A RHELMA Agent may act for a human/workspace principal and may request operations on a ZyrOS Node. RHELMA authorization alone cannot prove that the requested local OS operation is safe or permitted by the Node owner.

## Decision

Require two independent authorization checks:

1. RHELMA checks the human/workspace principal, Agent mandate, RHELMA policy and relevant entitlements.
2. ZyrOS checks the authenticated caller, local user consent, local capability manifest, data classification, placement and Node policy.

The effective authority is the intersection of both grants. Delegation cannot expand the original principal's authority. The model itself is never an authority source.

## Consequences

- A valid RHELMA token does not directly authorize Kernel or System API operations.
- Every state-changing action passes through the ZyrOS Policy Engine and Execution Broker.
- Audit records retain both the originating human and the executing Agent identity.
