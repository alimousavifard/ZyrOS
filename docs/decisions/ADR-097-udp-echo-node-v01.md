# ADR-097: UDP echo and Node v0.1 demo gate (NW-04)

Status: NW-04 candidate pending exact-commit CI (34
profiles, version `0.2.0`). NW-03 is accepted: PR #35,
exact-commit CI green (all 34 profiles), squash-merged
to `main` as `25101b2`, version `0.1.0`. This package
is based on `25101b2` and bundles that acceptance
record (STATUS, README, PROJECT_COMPLETION, WBS,
ADR-096 and the decisions index).

## Context

The v0.1 networking design (approved 2026-12-25)
splits the stack at the frame pipe: the kernel owns
only the virtio-net device and DMA (NW-02, ADR-095),
and the Ethernet/ARP/IPv4/ICMP/UDP protocol stack
runs in a supervised ring-3 service. NW-03 proved
ARP + ICMP echo to the slirp gateway from ring 3
(ADR-096). NW-04 closes the track: UDP echo against a
deterministic host peer, the versioned 64-bit
`net_status` counters, a bounded TX reap budget, and
the Node v0.1 demo gate at version `0.2.0`.

## Decision

- Operator `udp` command (opcmd code 13, exact line
  only; `udp 7777` is unknown). Init writes the ready
  line `udp: waiting port=7777 echoes=4` first, then
  sends netsvc request op 4 on IPC channel 3; the
  reply `[0xe3, echoes, present, drops_delta]` is
  rendered as `udp: echoes=4/4 drops=4` present /
  `udp: echoes=0/4 drops=0` absent. The ready line is
  emitted in both NIC classes, so console and message
  totals are identical by class. Ping and UDP replies
  report the drops delta during that operation, not a
  cumulative count.
- The demo sequence is now `net status`,
  `ping 10.0.2.2`, `udp`, `kill net`,
  `ping 10.0.2.2`, `udp`, then the Node v0 note
  sequence: UDP is proven before the kill and again
  after the supervised netsvc restart, in both boots.
  The same commands work over live serial input in
  the default serial scenario.
- netsvc UDP echo: guest port 7777, exactly 4
  datagrams per command. The expected payload is
  exactly 32 bytes, `ZYROS-UDP-ECHO-` + sequence
  digit `1`..`4` + pattern bytes `16..31`, in a
  74-byte frame. Validation before any mutation:
  ethertype IPv4, destination MAC is the guest MAC,
  source MAC not multicast, IPv4 `0x45`, total length
  60, no MF/fragment offset (DF allowed), TTL nonzero,
  protocol UDP, destination `10.0.2.15`, source IP
  nonzero / not multicast-or-broadcast class / not
  the guest, source port nonzero, destination port
  7777, UDP length 40, exact magic/sequence/pattern,
  IPv4 header checksum, and the UDP checksum when
  nonzero (zero accepted, RFC 768, as in the NW-01
  model). The echo swaps MAC/IP/ports in place,
  leaves the payload untouched and recomputes both
  checksums, so the payload echo is byte-exact.
  Malformed and other frames go through the existing
  inbound classifier: ARP requests and ICMP echo
  requests are answered during the UDP wait, the rest
  increment the classed drop count. Absent NIC:
  netsvc replies immediately with echoes 0.
- Deterministic host peer (`scripts/udp_echo_peer.py`):
  QEMU user-net forwards loopback only,
  `hostfwd=udp:127.0.0.1:17777-:7777` (host port
  overridable with `QEMU_TEST_UDP_PORT`;
  `scripts/run-qemu.sh` forwards
  `127.0.0.1:${QEMU_UDP_PORT:-17777}`). The peer
  synchronises count-based on the ready line in the
  serial log, then for each sequence sends one
  malformed datagram (final magic byte changed)
  followed by the exact valid datagram, and requires
  the byte-exact echo from the hostfwd port before
  the next sequence: two sessions per boot, bounded
  malformed/drop proof with guest drops delta exactly
  4 per session instead of a nondeterministic flood.
  The harness starts the peer only for the normal
  profile with a NIC present, fails on peer failure,
  and never leaves a peer behind on early exit.
- ABI v0.10 appends no syscall number. `net_status`
  is versioned by arguments (`rdi` = version, `rsi` =
  selector): version 0 selector 0 keeps the legacy
  packed word; version 2 selector 0 returns the
  header `(2 << 56) | present`, selectors 1/2/3
  return the full 64-bit tx/rx/drops counters;
  unknown version or selector is `-EINVAL` and is not
  counted as a successful query. Init-only stays
  enforced. Init probes header, tx, rx, drops and an
  unknown version at boot (`[RT-NET-PROBE]` records
  the versioned header and counters); successful
  `net_status` queries total 4. Host model tests cover
  counters above 32 bits, the legacy form and invalid
  version/selector.
