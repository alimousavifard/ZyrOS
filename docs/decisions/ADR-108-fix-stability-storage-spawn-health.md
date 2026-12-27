# ADR-108: Stability verdict, storage mount states, transactional spawn, health width (FIX-01..04)

Status: FIX-01..04 accepted: merged to `main` as
`bc04e35` (34 profiles, version stays `0.2.0`).
AD-09 is accepted: merged to `main` as `803516b`.
This package is based on `803516b` and bundles that
acceptance record (decisions index, STATUS,
CHANGELOG).

## Context

An independent review of `4ac936f` reproduced four
defects, each verified against the source before
fixing: the stability harness could report a false
clean boot, a fully corrupt disk was treated as fresh
(new node identity minted over the old one), genuine
memory exhaustion during spawn halted the node, and
the health line wrapped uptime modulo 1,000,000 ticks
(~16 minutes).

## Decision

- **FIX-01 strict stability verdict.**
  `scripts/check_stability_boot.py` decides one boot:
  QEMU exit must be the isa-debug-exit shutdown status
  (33), the log must carry
  `[RT-RESULT] terminal=clean` with
  `power_shutdown=1`, no `[RT-FAIL]`/panic/watchdog
  terminal, and the shared operational checker
  (`check_operational`, production/shutdown) must
  accept the record set. `stability-long-run.sh`
  captures the QEMU exit status (no `|| true`),
  preserves a failed boot log under `build/`, and
  fails on the first non-clean boot.
  `tests/test_stability_verdict.py` pins the
  reproduced false-pass case as a negative test.
- **FIX-02 storage mount states.** The storage model
  classifies every mount `fresh` / `healthy` /
  `degraded` (last-good + torn slots, writable) /
  `corrupt` (no valid record, recovery only) /
  `unsupported-version` (intact record of an unknown
  format version, recovery only) / `read-only`
  (last-good served, newer-version record protected).
  An intact unknown-version sector (magic + CRC
  valid) is `SlotClass::Unsupported`, distinct from
  corruption. Only writable mounts append the boot
  record or generate identity; recovery mounts keep
  `node_id` 0 (`generated=0 persisted=0 recovery=1`),
  refuse note writes classed (`-EPERM`,
  `[RT-STORE-WRITE] result=refused`, init replies
  `note: refused` and keeps serving), and shut down
  clean. `[RT-STORE-BASE]` records `mount=` and
  `unsupported_slots=`; the runtime checker pins the
  class against slot counts, and `consistent()`
  accepts the recovery accounting shape (no boot
  append: one flush, 17 requests) without weakening
  the healthy shape.
- **FIX-03 transactional spawn claim.** The guest
  pre-checks free Buddy frames against the exact
  claim; exhaustion refuses `-ENOMEM` before claiming,
  a mid-claim allocation failure rolls every claimed
  frame back, and a commit refusal after the claim
  rolls back and refuses classed. Every refusal
  records `[RT-SPAWN-REJECT]` with
  needed/claimed/rolled_back; the pid is committed
  only after the full claim. Init and other services
  keep running. `process::simulate_spawn_claim` pins
  the accounting at every failure stage (host
  memory-pressure test); allocator shape violations
  remain invariant halts, not exhaustion.
- **FIX-04 health width.** Health-line numeric fields
  are minimum-width, never modulo: full 64-bit
  decimal uptime/boot/ram/restarts always print
  (small values keep the exact previous shape, so
  demo pins are unchanged). The line lives in one
  128-byte IPC message; uptime sits early, so even
  an extreme value is complete and only trailing
  fields could truncate.

## Evidence (local, QEMU 8.2.2)

- All 14 unique `MODEL=` host steps standalone pass
  (process 44 incl. FIX-03/FIX-04 tests, storage 8
  incl. FIX-02 mount states, timer_lifecycle 179).
- Python: 787 tests OK (6 new stability-verdict
  tests).
- Serial production passes; stability short run:
  3 clean boots in a 25 s budget under the strict
  verdict (an earlier attempt correctly failed on a
  LAPIC calibration flake and preserved its log).
- Corrupt-disk boot (all records damaged):
  `mount=corrupt`, `persisted=0 recovery=1`,
  `note: refused`, clean shutdown (QEMU exit 33),
  disk image byte-identical before/after.
  Unsupported-version disk: same shape with
  `mount=unsupported-version`, disk unchanged.
- No-NIC demo telemetry boot passes
  (`test-qemu.sh` normal smoke); min stack headroom
  47,072 B (gate ≥ 32,768). Context 8,976 → 8,984 B
  registered in the inventory manifest.

## Consequences

Recovery is now a first-class, observable state
instead of silent identity replacement; a corrupt or
future-format disk can no longer be overwritten by
this kernel, at the cost of the node running without
persistent identity until an operator repairs or
replaces the disk (no automatic repair is attempted).
Spawn exhaustion is a classed refusal, so memory
pressure degrades one request instead of the node.
Deferred honestly: guest-level memory-pressure
injection in QEMU (the claim accounting is
host-modelled at every stage; the guest path mirrors
it), a structured versioned health struct (the text
line no longer wraps), and automatic storage repair.
No `ci.yml` change; 34 profiles; version stays
`0.2.0`.
