# ADR-095 — virtio-net device and frame pipe (NW-02)

Status: candidate pending exact-commit CI. NW-01 is
accepted: PR #32, exact-commit CI Run #457 green,
squash-merged to `main` as `488d217`, version `0.1.0`.
Profile count stays 34, version stays `0.1.0`, and no
`ci.yml` change is needed: the harness netdev flags
live in `scripts/test-qemu.sh`, the net replay checker
rides the existing runtime replay step, and every
host model already has a `MODEL=` step.

## Context

NW-01 (ADR-094) proved the protocol model on the host
only. NW-02 is the device half of the approved v0.1
split: the kernel owns the legacy virtio-net device,
the DMA pool and a narrow frame pipe; the protocol
stack itself arrives in NW-03 as a supervised ring-3
net service. There is still no ping, no UDP and no
operator `net` command, and nothing in this package
claims general networking.

## Decision

- Discovery follows the NV-07 virtio-blk pattern
  exactly: bus-0 PCI config scan via `0xCF8`/`0xCFC`
  (shared `pci_find_virtio`), legacy device `0x1000`,
  I/O BAR, bus mastering, INTx disabled and read back.
  A modern-only function (`0x1041`) or no function at
  all is a classed absent path (`class=absent` /
  `class=modern-only`), never a failure: no frames are
  claimed and the Node v0 demo still passes. A present
  device with a bad BAR, failed init or failed
  self-test is a classed retained failure, like the
  store disk.
- Feature negotiation accepts only `VIRTIO_NET_F_MAC`
  (bit 5), and requires it so the config-space MAC is
  authoritative. No checksum/TSO/GSO offload, no
  mergeable RX buffers (the virtio-net header is
  exactly 10 B), no control queue, no interrupts:
  completion is polled, IOAPIC routing stays deferred.
- Queues: RX 0 and TX 1 at the device-provided sizes,
  8 RX + 8 TX packet buffers of 2048 B (two per frame)
  posted/claimed through the NW-01 `BufferPool`
  ownership model, so double-post and
  use-after-complete are rejected by construction.
  RX completions that are runt/oversize are classed
  drops, counted and reposted; a full TX ring is
  `-EAGAIN`, never a kernel spin.
- DMA accounting is exact and audited before/after in
  `[RT-NET-BASE]`: order-2 RX queue + order-2 TX queue
  + 8 buffer frames = 16 retained Buddy frames, Buddy
  delta 100 -> 116 with a NIC and exactly 100 without
  one. This corrects the design estimate of 10 frames
  (delta 110), which assumed one frame per queue; at
  the device-provided queue size 256 the legacy layout
  needs descriptor + avail + used pages per queue, so
  each queue claims one order-2 block exactly like the
  NV-07 virtio-blk queue. The device-writable ranges
  are exactly the RX buffers and both used rings; the
  device-readable ranges are the TX buffers and both
  descriptor/avail rings. No IOMMU is claimed.
- ABI v0.8 appends `net_send=15`, `net_recv=16`
  (frame pipe, bounded copyin/copyout, 14..1514 B,
  non-blocking `-EAGAIN`) and `net_status=17`
  (init-only packed counters
  `present|tx<<8|rx<<16|drops<<24`; absent packs 0,
  never an error). No existing numbers move. The pipe
  is grant-gated by the new spawn grant bit 8
  (`GRANT_NET`, single live holder enforced at spawn
  like a recv grant) for the future net service; init
  holds no net grant and never touches frames.
- Raw-frame proof in normal boot, before first
  dispatch: the kernel builds an ARP request for the
  slirp gateway `10.0.2.2` from the static node
  address `10.0.2.15` through the NW-01 model, sends
  it through the same `net_tx`/`net_rx` pipe the
  syscalls use, and requires the exact ARP reply
  (`[RT-NET-SELFTEST] result=ok tx=1 rx=1
  arp_reply=1`, bounded polls, any other frame or
  timeout a classed retained failure). Init then
  probes the ABI in script: one `net_status` (exact
  word `0x10101` present, `0` absent) and
  `net_send`/`net_recv` without the grant, both
  `-EPERM` (`[RT-NET-PROBE]`). The successful
  grant-holder path is exercised from NW-03, when the
  service exists; NW-02 proves the mechanism and the
  refusal path.
- Harness: normal profile (both boots) carries
  `-netdev user,id=nw02net` plus
  `virtio-net-pci,disable-modern=on,mac=52:54:00:12:34:56`;
  `scripts/run-qemu.sh` matches. `QEMU_TEST_NO_NIC=1`
  (harness) / `QEMU_NO_NIC=1` (manual) is the
  absent-NIC control (`-nic none`). Slirp gateway
  ARP is QEMU-internal: no host network dependence.
  The gateway MAC and the padded reply length
  (42..64 B across QEMU versions) are bounded in the
  checker, not pinned.
- Records and totals: `[RT-NET-BASE]`,
  `[RT-NET-SELFTEST]`, `[RT-NET-PROBE]` (681 `[RT-`
  records), `[RT-RESULT]` gains the seven `net_*`
  counters, init syscalls 124 -> 127, total syscalls
  560 -> 563, resumes+wait_blocks+ipc_blocks
  530 -> 533, console/op totals unchanged.
  `scripts/check_network.py` replays the net records
  correlated with the result counters and Buddy delta
  in both present and absent boots, wired through the
  existing runtime replay step; `tests/test_network.py`
  mutates every pinned field and replays an absent
  transform of the good log through the full runtime
  and Node v0 checkers.

## Consequences and honest bounds

- The node has a network interface and a proven raw
  frame pipe, but no protocol stack in the guest yet:
  no ARP cache, ping, UDP or operator command until
  NW-03/NW-04. The kernel self-test ARP exchange is a
  device proof, not a networking claim.
- Kernel independence holds: absent NIC boots clean
  with delta 100 and the full Node v0 demo; a present
  but broken device fails closed retained. Service
  death cannot free DMA frames (the kernel owns the
  device); restart re-posting is NW-03's contract.
- Health inventory (`dev=blk,com1,lapic`) is
  unchanged in NW-02; `net status` arrives with the
  service in NW-03.
- Require exact-commit CI with all 34 profiles before
  accepting NW-02.
