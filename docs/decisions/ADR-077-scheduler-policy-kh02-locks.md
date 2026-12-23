# ADR-077 — Scheduler policy and KH-02 lock discipline

Status: KS-01b accepted in exact-commit CI run 51415155561 (#389)
on 2026-12-23 (PR #12, head `d4910e383609b3a42cf0efd28a0dd4f129ef2948`,
4m20s total, job 4m17s, all 28 smoke profiles; squash-merged to
`main` as `87be57d27cd846851cafcd7b8e8531080eb0510a`). WBS `ZYR.02.02` (CPU execution and concurrency) and
`ZYR.03.04` (runtime memory service): this package adds the policy
variables KS-01a deferred — run queue, quantum above one tick,
yield, blocked/sleep, idle, and KH-02 lock discipline.

## Scope

KS-01a (preemptive kernel-thread scheduling mechanism, ADR-076,
isolated 27th `kernel-sched` profile) was accepted in exact-commit
CI run `51408585145` (#387), which succeeded on 2026-12-23 in 3m51s
total (job 3m47s) with all 27 smoke profiles, for PR #11 head
`7d686270f07557a23ff0c6c52a42a72ee8e312c4`. It was squash-merged to
`main` as `10dafd272029b1e8a6be0ed9fcbcbf72ae9460a7`. That proved
tick-driven preemption and exact resume with fixed rotation and a
one-tick quantum; policy, blocked states and KH-02 were deferred
to this package.

KS-01b is a separate single-BSP q35 `kernel-sched-policy` image
(28th smoke profile, feature `qemu-kernel-sched-policy-test`)
repeating the WP06-10 calibration and WP06-12 read-only audit
in-boot, with `[SCHEDPOL-` records distinct from the KS-01a
`[SCHED-` prefix so contamination is checked both ways. The KS-01a
engine and profile are unchanged and remain as frozen evidence;
the policy engine is a separate module (`src/schedpol.rs`),
mirroring how the periodic and scheduler transaction probes are
separate. Production boot is unchanged: interrupts stay disabled
there, and no IOAPIC routing, `GlobalAlloc` or CR3 change is
introduced.

## Policy decision

The run queue is a bounded FIFO ring buffer (capacity 8 worker
ids) inside the scheduler table: no allocation and no links
through TCBs, so queue and TCB states cross-check each other.
Invariants are validated before every switch: queue length equals
the Ready worker count, no duplicates, the boot context is never
queued, and enqueue happens exactly on transitions into Ready
(create of a script worker, quantum-expiry preemption and yield
to the tail, wake to the tail). Capacity workers hold heap TCBs
without stacks, are created `New`, are never queued, and are
reaped never-run (KS-01a deviation inherited).

Quantum is 4 ticks, counted per worker and reset on dispatch, so
leftover quantum is never banked across a yield or sleep. Every
claimed tick is classified exactly once — preempt, quantum, solo,
idle or stop — and the checker recomputes
`ticks = (preemptions - deferred_preemptions) + quantum_ticks +
solo_ticks + idle_ticks + stop_ticks`. A quantum-one regression
produces no quantum ticks and cannot pass. Need-resched is set per
tick and cleared when a switch acts on it.

The boot context is the idle context; there is no separate idle
thread. When nothing is runnable and sleepers are blocked, boot
waits with the architected `sti; hlt` pair: an interrupt arriving
between them is not lost (STI shadow delivers out of the `hlt`),
and the idle loop re-checks the queue after every wake, so a
spurious wake is a counted no-op, never a dispatch. Idle ticks,
idle-wait entries and idle dispatches (switch from the boot IRQ
frame to the queue head) are recorded separately from boot
dispatches.

Sleep is a `Blocked` state with an absolute wake tick read from
the tick cell under IF=0. Wake is level-triggered
(`wake_tick <= tick_cell`, re-evaluated every tick, worker-id
order for equal deadlines), so a deadline that passes during a
host stall wakes on the next delivered tick; the state check
makes wake exactly-once and spurious wake impossible by
construction. Observed sleep duration is lower-bounded only:
coalescing can lengthen a sleep, never shorten it, and the
recorded minimum slack is required non-negative. The script's
final staggered sleep necessarily leaves every other worker
exited or blocked, which forces the all-asleep idle window
rather than hoping for it.

Switch accounting is exact by cause:
`switches = preemptions + yields + sleep_switches + exits +
boot_dispatches + idle_dispatches`, and each worker's run count
is its preemptions plus yields plus sleeps plus one.

## KH-02 lock decision

The heap is guarded by an IRQ-save critical section: acquire
saves IF, clears IF and increments a depth counter; release
decrements depth, restores the exact saved IF, then runs a
deferred-preemption check if need-resched is pending and the
quantum has expired (counted inside preemptions, and separately
as a subset). This is honestly single-BSP IF discipline plus
depth assertion, not a contended SMP spinlock; no atomic
read-modify-write is needed or claimed. Rules are asserted, with
violation a classed retained halt: allocation or free in IRQ
context is forbidden (`in_irq` flag set in dispatch, asserted at
lock and heap entry), the lock is never held across a switch
(depth asserted at schedule, yield, sleep and exit; with IF clear
inside the lock a tick cannot deliver there, so preemption inside
a critical section is impossible by construction), depth never
goes negative, and unlock restores the exact saved IF (worker
unlock restores IF=1, boot teardown restores IF=0). Because the
handler acts at the expiry tick itself and IF is clear inside the
lock, the deferred check normally finds nothing to do in the
guest; its count is recorded (zero in local boots) and the path
is proven in the host model. `GlobalAlloc` remains deferred to
the process stage: `alloc` invites allocation from contexts not
yet disciplined, and `alloc_error_handler` semantics deserve
their own decision. TCB allocation and free under the lock happen
at setup and teardown; worker heap use while the timer is armed
is the new proof, and create/reap under lock while armed is not
claimed.

## Script and bounds

Four workers run phases in order: exactly 6,000,000 work units
with 16 locked heap blocks per worker (a distinct size class per
worker, pattern-verified, up to eight live across preemptions)
interleaved at checkpoints and at least 4 preemptions each at
quantum 4; exactly 8 yields each; two staggered sleeps each
(4/8/12/16 ticks by worker) with the remaining heap frees between
them; then exit with result `(id << 32) | work_units`. Misuse
before arming (sleep of zero ticks, yield and exit with no
Running worker, unlock without lock) is rejected without state
change. Acceptance is count-based: the 512-tick cap stops the
timer in the handler and aborts classed, PM elapsed bounds are
the loose stall-tolerant KS-01a bounds, heap accounting returns
to zero (72 allocations, 72 frees), Buddy free frames return to
the zone baseline, and APIC registers return to the audited
baseline except the one named KS-01a closure IRR bit
(`closure_latched` in {0, 1}). Failure classes distinguish
`queue`, `quantum`, `yield`, `sleep`, `wake`, `idle`, `lock` and
`irq-alloc` from the KS-01a set; any ambiguity retains ownership
with a classed `[SCHEDPOL-FAIL]` record and no drain, re-EOI or
retry. Resources come from the inherited profile-only BSS Buddy
zone and 8-frame heap arena; the arena holds the TCBs plus the
live worker blocks with the same exact accounting.

## Evidence

Host: the policy state machine, queue invariants, quantum,
yield, sleep/wake, idle, lock model and tick-ownership model in
`src/schedpol.rs` (16 tests) and the probe accounting tests in
the timer-lifecycle host model pass with `-D warnings`. The
replay checker `scripts/check_kernel_sched_policy.py` recomputes
calibration, load, prediction and every identity from the serial
log and rejects `[SCHEDPOL-` records in any other profile and
`[SCHED-` records in the policy profile; the APIC publication
checker accounts the calibration rows and the same contamination
rules. Local QEMU (8.2.2, q35, 1 BSP, 256M, `scripts/test-qemu.sh`
exactly as CI): 12/12 `kernel-sched-policy` boots passed with
149–161 ticks, 28–30 preemptions (7–8 per worker, minimum 4),
89–99 quantum ticks, 0 solo ticks, 32 idle ticks, 32 yields, 8
sleeps and 8 wakes, 144 lock acquisitions and releases, deferred
preemptions 0, sleep slack 0, watermark 776–856 bytes, headroom
15,528–15,608 bytes, and `closure_latched=0` throughout.
Controls: `kernel-sched` and `kernel-threads` each passed once.
These are local results only; acceptance requires exact-commit
CI with all 28 profiles.

## Proves / does not prove

Proves, in the isolated profile: FIFO run-queue policy with
quantum 4, yield/preempt/sleep/idle coexistence with exact
switch-cause and tick-classification accounting, exactly-once
level-triggered wake, idle entry and dispatch through `sti; hlt`,
and heap use under IRQ-save lock discipline while the timer is
armed with no IRQ allocation. Does not prove: priorities or
fairness beyond FIFO plus quantum, SMP locking, `GlobalAlloc`,
blocking IPC, process or user-mode scheduling, guard pages,
production-boot scheduling, or real-hardware timing.
