# ADR-093 — Node identity, health and Node v0 demo gate (NV-08)

Status: NV-08 accepted: PR #31, exact-commit CI
Run #455 green (5m36s, all 34 profiles),
squash-merged to `main` as `8f0c208`. NV-07 was
accepted earlier: PR #30, exact-commit CI green,
squash-merged to `main` as `f761b0c`. WBS `ZYR.02.03` and
`ZYR.03.03`. Version bumps `0.0.80` -> `0.1.0` for the
Node v0 demo gate. Profile count stays 34; no new
profile and no `ci.yml` change: the demo checker is
wired through the existing runtime replay step.

## Context

Node v0 (Issue #3) requires a single native node in
QEMU with supervised services, console input, a
preemptive ring-3 workload, survival of service death,
small persistent state across reboot and clean
shutdown. NV-01..NV-07 delivered the mechanisms;
NV-08 adds persistent node identity, a health/status
surface with inventory and freshness, and an
end-to-end demo replayed as a CI gate. This is not a
usable server OS and there is no networking.

## Decision

- Persistent identity in the storage record: format
  version 2 stores a nonzero `u64` node id in the
  formerly-zero padding at sector bytes 100..108,
  inside the existing whole-sector CRC-32. Version 1
  records still decode with `node_id = 0` (not yet
  generated) and upgrade on the next append; a
  version 2 record with zero id, or any nonzero
  unexpected padding, is corrupt, so a torn/corrupt
  newest slot falls back to the last-good identity
  through the existing slot scan. Generation happens
  once, at mount, only when the mounted record has no
  identity: a SplitMix64 finalizer over a seed mixing
  `rdtsc`, virtio-blk capacity, PCI device, production
  root and Buddy free frames; the result is never
  zero and is preserved verbatim by every later boot
  and note write. The id is not a secret: boot prints
  `node: id=0x... boot_count=N` and records
  `[RT-NODE-ID] ... generated=0|1 persisted=1`.
- Health/status: operator command `health` (command
  code 9) and ABI v0.7 append `node` (14, init-only,
  `node(ptr, cap=128)`, `-EPERM`/`-EINVAL`/`-EFAULT`).
  The kernel formats one tick-stamped sample —
  identity, boot count, uptime ticks, per-service
  state/restarts, and inventory from existing
  discovery (`cpu=1` single BSP, `ram=` Buddy total
  frames discovered at mount, `dev=blk,com1,lapic`;
  no networking claimed) — records `[RT-HEALTH]`
  with `sampled_tick == uptime_ticks` and
  `age_ticks=0`, and init writes the exact 124-byte
  line through the console service. `status` now also
  reports the fourth service.
- Supervised kill/restart in the demo: the service
  table gains `killsvc` (id 4, waiter image 9,
  on-failure, max restarts 1, backoff 2). Operator
  `kill` spawns it (pid 29), acks, runs the kill
  error probes, kills it (status 265), sleeps the
  backoff, the supervisor restarts it (pid 30), it is
  killed again, the budget exhausts, it is marked
  failed with `node=up`, and the reply is
  `kill: status=265 restarted=1`. Power-stop order is
  reverse service order (killsvc, oncesvc, oksvc,
  faultsvc), then storage flush, then console stop
  as step 6.
- Scripted sequence: `statux<BS>s`, `bogus`, `help`,
  `health`, `status`, `spawn`, `kill`, `read note`,
  `write note hello-zyros`, `read note`, `shutdown`
  (11 console lines, 97 injected bytes, 10 operator
  commands).
- Demo gate: `scripts/check_node_v0.py` replays the
  two-boot sequence in order — boot identity/health,
  `status`, `spawn` compute workload exit status 42,
  kill a service and supervisor restart, `write
  note`, reboot, read the same note with the same
  identity and `boot_count + 1`, `shutdown` with
  `terminal=clean`. Boot 1 must generate the identity
  (`generated=1`, first read `note: empty`); boot 2
  must preserve it (`generated=0`, first read
  `note: hello-zyros`). It runs inside the existing
  `check_runtime_gate.py` replay step, so CI needs
  no workflow change.
- Totals exact: children 29, exits/first runs 34,
  spawn attempts 34, wait calls 30, init syscalls
  124, total syscalls 560,
  resumes+wait_blocks+ipc_blocks 530, init
  sleeps/wakes 5, total sleeps/wakes 13, init sleep
  requested 44, total sleep requested 124, getpid
  total 30, spawn/wait/reap ok 29, child exits 23,
  child kills 6, init writes ok 11, ipc_send_ok 82,
  ipc_recv_ok 193, ipc_kernel_sends 98, console_out
  110 messages / 513 bytes fresh / 519 note-at-boot,
  console_lines 11, injected_bytes 97, op_cmds 10,
  op_kills 2, svc starts 8, restarts 4, failed 2,
  stopped 2, heartbeats 2, rejects 2, status queries
  6, store reads 2, writes 1, flushes 3, requests 21,
  678 `[RT-` records.
- Default ELF 612,888 B, sha256
  `3b9c5ebe81c8964e2a2e9b1b6dd9742970a59def5330c7c840ee5e126a53d79e`
  (local release build).

## Consequences and honest bounds

- Node v0 complete wording, exactly: a single native
  node in QEMU — supervised services, console input,
  preemptive ring-3 workloads, survival of service
  death, small persistent state across reboot, clean
  shutdown. It is not a usable server OS. There is
  no networking, no general filesystem, no SMP, no
  physical-hardware claim, and normal boot still
  requires the attached legacy virtio-blk disk.
- The node id is a persistent label, not a credential
  or enrollment identity: it is generated from
  boot-local entropy-ish inputs, printed on the
  console, and carries no authentication. Device
  enrollment/trust remains future Device Fabric work.
- Health is a single synchronous sample at command
  time (`age_ticks=0` by construction), not a
  periodic heartbeat or remote observability feed.
- Issue #3 closure proposal: after exact-commit CI
  passes with all 34 profiles and this package is
  squash-merged, close Issue #3 as completed for the
  Node v0 scope above, linking ADR-086..ADR-093 and
  the demo-gate checker output; open follow-up issues
  separately for networking, a general filesystem,
  SMP and physical hardware rather than widening
  Issue #3.
- Node v0 is complete exactly in the scope above:
  NV-08 was accepted after exact-commit CI Run #455
  passed with all 34 profiles (PR #31, merged
  `8f0c208`). Networking is the v0.1 track starting
  at NW-01 (ADR-094).
