## AD-07 — Rust userspace program, multi-page ELF, per-process quota

- `feat(userspace): add Rust hello program, multi-page ELF loader and per-process quota (AD-07)`
- Based on `a09df2d` on `main`. AD-05+06 accepted:
  PR #37, merged `a09df2d`, version `0.2.0` (no CI
  run number recorded; none was available).
  Acceptance recorded in STATUS, README,
  PROJECT_COMPLETION, WBS, ADR-098 and the
  decisions index.
- AD-07 (ADR-099, no new profile; count stays 34;
  version stays `0.2.0`; no `ci.yml` change):
  independent `userspace/` workspace, `zyros-hello`
  `no_std` multi-page W^X ELF (image 11) built by
  kernel `build.rs` with explicit `RUSTFLAGS` and
  by `scripts/build-userspace.sh`; loader places
  multi-page segments in the widened user window
  (guard/stack and reserved data slots excluded),
  per-process quota 32 KiB / 15 pages / 24 frames
  (`-ENOMEM`, class `quota`, image 12 fixture),
  proportional allocation (hello 16 frames, blob
  and hand-laid ELF 10). Init spawns quota fixture
  then hello (pid 22) in every normal boot; hello
  verifies magic/pid, `getpid`, rodata checksum and
  bss pattern, writes `rust-ok`, exits 43. Totals:
  children 32, exits 37, init syscalls 169, ELF
  loads 3 / rejects 2, console out 175 (887/893 B),
  syscalls 805 NIC / 759 absent; later pids shift
  by one. Init/services remain blobs; gradual
  migration in ADR-099.
- Local evidence (QEMU 8.2.2): serial production
  passed (ticks=4091, dispatches=1702,
  buddy_delta=84, zero injected bytes); diagnostic
  shutdown/reboot and storage-failure controls
  passed; demo boot shows quota reject, hello load
  segments=3 pages=7 frames=16, `rust-ok`, exit 43,
  but the bounded demo harness reached
  `terminal=watchdog` at the UDP phase locally
  (present and absent NIC), reproduced identically
  on unmodified `a09df2d`; no clean local demo boot
  is claimed. Standalone model tests, Python suite,
  metadata/format/license/segment checks recorded
  in the PR description. Exact-commit CI with all
  34 profiles required before acceptance.

## AD-05+06 — Persistent runtime and production isolation

- `feat(runtime): persistent production runtime, demo as validation (AD-05+06)`
- Based on `2a8cd1f` on `main`. NW-04 accepted:
  PR #36, exact-commit CI green (all 34 profiles),
  merged `2a8cd1f`, version `0.2.0`. Acceptance
  recorded in STATUS, README, PROJECT_COMPLETION,
  WBS, ADR-097 and the decisions index.
- AD-05+06 (ADR-098, no new profile; count stays
  34; version stays `0.2.0`; no `ci.yml` change):
  scenario classes resolved in `build.rs`.
  Production (`serial` default) and diagnostic
  (`shutdown`/`reboot`) run no kernel test workers
  (init entity 1), no 1024-tick/dispatch cap,
  indefinite idle with late operator command, and
  a progress-based watchdog (8192-tick
  no-progress window, legitimate operator idle
  re-arms). Validation (`demo`) unchanged: four
  kernel test workers, init entity 5, bounded
  1024-tick watchdog, exact counters; the two-boot
  replay pins workers=4 entities=5 tick_cap=1024.
  Records carry mode/watchdog; operational Buddy
  delta 84 no-NIC / 100 NIC (validation 100/116),
  worker heap/work/lock exactly zero, tick
  counters u64. Serial CI control idles 3 s,
  late `health`, 80-`help` burst, asserts
  ticks>1024 and dispatches>1024, clean shutdown,
  zero injected bytes; operational checker also
  runs on both diagnostic controls.
- Local evidence (QEMU 8.2.2): serial ticks=4161
  dispatches=1694 buddy_delta=84 and 180 s idle
  long-run ticks=174572 dispatches=1690
  buddy_delta=84; diagnostic
  shutdown ticks=501 buddy_delta=100, reboot
  ticks=471 buddy_delta=88; storage-failure
  controls passed; standalone runtime/unified
  model tests and Python suite recorded in the
  PR description. Exact-commit CI with all 34
  profiles required before acceptance.

## NW-04 — UDP echo and Node v0.1 demo gate

- `feat(net): add UDP echo and Node v0.1 demo gate (NW-04)`
- Based on `25101b2` on `main`. NW-03 accepted:
  PR #35, exact-commit CI green (all 34 profiles),
  squash-merged `25101b2`, version `0.1.0`.
  Acceptance recorded in STATUS, README,
  PROJECT_COMPLETION, WBS, ADR-096/097 and the
  decisions index.
- NW-04 (ADR-097, no new profile; count stays 34;
  version bumps `0.1.0` -> `0.2.0`; no `ci.yml`
  change): operator `udp` command with byte-exact
  32-byte UDP echo on guest port 7777 against a
  deterministic loopback host peer through QEMU
  `hostfwd` (ready-line sync, one malformed datagram
  per valid one, drops delta 4), proven before and
  after `kill net` supervisor restart in both demo
  boots; ABI v0.10 versioned 64-bit `net_status`
  counters and bounded `net_recv` deadline; TX reap
  budget 8/poll; init blob subroutine extraction
  (demo 3,839 B, 257 B spare); Node v0.1 two-boot
  demo gate `scripts/check_node_v01.py` through the
  existing replay step, Node v0 gate kept as the
  absent-NIC regression. No TCP/DHCP/DNS/IPv6/
  sockets; static addressing; polling.

## NW-02 — virtio-net device and frame pipe

- `feat(net): add virtio-net device and frame pipe in normal boot (NW-02)`
- Based on `488d217` on `main`. NW-01 accepted:
  PR #32, exact-commit CI Run #457 green (all 34
  profiles), squash-merged `488d217`, version
  `0.1.0`. Acceptance recorded in STATUS, README,
  PROJECT_COMPLETION, WBS, ADR-094/095 and the
  decisions index.
- NW-02 (ADR-095, no new profile; count stays 34;
  version stays `0.1.0`; no `ci.yml` change): legacy
  virtio-net over PCI config ports (polling, only
  VIRTIO_NET_F_MAC, MAC from config space), RX/TX
  queues with NW-01 buffer ownership, 16 retained
  Buddy DMA frames exact (delta 116 present / 100
  absent; design estimate 10 corrected at queue size
  256), ABI v0.8 grant-gated frame pipe
  (`net_send`/`net_recv` 15/16, grant bit 8) plus
  init-only `net_status` (17), kernel ARP self-test
  against the slirp gateway in normal boot, init
  `-EPERM` probes, absent/modern-only NIC classed
  with the Node v0 demo still passing, harness
  user-net with fixed MAC, `check_network.py` replay
  through the existing runtime step. No guest
  protocol stack yet (NW-03).

## NW-01 — Net protocol model, host-only

- `feat(net): add host-only net protocol model (NW-01)`
- Based on `8f0c208` on `main`. NV-08 accepted:
  PR #31, exact-commit CI Run #455 green (5m36s,
  all 34 profiles), squash-merged `8f0c208`, version
  `0.1.0`; Node v0 complete exactly as contracted.
  Acceptance recorded in STATUS, README,
  PROJECT_COMPLETION, WBS, ADR-093/094 and the
  decisions index.
- NW-01 (ADR-094, no new profile; count stays 34;
  version stays `0.1.0`): pure allocation-free
  `src/net.rs` host model — Ethernet II / ARP /
  IPv4 / ICMP echo / UDP parse+build, checksums
  (zero-checksum UDP accepted and recorded),
  4-entry tick-timeout ARP cache, RX/TX buffer
  ownership state machine, 23 classed drops in fixed
  check order — with standalone host tests and the
  independent Python mutation suite
  `tests/test_net_model.py`. No device, no guest
  behaviour change, no new records, default ELF
  byte-identical (module not declared in the guest
  crate yet). `ci.yml` needs one added host-model
  step for `src/net.rs` (prepared for Mimo; marker
  step name contains `NV-01 marker`; workflow files
  cannot be pushed via the GitHub App route).

## NV-08 — Node identity, health and Node v0 demo gate

- `feat(runtime): add node identity, health and Node v0 demo gate (NV-08)`
- Based on `f761b0c` on `main`. NV-07 accepted: PR #30,
  exact-commit CI green, squash-merged `f761b0c`.
  Acceptance recorded in STATUS, README,
  PROJECT_COMPLETION, WBS, ADR-092/093 and the
  decisions index.
- NV-08 (ADR-093, no new profile; count stays 34; no
  `ci.yml` change): persistent node identity in storage
  record v2 (CRC-covered, v1-compatible, torn-write
  last-good fallback), `health` command + ABI v0.7
  `node` (14, init-only) with tick-stamped
  identity/boot/uptime/service/inventory sample,
  supervised `killsvc` kill/restart cycle, and
  `scripts/check_node_v0.py` two-boot demo replay wired
  through the existing runtime replay checker. Version
  bumps `0.0.80` -> `0.1.0`. Node v0 wording is exactly
  a single native node in QEMU, not a usable server OS,
  no networking; Issue #3 closure proposal in ADR-093.

## NV-07 — Persistent storage in normal boot

- `feat(runtime): add persistent storage and note commands in normal boot (NV-07)`
- Based on `9bc3353` on `main`. NV-06 accepted: PR #29,
  exact-commit CI green after a replay-checker fix
  (#448) and a `lapic-expiry` host flake (#449),
  squash-merged `9bc3353`. Acceptance recorded in
  STATUS, README, PROJECT_COMPLETION, WBS, ADR-091/092
  and the decisions index.
- NV-07 (ADR-092, no new profile; count stays 34):
  NV-07a pure storage model `src/storage.rs` (16 CRC
  slots, append/last-good, bounded request queue,
  host-modelled ramdisk); NV-07b legacy virtio-blk over
  PCI config ports `0xCF8`/`0xCFC`, 5 retained Buddy
  DMA frames (delta 95 -> 100, exact audit), boot
  counter appended at mount, ABI v0.6 `store` (13,
  init-only), operator `read note`/`write note`,
  power-stop storage flush. Harness boots twice on one
  fresh disk (boot 2 reads the note back, boot_count
  1 -> 2); replay checker validates both logs and the
  persistence relation. `ci.yml` needs one added
  host-model step for `src/storage.rs` (prepared for
  Mimo; workflow files cannot be pushed via the GitHub
  App route); the disk proof needs no workflow change.

## NV-06 — Operator commands, shutdown/reboot in normal boot

- `feat(runtime): add operator commands and shutdown in normal boot (NV-06)`
- Based on `72033aa` on `main`. NV-05 accepted: PR #28,
  exact-commit CI Run #446 green (4m25s, all 34
  profiles), Governance check #21 green, squash-merged
  `72033aa`. Acceptance recorded in STATUS, README,
  PROJECT_COMPLETION, WBS, ADR-090/091 and the decisions
  index.
- NV-06 (ADR-091, no new profile; count stays 34; no
  `ci.yml` change): ABI v0.5 `opcmd`/`kill`/`power`
  (init-only), ack-based console line delivery with the
  pure operator parser in `src/process.rs`, scripted
  bogus/help/status/spawn/kill/shutdown sequence,
  operator kill of the waiter image at status 265
  (immediate-or-deferred delivery, exact accounting),
  reverse-order service stop, clean shutdown exiting
  QEMU via the labelled isa-debug-exit device (ACPI S5
  not constructible from the FADT snapshot), reboot via
  keyboard-controller reset pulse (not script-exercised),
  non-terminating boot until shutdown with the tick-cap
  watchdog fail-closed. Checkers/fixtures/harness replay
  exact `[RT-OP-CMD]`/`[RT-KILL]`/`[RT-POWER*]` records
  and totals everywhere they are pinned.

## NV-05 — Service supervision in normal boot

- `feat(runtime): add service supervision in normal boot (NV-05)`
- Based on `8107443` on `main`. NV-04 accepted: PR #27,
  exact-commit CI green, squash-merged `8107443`.
  Acceptance recorded in STATUS, README,
  PROJECT_COMPLETION, WBS, ADR-089/090 and the decisions
  index.
- NV-05 (ADR-090, no new profile; count stays 34; no
  `ci.yml` change): static service table in
  `src/process.rs` (faultsvc on-failure/max 2/backoff 4,
  oksvc always/max 1/backoff 2 + heartbeat IPC, oncesvc
  never), ABI v0.4 `svc_status` (9) and `spawn` service
  id in `rdx`; init drives spawn/wait/sleep-backoff
  restarts, supervisor model enforces policy/budget/
  backoff/start order before frame claims; faultsvc
  marked failed at budget with the node staying up;
  bounded scripted supervised phase with controlled stop
  retained until NV-06 scripted shutdown; tick-cap
  watchdog records `terminal=watchdog` as checker
  failure. Checkers/fixtures replay exact `[RT-SVC-*]`
  records and totals everywhere they are pinned.

## NV-04 — ELF loader in normal boot

- `feat(runtime): add ELF loader in normal boot (NV-04)`
- Based on `46297a7` on `main`. NV-03 accepted: PR #26;
  CI Run #440 failed only on the `lapic-expiry` host
  flake; Run #441 failed on a stale `[RT-INIT-WRITE]`
  count pin in the APIC replay checker (fixed); Run #442
  passed (5m13s, all 34 profiles), Governance check
  green; squash-merged `46297a7`. Acceptance recorded in
  STATUS, README, PROJECT_COMPLETION, WBS, ADR-088/089
  and the decisions index.
- NV-04 (ADR-089, no new profile; count stays 34; no
  `ci.yml` change): static non-PIE ELF64 loader, PT_LOAD
  only, W^X enforced, fixed-order validation classes,
  placement in the existing code/data child window
  (10-frame claim unchanged), entry ABI v1, embedded
  ELF workload image 6 (console write, exit 42) and
  malformed RWX twin image 7 rejected at spawn with
  `-EINVAL` and no frame claim. Host parser in
  `src/process.rs` reuses its `MODEL=` step; Python
  mutation suite mirrors every class; checkers replay
  exact `[RT-ELF-LOAD]`/`[RT-ELF-REJECT]` records.

## NV-03 — IPC and console service in normal boot

- `feat(runtime): add IPC and console service in normal boot (NV-03)`
- Based on `b5310da` on `main`. NV-02 accepted: PR #25;
  CI Runs #435/#436/#437 failed only on the
  `lapic-expiry` host flake; Run #438 passed (5m3s, all
  34 profiles), Governance check green; squash-merged
  `b5310da`. Acceptance recorded in STATUS, README,
  PROJECT_COMPLETION, WBS, ADR-087/088 and the decisions
  index.
- NV-03 (ADR-088, no new profile; count stays 34; no
  `ci.yml` change): ABI v0.3 `send`=7/`recv`=8, four
  bounded directed channels (depth 4, 128-byte frames),
  spawn grant-mask capability (no ambient authority),
  blocking recv with wake, classed
  `-EPERM`/`-EINVAL`/`-EFAULT`/`-EAGAIN`/`-EPIPE`/`-EBUSY`;
  console service owns serial output (`write` is IPC to
  console, real bytes out); COM1 polling input with line
  discipline and a labelled deterministic injected script
  for CI. Design NV-03a/b implemented in one package.
  Checker replays exact per-channel IPC sequences.

## NV-02 — spawn, wait and reap in normal boot

