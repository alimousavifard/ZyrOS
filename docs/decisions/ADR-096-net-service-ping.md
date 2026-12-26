# ADR-096: Supervised ring-3 net service and ping (NW-03)

Status: NW-03 accepted: PR #35, exact-commit CI
green (all 34 profiles), squash-merged to `main` as
`25101b2` (34 profiles, version `0.1.0`), rebuilt on
the AD-01..04
architecture. NW-02 is accepted: PR #33, exact-commit
CI Run #459 green (all 34 profiles), squash-merged to
`main` as `349136f`, version `0.1.0`. AD-01 through
AD-04 are accepted: PR #34, merged to `main` as
`9b7e299` (runtime separated from the demo scenario,
`ZYROS_SCENARIO=serial|demo|shutdown|reboot` with
serial the default; PCI/VirtIO drivers separated from
boot with queue sizes read before DMA allocation;
process/syscall/ABI/user-memory split, ABI in
`crates/zyros-abi`, execution under `src/execution/`;
nonblocking storage I/O with dispatcher polling).

## Context

The v0.1 networking design (approved 2026-12-25) splits
the stack at the frame pipe: the kernel owns only the
virtio-net device and DMA (NW-02, ADR-095), and the
Ethernet/ARP/IPv4/ICMP/UDP protocol stack runs in a
supervised ring-3 service. NW-01 modelled the protocols
host-side (ADR-094); NW-02 proved the raw grant-gated
frame pipe with one kernel ARP exchange. NW-03 moves
the protocol work into ring 3 and proves operator
`net status` / `ping` against the QEMU slirp gateway.

## Decision

- `netsvc` is supervised service 4 (image 10,
  on-failure, max restarts 1, backoff 2 ticks), spawned
  by init after `oncesvc` with grant mask 386 (send
  channel 1, recv channel 3, `GRANT_NET`); `killsvc`
  becomes service 5. The service image is an embedded
  assembly blob (1937 B, one code page), like the
  console/waiter services, so its source is reviewable
  in-tree rather than opaque generated ELF bytes.
- ABI v0.9 appends `net_mac` (18) in `crates/zyros-abi`
  (append-only compat test updated): grant-gated like the
  frame pipe, returns the device MAC packed
  little-endian when present and `-ENOENT` when absent,
  which is how the service learns the absent class.
  Counted exactly (`net_mac=2`, one query per netsvc
  run); a caller without the grant gets `-EPERM`.
- `net_recv` is now blocking for the grant holder: the
  service parks, the dispatcher poll reaps TX
  completions and delivers at most one RX frame, or
  wakes it with `-EAGAIN` at a 64-tick deadline. The
  park is deterministic (the poll delivers even an
  already-queued frame), so every frame wait is exactly
  one net-block transition regardless of wire timing;
  the service never polls or yields.
- Bring-up per run: `net_mac`, gratuitous ARP when
  present, ack `[0xd0, pid, present]` on channel 1.
  Requests arrive on channel 3 (`[0xe0, op, ...]`):
  op 1 status replies `[0xe1, present, mac..]`; op 2
  ping ARP-resolves the target (single cached gateway
  slot, the subset of the NW-01 4-entry cache this
  service needs), then sends 4 ICMP echoes (id
  `0x1234`, seq 1..4, 32-byte payload) validating reply
  length, MACs, IPv4 header/checksum, ICMP
  type/code/id/seq/payload/checksum and source, and
  replies `[0xe2, replies, arp_ok, drops]`; op 3 stop
  exits 0 for clean shutdown. Inbound ARP/ICMP echo
  requests addressed to the node are answered while a
  ping is in flight; other frames are classed drops
  counted in the reply.
- Operator commands `net status`, `ping <ipv4>` and
  `kill net` (codes 10/11/12) join the scripted demo
  boot (`ZYROS_SCENARIO=demo`) and the live serial
  console (default scenario, same init handlers): net status, ping `10.0.2.2` 4/4, kill netsvc
  (status 265), supervisor restart after the 2-tick
  backoff with a clean ARP cache, ping 4/4 again, then
  the Node v0 note sequence and clean shutdown (init
  stops netsvc over IPC first, exit 0, supervisor
  `stopped`). Static addressing `10.0.2.15/24`,
  gateway `10.0.2.2`.
- Records are mechanism-only: the kernel emits
  `[RT-NET-FRAME] pid=.. dir=tx|rx len=..` per service
  frame (22 present: gratuitous ARP, ARP resolve, 4
  echoes, restart gratuitous ARP, ARP resolve, 4
  echoes; 0 absent) and does not parse wire protocols
  in ring 0 for evidence. Protocol semantics are
  validated by the ring-3 service and pinned by the
  operator replies and exact counters.
- Absent NIC is a classed path, not a failure: netsvc
  starts/restarts/stops identically, `net status`
  reports `present=0` with a zero MAC, both pings
  report `replies=0/4 arp=no drops=0`, and the Node v0
  demo still passes (`QEMU_TEST_NO_NIC=1` control).
- Health line carries the fifth service and net
  inventory within the 128 B IPC frame: abbreviated
  states (`fail/2,stop/1,stop/0,run/0,idle/0`) and
  `dev=blk,com1,lapic,net1|net0`, 127 B. The
  `[RT-HEALTH]` record keeps full state names.
- Exact totals, present / absent: children 31, exits
  36, init syscalls 152, total syscalls 729 / 707,
  resumes+wait_blocks+ipc_blocks+net_blocks 697 / 675
  (net_blocks 10 / 0), console_out 162 messages
  (759 / 753 bytes by note-at-boot), op_cmds 14,
  `[RT-` records 902 / 880, net tx/rx 13/11 present
  (including the NW-02 kernel self-test) and 0/0
  absent, drops 0. Buddy delta follows the AD-02 queue
  geometry (116 / 100 at the harness queue sizes; net
  DMA 16, 20 or 24 frames), replayed relationally, not
  pinned to one geometry.
- `scripts/check_network.py`, `check_node_v0.py` and
  `check_runtime_gate.py` replay the frame sequence,
  IPC request/reply payloads, service lifecycle and
  present/absent totals through the existing runtime
  replay step. No `ci.yml` change; profile count stays
  34; version stays `0.1.0` until the NW-04 demo gate.
- Default (serial) ELF 628,952 B, sha256
  `792d4fe3e100366ab6a205f9734c8508ccfc465d8c509f2779cfcf915a8457da`
  (local release build).

## Honest bounds

- No UDP yet (NW-04), no TCP, DHCP, DNS, IPv6,
  routing, sockets or general networking claim. The
  only wire peer proven is the QEMU slirp gateway.
- Inbound ARP/ICMP requests are answered while a ping
  operation is in flight; the idle service blocks on
  its IPC request channel, so an unsolicited inbound
  ping while idle is not answered until a later ping
  drains it. Multiplexing IPC and net waits needs a
  further mechanism.
- ARP is unauthenticated, as on any Ethernet; cache
  poisoning resistance is not a security property here.
  The grant boundary is the property: only the single
  `GRANT_NET` holder can send/receive frames or read
  the MAC.
- Polling only; no IOAPIC NIC interrupt routing.
- The init blob is 4006 B (serial) / 4087 B (demo) of
  its 4096 B code page; further operator commands need
  blob space work.
- Single BSP, polling, legacy virtio in QEMU only; the
  runtime tick bound/watchdog remains.
- Require exact-commit CI with all 34 profiles before
  accepting NW-03.