- Blocking `net_recv` takes a deadline in `rdx`:
  0 = the NW-03 64-tick default, 1..=512 explicit,
  above 512 is `-EINVAL`, never clamped. The grant
  check stays first and deadline validation precedes
  the absent-NIC class, so the bound is probed
  identically with no NIC (netsvc bring-up probes 513
  in both classes; no park or frame is consumed).
  Ping waits 64 ticks; the UDP wait uses 512 so the
  host peer can react to the ready line. Each frame
  wait remains exactly one net-block transition.
- TX reap budget: `net_reap_tx` reaps at most
  `TX_BUFFERS` (8, one full TX ring) completions per
  dispatcher poll; the rest reap on later polls and
  the exact final `tx_frames` is unchanged. A corrupt
  or flooded used ring can no longer make a poll
  unbounded.
- Init blob space is solved honestly, without
  widening the init code page or changing frame
  accounting: repeated assembly sequences (exact
  write, service-status check, 8-byte recv, net
  request) are extracted into subroutines with the
  same syscalls and exact checks. The demo init blob
  is 3,839 B (257 B spare in its 4,096 B page), the
  serial init blob 3,763 B, the netsvc blob 2,919 B.
- Node v0.1 demo gate (`scripts/check_node_v01.py`):
  a sibling of the Node v0 gate, wired through the
  existing runtime replay step (no `ci.yml` change).
  It requires the harness NIC present and replays, in
  both boots, identity/health, status, spawn,
  kill/restart, `net status`, ping 4/4, UDP 4/4 with
  drops=4, `kill net` with supervised restart, ping
  4/4 again, UDP 4/4 again, note persistence across
  the reboot and clean shutdown. The Node v0 gate
  remains the absent-NIC regression.
- Version bumps `0.1.0` -> `0.2.0` (kernel and
  `zyros-memory-core` packages and lockfile, README,
  STATUS, PROJECT_COMPLETION, ENGINEERING_STANDARDS)
  at this demo gate, as designed. Historical records
  keep the version they were accepted at. Profile
  count stays 34; no `ci.yml` change: the peer rides
  `scripts/test-qemu.sh` and the new checker rides
  the existing replay step.

## Evidence (local, candidate)

Demo totals exact, present / absent: children 31,
init syscalls 166, total syscalls 797 / 751,
resumes+wait+ipc+net blocks 765 / 719, net blocks
26 / 0, console_out 174 messages / 879 (note-empty)
or 885 (note-present) bytes, console lines 17,
injected bytes 153, op_cmds 16, IPC send/recv
95/270 with 154 kernel sends, `[RT-NET-FRAME]` x46
present (per netsvc run: gratuitous ARP, ARP
resolve, 4 ICMP echoes, then 4 x malformed UDP rx +
valid UDP rx + echo tx, all 74 B) / x0 absent,
978 / 932 `[RT-` records, net tx/rx 21/27 present /
0/0 absent, kernel drops 0, net eperm 2, net_status
queries 4, net_mac 2. Default (serial) ELF
634,464 B, sha256
`da80a41ccd99b657d1d0a34209717c287b25730fb356520c300bf5b2bef3b7d6`
(local release build). Exact-commit CI with all 34
profiles is required before accepting NW-04; local
harness, replay, host-model and Python evidence is
recorded in the PR description.

## Honest bounds

Node v0.1 is exactly: Node v0 plus one legacy
virtio-net interface in QEMU user-net, a supervised
ring-3 net service running Ethernet/ARP/IPv4/ICMP
echo and UDP echo, operator `net status` / `ping` /
`udp`, kill/restart recovery, clean shutdown, and
the Node v0 demo still passing with the NIC absent.
It is not a general networking stack or a usable
server OS: no TCP, DHCP, DNS, IPv6, routing or
sockets API, no network command channel, static
addressing (`10.0.2.15/24`, gateway `10.0.2.2`),
polling instead of NIC interrupts, ARP
unauthenticated, UDP echo only for the fixed
32-byte proof payload on port 7777, and an idle
netsvc does not answer unsolicited inbound traffic
until a ping or udp wait. Persisted network address
configuration (storage record v3 in the design) is
deferred; addressing stays static and compiled in.
