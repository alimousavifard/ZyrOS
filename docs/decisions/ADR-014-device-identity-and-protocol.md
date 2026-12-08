# ADR-014: Device Identity and Authenticated Fabric Protocol

- **Status:** Proposed for approval
- **Date:** 2026-12-06

## Context

RHELMA's Node protocol provides signed envelopes and receipts. The original envelope verification path can validate a signature against the public key embedded in the same message, which proves key possession but does not establish that the key belongs to the claimed Node.

## Decision

ZyrOS Device Fabric uses an external identity authority/trust store to resolve Node keys. Signed envelopes bind protocol version, message ID, audience, issue time, expiry, signer ID, intent, capability, classification, placement and payload. Receivers verify against the externally resolved key and atomically claim the message ID before side effects.

A Node endpoint's stable identifier is independent of its rotatable public key. Inventoried Device resource identity is a separate concept defined by proposed ADR-036. Work receipts bind the assigned provider, requester, work ID, capability and input/output digests.

## Consequences

- Embedded public keys are provenance metadata, not trust anchors.
- Replay protection requires a persistent atomic implementation in production.
- Identity enrollment, rotation and revocation remain explicit Device Fabric responsibilities.