- `feat(runtime): spawn, wait and reap child processes in normal boot (NV-02)`
- Based on `af5572e` on `main`. NV-01b accepted: PR #22
  conflicted with documentation standardization and was
  closed; PR #23 Runs #427/#428 failed metadata/whitespace
  gates; Run #429 (`51761846321`, 11m11s, all 34 profiles)
  passed; squash-merged `5677a34`. Governance live: PR #24
  Run #431 merged `dbe2ba5`; 31 labels created, defaults
  deleted; `governance.yml` `316bcd2`, `release.yml`
  `af5572e`; metadata/topics set; `main` branch protection
  (PR + required CI, up-to-date, conversation resolution,
  linear history, no force-push/delete, approvals 0).
  Acceptance recorded in STATUS, README, PROJECT_COMPLETION,
  WBS, ADR-086/087 and the decisions index.
- NV-02 (ADR-087, no new profile; count stays 34; no
  `ci.yml` change): ABI v0.2 `spawn`=5/`wait`=6, init-only,
  embedded images (exit-7, fault), cap 8 processes, zombie
  until reaped, status exit code or 256+vector, exact
  10-frame Buddy claim/free per child, orphan reparenting
  host-modelled. Checker replays spawn/reap pairing and
  Buddy baseline return.

## NV-01b — unified dispatcher in normal boot

- `feat(runtime): run unified kernel+user dispatcher in normal boot (NV-01b)`
- Based on `6914536d7ca6f12f892a9a2529872b541bcc7d92` on
  `main`. NV-01a accepted: PR #21; exact-commit CI Run #409 (51672441202, 4m1s) failed at the final unified replay because the checker rejected the designed `[RT-SKIP]` in the Buddy capacity logs (fixed); Runs #410/#411 failed on a `lapic-expiry` host flake (local evidence: 10/10 clean unloaded, 3/5 failures under CPU load with `held_tokens=3`, cfg isolation verified); Run #412 (51743834001, 4m24s, all 34 profiles) passed; squash-merged to `main` as `6914536`. Acceptance is recorded in STATUS,
  README, PROJECT_COMPLETION, WBS, ADR-086 and the decisions
  index. ADR-086 covers NV-01 as a whole (both a/b); NV-02
  remains ADR-087.
- Production flip (ADR-086, no new profile; count stays 34):
  normal boot replaces the two sequential GATE-02 phases and
  gate swap with one unified dispatcher — 4 schedpol kernel
  workers + embedded init (pid 1) concurrent from the first
  dispatch in one FIFO queue, Q=4, one permanent gate set,
  one arming, controlled stop `terminal=clean`; init fault
  `terminal=kill` no restart, non-zero exit `terminal=fail`,
  checker rejects both. Records extend `[RT-` (five
  `[RT-LOAD]`, single `[RT-LIVE]`, `[RT-INIT-LIVE]` removed);
  checker replays unified identities; isolated profiles
  assert zero `[RT-` except the designed single `[RT-SKIP]`
  in the four Buddy capacity logs. Static TCBs: heap 64/64,
  lock 128/128. Idle classified not floored;
  `deferred_preemptions` observed 0, not claimed. Default
  ELF 548,264 B. Candidate pending exact-commit CI with all
  34 profiles; not accepted until it passes.

## NV-01a — unified kernel+user dispatcher in isolation

- `feat(sched): prove unified kernel+user dispatcher in isolation (NV-01a)`
- Based on `80df46298dbe71b866beb247e2b0d17daf3974f0` on
  `main`. GATE-02b was accepted in exact-commit CI Run #407
  (`51658720873`, 12m44s, all 33 profiles) on 2026-12-24;
  PR #20 squash-merged as that commit. Acceptance is
  recorded in STATUS, README, PROJECT_COMPLETION, WBS,
  ADR-085 and the decisions index.
- Unified dispatcher in the new isolated `unified-sched`
  profile only (ADR-086, 34th profile): one FIFO queue with
  2 kernel workers (guarded stacks, schedpol subset
  compute/yield/sleep/heap-lock) and 2 user processes (own
  cloned roots, compute canary, sleep, yield, exit 42/7)
  plus boot idle, Q=4, tick-cap watchdog, count-based
  identities, no late timing bound. Every tick classified
  exactly once (kernel_worker/user_quantum/user_preempt/
  idle; dispatcher/IRQ ticks 0), EOI exactly once per tick
  before any switch, CR3 only on required root transitions
  (checker recomputes the transition matrix and switch
  identity). Host model `src/unified.rs` with standalone
  `MODEL=` CI step; `[USCHED-BASE/LOAD/RESULT/FAIL]`
  records, `scripts/check_unified_sched.py` replay,
  contamination checked both ways against `[RT-`,
  `[SCHEDPOL-` and `[UPRE-`, profile registered in the APIC
  publication checker. No production boot change (default
  ELF byte-identical, 548,224 B), no spawn/IPC/priority;
  `deferred_preemptions` observed 0 and not claimed.
  Candidate pending exact-commit CI at the time; accepted
  in Run #412 (PR #21, `6914536`).

## GATE-02b — embedded init process in normal boot

- `feat(runtime): run embedded init process in normal boot (GATE-02b)`
- Based on `c76f0364be69a8be1dbfc4744b7ab5cb305537fa` on `main`.
  GATE-02a was accepted in exact-commit CI Run #405
  (`51652696895`, 5m2s total, job 4m58s, all 33 profiles) on
  `aac2044` on 2026-12-24; PR #19 squash-merged as that
  commit. Acceptance is recorded in STATUS, README,
  PROJECT_COMPLETION, WBS, ADR-084 and the decisions index.
- Embedded init (pid 1) in the normal profile only (ADR-085,
  no new profile; count stays 33): after the GATE-02a worker
  phase controlled-stops, claim 10 retained Buddy frames
  (exact runtime delta 95), clone the production kernel half
  byte-exact into init's own root (6 user leaves, guard,
  16 KiB stack), install permanent user descriptors, rsp0
  entry stack and DPL3 `int 0x80` gate, swap timer gates to
  the user-preempt handler, and dispatch init under the live
  tick: getpid, banner write, 24M compute across solo
  quantum preemptions to the dispatcher, sleep(32), yield,
  `-EFAULT`/`-ENOSYS` probes, exit(0) `terminal=clean`.
  Authorized fault kills init (`terminal=kill`, kernel stays
  alive, no restart); non-zero exit is `terminal=fail`; the
  checker rejects kill/fail. Capacity-fallback boots record
  `[RT-SKIP] class=buddy-capacity`; isolated profiles carry
  zero `[RT-` records. Candidate pending exact-commit CI
  with all 33 profiles; not accepted until it passes.

## GATE-02a — live production tick and scheduler

- `feat(runtime): run live tick and scheduler in normal boot (GATE-02a)`
- Based on `efa5f473baa408d210a3be7c24438c611602e7c1` on `main`.
  GATE-01 was accepted in exact-commit CI Run #403
  (`51638438635`, 3m55s total, job 3m52s, all 33 profiles) on
  `6e6f5c8` on 2026-12-24 after Run #402 (`51543666781`,
  1m54s) failed before any QEMU boot on a stale
  `docs/resource-workspaces.json` bootstrap-stack size (65536
  vs 81920; fix `6e6f5c8`); PR #18 squash-merged as that
  commit. Acceptance is recorded in STATUS, README,
  PROJECT_COMPLETION, WBS, ADR-083 and the decisions index.
- Live runtime in the normal profile only (ADR-084, no new
  profile; count stays 33): after the final Buddy commit on
  the production root, claim and retain the 64-frame heap
  arena, publish the exact-UC APIC window permanently into
  the active root (atomic PTE CAS, PAT alias audit, no unmap,
  no baseline restore), calibrate and audit the LAPIC with
  IF=0, install permanent 0x40/0xFF gates, run the schedpol
  policy engine (Q=4, four kernel workers on guarded stacks,
  sleep/yield/heap-lock script, boot idle, `kernel_ticks=0`,
  512-tick watchdog, count-based evidence, no late bound),
  then controlled stop `terminal=clean` with everything
  retained (exact Buddy delta 85 frames) and return to the
  one terminal path. Capacity-fallback boots record
  `[RT-SKIP] class=buddy-capacity`; isolated profiles carry
  zero `[RT-` records. Candidate pending exact-commit CI
  with all 33 profiles; not accepted until it passes.

## GATE-01 — production CR3 activation

