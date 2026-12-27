# ADR-114: Stability validation, guest quota boundary, cross-layer contracts (TEST-01..03)

Status: TEST-01..03 candidate pending exact-commit CI
(34 profiles, version stays `0.2.0`). FIX-05..08 is
accepted: merged to `main` as `6eaf422`. This package
is based on `6eaf422` and bundles that acceptance
record (decisions index, STATUS, CHANGELOG, ADR-113
status line).

## Context

The external review of `36098f6` (RES-01) reproduced
two false passes in the STB-01 stability suites: an
idle log whose two health replies carried identical
uptime, and a mixed log whose ping reported `0/4`,
both accepted because the verdict counted reply
markers without parsing them. Boot-loop never compared
node identity or boot count across boots on its shared
disk. RES-01 quotas were host-model proven at their
boundaries, but no quota had been driven to refusal
and recovery in the guest except the validation child
quota. FIX-05..08 showed the recurring failure shape
is cross-layer contract drift (producer changed,
consumer kept the old assumption), with no test that
pins the two sides against each other.

## Decision 1: semantic stability verdict (TEST-01)

`scripts/stability_suites.py` keeps the FIX-01 strict
boot verdict and exact marker counts (mixed now also
counts `status:`/`net: mac=` replies, churn ends with
a final `status`), and adds parsed-reply checks:

- Every suite: health replies parse, node id is
  non-zero and constant within the boot, boot count
  is constant and at least 1.
- Idle: exactly two health replies and uptime gains
  at least half the idle duration in ticks (nominal
  1 tick = 1 ms), so a frozen or replayed uptime
  cannot pass without making host jitter a failure.
- Mixed: every ping reports `replies=4/4 arp=ok
  timeout=0`, every status shows `net=running/`, and
  health uptime strictly increases across cycles.
- Churn: result `spawn_ok`/`reaps` cover the cycle
  count with `reaps <= spawn_ok`, retained
  `buddy_delta` is bounded (the operational checker
  already pins the exact retained set; this is the
  second layer), final status shows netsvc running.
- Boot-loop: across boots on the shared disk the node
  id persists and the boot count increments by
  exactly one (`check_boot_sequence`).

The reproduced false passes are regression tests in
`tests/test_stability_suites.py`, with synthetic logs
carrying real health/status/ping reply lines.

## Decision 2: guest quota boundary (TEST-02)

`scripts/test_quota_guest.py` drives the storage
quotas to their exact boundary in the production
guest through the operator surface: epoch-aligned
bursts (aligned from health uptime) of 48
`write note` and 160 `read note` commands must admit
exactly 32 writes and 128 reads, refuse the rest with
`note: busy` (init's classed `-EAGAIN` reply), keep
serving, and admit again after the 1024-tick window
rolls over. The boot is judged by the shared
operational checker, which gains an
`expected_storage_rejects` parameter (default 0, the
clean-boot pin for every other caller); the quota
guest declares its exact count (48) and every other
quota counter stays pinned at zero.

The remaining quotas are not reachable from the
operator surface by design: child quota needs
concurrent unreaped children (guest-proven in the
validation demo, `quota_child_rejects=1` pinned),
CPU/IPC/net/log quotas need a misbehaving service.
Their host boundary tests now cover
reach/exceed/recover for every class: net RX and
child-reap recovery and the overall log window were
the gaps, added in `src/quotas.rs`. The overall log
counter lives in serial-layer atomics, so its
boundary is pinned by the Python audit of
`admit_log_record` plus a window-counter test at the
mirrored constants, not a direct host test of the
serial code.

## Decision 3: cross-layer contract tests (TEST-03)

`tests/test_cross_layer_contracts.py` (16 tests)
parses both sides of each contract semantically, no
line pins:

- Kernel↔Init: `NODE_LINE_BYTES=256` single source in
  `zyros-abi`, re-exported by `process.rs` with no
  second literal; SYS_NODE cap, SYS_WRITE cap and
  user-memory validation use the constant; no fixed
  `cmp rax, 127` remains, init's length literals pin
  to the parsed constant; init's compared errno set
  is exactly the nine ABI errnos it handles; every
  `{SYS_*}` asm placeholder binds `zyros_abi::` under
  its own name.
- Supervisor↔Init: status-line names are the
  SERVICE_TABLE names minus `svc`, in table order,
  matching the operator parser's id mapping; kernel
  svc code bases match init's decode and dispatch
  table; NetStopped (29) is one past the svc range on
  both sides; kernel reply slots and init's
  `reply_lens` table agree byte-for-byte.
- Quota↔Userspace: storage/net/child refusals are
  classed with `-EAGAIN` at the syscall boundary;
  init maps `-EPERM`/`-EAGAIN` to distinct replies;
  recovery `-EPERM` is decided before quota charging.
- Storage↔Node: mount-state variants and the writable
  set are exact; identity generation and boot append
  are guarded by writability.
- SDK↔ABI: the frozen compat table covers every
  `SYS_*` with equal values; SDK wrappers pass only
  named constants; docs ABI version matches.

## Evidence

Local, this package: all 15 MODEL host steps
standalone (timer_lifecycle 203, process 62, unified
29, net 22, runtime 20, schedpol 17, others as
before), Python 837 tests OK (812 + 16 contract + 8
stability semantic + 1 runtime-gate), metadata and
format checks pass. Guest proofs on the serial ISO:
quota boundary exact (32 stored/16 busy, 128 ok/32
busy, recovered, 48 storage rejects exact, clean
shutdown, ticks=5427); stability suites boot-loop 3
boots, idle 5 s, mixed 2 cycles, churn 3 cycles, all
clean under the semantic verdict; serial production
clean (ticks=3418, dispatches=725, buddy_delta=84).
No kernel behavior change (quota additions are
`#[cfg(test)]`), no `ci.yml` change; the guest quota
and stability scripts stay wall-clock local proofs,
exact-commit CI remains the gate.
