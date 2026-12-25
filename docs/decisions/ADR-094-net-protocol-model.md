# ADR-094 — Net protocol model, host-only (NW-01)

Status: candidate pending exact-commit CI. NV-08 is
accepted: PR #31, exact-commit CI Run #455 green
(5m36s, all 34 profiles), squash-merged to `main` as
`8f0c208`, version `0.1.0`; Node v0 is complete
exactly as contracted in ADR-093. WBS `ZYR.04.04`
moves to in progress with NW-01. Profile count stays
34, version stays `0.1.0`, no new records, and the
default ELF is byte-identical: `src/net.rs` is a pure
host model, not declared in the guest crate yet.
`ci.yml` needs one added host-model step for
`src/net.rs` (prepared for Mimo, marker step name
contains `NV-01 marker`; workflow files cannot be
pushed via the GitHub App route).

## Context

Networking was deferred out of Node v0 to v0.1 with
its own design and approval. Mimo approved the v0.1
networking design recommendations on 2026-12-26, in
full:

- The protocol stack runs in a supervised ring-3 net
  service; the kernel owns only the device (PCI
  discovery, virtqueues, DMA buffers, a narrow
  capability-gated frame pipe). Wire bytes are the
  most hostile input the node will see, so the parser
  stays out of ring 0; a parser fault is a supervised
  restart, not a node failure.
- Protocol scope is Ethernet II, ARP, IPv4, ICMP echo
  and UDP. No TCP in v0.1 (its state machine is its
  own design; a v0.2 candidate), and no DHCP, DNS,
  IPv6, routing, forwarding or sockets API.
- Static addressing first: `10.0.2.15/24`, gateway
  `10.0.2.2` (QEMU slirp defaults), with a persisted
  override in a later storage record version. DHCP is
  a possible later package.
- Polling, not interrupts: the dispatcher polls the RX
  used ring with a bounded frames-per-pass budget,
  following the console COM1 precedent. IOAPIC device
  routing is its own later package.
- Package naming NW-01..NW-04, ADRs 094-097.
- Version stays `0.1.0` through NW-01..NW-03 and
  bumps to `0.2.0` at the NW-04 demo gate.
- The deterministic CI proof core is ARP + ICMP to
  the slirp gateway (QEMU-internal, no host network
  dependence); the UDP echo peer runs on the CI
  runner loopback via slirp hostfwd.

Package sequence: NW-01 this host model; NW-02
legacy virtio-net device + frame pipe in production
(ADR-095); NW-03 ring-3 net service with ARP + ICMP
`ping` and operator commands (ADR-096); NW-04 UDP
echo, flood/drop counters and the Node v0.1 demo
gate (ADR-097). The kernel independence invariant
carries over: the node boots and passes Node v0 with
the NIC absent, and no network command channel exists
in v0.1 (the operator stays on the local console;
remote management is the separate Fabric track).

## Decision

NW-01 is exactly the pure, allocation-free model in
`src/net.rs`, host-tested standalone like
`src/storage.rs` was for NV-07a:

- Ethernet II parse/build: ethertypes ARP `0x0806`
  and IPv4 `0x0800` only; frames bounded to
  14..1514 B; broadcast/multicast RX accepted only
  for ARP; multicast/broadcast source MAC rejected.
- ARP request/reply parse/build, gratuitous ARP,
  reply construction, and a 4-entry cache with a
  static tick timeout (512 ticks in the model;
  NW-03 binds it to the production tick),
  last-reply-wins learning, oldest-entry eviction and
  exact insert/update/eviction/expiration/hit/miss
  counters. A sender claiming our IP from another
  MAC is the `arp-conflict` drop class and is never
  learned. Last-reply-wins is documented as not a
  security property: no trust is claimed from ARP.
- IPv4 parse/build: no options (IHL > 5 rejected),
  no fragmentation (MF or offset rejected, DF
  allowed and set on build), header checksum
  verified and computed, total length exact against
  the frame (Ethernet padding ignored), TTL 64 out
  and TTL 0 in rejected, protocols ICMP and UDP
  only, destination must be our static address,
  zero/multicast/broadcast sources rejected.
- ICMP echo request/reply parse/build with checksum
  verification and exact identifier/sequence matching
  for replies; other ICMP types are classed drops.
- UDP parse/build with pseudo-header checksum
  verification; a zero checksum field is accepted
  per RFC 768 and recorded on the parsed datagram
  (`zero_checksum`), while built datagrams never
  carry the zero sentinel (a computed zero is sent
  as `0xffff`). Length bounds exact, zero ports
  rejected, bound echo port 7777 recorded as a model
  constant for NW-04.
- Checksums: one RFC 1071 internet checksum core for
  the IPv4 header and ICMP, plus the UDP
  pseudo-header form.
- Buffer ownership state machine for the fixed pool
  NW-02 will back with DMA frames (RX 8 + TX 8
  buffers of 2048 B): RX `Free -> DeviceOwned`
  (posted) `-> Filled -> CopiedOut -> Free`, with a
  classed-drop path `Filled -> Free` and oversize/
  runt completions dropped in place; TX mirror
  `Free -> CopiedIn -> DeviceOwned -> Free`, with
  out-of-range submits refused in place. Every other
  transition is rejected with the state unchanged
  and counted: no double-post, no
  use-after-complete, no release while device-owned.
  Per-buffer generation counters make wrap/reuse
  exact.
- Malformed rejection is classed with a fixed,
  documented check order per layer (module docs in
  `src/net.rs`): truncated, oversize, ethertype,
  bad-source, not-for-us, then ARP fields/opcode/
  conflict, IPv4 version/IHL/options/fragment/
  checksum/length/TTL/protocol, ICMP type/code/
  checksum/id-seq match, UDP length/checksum/port.
  Twenty-three drop classes with stable string names
  and exact per-class counters; a flood degrades to
  counters, never to unbounded state.
- Evidence: host tests inside `src/net.rs` (standalone
  `rustc --test -D warnings`, the new `MODEL=` CI
  step) plus `tests/test_net_model.py`, an independent
  Python validator that builds frames from scratch,
  mutates one field at a time through every drop
  class in the same fixed order, sweeps single-byte
  flips, and extracts constants and class names from
  `src/net.rs` so model and suite cannot drift
  silently (NV-04 ELF-loader precedent).

## Consequences and honest bounds

- NW-01 proves parser/builder, checksum, cache and
  ownership logic on the host only. It is not
  networking: no NIC driver, no guest behaviour
  change, no records, no operator commands, and the
  node still has no network interface until NW-02
  and NW-03 land and pass exact-commit CI.
- The model constants that later packages must bind
  exactly are pinned here: pool shape (8 + 8 buffers,
  2048 B), ARP cache size and timeout, static
  addresses, echo port 7777, TTL 64. NW-02 audits the
  retained DMA frames against this pool shape.
- Require exact-commit CI with all 34 profiles,
  including the new host-model step once Mimo applies
  the prepared `ci.yml`, before accepting NW-01.
