# ADR-112: Independent RX, overall deadlines, link state, Rust netsvc (NET-01)

Status: NET-01 accepted: merged to `main` as
`9d523b3` (34 profiles, version `0.2.0`). SVC-01 is
accepted: merged to `main` as `b688f8a`. This package
is based on `b688f8a` and bundles that acceptance
record (decisions index, STATUS, CHANGELOG, ADR-111
status line).

## Context

Through NW-04/PERF-09 the kernel harvested inbound
frames only while netsvc was parked in `net_recv`:
completions sat in the 8 DMA buffers while the
service was busy or stopped, and a burst larger than
the pool was stranded at the device. Operator
`ping`/`udp` waits were bounded per frame (64/512
ticks) but not in total: a stream of junk frames
could extend a command indefinitely. Link state was
not tracked at all (`VIRTIO_NET_F_STATUS` was never
negotiated), so a down link looked like silence. And
netsvc was still a hand-written assembly blob, the
last service not on the Rust userspace SDK (AD-07).

## Decision 1: independent RX ring with classed backpressure

The dispatcher harvests RX completions on every pass
(production, NIC present), waiter or not, into a
bounded kernel ring of 16 frames
(`RX_RING_FRAMES`, pure model `RxRing` in
`src/net.rs`). Each frame is copied out of its DMA
buffer and the buffer is reposted in the same drain
with one batched notify, so burst absorption is
bounded by the ring, not the 8 DMA buffers. Delivery
to a parked netsvc is from the ring, FIFO, one frame
per pass; the RES-01 RX quota refusal still discards
the queued frame classed and wakes the service with
`-EAGAIN`. A frame that finds the ring full is a
classed `rx-ring-full` drop: the ring drop counter
and the device `drops` counter both increment, the
DMA buffer is still reposted, and the oldest queued
frame is never overwritten. Runt/oversize completions
stay classed drops as before.

The ring is its own static workspace (`net-rx-ring`,
24,304 B, registered in
`docs/resource-workspaces.json`), not part of the
dispatcher context: the context is constructed by
value on the boot stack and a 24 KiB ring inside it
overflowed that stack in local testing. The context
itself shrinks 9,928 -> 9,920 B (held-queue fields
out, link/TX-class counters in).

TX stays bounded by the 8 DMA buffers. A send that
finds every buffer outstanding is a classed TX-full
drop; a send while the link is known down is a
classed TX-link drop. Both increment the device
`drops` counter and return `-EAGAIN` to the caller;
the Rust netsvc counts a refused send as a drop in
its reply delta instead of dying (the blob faulted).

## Decision 2: overall operator deadlines, ETIMEDOUT class

`ping` has a 512-tick total bound and `udp` a
1024-tick total bound (`PING_TOTAL_DEADLINE_TICKS` /
`UDP_TOTAL_DEADLINE_TICKS` in the net model, with the
pure `OpDeadline` arithmetic host-tested). The
per-wait caps are unchanged (64/512); each wait is
capped at `min(per-wait cap, remaining, 512)`. Junk
frames, ARP retransmits and partial progress never
reset the total. Ping retransmits ARP and advances
echo sequences while budget remains; UDP keeps
waiting across per-wait expiries while budget
remains. On overall expiry the reply carries a
timeout byte (the ETIMEDOUT class, errno 110 added
append-only) and init prints it instead of treating
a partial result as a blob fault:

- `net: mac=... ip=10.0.2.15 gw=10.0.2.2 present=N link=N`
- `ping: replies=N/4 arp=ok|no drops=N timeout=N`
- `udp: echoes=N/4 drops=N timeout=N`

Absent-NIC ping/udp stay immediate `timeout=0`, as
before. Netsvc reads the tick through the new
`net_info` syscall (below), so the deadline is
enforced in ring 3 with no new kernel wait machinery.

## Decision 3: link state and reconnect

Bring-up negotiates `VIRTIO_NET_F_STATUS` in
addition to `VIRTIO_NET_F_MAC` when offered and
reads the legacy config status byte at
`io_base + 0x1a` (link-up bit 0). Without F_STATUS a
present device is `assumed-up`; without a device the
source is `absent`. The initial state is recorded
once in both NIC classes and every transition is
recorded once by the throttled (16-tick) dispatcher
poll (`LinkState` model, host-tested):

`[RT-NET-LINK] state=up|down source=config-status|assumed-up|absent transitions=N tick=N`

A down->up transition re-notifies the RX queue so
the device resumes filling posted buffers; queued
ring frames are retained across the flap. Netsvc
restart re-establishes as before (supervised restart
plus gratuitous ARP on each start; the ARP cache is
per-process and starts clean). Operator-visible
state is the `link=N` field in `net status`; the
netsvc status reply byte appends link as bit 1
(`present | link<<1`). The present-NIC base record
now reads `features=mac+status` when F_STATUS was
negotiated. Local QMP `set_link` evidence: down
recorded (`transitions=1`), `net status` showed
`link=0`, ping timed out classed with the ARP
retransmits counted as TX-link drops, up recorded
(`transitions=2`), and ping succeeded again.

