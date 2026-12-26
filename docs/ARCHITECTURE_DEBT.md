# Kernel architecture debt and migration

Baseline 349136f (NW-02, package 0.1.0). The table records the original plan.
Acceptance requires CI on the exact candidate. Keep the two Cargo workspaces
independent, the existing syscall numbers, all 34 profiles, and the strict
two-boot Node v0 replay. The IDs below track cross-cutting work alongside the
product WBS. They do not designate releases.

## Why these changes belong together

At the baseline, the boot orchestrator owns the runtime, device queues and user
programs. A frame pipe change also changed scheduler totals and APIC replay.
Normal shutdown requires a particular note, fixed command counts, zero serial
input and a shutdown request. A valid reboot therefore fails two checks
before the reset mechanism. With a NIC, gateway reachability is checked before
first dispatch. Device integrity, reachability and demo success need separate
verdicts. The following refinements to ADRs 086–095 are proposed.

## Bottom-up delivery and checks

| ID | Owner and change | Regression evidence required |
|---|---|---|
| AD-02a | x86 port primitives and PCI discovery leave boot | Same BAR and bus-master checks, absent and modern-only classification |
| AD-02b | Share legacy split ring geometry, descriptor publication and ordering | Layout through 1,024, index wrap, unchanged fences and bounds |
| AD-02c | Move block transport behind a device boundary | Write, flush, remount and counted completion |
| AD-02d | Move frame transport out of process handling | RX repost, TX completion, independent denial counters |
| AD-02e / AD-04c | Bind retained DMA allocations to device lifetime | Storage 5 or 9 frames, optional NIC 16, 20 or 24, no release on service exit |
| AD-03d | Consolidate user spans and copies | Preserve per-operation caps, page validation and direction |
| AD-03e | Share freestanding ABI constants with assembly | Pin v0.8 numbers and errno values in independent host tests |
| AD-03a / AD-04a | Give runtime control after boot handoff, scope BSP state | Exception and timer entry, isolated and unified profiles, no new SMP assumption |
| AD-03b | Coordinate child termination across spawn, IPC, supervisor and scheduler | Exit, fault, operator kill, parent wake and reap exactly once |
| AD-03c | Centralize syscall completion | Exactly one return, block or terminal transition per call |
| AD-04b | Separate block submission from bounded completion | Slow I/O allows other dispatches, no commit before successful flush |
| AD-01a | Represent shutdown and reboot as distinct valid clean outcomes | Reject missing, conflicting and duplicate requests, exercise both actions |
| AD-01b | Separate structural accounting from scripted expectations | Reject corrupted queue, frame and tick evidence regardless of scenario |
| AD-01c | Choose one console source per session | Interactive input never interleaves with injected bytes, preserve note whitespace contract |
| AD-01d | Keep gateway probe in explicit diagnostics | Boot offline with NIC, preserve strict slirp proof in CI, fail closed on invalid DMA |
| AD-04d / AD-04e | Centralize feature selection and separate replay responsibilities | Preserve exact scenario assertions and independent mutations, build every profile |

## Operating rules

Keep the bounded single-BSP model until a separate SMP proof exists. Polling
may remain bounded while interrupt routing is deferred. Do not free retained
DMA while a device can access it. Keep service restart separate from device
reset. Preserve the existing strict demo input and evidence under an explicit
test selection. Network protocol service work belongs to NW-03. Do not claim
general hardware support, sustained operation or SMP from QEMU tests.

Run the host models with the same standalone rustc invocations as CI, then
the Python suite, release builds, two-boot replay, absent-NIC control and
power-action checks. Record gaps and actual results separately from the plan.


## Implementation and evidence

| Layer | Implementation | Observable contract |
|---|---|---|
| AD-02 | `src/arch/x86_64/port_io.rs`, `src/drivers/pci.rs`, `src/drivers/virtio/` | Shared ring layout and ordered descriptor publication. Device claims are retained until reset, independently of service lifetime. |
| AD-03 | `crates/zyros-abi`, `src/execution/` | Boot hands off to execution. Guest programs, user spans, syscall dispatch, console and demo checks have separate modules. One child termination path covers exit, kill and fault. |
| AD-04 | `build.rs`, `src/unified.rs`, `src/execution/unified_guest/{mod,io}.rs` | Select profiles once. Scope mutable BSP access before context switches. A pending write parks init while other runnable entities can dispatch. Publish the record after flush. |
| AD-01 | `src/runtime.rs`, `src/execution/unified_guest/{console,demo}.rs`, `scripts/check_apic_publication.py` | Structural accounting is independent of demo totals. A clean stop requires exactly one power action. APIC checks accounting, the runtime replay owns the strict command trace. |
| AD-05+06 | `build.rs`, `src/runtime.rs`, `src/unified.rs`, `src/execution/unified_guest/mod.rs`, `scripts/check_runtime_gate.py` | Scenario classes (ADR-098): operational serial/diagnostic boots run no kernel test workers, no tick/dispatch cap and a progress watchdog; validation demo keeps the bounded exact-counter script. Operational Buddy delta drops the 16 worker-stack frames. |
| AD-07 | `userspace/`, `build.rs`, `src/process.rs`, `src/execution/unified_guest/mod.rs`, `scripts/build-userspace.sh` | Independent Rust userspace workspace (ADR-099): hello image 11 built by the kernel build, multi-page ELF placement, per-process quota (`-ENOMEM`, image 12), proportional frame allocation. Init/services remain blobs and migrate one crate at a time under the same totals. |

