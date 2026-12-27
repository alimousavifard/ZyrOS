# ADR-105: Runtime split, service migration, resource quotas, stability (PERF-10+11)

Status: PERF-10+11 candidate pending exact-commit CI
(34 profiles, version stays `0.2.0`). PERF-08+09 is
accepted: merged to `main` as `3ff2c5f`. This package
is based on `3ff2c5f` and bundles that acceptance
record (decisions index, STATUS, CHANGELOG).

## Context

The PERF-04/05 I/O-deadline and phase trackers lived
inside `unified.rs` (3,407 lines), mixing dispatcher
state with runtime accounting. Every supervised
service was still a hand-laid blob image, even though
AD-07 proved an independent Rust userspace program
(hello). Resource bounds were global only: the
per-process frame quota (24) and the IPC channel
queue depth (4), so one small service could claim as
much as the largest. Stability evidence was
boot-length only; there was no spawn/reap cycle proof
and no long-run harness.

## Decision: PERF-10 runtime split and service migration

- **Trackers split out**: `IoClass`/`IoTracker` and
  `Phase`/`PhaseTracker` move verbatim from
  `unified.rs` to `src/trackers.rs`, declared with
  `#[path]` and re-exported from `unified.rs`. Guest
  call sites and the standalone MODEL host tests
  (including the timer-lifecycle inclusion of
  `unified.rs`) are unchanged; no `ci.yml` change.
- **oksvc migrated to Rust userspace**:
  `userspace/oksvc` is a new workspace member built by
  the kernel build script beside hello and embedded
  as image 8. Image id, supervisor table entry,
  grants, restart policy (`always`, one restart,
  2-tick backoff) and the heartbeat wire format
  (`[0xb0, pid, 0, ...]` on console-in, then exit 0)
  are unchanged; init's spawn/recv/wait script is
  untouched. The hand-laid blob program for image 8
  is no longer spawned. A failed heartbeat send exits
  95, so the wait status names the obligation.
- **Deferred, honestly**: console, netsvc, faultsvc,
  oncesvc and killsvc remain blob images. Netsvc is
  the large one (full stack in ring 3); migrating it
  is its own package, not a rider here.

## Decision: PERF-11 resource quotas

- **Per-service frame quota** (`ServiceDef::frame_quota`):
  faultsvc/oncesvc/netsvc/killsvc 10 (their exact blob
  claim), oksvc 16 (Rust ELF claim, bounded). The
  guest checks the exact claim through
  `Supervisor::check_frame_quota` before claiming any
  frame; refusal is `[RT-SVC-REJECT] class=quota`,
  `-ENOMEM`, zero frames claimed, init survives.
- **Per-service IPC quota** (`ServiceDef::ipc_quota`):
  the most messages a service may hold queued across
  all channels (oksvc 1, killsvc 2, netsvc 4,
  faultsvc/oncesvc 0 -- they hold no send grant).
  `IpcTable::send_with_quota` refuses beyond-quota
  sends `-EAGAIN`, counted as quota rejects distinct
  from a full channel queue. Unsupervised processes
  keep the channel depth as their bound; kernel and
  console-write sends are unchanged.
- Host tests pin both quotas at and over the bound,
  cross-sender isolation, and quota recovery after a
  drain.

## Decision: PERF-11 stability

- **Bounded proof in CI**: host test
  `perf11_stability_1000_spawn_reap_cycles` runs 1000
  sequential spawn/terminate/reap cycles and asserts
  exact accounting with no zombie or slot leak.
- **Long-run harness**: `scripts/stability-long-run.sh`
  boots the production ISO repeatedly, drives a clean
  operator shutdown each boot, and fails on the first
  boot that does not shut down cleanly. Default budget
  is 3600 s (the 1-hour profile);
  `ZYROS_STABILITY_SECONDS` shortens it for a proof
  run. It is not part of CI and a full 1-hour run is
  not claimed here.

## Consequences

No ABI change, no `ci.yml` change, 34 profiles,
version stays `0.2.0`. Exact-commit CI is the
acceptance gate. The oksvc ELF is larger than the
blob it replaces; its frame claim is quota-bounded
at 16 and measured by the existing `[RT-PERF]`
spawn accounting. Dispatcher context
8,888 -> 8,896 B (IPC quota-reject counter).
