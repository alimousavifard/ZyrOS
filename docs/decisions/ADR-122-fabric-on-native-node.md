# ADR-122: Fabric on the native node (FAB-02)

Status: FAB-02 implemented locally on `6eeaa58`
(FAB-01 accepted on main); exact-commit CI is the
acceptance gate.

## Context

FAB-01 (ADR-121) proved the authenticated two-node
link at protocol level on host UDP sockets. The
kernel and netsvc did not send or receive fabric
frames, so no real ZyrOS node had ever spoken the
protocol. FAB-02 puts the endpoint on the native
node without changing the layering: the kernel owns
device/DMA and live inventory facts, netsvc (ring 3)
owns Ethernet/ARP/IPv4/UDP and now the fabric
endpoint, init owns the operator surface.

Design input credit: policy epoch/nonce staleness,
denial provenance and evidence-manifest ideas were
flagged from Joshua Kleinsasser's Sovereign
Intelligence Protocol briefing (see ADR-119). No SIP
code, text or specific mechanism is used; he is to
be credited/asked before anything specific is
adopted when Fabric/policy work goes further.

## Decision 1: operator-opened bounded listen window

The operator command `fabric` (code 36) opens one
1024-tick listen window in netsvc on UDP port 7778
and reports `fabric: accepted=A rejected=R peer=P
health=H drops=D timeout=T`. Netsvc never listens in
the background; the window is bounded like the `udp`
op, and `fabric` while netsvc is stopped is
kernel-mapped to `net: stopped` (FIX-08 pattern).
Help gains `fabric` (console pins 983 -> 990,
989 -> 996).

At window start netsvc broadcasts an authenticated
Hello carrying the node's inventory summary. A peer
answers a broadcast Hello with a unicast Hello
(unicast Hello is never answered again, so there is
no ping-pong). Observe requests are answered through
the FAB-01 policy gate: `Observe` only, every other
capability denied with provenance.

## Decision 2: kernel-built summary, ABI v0.19

Netsvc must never fabricate inventory. ABI v0.19
appends selector `NODE_OP_FABRIC` (4) to `node`: the
kernel builds the native inventory from live state
(same builder as `device`/agent) and returns the
binary 40-byte `InventorySummary`. This selector is
open to init and to the running supervised netsvc
process only; every other selector stays init-only.
No new syscall number.

## Decision 3: build-time test key, trust on first use

Key provisioning is deliberately not improvised:
netsvc carries a build-time TEST key published in
source (`zyros-fabric-test-key-...`). It proves the
authenticated path end to end and is not a secret;
anyone can forge frames with it. Real provisioning
(storage named object, enrollment, key establishment)
is deferred to the enrollment package.

With no enrollment, `peer_id = 0` learns the first
authenticated sender (trust on first use); a
configured peer is enforced exactly as FAB-01, and a
wrong-key frame teaches nothing. Endpoint state
(learned peer, replay nonce, counters) persists
across windows for one netsvc incarnation; a netsvc
restart resets it, so replay protection restarts
with the service. The tx nonce is seeded from the
boot tick so a restarted endpoint does not reuse low
nonces a peer already accepted.

Two native nodes share the static IP 10.0.2.15
today; fabric identity is the node id and MAC, not
the IP. Source-IP-equals-ours is accepted when the
source MAC is another unicast node.

## Evidence

- `scripts/test_fabric_guest.py`: one QEMU node on a
  socket netdev, host peer with the test key:
  broadcast Hello received and authenticated, Hello
  exchange, Observe answered with the kernel summary,
  Power policy-denied, replay and tampered frames
  rejected; operator line `accepted=3 rejected=2
  peer=1`; clean shutdown.
- `scripts/test_fabric_two_node.py`: two real QEMU
  nodes (socket netdev listen/connect, distinct
  MACs/disks) open fabric windows, learn each other
  and accept authenticated frames (`accepted=2
  peer=1` on both); both shut down clean.
- Host tests: device-model learn-peer/summary
  roundtrip added to `tests/fabric_udp.rs`.

## Honest limits

Authentication and replay protection only, as
FAB-01: plaintext payloads, no encryption, no key
exchange/enrollment/discovery beyond the broadcast
Hello, no transport reliability, remote observe
only, listen window is operator-opened (no always-on
Fabric runtime), test key is public, TOFU peer
learning, endpoint state resets on netsvc restart,
static shared IP. Device-model host tests are still
not CI-wired (pending the manual `ci.yml` package).
