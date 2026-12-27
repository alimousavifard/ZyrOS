# ADR-121: Authenticated two-node fabric link (FAB-01)

Status: FAB-01 implemented locally on `238f04c`
(AGT-01 accepted on main); exact-commit CI is the
acceptance gate.

## Context

D-01 (ADR-119) defined the Node/Device/Inventory/
Capability/Policy vocabulary with no wire format.
AGT-01 (ADR-120) made policy and audit live on one
node. The next fabric step is the smallest honest
link between two nodes: prove identity, exchange
inventory, and gate what a peer may ask for, before
any enrollment, discovery or remote control exists.

## Decision 1: authenticated, replay-guarded frames

`crates/zyros-device-model/src/fabric.rs` defines one
fixed frame carried in a single UDP datagram: magic,
version, kind, sender node id, monotonic nonce,
bounded payload, and an HMAC-SHA-256 tag under a
pre-shared 32-byte key. SHA-256/HMAC are implemented
in the crate (`no_std`, no dependencies) and pinned
by known-answer tests. Tag comparison is
constant-time. A receiver accepts a nonce only once
and only in increasing order, so captured frames
cannot be replayed; authentication and replay checks
run before policy, and a rejected frame changes no
state except counters and audit.

Honest scope: authentication and replay protection
only. Payloads are plaintext. There is no encryption,
no key exchange, no peer discovery, no enrollment
and no transport reliability. Confidentiality needs
an AEAD construction plus key establishment and is
deferred rather than improvised. The key is
provisioned out of band and never crosses the wire.

## Decision 2: inventory summary, remote observe only

Peers exchange a fixed 40-byte inventory summary
(node id, boot count, uptime, health rollup, device/
workload counts, capability set) via Hello and
ObserveResponse frames. The only remote capability
is `Capability::Observe`, decided by the existing
policy gate (`fabric_policy`, epoch/nonce staleness
guard, denial provenance). Any other requested
capability is denied with provenance before any
state change. No remote service control, spawn,
storage, network or power action exists.

## Decision 3: proof level

The two-node proof is a host test over real UDP
sockets (`tests/fabric_udp.rs`): two endpoints
exchange Hello, complete a policy-gated remote
observe, and reject replay, tampered payload,
wrong-key and unknown-peer frames; a Power request
is policy-denied. The kernel does not yet send or
receive fabric frames: netsvc integration, key
provisioning on a native node, and a two-QEMU-node
proof are the next package, not claimed here.
Device-model host tests are still not CI-wired
(pending the manual `ci.yml` package), though the
kernel build compiles the crate in every profile.

## Attribution

Policy epoch/nonce staleness guard, denial
provenance and evidence-manifest ideas remain
recorded design inputs from Joshua Kleinsasser
(Sovereign Intelligence Protocol) per ADR-119; no
SIP code, text or specific mechanism is used, and he
is to be credited/asked before anything specific is
adopted when Fabric/policy work deepens.