## Decision 4: Rust netsvc, ABI v0.12 append

netsvc is migrated to Rust (`userspace/netsvc`,
image 10, same supervisor entry, grants, IPC format
and wire behavior): entry-identity check, the
513-tick deadline probe expecting `-EINVAL` in both
NIC classes, `net_mac`, gratuitous ARP, ack
`[0xd0, pid, present]`, ops 1 status / 2 ping /
3 stop / 4 udp on channel 3, single-entry ARP cache,
ICMP id `0x1234` with the exact payload pattern,
byte-exact UDP echo validation (including checksum
rules), inbound ARP/ICMP requests answered during
waits, other frames counted in the reply drop delta.
Intentional robustness changes: a refused frame send
is a counted drop, not service death; unknown IPC op
exits 95, panic 96, misload 94 (the blob used `ud2`).
The assembly blob is deleted; init's reply templates
grow the link/timeout fields and its blob-space
factoring keeps one code page (4,072 B demo, 24 B
spare; 2,846 B production). Netsvc claims 13 frames
(4 tables + 4 stack + 1 data + 4 ELF segment pages);
its frame quota rises 10 -> 16, like oksvc.

ABI v0.11 -> v0.12, append-only: syscall 20
`SYS_NET_INFO` with selectors link / tick /
rx-queued / rx-ring-drops / tx-drops (full+link) /
link-transitions (init or `GRANT_NET`; unknown
selector `-EINVAL`, no grant `-EPERM`; absent NIC
reports zeros except tick, which always answers),
errno `ETIMEDOUT=110`, and SDK wrappers `net_send`,
`net_recv`, `net_mac`, `net_info`. The `zyros-abi`
crate version is `0.12.0`; frozen-table compatibility
tests pin the append.

## Decision 5: telemetry append

`[RT-PERF]` appends six fields after
`quota_log_drops`: `net_rx_ring_drops`,
`net_rx_queued`, `net_tx_full_drops`,
`net_tx_link_drops`, `net_link_up`,
`net_link_transitions`. The checker requires a clean
boot to drop nothing classed, never transition, keep
`net_link_up` matching presence, and bound the queued
depth by the 16-frame ring (unsolicited frames may
legitimately remain queued). `net_rx_held_max` is now
ring depth, bounded by 16.

## Burst evidence

Host model: `rx_ring_burst_fifo_and_backpressure`
pushes ring capacity + 5, checks exact FIFO order,
wrap cycles, counted full/oversize refusal, and no
overwrite. Guest/script: the UDP peer gains
`--burst` (all eight datagrams back-to-back, then
the four echoes in order) and the demo harness uses
it, so exact-commit CI proves the burst through
slirp. Locally, a serial-production script sent 12
datagrams (4 valid + 8 malformed, more than the 8
DMA buffers) both after the `udp` ready line and
before the `udp` command was issued; both runs
reported `udp: echoes=4/4 drops=8 timeout=0`, the
second proving independent queueing while netsvc was
not waiting. Honest limit: on this host's QEMU 8.2.2
slirp, UDP echo replies are lost on the hostfwd path
(the guest echoes; slirp answers ICMP unreachable),
so the peer-side echo receipt is CI evidence, not
local; the guest-side counts above are local.

## Derived demo deltas (justified, checker-pinned)

- Records: +1 `[RT-NET-LINK]`, +2 `[RT-ELF-LOAD]`
  (netsvc spawns twice as ELF): 578 present / 532
  absent. `elf_loads` 4 -> 6.
- Present-NIC `net_info` queries: status link 1 +
  ping 2x6 + udp 2x9 = 31 extra resumes/syscalls:
  resumes identity 496 -> 527, total syscalls
  528 -> 559. Absent makes none: 450 / 482 unchanged.
- Console output bytes +47 (net status +7, ping
  +10 x2, udp +10 x2): 937 / 943 by note-at-boot.
- Netsvc spawn/reap frames 10 -> 13 (pids 28/32);
  spawn-frame totals +6. `buddy_child_frames` stays
  the hardcoded 10 baseline field.
- Frame sequence and totals unchanged: tx=21,
  rx=27, drops=0, 46 `[RT-NET-FRAME]` records.
- Error-classification audit: 725 literal fail sites
  (one new device-class delivery site); net model
  class names 26 (link sources appended).

## Honest limits

No TCP, no DHCP, no multi-queue, no interrupt-driven
RX (dispatcher poll harvest, as before). The ring is
a single global queue for the single netsvc waiter;
there is no per-socket demultiplexing. Link state is
polled at 16-tick throttle, not interrupt-driven.
Overall deadlines bound operator commands, not
arbitrary netsvc waits. Present-NIC demo still
reaches the 1024-tick cap on this host (known local
limit; exact-commit CI is the acceptance gate).