`ZYROS_SCENARIO` is a build input. Changing it reruns the selector. Isolated
profiles retain their own selection. The four normal-path options are
`serial` (default), `demo`, `shutdown` and `reboot`. Only the demo checks the
gateway before user dispatch. All modes keep device validation. Since
AD-05+06 (ADR-098) only the demo keeps the 1,024-tick watchdog and the
four kernel test workers; serial/shutdown/reboot are operational
(no test workers, no tick/dispatch cap, progress-based watchdog), so
the default boot idles indefinitely and answers a late command.
See [build and test commands](DEVELOPMENT.md#kernel-and-qemu).

## Queue sizes and retained frames

The baseline failed at disk initialization when QEMU 10 exposed a
1,024-entry legacy queue. AD-02 now reads each queue size before allocating
DMA. Each power of two from 8 to 256 takes four frames. Sizes 512 and 1,024
take eight. Other sizes fail before queue publication. The disk adds one
bounce frame and a present NIC adds eight packet-buffer frames. RX and TX
can have different sizes. The replay calculates the required space from
descriptor and ring offsets independently of kernel-reported frame counts.
Invalid sectors and mismatched write buffers are rejected before submission.

The following local configurations passed strict Node v0 replay on two
successive boots per fresh disk. Totals include 95 other retained frames.

| Emulator | Entries per queue | Disk DMA | NIC DMA | Total without NIC | Total with NIC |
|---|---:|---:|---:|---:|---:|
| QEMU 7.2.22 | 256 | 5 | 16 | 100 | 116 |
| QEMU 10.0.13 | 1,024 | 9 | 24 | 104 | 128 |

Those totals are the validation (demo) geometry. Operational
serial/diagnostic boots retain 16 fewer frames (no worker stacks):
84 / 100 at baseline queue sizes, recomputed by the operational
checker from arena + table + init + DMA frames.

The serial test sent 41 bytes and observed zero injected bytes on both
versions. It also rejected the demo ISO as a negative control. The reboot
test requests a 1,024-entry disk queue explicitly so a small-queue default
cannot hide a regression. The offline shutdown control uses a disconnected
NIC. Full acceptance is tied to CI for the exact head, including the isolated
profiles and QMP tests.

Remaining bounds include a single BSP, one outstanding init store request,
bounded synchronous bootstrap I/O and polling. DMA reclamation would require
device quiescence. These tests cover the QEMU legacy I/O interface.

## Failed disk operations

The dispatcher reports the phase and sequence of a failed operation. A
failed note write reports `store-write-failed`. If the write completed
but its flush failed, `store-flush-uncertain` means a later mount might
see the record. The retained failure path neither advances in-memory
last-good state nor acknowledges the note. On remount the existing journal
chooses the highest complete CRC-valid record. A failed final power-stop
flush reports `store-stop-flush-failed` and prevents a clean stop.

The [fault test](../scripts/test_storage_failures.py) uses QEMU blkdebug
with disposable disks. It injects an error on the note sector and another
on the flush following that write, in separate boots. Each must produce
the specific failure and no successful write or clean terminal record.
The final power-stop failure is outside these two injection cases.

## Masked expiry validation

The isolated WP06-11 probe previously reported all rejected measurements
as teardown failures. It now distinguishes rejected expiry evidence and
reports the PM bracket widths when assessment fails after restoration.
The confirmation read has its own bracket. The full gap after the first
zero is still checked, including the time spent returning from the wait.
An intervening backwards PM step fails the probe.

A local QEMU 10 run showed a 583-tick confirmation bracket with a 176-tick
limit. Even with the fresh bracket, host scheduling can interrupt a poll.
CI selects `QEMU_EXPIRY_CLOCK=icount` only for `qemu-lapic-expiry`. The two
emulated timers advance with executed instructions. This measures their
relative consistency in virtual time. It provides no wall-clock latency
guarantee. The 5% bracket bound, 15% interval bound, baseline restoration,
single observation and independent replay in ADR-070 remain mandatory.
No automatic retry is used. Local runs default to QEMU's normal clock.
