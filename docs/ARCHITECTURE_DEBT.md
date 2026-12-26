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
| AD-02b | Share legacy split ring geometry, descriptor publication and ordering | Layout at 256, index wrap, unchanged fences and bounds |
| AD-02c | Move block transport behind a device boundary | Write, flush, remount and counted completion |
| AD-02d | Move frame transport out of process handling | RX repost, TX completion, independent denial counters |
| AD-02e / AD-04c | Bind retained DMA allocations to device lifetime | Storage 5 frames, optional NIC 16, no release on service exit |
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

`ZYROS_SCENARIO` is a build input. Changing it reruns the selector. Isolated
profiles retain their own selection. The four normal-path options are
`serial` (default), `demo`, `shutdown` and `reboot`. Only the demo checks the
gateway before user dispatch. All modes keep device validation and the
1,024-tick watchdog. With no serial commands the default can time out.
See [build and test commands](DEVELOPMENT.md#kernel-and-qemu).

Local QEMU 7.2 validation exercised the serial ISO with 41 real input bytes
and zero injected bytes, shutdown with an offline NIC, and reboot without a
NIC. The strict demo replay passed on two successive boots of a fresh disk
for each NIC configuration (116 retained frames present, 100 absent).
The serial test also rejected the demo ISO. Full acceptance is tied to CI
for the exact head, including the isolated profiles and QMP tests.

Remaining bounds include a single BSP, one outstanding init store request,
bounded synchronous bootstrap I/O and polling. DMA reclamation would require
device quiescence. The legacy block queue accepts at most 256 descriptors.
A local QEMU 10 configuration advertised 1,024 even on the baseline and
failed device initialization. This work preserves the existing rejection.