- `feat(cr3): activate production root after verified rollback (GATE-01)`
- Based on `1b533acceb4e6fde56f02d5b47def0c2ea476363` on `main`.
  UM-02b was accepted in exact-commit CI run `51523387283` (#400)
  on 2026-12-24 (PR #17, head `645ef32`, 5m5s total, job 5m1s,
  all 33 profiles) and squash-merged as that commit. Acceptance is
  recorded in STATUS, README, PROJECT_COMPLETION, WBS, ADR-082 and
  the decisions index.
- Activate the candidate root in the normal production boot
  (ADR-083, no new profile; count stays 33): after the exact
  pre-gate NO-GO audit (only blocker 19, mask 524288) with IF=0,
  re-verify rollback with the production mechanism on every boot
  (candidate switch, controlled `#UD`, dispatcher restores and
  verifies the exact old root, resume), re-evaluate readiness to
  Go (blocker mask 0, 21 checks), then commit permanently to the
  candidate root. No post-commit rollback; pre-commit failure
  halts retained on the old root. The old root is retained and
  only live table frames are retained (`used=9` of
  `capacity=512`; 503 unused pool frames returned, deviating from
  the earlier retained=capacity design), excluded from Buddy by
  reserve-exact exclusion and from the capacity-fallback PMM by
  its excluded-address set. Bootstrap stack grows 64 KiB to
  80 KiB (deepest profile headroom fell below the unchanged
  32 KiB gate). Candidate pending exact-commit CI
  with all 33 profiles; not accepted until it passes.

## UM-02b — timer preemption and sleep for processes

- `feat(user): prove timer preemption and sleep for processes in isolation`
- Based on `d3d14e94e3f343b5693a00e4c02aed4f3177cd29` on `main`.
  UM-02a was accepted in exact-commit CI run `51517096910` (#398)
  on 2026-12-24 (PR #16, head `d6b0938`, 4m30s total, job 4m27s,
  all 32 profiles) and squash-merged as that commit. Acceptance is
  recorded in STATUS, README, PROJECT_COMPLETION, WBS, ADR-081 and
  the decisions index.
- Require timer preemption and sleep for processes in an isolated
  q35 image (33rd profile): the three UM-02a processes with IF=1
  in ring 3 under the calibrated one-millisecond periodic LAPIC
  tick (quantum 4 ticks, EOI before any CR3 switch, every tick
  classified exactly once with `kernel_ticks=0` asserted), A and B
  each preempted at least 4 times while computing with bit-exact
  frame save/resume, `sleep` appended to the ABI as number 4
  (32/64/96 ticks requested, observed at least requested, invalid
  duration `-EINVAL` with the process continuing), an idle `hlt`
  window while all processes sleep, A exiting 42 after the
  error-path script and B/C killed by exactly authorized `#PF`s
  under the live timer, exact tick/dispatch/sleep accounting
  identities recomputed by replay, teardown restoring timer
  baseline, gate, descriptors, rsp0, additions (mappings +8,
  guards +1) and frames exactly, and full candidate-frame
  reclamation, with host model tests and independent replay.
  SMEP/SMAP enabled only if advertised, CR4 restored exactly. No
  scheduling policy, ELF loading, `syscall/sysret`, production
  activation, or production-boot change; the NO-GO boundary is
  unchanged.

## UM-02a — processes and syscall ABI v0

- `feat(user): prove processes and syscall ABI v0 in isolation`
- Based on `7b2948065ae5815165ebbc07d39cd13092a69113` on `main`.
  UM-01 was accepted in exact-commit CI run `51467032414` (#396)
  on 2026-12-24 (PR #15, head `9a97af6`, 4m24s total, job 4m21s,
  all 31 profiles) and squash-merged as that commit. Acceptance is
  recorded in STATUS, README, PROJECT_COMPLETION, WBS, ADR-080 and
  the decisions index.
- Require processes and syscall ABI v0 in an isolated q35 image
  (32nd profile): three processes in own roots with the kernel
  half shared literally (candidate for A, cloned roots for B and
  C), same user window VA in every root, cooperative dispatch
  with IF=0 and a CR3 switch per dispatch, resume-after-syscall
  via `yield`, append-only ABI v0 (`exit`/`write`/`yield`/
  `getpid` over the DPL3 `int 0x80` gate, unknown number
  `-ENOSYS`, invalid write pointer `-EFAULT` with bounded copyin
  validation and checksummed evidence), A exiting 42 after the
  error-path script, B killed probing an A-only VA and C killed
  writing its code page (W^X) under exact conjunctive
  authorization with survivors continuing, exact accounting
  identities recomputed by replay, teardown restoring gate/
  descriptors/rsp0/additions/frames exactly, and full
  candidate-frame reclamation, with host model tests and
  independent replay. SMEP/SMAP enabled only if advertised, CR4
  restored exactly. No preemption of user code (UM-02b), ELF
  loading, `syscall/sysret`, production activation, or
  production-boot change; the NO-GO boundary is unchanged.

## UM-01 — ring-3 entry/exit

- `feat(user): prove ring-3 entry and exit in isolation`
- Based on `cec416652112a7a1bc609056fec68c345429324e` on `main`.
  CR3-02 was accepted in exact-commit CI run `51457931590` (#394)
  on 2026-12-24 (PR #14, head `0895faa`, 3m18s total, job 3m14s,
  all 30 profiles) and squash-merged as that commit; the first run
  #393 failed the host timer test on an incomplete `Snapshot`
  initializer, fixed in `0895faa`. Acceptance is recorded in
  STATUS, README, PROJECT_COMPLETION, WBS, ADR-079 and the
  decisions index.
- Require ring-3 entry/exit in an isolated q35 image (31st
  profile): candidate extended with exactly six user leaves (blob
  code RX, data RW/NX, 4-page stack RW/NX) plus one guard via a
  narrow branch-consistent `map_user_4k` builder API, DPL3 user
  descriptors appended after the TSS, dedicated rsp0 entry stack,
  DPL3 `int 0x80` exit gate, in-boot 21-blocker audit with mask
  exactly the production NO-GO bit, two CPL3 entries with IF=0
  (clean compute + exit, then kernel-page probe killed by the
  authorized `#PF`, never resumed), exact conjunctive
  authorization, teardown restoring gate/descriptors/rsp0/
  additions/frames exactly, and full candidate-frame reclamation,
  with host transition-model tests and independent replay.
  SMEP/SMAP enabled only if advertised, CR4 restored exactly. No
  production activation, syscall ABI, scheduler integration, or
  production-boot change; the NO-GO boundary is unchanged.

## CR3-02 — scheduler under candidate root with guard pages

- `feat(cr3): prove scheduler under candidate root with guard pages in isolation`
- Based on `e6b42450ce47c90561d4088e788150081d3a8b81` on `main`.
  CR3-01 was accepted in exact-commit CI run `51450276350` (#391)
  on 2026-12-24 (PR #13, head `a4a2611`, 4m17s total, job 4m14s,
  all 29 profiles) and squash-merged as that commit. Acceptance is
  recorded in STATUS, README, PROJECT_COMPLETION, WBS, ADR-078 and
  the decisions index.
- Require the scheduler under the candidate root in an isolated
  q35 image (30th profile): full KS-01b script plus a sacrificial
  victim worker, candidate-only guarded stack window (guard page
  below each 16 KiB stack, trailing guard), exact-UC APIC alias
  mirrored into the candidate, in-boot 21-blocker audit with mask
  exactly the production NO-GO bit, both CR3 switches with IF=0
  and the timer masked, timer armed under the candidate, exactly
  one authorized guard kill with exact accounting, teardown under
  the candidate, exact switch-back, candidate additions removed
  with counts restored, and full candidate-frame reclamation, with
  host transition-model tests and independent replay. SMEP/SMAP
  enabled only if advertised, CR4 restored exactly. No production
  activation, user mappings, ring-3 entry, or production-boot
  change; the NO-GO boundary is unchanged.

## CR3-01 — sustained candidate-root operation

- `feat(cr3): prove sustained candidate-root operation in isolation`
- Based on `87be57d27cd846851cafcd7b8e8531080eb0510a` on `main`.
  KS-01b was accepted in exact-commit CI run `51415155561` (#389)
  on 2026-12-23 (PR #12, head `d4910e3`, 4m20s total, job 4m17s,
  all 28 profiles) and squash-merged as that commit. Acceptance is
  recorded in STATUS, README, PROJECT_COMPLETION, WBS, ADR-077 and
  the decisions index.
- Require sustained candidate-root operation in an isolated q35
  image (29th profile): in-boot 21-blocker audit with mask exactly
  the production NO-GO bit, CR3 switch with IF=0, deterministic
  heap/Buddy/serial/HHDM workload under the candidate, exactly one
  authorized guard `#PF` recovered under the candidate, exact
  switch-back, and full candidate-frame reclamation through the
  normal reclaim path, with host transition-model tests and
  independent replay. SMEP/SMAP enabled only if advertised, CR4
  restored exactly. No production activation, scheduler-under-
  candidate, user mappings, or production-boot change; the NO-GO
  boundary is unchanged.

## KS-01b — scheduler policy and KH-02 locks

- `feat(sched): prove scheduler policy and KH-02 lock discipline in isolation`
- Based on `10dafd272029b1e8a6be0ed9fcbcbf72ae9460a7` on `main`.
  KS-01a was accepted in exact-commit CI run `51408585145` (#387)
  on 2026-12-23 (PR #11, head `7d68627`, 3m51s total, job 3m47s,
  all 27 profiles) and squash-merged as that commit. Acceptance is
  recorded in STATUS, README, PROJECT_COMPLETION, WBS, ADR-076 and
  the decisions index.
- Require scheduler policy in an isolated q35 image (28th
  profile): bounded FIFO run queue with invariants checked at
  every schedule, quantum 4 ticks with reset on dispatch,
  exactly 8 yields and two staggered sleeps (4/8/12/16 ticks) per
  worker, boot context as idle with `sti; hlt`, level-triggered
  exactly-once wake, 16 locked heap blocks per worker under
  KH-02 IRQ-save lock discipline (save IF, clear IF, depth
  counter, exact IF restore, deferred-preemption check at
  unlock, no allocation in IRQ context, lock never held across
  a switch), exact tick-classification and switch-cause
  accounting, 512-tick cap with handler stop and abort, heap
  zero, Buddy and APIC baseline equality with the one named
  KS-01a closure IRR-bit allowance, host state-machine tests and
  independent replay with `[SCHEDPOL-` contamination checked
  both ways against the KS-01a `[SCHED-` records. Resources
  come from the inherited profile-only Buddy zone and 8-frame
  arena. No priorities, SMP locking, `GlobalAlloc`, IOAPIC
  routing, production-boot or CR3 change.

## KS-01a — preemptive kernel-thread scheduling

- `feat(sched): prove preemptive kernel-thread scheduling in isolation`
- Based on `dab0fcc807295349feb566644cbf33c533abae85` on `main`.
  TM-01 was accepted in exact-commit CI run `51390568106` (#385)
  on 2026-12-23 (PR #10, head `86a5208`, 4m4s total, job 4m0s,
  all 26 profiles) and squash-merged as that commit. Acceptance is
  recorded in STATUS, README, PROJECT_COMPLETION, WBS, ADR-075 and
  the decisions index.
- Require tick-preempted kernel workers in an isolated q35 image
  (27th profile): fixed rotation, quantum one tick, dispatch in
  the IRQ handler after CAS claim, tick increment, ISR evidence
  and exactly one EOI, KT-01 context switch reused with the
  outgoing saved rsp in the IRQ frame, workers IF=1 and
  handler/schedule/switch IF=0, exactly 6,000,000 work units and
  at least 4 preemptions per worker, 512-tick cap with handler
  stop and abort, exact switch/tick accounting, heap zero, Buddy
  and APIC baseline equality with one named closure IRR-bit
  allowance, host state-machine tests and independent replay.
  Resources come from a dedicated profile-only Buddy zone because
  the APIC mapping lifetime does not overlap the final Buddy
  manager. No scheduling policy, run queue, blocked state, KH-02,
  `GlobalAlloc`, IOAPIC routing, production-boot or CR3 change.

## TM-01 — periodic LAPIC tick

- `feat(timer): prove periodic LAPIC tick with controlled stop`
- Based on `79485b7e1a34dacb222b08f23a8c27afbc7fcc3a` on `main`.
  KT-01 was accepted in exact-commit CI run `51377921106` (#383)
  on 2026-12-23 (PR #9, head `0596ed5`, 4m22s total, job 4m18s,
  all 25 profiles) and squash-merged as that commit. Acceptance is
  recorded in STATUS, README, PROJECT_COMPLETION, WBS, ADR-074 and
  the decisions index.
- Require exactly 16 hardware-periodic LAPIC deliveries on vector
  0x40 at the calibrated nominal 1 ms period in an isolated q35
  image (26th profile): staged masked `0x30040`, unmasked
  `0x20040`, ownership cycles per tick, exactly one EOI and ISR
  evidence per tick, spurious zero, cumulative PM bounds with one
  entry-latency allowance, coalesced-observation accounting,
  handler controlled stop on the final tick, tick cell and
  need-resched seam for KS-01, exact baseline restoration and
  independent replay. No scheduler, thread interaction, heap,
  IOAPIC routing, production-boot or CR3 change.

## KT-01 — cooperative kernel threads

- `feat(threads): prove cooperative kernel threads in isolation`
- Based on `c8a9c5abf53dd6304b629a880e1383d64d82c07f` on `main`.
  KH-01 was accepted in exact-commit CI run `51364507606` (#381)
  on 2026-12-23 (PR #8, head `a8e4b51`, 4m6s total, job 4m3s, all
  24 profiles) and squash-merged as that commit. Acceptance is
  recorded in STATUS, README, PROJECT_COMPLETION, WBS, ADR-073 and
  the decisions index.
- Require cooperative kernel threads with host state-machine tests
  and an isolated q35 script (25th profile): heap-allocated TCBs,
  16 KiB Buddy stacks with canary/watermark, 4 workers x 64 yields,
  exactly-once handoff, clean exit, capacity/misuse rejection,
  exact heap and Buddy equality, independent replay. No
  preemption, timer, scheduler policy, `GlobalAlloc`,
  production-boot or CR3 change. KH-02 deferred until KS-01.

## KH-01 — bounded kernel heap core

- `feat(heap): prove bounded size-class kernel heap core in isolation`
- Based on `b18adc703560bb44a3f5ed8f7f6e88a5a0fa2844` on `main`.
  WP06-13 was accepted in exact-commit CI run `51356611838`
  (#379) on 2026-12-23 (PR #7, head `888c6ec`, 4m10s total, job
  4m7s, all 23 profiles) after run #378 failed at the delivery
  step on an entry-latency acceptance bound; it was squash-merged
  as that commit and WP06 is closed. Acceptance is recorded in
  STATUS, README, PROJECT_COMPLETION, WBS and the decisions index.
- Require a size-class heap core with host model tests and an
  isolated q35 workload (24th profile) over a fixed 64-frame
  Buddy-sourced HHDM arena: pattern verify, clean exhaustion,
  double-free/foreign/invalid rejection, exact accounting and
  arena return with Buddy equality, independent replay. No
  `GlobalAlloc`, `alloc` crate, production-boot or CR3 change.

## WP06-13 — live delivery

- `feat(timer): deliver one unmasked one-shot with a real EOI`
- Based on `a3fe51f1996a040bda5a72f706d140ae1f62005b` on `main`.
  WP06-12 was accepted in exact-commit CI run `51282631768`
  (#376) on 2026-12-23 (PR #6, head `30b9bb1`, 3m31s total, job
  3m27s, all 22 profiles) and squash-merged as that commit;
  acceptance is recorded in STATUS, README, PROJECT_COMPLETION,
  WBS and the decisions index.
- Require one live unmasked one-shot delivery on vector 0x40
  with exactly one tick, ISR in-service evidence and exactly one
  EOI in an isolated q35 image (23rd profile), bounded STI
  window, exact baseline restoration and independent replay.
  Any ambiguity retains ownership; no drain, re-EOI or retry.
  Production boot and scheduling do not change.

## WP06-12 — delivery preparation

- `feat(timer): audit delivery registers and gate lifetime before live delivery`
- Based on `95c4b27ea9ccfadf83ad37b2660a8a8f0dc42ae7` on `main`.
  WP06-11 was accepted in exact-commit CI run `51276198068` on
  2026-12-23 (PR #5, head `f1599cd`, job 3m37s, all 21 profiles)
  and squash-merged as that commit; acceptance is recorded in
  STATUS, README, PROJECT_COMPLETION, WBS and the decisions index.
- Require a read-only SVR/TPR/LVT audit with reserved-bit
  rejection, IDT gate install/restore inside the APIC transaction
  with IF clear, exact register restoration and independent replay
  in an isolated q35 image (22nd profile). No SVR write, unmask,
  STI or EOI; live delivery is WP06-13.

## WP06-11 — masked one-shot prediction and expiry

- `feat(timer): check masked one-shot prediction and expiry against calibrated rate`
- Based on Run 371 at `37415ea299afbfcce2a3b2866e9970b1f10fa748`.
- Require a holdout masked window and real masked expiry to zero,
  explicit integer rounding, unconditional stop and LVTT restore,
  full register restoration and independent replay in isolated q35
  images. A latched IRR bit fails retained; no EOI or unmasking.

## WP06-10 — masked LAPIC calibration

- `feat(timer): bound masked LAPIC rate against the ACPI PM clock`
- Based on Run 370 at `b8ce32b0b8413c4eeef61b6116dbce1c5d71c228`.
- Require overlapping measurements, unconditional stop, full register
  restoration and independent replay in an isolated q35 image.

## WP06-09 — validate the ACPI PM clock

- `feat(timer): validate bounded ACPI PM clock reads on q35`
- Based on Run 369 at `176b9107cd103ed0fb7b9a3e77cc2d7eb7af91e9`.
- Gate port reads on validated firmware, bound both windows and
  replay observations independently of the existing LAPIC profiles.

## WP06-08 — masked countdown and host tick budget

- `feat(irq): verify masked LAPIC countdown and model tick consumption`
- Based on successful Run 368 at `9369a05efd88a32651c4584a241bee3e66a53e49`.
- Require a decreasing counter, unconditional stop after load, full
  readback and normal teardown in a new isolated QEMU image.
- Charge one synthetic tick only after a verified firing and release.

## WP06-07 — masked rollback and faster QEMU builds

- `feat(irq): verify masked LAPIC rollback and parallelize validation builds`
- Based on Run 367, commit `2eab87089bd3870c2fa23efa4312166c422e0bed`.
- Keep the ISR control read-only. Test the masked vector in a separate
  image, restore before teardown and reject readback drift.
- Use two private build directories and maps. Keep serial boot checks.

## WP06-06 — verify masked timer rollback

- `test(irq): require masked timer restoration before releasing ownership`
- Cumulative baseline is Run 366 at `e8b09d5118f9640fd75eb20e20853b236435f822`.
- Remember queued delivery through empty IRR samples. Separate stop,
  delivery closure and restoration. Retain the token on readback drift.

## WP06-05 — bounded one-shot lifecycle on the host

- `docs(irq): accept Run 366 and define one-shot ownership rules`
- `test(irq): model timer cancellation, late delivery and bounded drain`
- Based on Run `50630829960` at `e8b09d5118f9640fd75eb20e20853b236435f822`.
- Exercise the existing decoders, finite wait and shutdown budgets and
  token retention before the QEMU builds. Keep the model host-only.

## WP06-04 — masked timer and pending requests

- `docs(irq): accept Run 365 and define the masked timer baseline`
- `feat(irq): verify masked LAPIC timer and idle IRR before teardown`
- Based on Run `50628123850` at `d7e380ac41b1c9913b5cb0480210ec0325ca794e`.
- Extend the isolated ISR image with twelve reads. Reject active state
  after release. Require complete timer evidence in CI and preserve
  independent replay of older runs.

## WP06-03 — read-only LAPIC in-service check

- `docs(irq): accept Run 364 and scope read-only LAPIC inspection`
- `feat(irq): verify idle LAPIC ISR banks before releasing the q35 window`
- Based on Run `50617100472` at `ecdf1808bfa280c6e56ff91170776c952544d401`.
- Read all eight banks while the transaction owns the mapping.
  Reject an unexpected vector after cleanup and require the independent
  replay to verify the ordering and the version-only control.

## WP06-02 — software timer accounting

- `docs(irq): accept Run 363 software entry and scope timer accounting`
- `feat(irq): verify a single timer tick and mock EOI in QEMU`
- Based on Run `50614650622` at `2151d390501d79b8234fb0f43e61c5082bd888e6`.
- Reuse the synchronous entry stub. Reject wrong vectors, repeated
  ticks and inconsistent acknowledgements. Verify a separate timer
  image against normal and spurious controls. Keep IF clear.

## WP06-01 — software spurious-vector entry

- `feat(irq): verify isolated x86-64 software interrupt entry and IRETQ`
- Based on Run `50295337877` at `7d6a1c884c89c2d24ea1d91f19d6d5b00b27bd1f`.
- Check saved and restored registers, stack alignment, flags and gate
  teardown. Keep hardware interrupts disabled and avoid controller writes.
- Add Rust vector/frame tests and replay the IRQ probe against controls.

## WP05 T007 B.4 — q35 IOAPIC masking

- `feat(apic): mask and verify all 24 q35 IOAPIC entries in isolation`
- Based on Run `50291974295` at `d22652b2425771338525d4c30bfdf5d502d66c64`.
- Validate identity and bounds before touching the table. Verify each
  low word and restore the selector. Never unmask after a partial pass.
- Test bit preservation on the host and require ordered mask evidence
  and cleanup in CI. Run 362 accepted Gate B on single-BSP q35.

## WP05 T006 B.2–B.3 — q35 IOAPIC discovery

- `feat(apic): verify IOAPIC identity and GSI bounds on q35`
- Based on Run `50289170214` at `b30dea70133cccd7a28f0cd561acdc008054b067`.
- ADR-058 limits writes to the selector. Verify its restoration, check
  the written leaf exactly and decode ID and Version after cleanup.
- Run 361 accepted T006. ADR-059 covers T007.

## WP05 T006 B.1 — q35 Local APIC Version

- `feat(apic): read Local APIC version once in an isolated q35 test`
- Based on Run `50286120858` at `f0d2d00ef54ab7d5d0ea126f2b1d6e5628b76064`.
- Review in ADR-057. Read the fixed 32-bit Version register after
  verified publication. Check the result only after teardown and release.
- Keep device writes and IOAPIC access out of scope. B.1 passed Run 360.

## WP05 Gate A.2 — q35 review and repeatable host checks

- `test(apic): replay Gate A.2 and bind the halted walk to guest CPU state`
- Based on Run `50282049498` at `dd264d83d23cfc17300a5594dc1525e2b1d2c83c`.
- Cross-check the root, CPU state and transaction plan per boot.
  Replay existing serial, debug and monitor logs with the live walker.
- Gate A.2 accepted in the tested scope. Host checks passed Run 359.
  No kernel or MMIO changes.

## WP05 A.2.2.3-05 — resume the final local invalidation

- `feat(apic): resume the final TLB flush before frame handoff`
- Based on Run `50246611325` at `e3366ed6e4d30b3719e1b9789049a89f384a6907`.
- Start a fresh batch after clearing the root slot. Recheck the detached
  tables and their aliases while retaining all three tokens. Execute
  only the remaining addresses and repeat the final absence audit.
- Test all five cuts in existing profiles. Run 358 passed.

## WP05 A.2.2.3-04 — resume a partially completed local flush

- `feat(apic): complete only the remaining INVLPGs after cancellation`
- Based on Run `50243779380` at `65432d0b723bc1555a915a69609472085fd0e966`.
- Carry the completed prefix with the borrowed plan. Check ownership
  and the root again before completing the suffix. Test all five cuts
  in existing profiles, including three combined teardown pauses.
- Controlled cuts only. Run 357 passed.

## WP05 A.2.2.3-03 — cancel a live installation before verification

- `feat(apic): roll back controlled cancellation after root installation`
- Based on Run `50241336853` at `aeff67057b15766733fe842e5a374bd62148b455`.
- Track the completed invalidation batch and audit the retained suffix
  before teardown. Test cancellation in two capacity profiles without
  adding a boot. Keep the terminal publication proof independent.
- Run 356 passed.

## WP05 A.2.2.3-02 — resume a paused APIC teardown

- `feat(apic): revalidate and resume a paused teardown on the BSP`
- Based on Run `50238124140` at `71e34a909441667237748885f605b2ce093867f2`.
- Reuse five specialized boots to test the five clear boundaries.
  Preserve three uninterrupted controls and the terminal inspection.
- Resume only after a full retained-page and live-path audit. Keep
  uncertain states terminal. Run 355 passed.

## WP05 02c-3h and A.2.2.3-01 — unmap and reclaim

- `feat(apic): verify bottom-up unmap before returning Buddy frames`
- Based on `395455094c24ca8cfca10f5f567804836eba7cc4`, Run `50140332596`.
- Publish and verify the live window in all eight specialized boots.
  Clear the two leaves, unlink only empty children, invalidate the full
  window and prove the original inventory before scrubbing or release.
- Keep the independent terminal inspection image. Run 354 passed.

## WP05 02c-3g — terminal APIC publication

- `feat(apic): publish and verify a retained subtree in a terminal QEMU boot`
- Based on `ff40e91f501969e83f4abd1f4b0fea5c2137a223`, Run `50135528891`.
- Consume the owner before linking the suffix. Halt on success or
  uncertainty. Independently inspect the halted CPU and tables over QMP.
- Nine existing profiles and the new terminal test passed locally.
  Nine negative boots retained every token. Run 353 passed.

## WP05 02c-3f — exercise the live parent without publication

- `feat(apic): probe the live parent with one zero-to-zero CAS`
- Based on `564aa162b88c6b0fe770a1e4b5abf4ee305a82a2`, Run `50132572445`.
- Borrow the transaction and inventory exclusively, revalidate access
  and CPU state, perform a fixed zero CAS and require zero readback.
  Count one write and no APIC publications.
- Nine local profiles, 40 retained failures and a separate cleanup
  control checked. Run 352 passed.

## WP05 02c-3e — verify the active parent path before handoff

- `feat(apic): audit parent path uniqueness and HHDM alias stability`
- Based on `9a6561113ec61435b2ccaa40bfa3309a66590916`, Run `50129959975`.
- Check incoming edges, identity, PAT, permissions and atomic readback
  around the private link. Reject drift before transferring frame tokens.
- Nine local profiles, 33 retained failures and one cleanup control
  checked. CI pending. No live APIC mapping or device access.

## WP05 02c-3d — require recovery evidence before frame return

- `fix(apic): retain frames on ambiguous private parent recovery`
- Based on `25f4fb7e1e472b02cc461ffcf014866f4929e6f1`, Run `50127236539`.
- Block handoff across CAS, detach and invalidation until an independent
  audit succeeds. Borrow path records and exit QEMU promptly when the
  Buddy experiment halts. Preserve the failure diagnosis.
- Nine local profiles, 25 retained failures and one pre-install cleanup
  control checked. CI pending. No live APIC mapping or register access.

## WP05 02c-3c — local invalidation on an unmapped window

- `feat(apic): execute local INVLPG around the private parent probe`
- Based on `8d5a3de93916ea7d572a645668def94638773aba`, Run `50082858163`.
- Check both guards and both targets before link, while linked and
  after unlink. Verify absence before releasing any token.
- Nine local boot profiles and 17 fault boots checked. CI pending.
  No active-root APIC publication or register access.

## WP05 02c-3b — bounded detach on a private parent

- `feat(apic): retry private parent detach once on Accessed-only drift`
- Based on `07c4416bc2b83d1970b61270ccf1adf82c8f226e`, Run `50078692658`.
- Retain tokens during the simulated race. Require the exact observed
  word for the retry. Reject Dirty, software, address and NX conflicts.
- Local matrix and twelve separate failure boots checked. CI pending.
  No active-root APIC publication or register access.

## WP05 02c-3a — share atomic reads and index target leaves directly

- `perf(apic): audit held tables atomically with one lookup per target`
- Based on `2650517c43b95244bd09fa1109b9991db407a833`, Run `50073564205`.
- Check the target prefix and trailing guard before writing offline leaves.
  Compare each word exactly, including private A/D bits. Reconcile atomic
  leaf reads with the two guards and the independently planned page count.
- Local matrix passed. Full CI pending. No active publication or MMIO.

## WP05 02c-2e — verify private table contents before detach

- `feat(apic): scope the local link and verify held tables before detach`
- Based on `b6b52a47e389195df24f160915e20bb86fa6ee24`, Run `50070179764`.
- Borrow the transaction across the successful local install. Require
  exact readback, zone accounting and a complete linked entry audit.
- Nine local profiles, five fault boots and two compile checks completed.
  CI pending. Active APIC publication and device access remain disabled.

## WP05 02c-2d — keep Buddy ownership on uncertain detach

- `feat(apic): retain the Buddy manager and halt on uncertain detach`
- Based on `12afaef9f8676d2e282c67b6b2bec661f20646c4`, Run `50066929043`.
- Audit the borrowed zone while linked and before token return. Halt in
  scope on inconsistent accounting, stuck links or unsafe cancellation.
- Local nine-profile matrix and three negative boots checked. CI pending.
  No live mapping or device access.

## WP05 02c-2c — transaction-owned frame tokens

- `feat(apic): hold Buddy tokens until checked local parent detach`
- Based on `d40ce6d78e2e61578a60d043ea7d8783824f497c`, Run `50063575970`.
- Move tokens after preflight. Block early return while linked, reject
  a stale detach, then require an exact local unlink and live recheck.
- Local matrix and separate stuck-link fault boot verified. CI pending.
  Active APIC PTE writes, TLB execution and MMIO remain disabled.

## WP05 02c-2b — scoped atomic APIC path reads

- `feat(apic): read audited path slots atomically before checked abort`
- Based on `e03de157d818be578c16cce82de8c1421c11cbb8`, Run `49900386636`.
- Validate the frame, level, index and alignment before an Acquire load.
- Recheck the absent parent before returning tokens. Reject malformed
  slot coordinates in the eight specialized QEMU profiles.
- Pending CI. No active PTE write, APIC MMIO or TLB execution.

## WP05 02c-2a — exact-zero parent CAS rehearsal

- `test(apic): probe exact-zero parent CAS and scope retained TLB buffers`
- Based on `18c5c8b894dc8cade76353d55513bbdb71050e0b`, Run `49895734792`.
- Verify the parent level, index and alignment. Exercise one installation
  and seven conflicts on private atomic storage. Retain both plan buffers
  inside preflight and propagate probe errors after checked cancellation.
- Pending exact-commit CI. No publication, INVLPG execution or MMIO.

## History of earlier candidates

## WP05 02c-1c — checked cancellation of an unpublished APIC transaction

- `feat(apic): bind retained plans to frame ownership and verify abort`
- Based on `604630fe94f33b2f8318aba8e6a22b8a3b45fb76`, Run `49891050203`.
- Hold both TLB plan sets with the original guard until explicit cancellation.
  Recheck the live hierarchy, reject a simulated parent conflict and verify
  the contents of cleared frames before release. Require ordered CI evidence.
- Candidate pending CI. No active APIC PTE write, TLB execution or MMIO.

## WP05 02c-1b — paired TLB plans for retained APIC tables

- `feat(apic): verify paired TLB plans under retained frame ownership`
- Base `7d2ee27be08b8558b05e990a29ec61216af7be7f` passed the 02c-1a
  revalidation checks in Run `49886954154`.
- Build separate pre/post plans in bounded local arrays. Match each
  operation to the exact CPU snapshot and page address. Reject an absent
  target and reversed guards, then restore and recheck both sets.
- Candidate pending CI. No TLB execution, active APIC PTE write or MMIO.

## WP05 02c-1a — retained offline table revalidation

- `feat(apic): revalidate retained offline tables before release`
- Base commit `706f05eb67d428386ded65ffb6fcf4aa3e85e3e5` passed the
  02c-0c and 02c-0d checks in Run `49881028082`.
- Keep the guard live during fresh CPU, alias, path, frame and content
  checks. Require NX on new private links and reconcile the preflight
  evidence with the existing target and guard counts in QEMU.
- Pending exact-commit CI. No active APIC mapping or device access.

## WP05 02c-0d candidate — abort incomplete frame batches

- Subject: `fix(apic): roll back incomplete Buddy frame batches before offline build`
- Includes the local 02c-0c changes on upstream `657d1400fa3b8c63488b959272accd75bbb39e3f`.
- Reuse the same bounded workspace for every prefix and check the live
  allocation count, release capacity, empty slots and baseline restoration.
- Cross-check the abort counters against the independent Buddy summary in
  all eight specialized QEMU profiles. Normal Boot must omit the marker.
- Acceptance pending exact-commit CI. No active APIC mapping or MMIO.

## WP05 02c-0c candidate — live retained ownership accounting

- Exact accepted base: `657d1400fa3b8c63488b959272accd75bbb39e3f` / Run `49791045271`.
- Proposed subject: `feat(apic): reconcile retained frame identity and live buddy accounting`.
- Comment: Prove exact ordered frame-token identity and live Buddy budget
  before consuming the retention guard, then require complete baseline
  restoration after offline cleanup. Extend CRLF-safe QEMU evidence and
  exercise the actual parser with valid and rejected fixtures.
- Scope: QEMU-only; no publication, MMIO, TLB execution or static workspace.
- Acceptance: 9/9 QEMU, 3 retained frames / 13 free on current fixture,
  exact reclaim baseline, unchanged production ELF/BSS, stack headroom >=
  32 KiB. This candidate is not CI accepted.

## Exact-commit CI — WP05 A.2.2.2-02a accepted (Run 49631331514)

- Exact checked-out source commit: `4b30d24276947e436a1d7b9d401fa5fd74d9c7ef`.
- Commit subject: `fix(apic): satisfy rustfmt for exact path plan`.
- GitHub Actions Run `49631331514`: **SUCCESS**; the complete workflow completed.
- Repository regressions: **451 passed**; Project Metadata and both Rustfmt workspaces passed.
- Dependency governance inspected **86 packages with zero policy failures**.
- Memory Core host: **89 tests plus one compile-fail documentation test**; QEMU telemetry: **90 tests plus one compile-fail documentation test**; freestanding check passed.
- Hosted Platform: **33 tests passed**. Both Clippy jobs, Kernel Release, ELF/W^X, both ISO builds, all nine QEMU profiles and resource reports passed.
- The active-path marker appeared in all eight specialized QEMU profiles and remained absent from Normal Boot. It reported two target pages, two guards, 11 active tables, three missing tables, four target-plus-guard INVLPG plans, zero pre-existing aliases and PAT UC index 3. No active APIC PTE write, TLB invalidation or MMIO dereference occurred.
- Production ELF: **480,304 B**, SHA-256 `91558b10d31093afbe7ca84e83ff12de446d2264b33534d01352446567f6d5e1`, bit-identical to the prior baseline. Validation ELF: **652,856 B**, PT_LOAD memory **2,125,471 B**, allocated NOBITS **1,609,728 B**.
- Bootstrap Stack high-water: **23,736 B**; minimum headroom: **41,544 B** across 747 observations and nine profiles. PMM peak: **517 frames**; Buddy peak: **15 frames / 5 blocks**; peak occupied free-block slots: **58**.
- This accepts A.2.2.2-02a only for read-only exact-path and CPU-state planning. It does not accept active APIC PTE publication, Gate B, or Production CR3 activation.

## Current local implementation candidate — WP05 A.2.2.2-02b offline APIC subtree

- Base source commit: `4b30d24276947e436a1d7b9d401fa5fd74d9c7ef`, accepted by Run `49631331514`.
- Proposed subject: `feat(apic): build audited UC mapping subtree offline`.
- The candidate refreshes active table inventory, HHDM RW/Supervisor/NX permissions, PAT, physical aliases, full paging state and IA32_APIC_BASE after frame allocation.
- It allocates exactly the missing table suffix, retains Buddy ownership tokens, zeroes each frame and writes only the private offline hierarchy. APIC leaves use the fresh PAT UC selector; both guard slots and all unused entries must remain zero.
- It audits every entry in every new table, re-runs the active path plan and requires unchanged parent/guard paths, PAT, APIC base and CPU state. It then clears and releases all tokens; no active-root PTE is published, no INVLPG executes and no MMIO virtual address is dereferenced.
- Local validation: **452 Python regressions**, **10 focused APIC tests**, Python source compilation and `bash -n scripts/test-qemu.sh` passed.
- Rustfmt, Cargo/rustc, Kernel build, ELF/W^X, ISO and QEMU are unavailable in this local packaging environment. This candidate is **not accepted** until exact-commit CI passes.

## Historical CI — WP05 A.2.2.2-02a stopped at Kernel Rustfmt (Run 49626052066; superseded)

- Exact checked-out source commit: `1e237b0dc904316c3ec93b01bad68f0cf32378f2`.
- Commit subject: `refactor(apic): model exact active-root mapping path & docs(apic): record exact active-root path planning gate`.
- GitHub Actions Run `49626052066`: **FAILURE** at `Verify Rust formatting in both workspaces`.
- Repository regression suite: **451 passed**. Project Metadata and committed-whitespace checks passed.
- Hosted Platform Rustfmt passed. Kernel Rustfmt found one formatting-only hunk in `src/arch/x86_64/interrupts/active_apic_transaction.rs`, in the `leading` guard-path call inside `inspect_active_apic_paths`; the exact expected layout was applied before the successful follow-up Run `49631331514`.
- The workflow stopped before dependency-license auditing, Memory Core Rust checks, Hosted Platform build/tests, Clippy, Kernel Release, ELF/W^X, ISO generation, QEMU profiles and resource reports. No runtime or resource acceptance is established by this run.
- The uploaded `zyros-platform-lock-and-license-report` artifact contains only `platform/Cargo.lock` (19,241 bytes); the actual dependency-license report was not generated. The `Packages inspected: 0 / Policy failures: 1` line in the Python log belongs to a regression-test fixture that mocks unavailable Cargo metadata, not to the CI license-audit step.
- The uploaded full-source artifact contains 281 source files and records snapshot commit `1e237b0dc904316c3ec93b01bad68f0cf32378f2`. Boot-diagnostics and ISO upload steps found no files because build/boot stages had not run.
- This is a formatting-only correction candidate. At the time of this run A.2.2.2-02a remained pending; Run `49631331514` subsequently passed the complete workflow and accepted its read-only scope.

## Accepted implementation — WP05 A.2.2.2-02a exact path model

- Base source commit: `7884c82c2aa1e131f5126c80fc27bf79eee622e1`, validated by GitHub Actions Run `49611166261`.
- Implementation subject: `refactor(apic): model exact active-root mapping path`; formatting correction accepted by Run `49631331514`.
- The candidate replaces the count-only target-path walk with bounded parent-slot records containing table physical address, level, index and raw entry; it records the first missing parent and ordered child-table levels.
- The leading guard is inspected independently; target pages and trailing guard are checked against the target leaf table when present.
- `PagingCpuState` is captured and revalidated, including CR0.WP and EFER.NXE. IA32_APIC_BASE is re-read against the immutable MADT candidate before and after the path walk.
- The QEMU marker reports paging levels, exact target/guard path depth, missing-level masks, parent physical addresses/indices, leaf indices, NXE and APIC-base verification.
- This candidate remains read-only: no frame allocation/zeroing, PTE write, INVLPG execution, CR3/CR4 write, MSR write or MMIO dereference.
- Exact-commit acceptance: Run `49631331514` passed the full workflow and all nine QEMU profiles. This is accepted only for read-only planning; active APIC PTE publication remains a separate gate.

## Exact-commit CI — WP05 A.2.2.2-01 accepted (Run 49611166261)

- Exact source commit: `7884c82c2aa1e131f5126c80fc27bf79eee622e1`.
- Commit subject: `style(apic): apply rustfmt to guard-page plan validation & docs(apic): record guard-plan CI formatting blocker`.
- GitHub Actions Run `49611166261`: **SUCCESS**; the complete workflow completed.
- Repository regressions: **449 passed**; Project Metadata passed; both Rustfmt workspaces passed.
- Dependency governance inspected **86 packages with zero policy failures**.
- Memory Core host: **89 tests plus one compile-fail documentation test**; QEMU telemetry: **90 tests plus one compile-fail documentation test**; freestanding check passed.
- Hosted Platform: **33 tests passed**. Both Clippy jobs, Kernel Release, ELF/W^X, both ISO builds and all nine QEMU profiles passed.
- All eight specialized QEMU profiles reported two APIC target pages, two guard pages and four read-only local INVLPG plans. Normal Boot remained free of the active transaction marker.
- The active transaction still performed zero software PTE writes, zero TLB invalidations and no MMIO dereference.
- Production ELF remained **480,304 B**, SHA-256 `91558b10d31093afbe7ca84e83ff12de446d2264b33534d01352446567f6d5e1`, bit-identical to the baseline. Validation ELF: **647,776 B**, PT_LOAD memory **2,125,551 B**, allocated NOBITS **1,609,728 B**.
- Bootstrap Stack high-water: **23,736 B**; minimum headroom: **41,544 B** across 747 observations and nine profiles. PMM peak: **517 frames**; Buddy peak: **15 frames / 5 blocks**; peak occupied free-block slots: **58**.
- This accepts only the read-only A.2.2.2-01 plan. It does not accept active APIC PTE publication or Gate B.

## Historical implementation candidate — WP05 A.2.2.2-01 (Rustfmt correction prepared; superseded by Run 49611166261)

- Proposed implementation subject: `fix(apic): plan invalidations for target and guard pages`.
- Candidate source commit tested by GitHub Actions Run `49606360378`: short hash `877a9d7`; subject `fix(apic): plan invalidations for target and guard pages`.
- Run `49606360378` failed at `Verify Rust formatting in both workspaces`. Kernel Rustfmt reported one formatting-only hunk in `src/arch/x86_64/interrupts/active_apic_transaction.rs` at the `plan_count` completeness condition. Hosted Platform Rustfmt passed.
- Repository regressions: **449 passed**. Project Metadata passed. The `cargo metadata --manifest-path platform/Cargo.toml --locked --format-version 1` lockfile-validation step completed successfully.
- The workflow stopped before the actual dependency-license audit, Memory Core Rust checks, Hosted Platform build/tests, Clippy, Kernel Release, ELF/W^X, ISO generation, QEMU profiles and resource reports. No runtime or resource acceptance is established by Run `49606360378`.
- The uploaded governance artifact contains only `platform/Cargo.lock`; the dependency audit report was not produced. The `Packages inspected: 0 / Policy failures: 1` text in the Python log is emitted by the regression fixture `test_main_writes_report_when_metadata_fails`, not by the actual CI license audit.
- The QEMU diagnostics and bootable ISO upload steps found no files because the build/boot steps had not run.
- Prepared correction: `style(apic): apply rustfmt to guard-page plan validation`, changing only the single condition to the exact layout printed by Rustfmt. Rustfmt is not installed in the local packaging environment; the exact pushed CI must verify it.
- Guard-plan behavior remains unchanged: one leading guard, all target pages and one trailing guard are represented by `page_count + 2` read-only `InvlpgCurrentPage` plans. No PTE writes, executed TLB invalidations, MMIO dereferences, frame allocations or production-path changes are introduced.

## Exact-commit CI — guard-page plan candidate stopped at Kernel Rustfmt (Run 49606360378)

- Tested source commit short hash: `877a9d7`.
- Commit subject: `fix(apic): plan invalidations for target and guard pages`.
- GitHub Actions Run `49606360378`: **FAILURE** at `Verify Rust formatting in both workspaces`.
- Python regression suite: **449 passed**; Project Metadata: passed; Hosted Platform Rustfmt: passed; Kernel Rustfmt: failed on one formatter-only condition in `src/arch/x86_64/interrupts/active_apic_transaction.rs`.
- The platform lockfile metadata validation step completed. The actual dependency-license audit and every later Rust build, Clippy, ELF/W^X, ISO, QEMU and resource-footprint step were skipped.
- No QEMU diagnostics or bootable ISO artifacts were produced. This run does not accept A.2.2.2-01.


## Latest exact-commit CI — ADR-053 active APIC mapping design (Run 49601175481)

- Exact source commit: `109932d1d076b2a079919fe9a1eda6a99fd664c7`.
- Commit subject: `docs(apic): specify active-root UC mapping publication`.
- GitHub Actions Run `49601175481`: workflow reached job completion; all required steps completed without a CI failure.
- Repository regressions: **448 passed**. Project Metadata and committed-whitespace checks passed.
- Both Rustfmt workspaces passed. Dependency governance inspected **86 packages** with **zero policy failures**.
- Memory Core host: **89 tests passed** plus one compile-fail documentation test. QEMU telemetry build: **90 tests passed** plus one compile-fail documentation test. Freestanding Memory Core check passed.
- Hosted Platform: **33 tests passed**. Both Clippy jobs passed. Kernel Release, ELF inspection, W^X checks, both ISO builds and all nine QEMU profiles passed.
- The active APIC transaction marker appeared in all eight specialized profiles and was absent from Normal Boot. It reported two target pages, 11 active tables, three missing intermediate tables, three temporary frames zeroed/released, zero aliases, **two TLB plans**, and PAT UC index 3. No APIC PTE write, TLB invalidation or MMIO dereference occurred.
- Production ELF: **480,304 B**, SHA-256 `91558b10d31093afbe7ca84e83ff12de446d2264b33534d01352446567f6d5e1`, unchanged from the prior baseline. Validation ELF: **647,560 B**, SHA-256 `c2c31fbe1ca031be919ce24a277410d540f77e328caf0106626f01769d90adb7`.
- Production allocated NOBITS remained **1,425,408 B**; validation allocated NOBITS remained **1,609,728 B**. No permanent BSS or production image growth.
- Bootstrap Stack high-water remained **23,736 B**, with **41,544 B** minimum headroom over 747 observations and nine profiles.
- Runtime allocator telemetry: PMM peak **517 frames**; Buddy peak **15 frames / 5 blocks**; peak occupied free-block slots **58**. Buddy free-block requirement remained 64,951 / 65,536, leaving 585 slots.
- The Kernel build emitted 68 non-fatal warnings. Warning cleanup remains separate from APIC transaction work.
- This is a documentation-only CI acceptance for ADR-053. It does **not** accept active-root APIC PTE publication. The next code candidate is `fix(apic): plan invalidations for target and guard pages`; exact-commit CI is pending.

## Latest exact-commit CI — Atomic active-PTE CAS validated (Run 49592809932)

- Exact source commit: `1d5c093728f9d477a01f740ad494dfa809b77d2b`.
- Commit subject: `docs(apic): record CI 49587521964 validation result`.
- GitHub Actions Run `49592809932`: **SUCCESS**; the complete workflow reached artifact upload and job completion.
- Repository regressions: **448 passed**. Project Metadata and committed-whitespace checks passed.
- Both Rustfmt workspaces passed. Dependency governance inspected **86 packages** with **zero policy failures**.
- Memory Core host: **89 tests passed** plus one passing compile-fail documentation test. QEMU telemetry build: **90 tests passed** plus one passing compile-fail documentation test. Freestanding Memory Core check passed.
- Hosted Platform: **33 tests passed** across its four crates. Both Clippy jobs passed. Kernel Release build, ELF inspection, W^X checks and both ISO builds passed.
- Clippy and compiler output still contains non-fatal warnings. The Kernel build reported 68 warnings; the freestanding Memory Core emitted four `fetch_update` deprecation warnings. These are technical debt, not CI failures; do not apply broad `cargo fix` automatically.
- All nine QEMU profiles passed: Normal, Exception, IST1, CR3 rollback, HHDM NX rollback and the four Buddy capacity-fallback profiles.
- The deterministic active-PTE A/D probe appeared in all eight specialized profiles and was absent from Normal Boot. It reported `publish_retries=2`, `restore_retries=2`, `preserved_ad=1` and `unexpected_state_rejected=1`. The actual active-table NX transaction observed `pte_cas_retries=0`; this means no natural A/D race occurred during those runs, while the deterministic probe exercised the retry path.
- The active-table NX transaction hardened **11/11** page-table frames with **11/11** local invalidations. The dedicated rollback profile injected failure after five invalidations, restored **11/11** PTEs, completed **11** rollback invalidations and restored the alias audit.
- Bootstrap Stack high-water remained **23,736 B**; minimum headroom was **41,544 B** across **747** phase observations in nine profiles.
- The Production ELF is bit-for-bit identical to the CI #313 baseline: **480,304 B**, SHA-256 `91558b10d31093afbe7ca84e83ff12de446d2264b33534d01352446567f6d5e1`, PT_LOAD memory union **1,807,743 B**, allocated NOBITS **1,425,408 B**. Production `.bss` is **1,359,872 B** and Bootstrap Stack is **65,536 B**.
- The QEMU validation ELF is **647,560 B**, PT_LOAD memory union **2,125,271 B**, allocated NOBITS **1,609,728 B**. Compared with the prior validation image, its `.text` grew by 1,104 B and `.rodata` by 648 B for the CAS validation code/diagnostics; validation `.bss` remained **1,544,192 B** and the 65,536 B stack remained unchanged. No new permanent BSS was introduced.
- The read-only APIC active transaction plan reported `pages=2`, `active_tables=11`, `missing_tables=3`, `frames_zeroed=3`, `frames_released=3`, `aliases=0`, `alias_storage_bytes=1792`, `tlb_plans=2`, `pat_uc_index=3`. It performed **zero APIC mapping PTE writes**, **zero TLB invalidations** and no MMIO dereference.
- ADR-050, ADR-051 and ADR-052 and WP05 Gate A.2.2.1 are accepted for their explicitly bounded QEMU-only scope. This does **not** accept active APIC mapping, Gate B register access, Production CR3 activation, interrupt enablement or SMP.

## Latest exact-commit CI — Atomic active-PTE CAS candidate stopped at Rustfmt (Run 49587521964)

- Exact tested source commit: `7d75fa7f76e5da69e6eb50dfd3d0c9a3514d402f`.
- GitHub Actions Run `49587521964`: **FAILURE** at `Verify Rust formatting in both workspaces`, after 34 seconds.
- The 448 repository Python regressions and Project Metadata passed. Hosted Platform Rustfmt passed; Kernel Rustfmt failed on four formatter-only changes in `src/arch/x86_64/buddy_page_table.rs`.
- The workflow stopped before Rust compilation, Clippy, ELF/W^X, ISO generation or QEMU. No runtime proof was available from that run. The follow-up exact-commit Run `49592809932` supersedes this failed candidate status and validates the formatted CAS implementation.

## Latest exact-commit CI — Atomic active-PTE CAS candidate stopped at Rustfmt (Run 49587521964)

- Exact tested source commit: `7d75fa7f76e5da69e6eb50dfd3d0c9a3514d402f`.
- GitHub Actions Run `49587521964`: **FAILURE** at
  `Verify Rust formatting in both workspaces`, after 34 seconds.
- The 448 repository Python regressions and Project Metadata passed.
- Hosted Platform Rustfmt passed. Kernel Rustfmt failed on four formatting
  hunks in `src/arch/x86_64/buddy_page_table.rs`: the strong-CAS invocation,
  the NX publication helper call and the two final PTE equality conditions.
- The workflow stopped before the actual dependency-license audit, Memory Core
  and Hosted Platform Rust checks, Clippy, Production Kernel build, ELF/W^X,
  ISO generation and QEMU. The `cargo metadata unavailable` text in the Python
  test log is emitted by the passing mocked error-path test
  `test_main_writes_report_when_metadata_fails`; it is not an executed
  dependency-audit failure.
- The full-source artifact was uploaded. No QEMU boot logs or bootable ISO were
  produced, so this run provides no runtime proof for ADR-052.
- Commit title `docs(apic): record atomic PTE candidate and validation status`
  understates its scope: the commit includes the CAS implementation, tests,
  QEMU acceptance checks and documentation. Keep the existing history; use
  narrowly scoped, accurately named commits for follow-up work.
- Next action: apply the formatter's four changes as a formatting-only
  follow-up, then rerun the exact-commit workflow. ADR-052 remains Proposed;
  WP05 A.2.2.1 remains unaccepted.

## Latest exact-commit CI — WP05 active-table NX commit and rollback passed (Run 49537074738)

- Exact tested source commit: `7e59ee1ed86908ff129e51d51c9b72790b1df1fd`.
- GitHub Actions Run `49537074738` (CI #313): **SUCCESS**, 2m06s.
- 443 Python regressions passed. Project Metadata, both Rustfmt workspaces,
  dependency governance (86 packages, zero policy failures), Memory Core host
  (89 tests plus compile-fail doc test), QEMU telemetry (90 tests plus
  compile-fail doc test), freestanding Memory Core, Hosted Platform (33 tests),
  both Clippy jobs, Production Kernel Release, ELF/W^X and both ISO builds passed.
- All nine QEMU profiles passed: Normal, Exception, IST1, CR3 rollback, HHDM NX
  rollback and four Buddy capacity-fallback profiles.
- Active-table NX commit hardened 11/11 frames. The dedicated rollback profile
  injected failure after five invalidations, restored 11/11 PTEs, completed all
  11 rollback invalidations and verified the original alias audit.
- Stack high-water was 23,736 B; minimum headroom was 41,544 B. The Production
  ELF remained 480,304 B with PT_LOAD memory 1,807,743 B and allocated NOBITS
  1,425,408 B.
- CI #313 did not contain the A/D-safe CAS implementation. That candidate was
  subsequently pushed in commit `7d75fa7` and tested by Run `49587521964`,
  which passed Python/Metadata but stopped at Kernel Rustfmt before compilation,
  Clippy, ELF comparison or QEMU.

## Latest exact-commit CI — WP05 active-table NX commit; stack telemetry parser phase mismatch (Run 49532606318)

- Exact tested source commit: `6bf92c34b8cd6aa74eecff045ab028d14d06cba5`.
- GitHub Actions Run `49532606318` (CI #312): **FAILURE**, 1m42s, in
  `Test CPU exception handler in QEMU` after the guest completed its expected
  exception path and the QMP graceful shutdown was requested.
- 439 Python regressions and Project Metadata passed. Both Rustfmt workspaces
  passed. Dependency license governance inspected 86 packages with zero policy
  failures. Memory Core host passed 89 tests plus one compile-fail doc test;
  QEMU telemetry passed 90 tests plus one compile-fail doc test; freestanding
  Memory Core passed; Hosted Platform passed 33 tests; both Clippy jobs passed.
- Production Kernel Release, ELF inspection, W^X, normal/exception ISO builds
  and Normal QEMU passed.
- Exception QEMU completed the active-table alias topology and NX commit on
  11 frames: `ptes_updated=11`, `tlb_invalidations=11`,
  `executable_aliases_before=11`, `executable_aliases_after=0`,
  `cross_frame_duplicate_pte_slots=0`, `mutation=NX-only`,
  `status=committed`. All nine NX commit checkpoints were observed.
- Bootstrap stack high-water: 23,736 B; headroom: 41,544 B. Detached APIC
  mapping/reclamation, active transaction plan, Buddy HHDM NX audit, critical
  table reclamation, PMM quiescence, Buddy runtime self-test/stress and the
  controlled INT3 exception handler all completed.
- The only reported failure was host-side stack telemetry parsing:
  `unknown stack telemetry phase 'buddy_apic_active_plan_prepared' at line 382`.
  Four APIC active-plan checkpoints were emitted by the kernel but omitted from
  `scripts/check-stack-telemetry.py`'s allowed/required phase sequence.
- The parser correction registers all four phases, requires them in order,
  adds regression tests and enforces at least 32 KiB headroom at each. It does
  not modify the kernel NX transaction or production behavior.
- Later IST, CR3 rollback, dedicated five-invalidation active-table NX rollback
  and four Buddy capacity-fallback profiles were not reached. CI #312 does not
  prove the dedicated rollback probe. ADR-051's volatile PTE read/modify/write
  versus hardware Accessed/Dirty atomicity review remains open.
- Production ELF: 480,304 B; SHA-256
  `91558b10d31093afbe7ca84e83ff12de446d2264b33534d01352446567f6d5e1`;
  PT_LOAD memory 1,807,743 B; allocated NOBITS 1,425,408 B.
- Validation ELF: 643,256 B; SHA-256
  `3bad0dd6a98a49ffc34c0a30c66cf3f2c85160b81e94e6688c3f77fb9d4c090b`;
  PT_LOAD memory 2,127,615 B; allocated NOBITS 1,609,728 B; `.bss`
  1,544,192 B. The validation NOBITS delta over Production is 184,320 B.
  Named validation-only workspaces account for 139,264 B; 45,056 B remains
  unassigned by the named workspace registry and needs linker-map review.
- A.2.2.1-NX remains unaccepted until the dedicated rollback profile, A/D-safe
  PTE update proof and full exact-commit QEMU matrix pass. A.2.2.2 and Gate B
  remain NO-GO.

## Latest exact-commit CI — WP05 active-table NX rollback feature-gate error (Run 49518310074)

- Exact tested source commit: `8fa1de89b6577dd4f7718cb76695378745f2af86`.
- GitHub Actions Run `49518310074` (CI #311): **FAILURE**, 1m30s, at
  `Build exception-test kernel`.
- 436 Python regressions and Project Metadata passed.
- Both Kernel and Hosted Platform Rustfmt passed.
- Dependency license audit inspected 86 packages with zero policy failures.
- Memory Core host passed 89 tests plus one compile-fail doc test; QEMU
  telemetry passed 90 tests plus one compile-fail doc test; freestanding
  Memory Core passed; Hosted Platform passed 33 tests; both Clippy jobs passed.
- Production Kernel Release, ELF inspection, W^X, normal ISO and Normal QEMU
  boot passed.
- Exception-test kernel build failed with Rust E0425 at
  `buddy_page_table.rs:2977`: the rollback success-report block referenced
  `ACTIVE_TABLE_NX_ROLLBACK_TEST_FAULT_AFTER_INVALIDATIONS`, declared only
  under `qemu-hhdm-nx-rollback-test`, without its own matching feature gate.
  `qemu-exception-test` intentionally does not imply the rollback-test feature.
- A narrow correction is prepared against this exact source: remove the
  unnecessary non-rollback false binding and gate the success-report block
  under `qemu-hhdm-nx-rollback-test`. No NX algorithm, PTE, TLB, allocator or
  production behavior changes.
- The exception build failed before validation ELF/workspace inventory,
  exception ISO generation and all specialized QEMU profiles. No active-table
  NX rollback or normal NX commit runtime proof exists.
- Production ELF: 480,304 B; PT_LOAD memory 1,807,743 B; allocated NOBITS
  1,425,408 B; SHA-256
  `91558b10d31093afbe7ca84e83ff12de446d2264b33534d01352446567f6d5e1`.
- Validation ELF was not rebuilt in CI #311; the latest prior validation
  baseline remains CI #308: 629,864 B, PT_LOAD memory 2,062,103 B, allocated
  NOBITS 1,609,728 B.
- Normal QEMU bootstrap stack high-water 23,736 B and headroom 41,544 B.
  Active-table NX transaction stack budget was not measured because its
  exception-test kernel failed to compile.
- A.2.2.1-NX remains unaccepted; A.2.2.2 and Gate B remain NO-GO.

## Latest exact-commit CI — WP05 active-table NX transaction formatting follow-up (Run 49511551721)

- Exact tested source commit: `4bbe90f4864af9edab96193e0b75f9b27b390498`.
- GitHub Actions Run `49511551721` (CI #310): **FAILURE**, 1m08s, at
  `scripts/format-rust-workspaces.sh --check`.
- All 436 Python repository tests and Project Metadata passed.
- Hosted Platform Rustfmt passed. Kernel Rustfmt reported formatting-only
  differences in `src/arch/x86_64/buddy_page_table.rs`: block-valued match-arm
  trailing commas in `ActiveTableNxCheckpointNamespace::phase` and indentation
  of the QEMU rollback-test `match` assignment.
- The real dependency-license audit is ordered after Rustfmt and was not
  reached. The uploaded governance artifact contains only `platform/Cargo.lock`;
  no resolved-dependency report was produced. The `cargo metadata unavailable`
  report emitted after the Python test summary is a test-harness diagnostic,
  not the actual dependency audit.
- Memory Core, Hosted Platform compile/tests, Clippy, Kernel Release, ELF/W^X,
  ISO generation, resource measurement and QEMU were not reached. No boot
  diagnostics or ISO artifact was produced.
- A formatting-only correction is prepared against this exact commit. It does
  not change NX transaction behavior, PTE writes, TLB operations, allocation,
  BSS or stack layout. The transaction remains uncompiled and unaccepted.
- The separate pre-acceptance A/D review remains open: volatile PTE
  read/modify/write must be replaced by an atomic update/retry protocol or
  supported by a documented architecture-specific proof before acceptance.

## Latest exact-commit CI — WP05 active-table NX transaction formatting (Run 49504342358)

- Exact tested source commit: `00ea609291225c74144e9b4d7a8cf9c0e359115d`.
- GitHub Actions Run `49504342358` (CI #309): **FAILURE**, 1m18s, at
  `scripts/format-rust-workspaces.sh --check`.
- 436 Python repository regressions and Project Metadata passed.
- Hosted Platform Rustfmt passed. Kernel Rustfmt failed with nine diff blocks,
  all in `src/arch/x86_64/buddy_page_table.rs`: checkpoint match-arm formatting,
  function signature wrapping, long error expressions, volatile-read layout,
  boolean-condition wrapping and the QEMU rollback-test `match` assignment.
- The actual dependency license audit is ordered after Rustfmt and was not
  reached. The uploaded governance artifact contains only `platform/Cargo.lock`;
  no dependency-license report was generated. The `cargo metadata unavailable`
  text in the Python test log is an expected unit-test diagnostic, not the
  resolved-dependency audit result.
- Memory Core, Hosted Platform compile/tests, both Clippy jobs, Kernel Release,
  ELF/W^X, ISO generation, resource-footprint reports and all QEMU profiles
  were not reached. No boot diagnostics or ISO artifact was produced.
- Production and Validation ELF measurements remain the CI #308 baselines;
  CI #309 produced no new ELF/resource measurement.
- A formatting-only correction is prepared against this exact commit. No
  runtime behavior or transaction semantics changed. The NX candidate remains
  unaccepted pending a fresh exact-commit CI, including fault-injection
  rollback, normal commit, post-audit and at least 32 KiB stack headroom.

## Latest exact-commit CI — WP05 complete alias topology (Run 49393894924)

- Exact tested source commit: `51f506caefff15a12a9d90fec201636700359348`.
- GitHub Actions Run `49393894924` (CI #308): **FAILURE** in the exception-test
  QEMU profile after the complete read-only active-table alias report.
- 429 Python regressions and Project Metadata passed. Both Rustfmt workspaces
  passed; dependency governance inspected 86 packages with zero policy
  failures.
- Memory Core host passed 89 tests plus one compile-fail doc test; QEMU
  telemetry passed 90 tests plus one compile-fail doc test; freestanding
  Memory Core and Hosted Platform contracts passed; both Clippy jobs passed.
- Kernel Release, ELF inspection, W^X, normal/exception ISO builds and Normal
  QEMU passed. Exception QEMU failed closed at the active APIC planner; no
  active PTE write or TLB invalidation occurred.
- Complete alias topology: ten active table frames, ten identity 4 KiB HHDM
  aliases, all RW/Supervisor/executable, no non-HHDM executable aliases, no
  large executable leaves and no user aliases. All target PTEs are stored in
  physical level-one table `0x0ff75000` at unique indices
  `371,372,373,374,375,376,378,379,380,381`; index 373 is the self-HHDM map.
- Production ELF: 480,304 B; SHA-256
  `91558b10d31093afbe7ca84e83ff12de446d2264b33534d01352446567f6d5e1`;
  PT_LOAD memory 1,807,743 B; allocated NOBITS 1,425,408 B.
- Validation ELF: 629,864 B; SHA-256
  `0e7d977a10f1ac0f3fc221ee24b01521e1639e0ea753eca28c373aa2c2f997c8`;
  PT_LOAD memory 2,062,103 B; allocated NOBITS 1,609,728 B.
- Bootstrap stack high-water: 23,736 B; minimum headroom: 41,544 B.
- Active-table NX transaction candidate is prepared in ADR-051; exact-commit
  CI, fault-injection rollback and 32 KiB per-phase stack headroom remain
  unverified. WP05 A.2.2.1 and A.2.2.2 remain NO-GO.

## Latest exact-commit CI — WP05 A.2.2.1 active-table HHDM alias finding (Run 49388657701)

- Exact tested source commit: `4fc25c41ddc6a0f62cff73ce045afd23ccc1fd7f`.
- GitHub Actions Run `49388657701` (CI #307): **FAILURE** at the exception-test
  QEMU step after the 30-second harness timeout.
- 426 Python regressions and Project Metadata passed.
- Both Rustfmt workspaces passed; dependency governance inspected 86 packages
  with zero policy failures.
- Memory Core host passed 89 tests plus one compile-fail doc test; QEMU
  telemetry tests and freestanding check passed; Hosted Platform passed
  33 tests; both Clippy jobs passed.
- Kernel Release, ELF inspection, W^X, normal/exception ISO generation and
  Normal QEMU boot passed.
- Exception QEMU completed the 16-frame Buddy HHDM NX transaction and detached
  APIC MMIO mapping tests, then failed closed:
  `count=10 first_physical=0x000000000ff7d000
  first_hhdm_virtual=0xffff80000ff7d000 first_leaf_bytes=4096`.
  The first frame is the active CR3 root. No active APIC PTE was written and
  no TLB invalidation was performed.
- The exception kernel halted after the fail-closed result; the QEMU harness
  terminated it on timeout. IST, CR3 rollback, HHDM NX rollback and four Buddy
  capacity-fallback profiles were not reached.
- Production ELF: 480,304 B; SHA-256
  `91558b10d31093afbe7ca84e83ff12de446d2264b33534d01352446567f6d5e1`;
  PT_LOAD memory 1,807,743 B; allocated NOBITS 1,425,408 B.
- Validation ELF: 625,552 B; PT_LOAD memory 2,061,615 B; allocated NOBITS
  1,609,728 B. Validation-only NOBITS overhead versus Production: 184,320 B.
- Bootstrap stack high-water: 23,736 B; minimum headroom: 41,544 B.
- Gate A.2.2.1 remains unaccepted. Complete physical-alias topology is the
  next read-only diagnostic gate; A.2.2.2 PTE publication remains NO-GO.

## Latest exact-commit CI — WP05 A.2.2.1 HHDM diagnostic formatting (Run 49385424586)

- Exact tested source commit: `1d1458e2c9b4392655fc68df9556e812da7a8674`.
- GitHub Actions Run `49385424586` (CI #306): **FAILURE**, 1m03s.
- 426 Python repository regressions and Project Metadata passed.
- Hosted Platform Rustfmt passed. Kernel Rustfmt failed on two line-wrap
  differences in `src/arch/x86_64/interrupts/active_apic_transaction.rs`:
  the `active_table_hhdm_executable_details(self)` signature and the
  `ActiveTableHhdmExecutable { .. }` match arm.
- The dependency license audit, Memory Core, Hosted Platform compile/tests,
  Clippy, Kernel Release, ELF/W^X, ISO generation, resource reports and QEMU
  did not run after the formatting failure.
- The run produced the full-source and platform lock/license artifacts but no
  boot-diagnostics or ISO artifact. The diagnostic marker has not been
  verified at runtime.
- A formatting-only correction is prepared against this exact source commit.
  The executable active-table HHDM alias found by CI #305 remains unresolved;
  A.2.2.1 is unaccepted and A.2.2.2 PTE publication remains NO-GO.

## Latest exact-commit CI — WP05 A.2.2.1 HHDM NX blocker (Run 49380721638)

- Exact tested source commit: `2af291fdb6db09b7ca2d3fc12f168b8ea9412e9e`.
- GitHub Actions Run `49380721638` (CI #305): **FAILURE**, 1m58s, six artifacts.
- 424 Python regressions and Project Metadata passed.
- Both Rustfmt workspaces passed; dependency license audit passed.
- Memory Core host/freestanding/telemetry, Hosted Platform, both Clippy jobs,
  Kernel Release, ELF inspection, W^X, normal and exception ISO builds passed.
- Normal QEMU boot passed. Exception-test QEMU failed after 30 seconds in the
  Buddy-backed page-table experiment:
  `active page-table HHDM alias is executable`.
- The active APIC transaction planner correctly refuses to proceed when an
  active page-table frame is writable and supervisor-only but executable
  through HHDM. The existing 16-frame Buddy NX transaction covers only its
  dedicated test zone, not every active page-table frame.
- Production ELF: 480,304 B; SHA-256
  `91558b10d31093afbe7ca84e83ff12de446d2264b33534d01352446567f6d5e1`;
  PT_LOAD memory 1,807,743 B; allocated NOBITS 1,425,408 B.
- Validation ELF: 625,728 B; PT_LOAD memory 2,060,879 B; allocated NOBITS
  1,609,728 B; validation `.bss` 1,544,192 B.
- Stack high-water 23,736 B; minimum headroom 41,544 B.
- Gate A.2.2.1 remains unaccepted. A.2.2.2, Gate B, interrupt enablement,
  SMP and Production CR3 remain NO-GO.

## Latest exact-commit CI — WP05 Gate A.2.2.1 candidate (Run 49375746117)

- Exact tested source commit: `53a1673cf68545b7eda0f196a483847de3cdb75d`.
- GitHub Actions Run `49375746117` (CI #304): **FAILED** after 1m02s;
  the workflow stopped at `scripts/format-rust-workspaces.sh --check`.
- All 424 Python repository regressions passed and Project Metadata passed.
  Hosted Platform Rustfmt passed; Kernel workspace Rustfmt failed on
  formatting-only differences in `buddy_page_table.rs`,
  `active_apic_transaction.rs` and `buddy_experiment.rs`.
- No Cargo compilation, dependency-license audit, Clippy, ELF/W^X, ISO,
  resource-footprint or QEMU acceptance gate ran after the formatting failure.
- The `cargo metadata unavailable` diagnostic in the Python test output is
  emitted by `test_license_audit_diagnostics.py`, which deliberately tests
  license-audit failure reporting before the Rust toolchain is installed.
  The actual resolved-dependency license audit step occurs after Rustfmt and
  was not reached in this run.
- A formatting-only correction is prepared against this exact source commit.
  The A.2.2.1 implementation remains **unaccepted** until a fresh exact-commit
  CI passes formatting, compilation, runtime/resource gates and all nine
  QEMU profiles. A.2.2.2 PTE publication is not started.

## Latest exact-commit CI — WP05 Gate A.2.1 accepted (Run 49361261614)

- Exact tested source commit: `9efdbee84a763d2a56fcccc6be3ec87cad03e063`.
- GitHub Actions Run `49361261614` (CI #303): **SUCCESS**, total duration
  approximately 8m16s.
- 418 Python regressions; Project Metadata; both Rustfmt workspaces;
  dependency governance (86 packages, zero policy failures); Memory Core host
  (89 tests + compile-fail doc test), QEMU telemetry (90 tests + compile-fail
  doc test), freestanding check, Hosted Platform (33 tests), both Clippy jobs,
  Kernel Release, ELF/W^X, both ISOs and all nine QEMU profiles passed.
- The active-window preflight marker appeared in all eight specialized QEMU
  profiles and was absent from Normal Boot. The serial report showed two APIC
  pages, both guards, unchanged active root, IF disabled, zero TLB invalidations
  and `software_pte_writes=0`.
- TlbCpuState capture reads CR3/CR4 directly and uses CPUID-only PCID/INVPCID
  feature queries; it no longer calls PagingCpuState::capture or reads EFER.
- Production ELF: 480,304 B; SHA-256
  `91558b10d31093afbe7ca84e83ff12de446d2264b33534d01352446567f6d5e1`;
  PT_LOAD memory union 1,807,743 B; allocated NOBITS 1,425,408 B.
- Validation ELF: 615,624 B; PT_LOAD memory union 2,061,183 B;
  allocated NOBITS 1,609,728 B; validation `.bss` 1,544,192 B.
- Stack high-water 23,736 B; minimum headroom 41,544 B; PMM peak 517 frames;
  Buddy peak 15 frames / five blocks. Free-block requirement 64,951/65,536;
  margin 585.
- The host-tools APT install step consumed 374.6s due to the selected Azure
  Ubuntu mirror serving about 60.9 KB/s. Rust build and QEMU remained near
  previous timings; this is an external mirror issue, not a kernel regression.
- Gate A.2.1 is accepted. Gate A.2.2.1 is the current read-only active-root
  transaction-plan candidate; A.2.2.2 PTE publication and A.2.2.3 rollback/
  unmap/reclamation are not started. Gate B, interrupt enablement, SMP and
  Production CR3 remain NO-GO.

## Latest exact-commit CI — WP05 Gate A.2.1 (Run 49355523053)

- Exact tested source commit: `22d4cc447683b7d50a9f9c4587ef81e35ca2cfbf`.
- GitHub Actions Run `49355523053` (CI #302): **SUCCESS**, 2m57s.
- 417 Python repository regressions; Project Metadata; both Rustfmt workspaces;
  dependency governance (86 packages, zero policy failures); Memory Core host
  (89 tests plus compile-fail doc test), QEMU telemetry (90 tests plus
  compile-fail doc test), freestanding check, Hosted Platform (33 tests),
  both Clippy jobs, Kernel Release, ELF/W^X, both ISOs, resource inventories
  and all nine QEMU profiles passed.
- Active-window preflight marker appeared in all eight specialized profiles
  and was absent from Normal Boot. The serial report showed two APIC pages,
  both guards, IF clear, unchanged active CR3/CR4 and zero TLB invalidations.
  The follow-up changes the evidence label to `software_pte_writes=0`.
- Production ELF: 480,328 B; SHA-256
  `4df7d4f66896e5834a2f3a2062a1fdd5a77a251deeaa6ec5743943906997d85d`;
  PT_LOAD memory union 1,807,775 B; allocated NOBITS 1,425,408 B.
  Production ELF is byte-identical to the preceding baseline.
- Validation ELF: 615,648 B; PT_LOAD memory union 2,061,199 B;
  allocated NOBITS 1,609,728 B; validation `.bss` 1,544,192 B.
  Validation PT_LOAD grew 2,856 B from CI #300; validation BSS did not grow.
- Stack high-water 23,736 B; minimum headroom 41,544 B; PMM peak 517 frames;
  Buddy peak 15 frames. Free-block requirement 64,951/65,536; margin 585.
- **Formal Gate A.2.1 acceptance held:** audit found that the prior
  `TlbCpuState::capture()` indirectly executed `RDMSR` for EFER, contrary to
  ADR-049. A follow-up removes this unnecessary MSR read. The serial label
  `page_table_mutations=0` is also narrowed to `software_pte_writes=0` to
  account for hardware-managed Accessed bits in HHDM translations (ADR-031).
- Gate A.2.2 active-root PTE transaction/local TLB lifecycle remains not
  started. Gate B volatile device access, interrupt enablement, SMP and
  Production CR3 remain NO-GO.

## Latest exact-commit CI — WP05 Gate A.2.1 formatting gate (Run 49350344100)

- Exact tested source commit: `637841dfe481d11a704621d51eb4dd853dd351c2`.
- GitHub Actions Run `49350344100` (CI #301): **FAILURE**, 1m07s.
- All 417 Python repository regressions passed. Project Metadata passed.
  Hosted Platform Rustfmt passed.
- Kernel workspace Rustfmt failed only on formatting in
  `src/arch/x86_64/interrupts/active_apic_mapping.rs` and alphabetical module
  declaration order in `src/arch/x86_64/interrupts.rs`.
- The exact formatter diff is limited to import/module order, chained-call
  wrapping, multiline getters/branches, and a multiline geometry-test call.
  No semantic change is indicated by the formatter output.
- CI stopped at Rustfmt. Dependency license audit, Memory Core tests,
  Hosted Platform tests, Clippy, Kernel Release, ELF/W^X, ISO generation,
  resource inventories and all nine QEMU profiles did **not** run.
- The source/lockfile artifacts were uploaded, but no boot diagnostics or ISO
  artifact was produced. Gate A.2.1 remains a candidate and is **not accepted**.
- Corrective patch applies the exact Rustfmt diff to the two affected Rust
  files and updates the CI record. A new exact-commit CI run is mandatory.

## Latest exact-commit CI — WP05 Gate A.1 accepted (Run 49338123368)

- Exact tested source commit:
  `9106d521bcb634758a14c0f17290ef3313dfbbe9`.
- GitHub Actions Run `49338123368`: **SUCCESS**.
- 411 Python regressions; both Rustfmt workspaces; dependency governance
  (86 packages, zero policy failures); Memory Core host/freestanding/telemetry;
  Hosted Platform (33 tests); Clippy; Kernel Release; ELF/W^X; both ISOs;
  resource inventories and all nine QEMU profiles passed.
- The corrected Local APIC Max LVT field is bits 23:16 (8 bits), EOI
  broadcast suppression is bit 24, and bits 31:25 are reserved. The APIC
  discovery marker appeared in all eight specialized QEMU profiles and was
  absent from Normal Boot.
- Production ELF: 480,328 B; PT_LOAD memory union: 1,807,775 B; allocated
  NOBITS: 1,425,408 B. Validation ELF: 615,304 B; PT_LOAD memory union:
  2,058,343 B; allocated NOBITS: 1,609,728 B; validation-only storage:
  139,264 B.
- Stack high-water: 23,736 B; minimum headroom: 41,544 B; PMM peak 517 frames;
  Buddy peak 15 frames. Buddy free-block requirement remains 64,951 of
  65,536 slots, leaving 585 slots.
- WP05 Gate A.1 is accepted. Next candidate is Gate A.2.1 read-only active
  window preflight; Gate A.2.2 active-root PTE/TLB transaction is not yet
  implemented or accepted. No volatile MMIO access is authorized.

## Current implementation candidate — WP05 Gate A.2.1

- Base commit: `9106d521bcb634758a14c0f17290ef3313dfbbe9`.
- Proposed subject:
  `feat(apic): preflight fixed active-root MMIO window`.
- Candidate fixed window: `0xffff_fe00_0000_0000`, maximum nine mapped APIC
  pages, one guard page on each side.
- The candidate only inspects the active root, proves all target/guard
  translations absent, and revalidates CR3/CR4/features with IF clear.
- No page-table mutation, frame allocation, TLB invalidation, volatile MMIO,
  MSR access, heap or permanent BSS is added.
- Rustfmt/Cargo are unavailable in the preparation environment. Exact-commit
  CI is required before accepting Gate A.2.1.

## Latest WP05 CI — Run 49332299987 (CI #299)

- Exact tested source commit: `768681c438bfaab48c1ed0dd5b92ac0507c2ac93`;
  GitHub Actions status: SUCCESS, 2m32s.
- 410 Python regressions and Project Metadata passed; both Rustfmt workspaces
  passed; dependency governance inspected 86 packages with zero policy
  failures.
- Host Memory Core: 89 tests plus one compile-fail doc test; QEMU telemetry
  Memory Core: 90 tests plus one compile-fail doc test; freestanding check
  passed; Hosted Platform: 33 tests; both Clippy jobs passed.
- Kernel Release, four-segment ELF inspection, W^X, both ISOs, all nine QEMU
  profiles, resource inventory and all eight specialized APIC discovery
  contract markers passed. Normal Boot intentionally excludes the feature.
- Production ELF: 480,328 B; PT_LOAD memory union: 1,807,775 B; allocated
  NOBITS: 1,425,408 B; 22 registered static objects; 1,419,888 tracked bytes.
  These metrics match the accepted WP04 production baseline.
- QEMU validation ELF: 615,320 B; PT_LOAD memory union: 2,058,407 B;
  allocated NOBITS: 1,609,728 B. Validation-only static storage remains
  139,264 B and is excluded from the default Production ELF.
- Stack high-water: 23,736 B; minimum headroom: 41,544 B across 615
  observations and nine profiles. PMM peak: 517 frames; Buddy peak: 15 frames
  / five blocks; maximum occupied free-block slots: 56.
- A post-CI review of Intel SDM Vol. 3A §12.4.8, Figure 12-7 found a correctness
  defect in the new pure Local APIC Version decoder: Max LVT Entry is the
  8-bit field bits 23:16, not seven bits 22:16. The previous decoder rejected
  bit 23 as reserved. The contract test had repeated the same wrong assumption.
- Gate A.1 acceptance is withheld until the corrected 8-bit field, regression
  tests and exact-commit full CI are accepted. Gate A.2 must not start before
  that correction passes.
- No hardware register access, volatile MMIO, active-root mapping, TLB
  invalidation, CR3/CR4 mutation or interrupt enablement was introduced.

# ZyrOS — current accepted state and next implementation candidate

## Current accepted state — B2.1 WP04

- Stable WBS: `ZYR.02.01.02.001-WP04`; ADR-047 Accepted.
- Exact accepted source commit: `91f0c2a3052fd00a7f20c52a6d3d6d5eaf522bcc`.
- Exact-commit GitHub Actions Run: `49309782137`; result: **SUCCESS**.
- Repository regressions: 403 passed; Project Metadata passed; both Rustfmt
  workspaces passed; dependency governance audited 86 packages with zero
  policy failures.
- Host Memory Core: 89 tests plus one compile-fail documentation test passed;
  freestanding check passed; QEMU telemetry Memory Core: 90 tests plus one
  compile-fail documentation test passed; Hosted Platform: 33 tests passed.
- Both Clippy jobs passed with non-blocking warnings. Kernel Release, ELF/W^X,
  Normal and Exception ISO, resource inventories and all nine QEMU profiles
  passed.
- WP04 detached APIC mapping evidence passed in all eight applicable
  specialized profiles: two pages mapped/unmapped; duplicate rejection and
  rollback; detached root; ten active table frames; zero aliases; 1,792-byte
  alias workspace; UC PAT selector 3; fresh audit; zero TLB invalidations.
- Production ELF: 480,328 bytes; PT_LOAD memory union: 1,807,775 bytes;
  allocated NOBITS: 1,425,408 bytes; 22 registered static objects and
  1,419,888 tracked static-symbol bytes. No permanent APIC workspace was added.
- QEMU validation ELF: 608,032 bytes; PT_LOAD memory union: 2,059,319 bytes;
  allocated NOBITS: 1,609,728 bytes; 139,264 bytes of validation-only static
  storage are excluded from the default Production ELF.
- Bootstrap Stack high-water: 23,736 bytes; minimum headroom: 41,544 bytes
  across 615 observations and nine QEMU profiles. PMM peak: 517 frames; Buddy
  peak: 15 frames / five blocks; maximum occupied free-block slots: 58.
- The 64,951-slot Buddy free-block requirement leaves 585 of 65,536 slots;
  no capacity reduction is authorized. The 256 MiB QEMU guest is not a
  minimum-RAM support claim.
- WP04 proves detached mapping only. Active-root MMIO, volatile device access,
  Production CR3 activation and interrupt enablement remain unauthorized.

## Latest WP05 candidate CI #298 — Run 49328703192

- Exact tested commit: `d6a193017c27901d05e6e59e59194330f1222f4d`.
- Repository regressions: 410 passed; Project Metadata passed.
- Kernel Rustfmt failed only on canonical wrapping in
  `src/arch/x86_64/interrupts/apic_discovery.rs` and
  `src/arch/x86_64/interrupts/apic_discovery/contract.rs`.
  Hosted Platform Rustfmt passed.
- The patch candidate is formatting-only and follows every reported Rustfmt
  hunk. No decoder, register-mask, GSI, arithmetic, capacity or feature-gating
  behavior changes.
- Formal dependency governance did not run because the workflow stopped at
  Rustfmt. The earlier `cargo metadata unavailable` message was emitted before
  the Rust toolchain installation and inspected zero packages; it is not a
  license-policy finding. The uploaded governance artifact contains only
  `platform/Cargo.lock`.
- Kernel compilation, Memory Core/Hosted Platform Rust tests, Clippy,
  dependency-license audit, ELF/W^X, ISO, resource inventory and QEMU profiles
  remain unverified for this commit.

## Current implementation candidate — B2.1 WP05 Gate A.1

- Stable WBS: `ZYR.02.01.02.001-WP05`; ADR-048 remains Proposed.
- Implement pure Local APIC Version and IOAPIC ID/Version decoders plus checked
  inclusive GSI range derivation from the validated MADT registry. Local APIC
  Max LVT Entry is the 8-bit bits-23:16 field; EOI suppression is bit 24.
- Current strict support policy: Local APIC versions `0x10..=0x15`; IOAPIC
  versions `0x11` and `0x20`; PCH-only ID Scratchpad/Version PRQ bit-15 fields
  are captured separately; exact maximum index 23 for `0x11` and 119 for `0x20`.
- Decoder and topology contracts are compiled only with
  `qemu-buddy-page-table-test`; they add no permanent BSS or heap workspace and
  are intended to run in the eight specialized QEMU profiles, not Normal Boot.
- This candidate does not perform MMIO/volatile access, active-root mapping,
  TLB invalidation, CR3/CR4 mutation or hardware register access.
- Corrected candidate local checks: **411 Python repository tests passed**,
  including the new bit-23/8-bit-field regression, and Project Metadata passed.
  The local container has no Cargo/Rustc/Rustfmt toolchain, so Rustfmt, Rust
  compilation, ELF comparison, resource inventory and QEMU acceptance remain
  pending on exact-commit GitHub Actions.

## Historical WP04 failure — Run 49306064895

- Exact tested commit:
  `1ce852f88903fb92d1d8b937954255415ffc1ed1`
  (`fix(apic): resolve detached mapping architecture imports`).
- Repository regressions: **403/403 passed**, including
  `test_nested_mapping_imports_architecture_siblings_from_x86_parent`.
  Project Metadata passed.
- Kernel workspace Rustfmt failed only on import-group ordering in
  `src/arch/x86_64/interrupts/apic_mapping.rs`. The formatter requires the
  `use super::super::{...}` architecture-sibling group before the
  `use super::{...}` interrupts-local group. Hosted Platform Rustfmt passed.
- The correction is formatting-only; module paths and runtime semantics remain
  unchanged. No mapping algorithm, permissions, rollback, CR3/TLB, allocator
  ownership or static resource capacity changes.
- The governance artifact contains only `platform/Cargo.lock`, not a resolved
  dependency-license report. The actual dependency audit and all later build,
  ELF/W^X, ISO and QEMU gates did not run.
- No boot diagnostics or ISO were produced by this run. Do not infer a Normal
  QEMU pass from the previous run; this commit has not reached any QEMU gate.
- Next gate: both Rustfmt workspaces, then dependency governance, Memory Core,
  Hosted Platform, Clippy, Kernel Release, ELF/W^X, ISO, exception build and
  all nine QEMU profiles (including eight applicable WP04 Buddy/APIC profiles).
- Production CR3 remains NO-GO; hardware APIC/IOAPIC register access,
  volatile MMIO dereference and interrupt activation remain unauthorized.

## Historical WP04 failure — Run 49303399454

- Source commit under test:
  `d148540af2bb71d7902739b6595b848983019138`
  (`fix(apic): finish canonical formatting for detached mapping`).
- Both Rustfmt workspaces passed. Dependency governance inspected 86 packages
  with zero policy failures. Memory Core, Hosted Platform, Clippy, Kernel
  Release, ELF/W^X, Normal ISO and Normal QEMU boot passed.
- The feature-gated `cargo build --locked --release --features qemu-exception-test`
  failed with E0432 in `src/arch/x86_64/interrupts/apic_mapping.rs`: four
  architecture sibling modules were resolved from the immediate `interrupts`
  parent instead of `x86_64`. E0599 at `existing.is_some()` follows the
  unresolved `DetachedPageTable` type and must be rechecked after the import fix.
- Candidate correction: import `cpu`, `paging_build`, `paging_inspect` and
  `pat` from `super::super`; retain APIC-local types from `super`. A Python
  source regression now guards this boundary.
- Normal QEMU is not WP04 evidence: its feature set omits the Buddy experiment
  and detached APIC mapping. Exception build and all eight applicable
  specialized QEMU profiles remain pending.
- Resource baseline from this run: production ELF 480,328 bytes; PT_LOAD memory
  union 1,807,775 bytes; allocated NOBITS 1,425,408 bytes. Normal QEMU stack
  high-water 23,736 bytes; minimum headroom 41,544 bytes. The 64,951-slot
  Buddy free-block requirement and 585-slot margin remain unchanged.
- Production CR3 remains NO-GO; no real APIC/IOAPIC register access, volatile
  MMIO dereference, interrupt enablement or hardware activation is authorized.

## Historical CI failure — Run 49300753438

- Source commit under test: `c92da568654ebc453ca2f123faadc387726a962f`
  (`fix(apic): apply canonical Rust formatting to detached mapping`).
- Exact failure: Kernel workspace Rustfmt check. The Hosted Platform workspace
  Rustfmt check passed.
- The remaining Rustfmt diff is confined to
  `src/boot/orchestrator/buddy_experiment.rs`; the previous
  `apic_mapping.rs` formatting mismatch no longer appears in the CI diff.
- All 402 repository Python regressions passed. Project metadata and committed
  whitespace checks passed.
- Dependency governance, Memory Core tests, Hosted Platform tests, Clippy,
  Kernel Release, ELF/W^X, ISO and all nine QEMU profiles did not run because
  the Rustfmt step stopped the job.
- The current correction is formatting-only in `buddy_experiment.rs`; no
  executable logic, APIC mapping semantics, page-table state, CR3/TLB behavior,
  allocator ownership or resource capacity is changed.
- Local Rustfmt/Cargo are unavailable; the exact-commit Rustfmt result and all
  subsequent CI gates remain pending.

## Previous CI diagnosis — Run 49296231505



- Source commit under test: `3b2027c` (`feat(apic): add detached xAPIC MMIO mapping transaction`).
- Exact failure: Kernel workspace Rustfmt check; Hosted Platform Rustfmt passed.
- The 402 repository Python regressions and project metadata check passed.
- Kernel Release, ELF/W^X, ISO and all nine QEMU profiles were **not run** because CI stopped at Rustfmt.
- Dependency governance did not run; the supplied governance artifact contains
  only `platform/Cargo.lock`, not the dependency-license report.
- The candidate correction is formatting-only in `apic_mapping.rs` and
  `buddy_experiment.rs`; no APIC mapping, page-table, CR3, TLB, memory ownership
  or allocator behavior is changed.
- Local revalidation after the correction: 402/402 Python regressions and
  Project Metadata passed. Rustfmt, Cargo, Kernel Build and QEMU still require
  exact-commit GitHub Actions confirmation.
- Proposed commit subject: `fix(apic): apply canonical Rust formatting to detached mapping`

## Current implementation candidate — B2.1 WP04

- Stable WBS: `ZYR.02.01.02.001-WP04`; ADR-047.
- Add a QEMU-only detached mapping experiment that consumes the accepted
  WP01 registry and WP03 enabled-xAPIC snapshot. After the existing Buddy
  HHDM NX transaction, it re-inventories the active page-table frames, captures
  IA32_PAT and freshly audits every APIC-page alias immediately before mapping.
- The fresh alias audit uses the shared 32-record (1,792-byte) stack workspace
  and existing active-page-table inventory storage.
- Map the actual Local APIC and every registered IOAPIC page through the
  existing `DetachedPageTable::map_mmio_4k` API. Verify exact physical
  translations, 4 KiB leaf size, exact UC PAT selector, writable,
  supervisor-only and NX permissions.
- Exercise duplicate-leaf rejection, rollback of the mapped prefix, complete
  unmap, translation absence and empty-workspace restoration.
- The candidate root must differ from the active root and is never loaded into
  CR3. TLB invalidations remain zero because the detached root was never active.
- The experiment is feature-gated by `qemu-buddy-page-table-test`, reuses the
  existing reserved Buddy page-table pool and active-table inventory workspace,
  and adds no permanent BSS or heap.
- APIC detached mapping is required in eight applicable Buddy-validation
  profiles; the Normal Boot profile intentionally omits the Buddy experiment.
- No volatile MMIO dereference, APIC/IOAPIC register access, WRMSR or PAT
  write is authorized. The APIC mapping substep does not mutate the active
  root or CR3, enable interrupts, access timers, dispatch IRQs, start APs or
  activate production drivers.
- **Local validation:** 402/402 Python regressions and Project Metadata pass.
  Rust/Cargo/Rustfmt are unavailable in the local environment; exact-commit
  Rustfmt, Kernel Build and QEMU acceptance remain pending.


---

# ZyrOS — B2.0C PAT discovery and detached UC MMIO mapping

## Accepted source baseline

- Project: ZyrOS
- Kernel package: `0.0.80` (experimental; not a stable OS release)
- Exact accepted source commit: `ae285068c3d1fa332235ec52b9c89e31d2761151`
- Exact-commit GitHub Actions run: `49213185875`
- Result: **Accepted for the B2.0C implementation boundary** — repository,
  Rust, Kernel, ELF/W^X, ISO, resource-inventory and all nine QEMU gates passed.
- Previous accepted baseline: B2.0B.2, CI Run `49159012712`, commit
  `62c5bab0ecb6cb87e54a66773378b3601856c60c`.

## Accepted work package

- Stable WBS: `ZYR.02.01.01.004`
- Legacy milestone: `B2.0C`
- ADR: `ADR-043`
- Accepted commit subject: `fix(ci): register PAT MMIO stack checkpoint`

## Delivered implementation

- CPUID.PAT capability detection.
- Guarded, read-only capture of IA32_PAT (MSR `0x277`) and typed decoding of
  all eight PAT entries, including reserved encodings and non-default layouts.
- Exact-UC selection without assuming a fixed PAT index.
- PAT selector decoding for 4 KiB and large page-table leaves; correct handling
  of the 4 KiB PAT bit 7 versus the large-page PAT bit 12.
- PAT-aware active and detached page-table inspection.
- Complete-alias inventory API and a PAT-snapshot/physical-page-bound
  `MmioAliasAudit` token.
- A separate detached 4 KiB supervisor-only, NX UC MMIO mapping API.
- Ordinary borrowed-RAM mapping APIs remain prohibited for MMIO/device memory.
- QEMU-only synthetic detached map/translate/unmap test with PAT selector
  retention and empty-workspace restoration.

## Exact-commit validation evidence

- Python repository regressions: **378 passed**.
- Host Memory Core: **89 passed** plus one compile-fail documentation test.
- QEMU telemetry Memory Core: **90 passed** plus one compile-fail documentation
  test.
- Hosted Platform: **33 passed** across four crates.
- Dependency governance: **86 packages inspected; zero policy failures**.
  The early `cargo metadata unavailable` diagnostic in the Python log is the
  intentional failure-path regression fixture; the actual CI license audit
  subsequently passed.
- Rustfmt: Kernel and Hosted Platform workspaces passed; no formatting changes
  were required by the packaged source.
- Clippy: both workspaces passed with non-blocking warnings.
- Kernel Release, ELF/W^X, resource inventory and ISO: passed; four `PT_LOAD`
  segments, no writable+executable segment, 22 registered production objects,
  99.61% named-BSS coverage and zero workspace overlap.
- QEMU: **9/9 profiles passed** — Normal, Exception, IST1, CR3 rollback,
  HHDM NX rollback and four Buddy capacity-fallback profiles.
- PAT policy contract marker: **9/9 profiles**.
- Detached UC MMIO round-trip marker: **8/8 applicable specialized profiles**;
  Normal production boot intentionally omits the Buddy page-table experiment.
- QEMU PAT capture: `available=1`, raw value `0x0000010500070406`,
  exact-UC index `3`.
- Bootstrap Stack: peak observed high-water **23,752 bytes**; minimum headroom
  **41,528 bytes** across 615 observations and all nine profiles.
- Runtime allocator telemetry: PMM peak **517 frames**; Buddy peak **15 frames**,
  five blocks and 57 occupied free-block slots. CR3 rollback retains 512
  candidate frames at its final snapshot.
- Production ELF: **461,040-byte file**, `PT_LOAD` memory union **1,810,711
  bytes**, allocated NOBITS **1,425,408 bytes**.
- QEMU validation ELF: 586,920-byte file and 2,058,031-byte PT_LOAD memory
  union. Its additional 139,264-byte Buddy test-memory and alias-inventory
  workspaces are validation-only and excluded from the production ELF.

## Safety boundaries and validation limits

- IA32_PAT is read only after CPUID.PAT is confirmed; no PAT write or MTRR
  change is introduced.
- The QEMU Buddy experiment uses a synthetic audit token to verify detached
  PTE encoding and map/translate/unmap behavior. It does not exercise a live
  active-root alias inventory, activate CR3, dereference the synthetic device
  address or access real device registers.
- The alias collector returns an error when its fixed-capacity output storage
  is full; callers must treat that result as incomplete and must never pass a
  truncated prefix to `audit_mmio_page_aliases`.
- No APIC/IOAPIC initialization, PIC/LINT masking, IRQ dispatch, timer access,
  interrupt enablement, SMP startup or Production CR3 activation is authorized.
- No minimum-RAM or general hardware-compatibility claim follows from the
  256 MiB QEMU test configuration.

## Resource interpretation

- The production Buddy free-block workspace remains 65,536 slots. The
  source-derived requirement is 64,951 slots, leaving 585 slots of
  source-derived capacity headroom. This is not live occupancy and does not
  authorize a capacity reduction.
- Runtime Buddy occupied-slot telemetry is a separate measurement: peak 57
  occupied slots in the tested profiles.
- The 1 MiB Buddy free-block metadata workspace remains a major RAM cost.
  Any future reduction requires a representation redesign, worst-case proof,
  and all capacity-fallback/recovery tests.
- Static workspace capacity, runtime occupancy, ELF PT_LOAD/NOBITS, HHDM
  coverage and PMM frame inventory are separate measurements and must not be
  added together.

## Next work package

- B2.1 — staged IRQ and xAPIC/IOAPIC bring-up, per ADR-034; establish its stable WBS before implementation.
- Before any real device mapping, integrate validated firmware resource
  ownership with a complete active-root alias inventory, fail-closed storage
  capacity handling, cache-type reconciliation and a test-only candidate-root
  transaction with rollback/TLB validation.
- Keep Normal Boot interrupt-disabled and Production CR3 **NO-GO** until a
  later exact-commit milestone explicitly proves otherwise.


## Historical candidate record — B2.1 WP01 before exact-commit acceptance (superseded)

- Stable WBS: `ZYR.02.01.02.001-WP01`; parent `ZYR.02.01.02.001`.
- Base accepted commit: `ae285068c3d1fa332235ec52b9c89e31d2761151`
  (B2.0C, CI Run `49213185875`).
- New module: `src/arch/x86_64/interrupts.rs`.
- The bounded registry validates the enabled BSP identity against MADT,
  CPU APIC support, physical-address width, 4 KiB alignment, memory-map
  ordering and memory class, duplicate IOAPIC IDs/GSI bases and resource-page
  overlap. Capacity is fixed at eight IOAPIC descriptors, matching the
  accepted MADT parser bound.
- Boot diagnostics expose the Local APIC page and each IOAPIC page/GSI base
  with `candidate_only=1`.
- A focused allocation-free Rust contract is wired into boot. A Python
  source-contract suite covers module registration and fail-closed wiring.
- No APIC-base MSR access, MMIO, port I/O, page-table mutation, PIC/LINT
  masking, CR3 transition or interrupt enablement is included.
- CI attempt `49224423767` on source commit
  `e6b583025cfb7186f63510e8226b661fa9def600` failed before Rust/QEMU stages:
  12 of 383 repository regressions exposed module-order, duplicate-WBS and
  typed-handoff compatibility issues.
- Corrective candidate: restore canonical Orchestrator module order; keep the
  original compact `CapturedBootState` and `CpuBootstrapState` contracts by
  capturing the read-only CPUID identity in the dedicated APIC phase; remove
  the duplicate WBS identifier. The corrected full Python suite passes
  383/383 and the project metadata checker passes.
- **Superseded by acceptance:** exact source commit
  `c86157c3d39fa257b4497f7309a04935e60fc057` passed GitHub Actions Run
  `49253447815`, including Rustfmt, Cargo, Clippy, ELF/W^X, resource inventory
  and all nine QEMU profiles. The accepted boundary is recorded at the top of
  this file; this section is retained only as the implementation history.
