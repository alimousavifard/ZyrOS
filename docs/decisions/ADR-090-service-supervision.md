# ADR-090 — Service supervision in normal boot (NV-05)

Status: accepted. PR #28; exact-commit CI Run #446
passed (4m25s, all 34 profiles), Governance check #21
green; squash-merged as `72033aa`. WBS `ZYR.02.03` and `ZYR.03.03`. Version stays
0.0.80. Default ELF (local release build): 588,488 B, sha256
`6e83290a5ce1002486e14262bbb46ba1ac9170e7ec506d0816a34031708bd620`.

## Context

NV-04 acceptance is bundled with this package: PR #27,
exact-commit CI green, squash-merged to `main` as
`8107443`. The static ELF64 loader (PT_LOAD only, W^X,
classed malformed rejection) is the accepted workload
path alongside embedded-blob services.

Node v0 next needs service supervision: init becomes the
supervisor over a static service table, a faulting service
is restarted within bounded ticks up to a restart budget,
and exceeding the budget marks the service failed while
the node stays up. Per the approved design decision, this
replaces the GATE-era stop condition with supervision in
design terms, and the tick-cap watchdog is fail-closed:
exceeding the cap records `terminal=watchdog`, which the
checker treats as failure for the demo script.

## Decision

1. **Bounded supervised phase, honestly labelled.** Normal
   boot does not yet run non-terminating: NV-05 proves
   supervision inside a bounded, scripted supervised phase
   of the existing boot, after the ELF workload and before
   the console shutdown, and the controlled stop is
   retained. The full non-terminating boot lands with
   NV-06, when CI drives the scripted `shutdown` command;
   until then the 1024-tick cap remains the watchdog and
   records `terminal=watchdog` (a checker failure) if the
   phase does not finish inside it. No claim of a
   long-running node is made here.
2. **Static service table.** `SERVICE_TABLE` in
   `src/process.rs` (existing standalone `MODEL=` CI step
   reused; no `ci.yml` change) carries name, image, spawn
   grants, restart policy (`never`/`on-failure`/`always`),
   max restarts, backoff in ticks, and health mode, in
   start order. First starts must follow table order.
   `faultsvc` (svc 1, fault image 2, on-failure, max 2,
   backoff 4, exit-watch health) is the fault-injection
   demo; `oksvc` (svc 2, heartbeat image 8, always, max 1,
   backoff 2, heartbeat IPC + exit watch) succeeds and
   restarts once; `oncesvc` (svc 3, exit-7 image 1, never,
   max 0) proves the `never` policy.
3. **Init is the supervisor; the model enforces.** ABI
   v0.4 appends `svc_status` (9) and gives `spawn` an
   optional third argument, `rdx` = service id (0 =
   unsupervised, the NV-02..NV-04 behaviour). Init drives
   the loop — spawn, wait (exit watch), `sleep(backoff)`,
   restart — while the pure `Supervisor` model decides
   legality before any frame is claimed: table image/grants
   must match exactly, start order, policy, restart budget
   and backoff (restart start tick at/after the ready
   tick) are all enforced. Refused starts claim no frames,
   emit `[RT-SVC-REJECT]` with a class
   (`budget-exhausted` -> `-EAGAIN`, `policy-never` ->
   `-EPERM`, `backoff`/`busy`/`start-order` -> `-EAGAIN`,
   table mismatch -> `-EINVAL`), and init survives.
4. **Failure semantics.** A failure is a kill or a
   non-zero exit status. `on-failure` restarts only
   failures, `always` restarts any termination, `never`
   restarts none. Exhausting the budget on failure marks
   the service `failed` (`[RT-SVC-FAILED] ...
   class=budget-exhausted node=up`); exhausting it on a
   clean exit, or `never`, marks it `stopped`. The node
   stays up: after `faultsvc` is marked failed, `oksvc`,
   `oncesvc`, the status queries and the console shutdown
   all still run, and the checker pins that order.
5. **Health and status.** `oksvc` sends one 8-byte
   heartbeat message (`[0xb0, pid]`) on channel 1 per run
   before exiting 0; init receives it and the kernel
   records `[RT-SVC-HEARTBEAT]` with the exact count.
   `svc_status(id)` is the `status` data source: init-only,
   returning a packed word (state, restarts, starts,
   heartbeats, last status) and emitting `[RT-SVC-STATUS]`;
   init verifies the exact packed word for all three
   services. The operator `status` command itself is
   NV-06.
6. **Records and totals are exact.** `[RT-SVC-START]`
   (6, with restart count, policy, budget, backoff, health
   and start tick), `[RT-SVC-EXIT]` (6, class, action,
   restarts, ready tick), `[RT-SVC-HEARTBEAT]` (2),
   `[RT-SVC-FAILED]` (1), `[RT-SVC-REJECT]` (2),
   `[RT-SVC-STATUS]` (3); the checker replays the exact
   sequences and asserts each restart lands at/after its
   backoff ready tick and within 64 ticks of it (a bound,
   not a timing claim). Children 26, spawn_ok/wait_ok/
   reaps 26, child_exits 22, child_kills 4, exits 31,
   init syscalls 84, total syscalls 315,
   `resumes + wait_blocks + ipc_blocks = 287` (split not
   pinned), sleeps/wakes 12, sleep_requested 122
   (workers 80 + init 32 + backoffs 4+4+2), ipc_send_ok
   80, ipc_recv_ok 93, svc_starts 6, svc_restarts 3,
   svc_failed 1, svc_stopped 2, svc_heartbeats 2,
   svc_rejects 2, svc_status_queries 3, 320 `[RT-`
   records. Every checker and fixture pinning a changed
   count was updated (runtime checker, APIC publication
   checker, `test-qemu.sh`, both Python fixtures — the
   NV-03 stale-pin lesson). Profile count stays 34; no
   `ci.yml` change.

## Consequences

Init now supervises services end to end: a faulting
service is restarted within bounded ticks up to its
budget and then marked failed without stopping the node,
a succeeding service restarts under `always`, and
`never` is enforced, all with exact records and a status
data source. Still missing for Node v0: operator commands
and clean shutdown/reboot (NV-06, which also makes the
boot genuinely non-terminating with CI-scripted
shutdown), minimal persistent storage (NV-07), and the
demo gate (NV-08). ZyrOS remains experimental and is not
a usable server OS.
