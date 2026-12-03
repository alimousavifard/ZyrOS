# ZyrOS Development Status

**Current development line:** 0.0.32 (controlled CR3 rollback probe; not a stable operating-system release)
**Canonical status sources:** [README](../README.md), [Architecture](ARCHITECTURE.md), [Roadmap](ROADMAP.md), and [GitHub Actions](https://github.com/alimousavifard/ZyrOS/actions).

## Platform and boot

- Kernel: freestanding Rust `no_std` / `no_main`.
- Current test target: x86-64 in QEMU.
- Current boot adapter: Limine.
- The kernel is experimental. It is not a desktop, mobile, or general-purpose operating system.

## Implemented foundations in the source tree

- Validated boot memory-map normalization and a ZyrOS-owned boot information snapshot.
- CPU exception IDT and serial diagnostics.
- Bounded physical-frame allocation with explicit ownership, release, and reuse.
- Read-only inspection of active x86-64 page tables and a bounded inventory of active table frames.
- Construction, independent walking, unmapping, and reclamation of detached page-table hierarchies.
- Address-space lifecycle records and exclusive leases, including two independent detached roots.
- Read-only activation preflight and a linker-defined audit of kernel-image mappings.
- Physical reservation records for kernel image pages, bootstrap stack, boot snapshot storage, active page-table frames, IDT/GDT descriptor tables, optional real active TSS, and allocator metadata.
- Reservation-aware physical-frame allocation that excludes the union of reserved ranges and rounds partial-page claims outward.
- Audited admission of unreserved Limine `BootloaderReclaimable` ranges into the PMM, with explicit frame-origin accounting.
- Explicit non-zeroing allocation contract: consumers initialize frames before use; detached page-table construction clears its supplied table frames.

## Important boundaries

- Candidate page-table roots remain detached during normal boots.
- A dedicated `qemu-cr3-rollback-test` build temporarily loads the candidate root, triggers a controlled exception, and verifies restoration of the old CR3.
- The normal kernel build does not switch address spaces or invalidate TLB entries. The test-only probe does not establish production activation or process isolation.
- The activation preflight is validation only; it is not an activation mechanism and does not establish process isolation.
- Reservation lifetime metadata remains descriptive; 0.0.29 does not delete reservation records. It exposes only unreserved BootloaderReclaimable pages after a complete readiness audit.
- Active page-table frames and current IDT/GDT pages remain reserved. A real active TSS is also reserved when present. Limine base revision 5+ explicitly enters with TR base=0 and limit=0 and no TSS present; the protocol's no-TSS guarantee is used directly after verifying the bootloader's base-revision acknowledgement; no GDT slot is interpreted as a real TSS. The kernel currently uses IST=0, keeps RFLAGS.IF clear, and has no CPL3 transition. Any future IST or privilege transition must install a ZyrOS-owned GDT/TSS first. Active LDT state causes reclaim readiness to fail closed.
- `ExecutableAndModules`, ACPI, NVS, reserved, bad-memory, framebuffer, and unknown regions remain unavailable to PMM.
- 0.0.27 passed its exact-commit CI gate on `e30a456` (GitHub Actions #36).
- 0.0.28 passed GitHub Actions, as confirmed by the project maintainer.
- The 0.0.31 activation-readiness commit `4e7c13c` passed GitHub Actions, as confirmed by the project maintainer.
- 0.0.29's latest QEMU diagnostics show `TR=0x38` and a busy TSS descriptor with base=0 and effective limit=0. This matches the official Limine base-revision-5+ entry contract: no TSS is present. The candidate now verifies the acknowledged Limine base revision, uses the protocol-defined no-TSS state without dereferencing a GDT TSS slot, retains the active GDT reservation, and preserves strict decoding for future real-TSS boot paths. The project maintainer confirmed the corrected 0.0.29 commit passed GitHub Actions (Build and QEMU boot test).

## Not implemented

A general-purpose heap, scheduler, task/process and thread execution, system calls, filesystem, networking stack, graphics system, broad device-driver set, application runtime, and AI agent runtime are not implemented. The long-term AI coordination direction is outside the kernel and must not be required for boot.

## How to verify current status

1. Read the [current roadmap](ROADMAP.md).
2. Inspect the [latest GitHub Actions runs](https://github.com/alimousavifard/ZyrOS/actions).
3. Confirm that the relevant QEMU checks passed on the exact commit being evaluated.
4. Review the [architecture notes](ARCHITECTURE.md) before describing implementation boundaries.


## 0.0.30 — complete detached kernel address space (accepted)

- The detached root now includes every 4 KiB page in the linker-defined kernel
  image and every page touched by the current IDT/GDT, optional real TSS, boot
  snapshot storage, allocator object, allocator metadata workspace, and every
  active page-table frame not already covered by an allocatable HHDM region.
- Every `Usable` and `BootloaderReclaimable` HHDM range is populated into the
  candidate. Aligned spans use 2 MiB leaves; edge pages and spans containing an
  existing critical mapping use 4 KiB leaves. Firmware, ACPI, framebuffer,
  device, reserved, and unknown ranges remain excluded unless separately
  inventoried as a runtime dependency.
- The candidate HHDM is audited page-by-page against the active root for physical
  identity, supervisor-only access, writable data access, and NX. Every page-table
  workspace frame (including unused reserve frames) must be reachable through
  the candidate HHDM.
- The candidate remains detached. CR3, active page tables, TLB state, interrupt
  state, and privilege level are unchanged.
- The project maintainer confirmed successful Build and QEMU boot-test CI on
  the exact pushed 0.0.30 commit.

## 0.0.31 candidate — address-space activation readiness

- The rehearsal rechecks CR0/CR3/CR4/EFER and proves the captured paging state is
  unchanged. It also compares IDTR/GDTR, CS/SS, TR/LDTR, and the current stack.
- The current RSP and complete 64 KiB bootstrap stack are checked against the
  candidate. The stack must retain at least 2 KiB of downward-growing headroom.
- All 32 architectural exception gates are audited for presence, ring-0
  interrupt-gate attributes, current CS selector, reserved bits, and IST=0.
  Each handler target must be supervisor RX in the candidate.
- The active ring-0 64-bit code descriptor is checked in the current GDT.
  Limine base revision 5+ no-TSS entry state and inactive LDTR remain mandatory.
- The candidate root and old root are both checked through candidate HHDM.
  Allocator, snapshot, descriptor-table, stack, and page-table dependencies
  remain mapped.
- The report records a proposed CR3 value. With PCID enabled it retains the
  current PCID and clears bit 63 so a future CR3 reload flushes non-global
  translations for that PCID. If PGE is enabled, it selects INVPCID type 2
  when PCID and INVPCID are available; otherwise it records a CR4.PGE-toggle
  strategy. Neither strategy is executed here.
- QEMU must report NO-GO with exactly one blocker:
  `RollbackMechanismNotImplemented`. This is intentional; no tested post-switch
  rollback mechanism or CR3 switch stub exists yet.
- CR3, active page tables, TLB state, interrupt state, and privilege level
  remain unchanged throughout the rehearsal.
- [x] Pass Rust build, ELF inspection, normal QEMU boot, and controlled-exception
  QEMU tests on the exact pushed 0.0.31 commit `4e7c13c` (confirmed by the maintainer).


## 0.0.32 candidate — controlled CR3 rollback probe

- A one-shot atomic rollback guard stores the currently active CR3 before a
  transition attempt. It moves through idle, arming, armed, rollback-in-progress,
  restored, or failed states and refuses to arm twice.
- The common architectural exception dispatcher checks the guard before serial
  diagnostics. If armed, it restores the saved CR3, clears the CR3 no-flush bit
  so non-global translations are invalidated, then applies the global flush
  strategy: INVPCID type 2 when PCID and INVPCID are available, otherwise a
  CR4.PGE toggle.
- The rollback result records the CR3 active immediately before rollback,
  compares the observed CR3 with the exact saved root and PCID/cache-control
  bits, and reports whether the candidate was genuinely active.
- The `qemu-cr3-rollback-test` feature loads the detached candidate CR3 and
  deliberately raises #UD. The existing IDT/exception path must restore the
  old root before it reports and halts.
- Ordinary boot remains read-only and continues to report NO-GO with the single
  `RollbackMechanismNotVerified` blocker. The dedicated test must pass on the
  exact pushed commit before this evidence can be accepted.
- [ ] Pass normal build, ELF inspection, normal QEMU boot, controlled exception,
  and post-switch CR3 rollback QEMU tests on the exact pushed 0.0.32 commit.

This is a controlled single-BSP rollback probe, not production activation. It
does not prove recovery from double/triple faults, missing exception stacks,
SMP/TLB shootdown, enabled external interrupts, IST/TSS paths, CPL3 transitions,
or arbitrary process address spaces.
