# ZyrOS Development Status

**Current development candidate:** 0.0.73 (generic detached page-table workspace candidate; PMM remains the normal-boot allocator; Buddy is not activated for normal boot; exact-commit CI pending; not a stable operating-system release)
**Last accepted milestone:** 0.0.72 (generic kernel frame provider; GitHub Actions #95 passed on commit `5ac8b3a` and produced the 0.0.72 ISO (1.43 MB) and boot diagnostics (23.4 KB), per maintainer-provided result)
**Canonical status sources:** [README](../README.md), [Architecture](ARCHITECTURE.md), [Roadmap](ROADMAP.md), and [GitHub Actions](https://github.com/alimousavifard/ZyrOS/actions).

## Platform and boot

- Kernel: freestanding Rust `no_std` / `no_main`.
- Current test target: x86-64 in QEMU.
- Current boot adapter: Limine.
- The kernel is experimental. It is not a desktop, mobile, or general-purpose operating system.

## Implemented foundations in the source tree

- Validated boot memory-map normalization and a ZyrOS-owned boot information snapshot.
- CPU exception IDT and serial diagnostics.
- Accepted 0.0.44: capability-gated local x86-64 TLB invalidation planning and execution; no remote shootdown.
- Accepted 0.0.45: read-only CPUID identity, architectural feature, and logical-processor topology discovery; Build and QEMU boot-test passed on commit `470b164` per the maintainer-provided CI result.
- Accepted 0.0.46: kernel-wide unique physical-frame allocator token identities and ELF PT_LOAD W+X rejection in CI; GitHub Actions #62 passed on commit `b8da991`.
- Accepted 0.0.47: non-cloneable `PhysicalMemoryDomain` claims guarded by a one-shot `PhysicalMemoryDomainOwner`; allocator and frame-token lifetimes retain the owner borrow. GitHub Actions #63 passed on `db3d6dd`; independently-created overlapping owners remain an unsafe contract violation.
- Accepted 0.0.48: assembly-initialized bootstrap-stack watermark, 256-byte bottom canary area, 2 KiB minimum headroom audit before reclaim and activation, plus version-derived CI artifact naming. GitHub Actions #64 passed on commit `7183275` (maintainer-provided result).
- Accepted 0.0.49: extract physical-frame allocation, memory-map descriptions, reservation registry, shared-frame registry, and virtual-memory mapping descriptions into a standalone `no_std` crate; preserve kernel-facing module paths; add host unit tests. GitHub Actions #65 passed on commit `63ad8f2` (maintainer-provided result). Address-space lifecycle and bootloader-reclaim admission remain kernel-side adapters.
- Accepted 0.0.50: add a fixed-capacity, allocation-free buddy allocator for one aligned power-of-two zone, with move-only allocation tokens, per-token return-capacity reservation, bitmap validation, splitting, coalescing, and host tests. GitHub Actions #66 passed on commit `7cbc801` (maintainer-provided result). The existing physical-frame allocator remains in the boot path.
- Accepted 0.0.51: compose multiple independently constructed buddy zones with one frame size, disjoint physical ranges, opaque caller-defined zone classes, global best-fit allocation, token-routed release, and per-zone/aggregate accounting.
- Accepted 0.0.52: add a platform-neutral memory-map zone planner that excludes frame zero and active reservations, validates frame-granular owner conflicts, and decomposes allocatable ranges into naturally aligned power-of-two buddy-zone plans. GitHub Actions #68 passed on commit `c362b64` (maintainer-provided result).
- Kernel-owned GDT created by copying the Limine table while preserving selector indices; an IST0 bootstrap IDT remains active during the handoff, then a kernel-owned 64-bit TSS is appended and loaded with LTR before the final IST1 IDT is installed.
- Dedicated 16 KiB Double Fault IST1 stack; vector 8 uses IST1, while a separate QEMU-only INT3 test exercises the stack-switch path. The active IDT/GDT/TSS/IST1 backing pages are audited supervisor RW/NX before the final IST1 IDT is installed.
- Bounded physical-frame allocation with explicit ownership, release, and reuse. Allocated/reused frames are not automatically cleared; the x86-64 direct-map window now exposes explicit volatile zero-fill for exclusive frame initialization.
- Read-only inspection of active x86-64 page tables and a bounded inventory of active table frames.
- Construction, independent walking, unmapping, and reclamation of detached page-table hierarchies.
- Address-space lifecycle records and exclusive leases, including two independent detached roots.
- Read-only activation preflight and a linker-defined audit of kernel-image mappings.
- Physical reservation records for kernel image pages, bootstrap stack, boot snapshot storage, active page-table frames, IDT/GDT descriptor tables, optional real active TSS, and allocator metadata.
- Reservation-aware physical-frame allocation that excludes the union of reserved ranges and rounds partial-page claims outward.
- Audited admission of unreserved Limine `BootloaderReclaimable` ranges into the PMM, with explicit frame-origin accounting.
- Explicit non-zeroing allocation contract: consumers initialize frames before use; detached page-table construction clears its supplied table frames.
- Accepted 0.0.35 adds verified 4 KiB leaf permission changes to detached page tables and exposes the operation through the registered-address-space adapter; it does not modify active roots or flush TLBs.
- Accepted 0.0.36 adds non-present software guard markers to detached 4 KiB leaves, explicit release/reclamation, separate guard accounting, and a retirement guard in the registered-address-space adapter. The maintainer reports successful Build and QEMU boot-test CI.
- Accepted 0.0.37 extends shared kernel-region transactions with optional leading/trailing guard pages, full guarded-interval overlap reservations, paired marker installation, two-root guard preflight, and fail-closed cleanup. The maintainer reports successful Build and QEMU boot-test CI; these remain detached page-table operations.
- Accepted 0.0.38 moves guard-reservation accounting into the portable address-space lifecycle record. Mapping and guard counts are independently synchronized with the x86-64 detached page table, and retirement/destruction reject outstanding guards. Guard operations use rollback if the native table and registry cannot be committed together; the maintainer confirms Build and QEMU boot-test CI passed.
- Accepted 0.0.39 adds an independently synchronized count of active intermediate page-table frames below each detached root. The x86-64 adapter verifies this count on attachment and before every registered operation, updates it after successful mapping/guard operations and table reclamation, and rejects retirement while branches remain. The root token remains in the caller-owned workspace; mapped data-frame tokens remain caller-owned and are not transferred to the registry. The maintainer confirms Build and QEMU boot-test CI passed.
- Accepted 0.0.40 adds a checked handoff from an empty detached page-table builder to `ReclaimedPageTableFrames`. The handoff verifies zero mappings, zero guards, only the empty root active, all workspace tokens present and issued by the supplied PMM, and enough bounded reuse capacity. The reclamation handle returns the root and all inactive workspace frame tokens explicitly; mapped data-frame tokens remain caller-owned.

## Important boundaries

- Candidate page-table roots remain detached during normal boots.
- Candidate 0.0.40 reclaims only a consumed detached workspace after an unsafe caller assertion that the root was never loaded into CR3 and no external reference remains. It does not reclaim mapped data frames or active Limine page tables.
- Accepted 0.0.39 branch accounting covers active intermediate table frames only; it does not take ownership of mapped data frames or the root token, and it does not perform active-root teardown.
- A dedicated `qemu-cr3-rollback-test` build temporarily loads the candidate root, triggers a controlled exception, and verifies restoration of the old CR3.
- The normal kernel build does not switch address spaces or invalidate TLB entries. The test-only probe does not establish production activation or process isolation.
- The activation preflight is validation only; it is not an activation mechanism and does not establish process isolation.
- Reservation lifetime metadata remains descriptive; 0.0.29 does not delete reservation records. It exposes only unreserved BootloaderReclaimable pages after a complete readiness audit.
- Active page-table frames, the kernel-owned IDT/GDT, the active TSS, the bootstrap stack, and the IST1 stack remain reserved. Limine base revision 5+ still defines the entry-time no-TSS state; ZyrOS copies the bootloader GDT, appends its own TSS descriptor, and loads it before installing the kernel IDT. The Double Fault gate uses IST1. RFLAGS.IF remains clear, external interrupts remain disabled, and there is no CPL3 transition. Active LDT state causes reclaim readiness to fail closed.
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
  interrupt-gate attributes, current CS selector, reserved bits, and IST policy:
  vector 8 uses IST1, all other architectural vectors use IST0 (except vector 3
  in the dedicated qemu-ist-test build). Each handler target must be supervisor
  RX in the candidate, and every page of the IST1 stack must be supervisor RW/NX.
- The active ring-0 64-bit code descriptor, copied GDT, loaded TSS descriptor,
  TSS backing range, and IST1 pointer are audited. Limine base revision 5+ is
  still required at entry; the current runtime TSS is kernel-owned. LDTR remains
  inactive.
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


## 0.0.32 — accepted controlled CR3 rollback probe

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
  `RollbackMechanismNotVerified` blocker. The dedicated QEMU rollback test does
  not enable production address-space activation.
- [x] Pass normal build, ELF inspection, normal QEMU boot, controlled exception,
  and post-switch CR3 rollback QEMU tests; success confirmed by the maintainer.

This is a controlled single-BSP rollback probe, not production activation. It
does not prove recovery from double/triple faults, missing exception stacks,
SMP/TLB shootdown, enabled external interrupts, IST/TSS paths, CPL3 transitions,
or arbitrary process address spaces.


## 0.0.33 — kernel-owned GDT/TSS and Double Fault IST1 (accepted)

- Copy the bootloader GDT into aligned kernel-owned storage before changing
  GDTR, preserving active CS/SS descriptors and selector indices; clear an
  obsolete in-table Limine TR slot when present.
- Append a 64-bit available-TSS descriptor after the copied entries, load the
  new GDTR, reload the current CS selector, and execute LTR.
- Initialize the 104-byte TSS with the current bootstrap stack as RSP0, a
  16 KiB kernel-owned Double Fault stack as IST1, and an I/O-map base beyond
  the fixed TSS limit (no I/O bitmap).
- Assign IST1 to the architectural Double Fault gate. A test-only build also
  assigns IST1 to INT3 and verifies the saved exception frame lies within the
  dedicated IST stack.
- Extend the detached-root exception audit to verify the active TSS contract,
  IST1 pointer, and every candidate mapping page of the IST1 stack.
- Keep external interrupts disabled, do not enter CPL3, and do not activate the
  detached candidate in normal boot.
- [x] Pass Rust build, ELF inspection, normal QEMU boot, controlled exception,
  dedicated IST1 stack-switch, and CR3 rollback tests on the exact pushed commit
  (success confirmed by the maintainer).

Safety boundary: the INT3 IST test proves the CPU's IST stack-switch mechanism
for a controlled software exception; it is not a deliberately induced Double
Fault recovery test. The kernel still has no external IRQ subsystem, SMP/TLB
shootdown, CPL3 execution, or production address-space activation.


## 0.0.34 — explicit physical-frame zeroing (accepted)

- Add a volatile zero-fill operation to an exclusively borrowed HHDM
  `FrameWindow`; it clears the complete frame without exposing a raw pointer.
- Keep allocator behavior explicit: `allocate_frame` and reuse do not promise
  zeroed contents. Callers must clear frames before exposing their contents to
  less-trusted consumers.
- Extend the QEMU direct-map smoke test to seed every byte with a non-zero
  pattern, clear the frame, verify every byte is zero, test bounds, and leave
  the frame clean for later paging tests.
- Require the new serial and debug-console success markers in every QEMU test.
- Preserve the existing detached-address-space and no-CPL3 boundaries.
- [x] Pass Build and QEMU boot-test GitHub Actions workflow on the exact pushed commit (success confirmed by the project maintainer).

Safety boundary: this is an explicit initialization primitive, not automatic
zero-on-allocation or zero-on-release. It does not change active page tables,
CR3, TLB state, privilege level, or interrupt state.


## 0.0.35 accepted — detached 4 KiB page protection

- Add `DetachedPageTable::protect_4k` to change the writable and NX bits of an
  existing 4 KiB leaf while preserving its physical address and all unrelated
  leaf flags.
- Verify the effective permissions after the write; restore the original PTE
  and verify restoration if the post-write audit fails.
- Return `None` for absent pages; reject non-canonical addresses, unsupported
  2 MiB leaves, unreadable policies, and non-executable policies when NX is unavailable.
- Expose the operation through `RegisteredAddressSpace` without changing its
  mapping count or allowing operations on retired spaces.
- Add QEMU checks for RW/NX -> RO/NX -> RX -> RW/NX, missing-page behavior,
  non-canonical rejection, mapping-count stability, and fail-closed 2 MiB
  handling.
- [ ] Pass Rust build, ELF inspection, normal boot, controlled exception, IST1,
  and CR3 rollback QEMU tests on the exact pushed commit.

Safety boundary: the operation is limited to detached page tables. It performs
no active-root update or TLB invalidation. The caller must audit physical aliases
before granting executable permissions; this method does not search all roots
for aliases. It is not a production page-protection transition.


## 0.0.36 accepted — detached guard-page reservations

- Guard leaves use bit 9 only while PRESENT is clear. Hardware therefore
  continues to treat the page as not present; the detached software walker
  distinguishes a guard marker from an ordinary empty leaf.
- Guard reservations have a separate count and do not inflate present mapping
  counts. Mapping over a guard, duplicate reservation, ordinary unmapping, and
  permission changes on a guard fail closed.
- `release_guard_4k` clears the marker and prunes empty intermediate tables.
  Registered address spaces expose the same operations and cannot be retired
  while guards remain.
- QEMU fixtures cover collision, duplicate reservation, input validation,
  release, mapping-count stability, table-frame reclamation, and registered
  address-space retirement behavior.

This remains a detached-table feature. It does not place a live guard under the
active bootstrap or IST stacks and does not test a hardware page fault from
dereferencing a guard page. Active CR3, TLB state, external interrupt state,
and privilege level remain unchanged.


## 0.0.37 accepted — guarded shared kernel regions

- `KernelMappingRegion::with_guard_pages` can describe an optional leading and/or trailing 4 KiB guard around a contiguous mapped kernel region.
- Virtual-overlap checks include the complete reserved interval, so another kernel region cannot occupy either guard page.
- `map_into_two` reserves matching guard markers in both detached address spaces before installing region mappings. Partial guard reservation is rolled back; failed rollback marks the registry record `Inconsistent`.
- `unmap_from_two` verifies both guard markers in both roots before removing any mapped page. Only after every mapped page is removed are the paired guard markers released.
- Missing or mismatched guard markers stop unmap preflight without modifying mapped pages. Failed guard cleanup leaves the region record fail-closed.
- QEMU tests cover guarded interval overlap, marker presence in both roots, mapping rejection on a guard, mismatch preflight, successful unmap, and guard release.

Safety boundary: the guarded-region API operates only on detached roots. It does not install a live guard around the active bootstrap stack or IST1 stack, switch CR3, invalidate TLBs, enable interrupts, or enter CPL3. The project maintainer confirmed the Build and QEMU boot-test workflow succeeded on the pushed 0.0.37 commit.


## 0.0.38 accepted — portable address-space guard accounting

- Extend the platform-neutral address-space record and `AddressSpaceInfo` with a separate guard-reservation count.
- Add checked guard add/remove operations to both the registry and exclusive record handles; reject overflow, underflow, and changes after retirement.
- Require both present mapping count and guard count to be zero before retirement or record destruction.
- Synchronize `RegisteredAddressSpace::reserve_guard_4k` and `release_guard_4k` with the portable registry only after native page-table success.
- Roll back native guard installation when registry commit fails; restore a released native marker when registry removal accounting fails.
- Verify mapping and guard counts on adapter attachment and before every registered operation.
- Extend the portable lifecycle test and registered QEMU guard-lifecycle checks to prove per-address-space guard accounting and retirement behavior.

Safety boundary: all changes remain detached. No CR3 switch, TLB invalidation, live stack guard, external interrupt enable, CPL3 transition, or production process-isolation claim is introduced.


## Accepted milestone: 0.0.47

The 0.0.46 allocator-identity and ELF-hardening milestone passed GitHub Actions
#62 on commit `b8da991`. The 0.0.47 exclusive physical-memory domain milestone
passed GitHub Actions #63 on commit `db3d6dd`, according to the maintainer-provided
run result. It introduces a non-cloneable `PhysicalMemoryDomain` token guarded by a one-shot `PhysicalMemoryDomainOwner`. Its
unsafe claim operation is the explicit boundary at which the boot/platform layer
must establish exclusive ownership of all allocatable physical ranges. Safe
allocator constructors consume the token, so one claim cannot be reused to
construct another allocator. This is a type-level ownership boundary, not a
runtime global overlap registry.

- Accepted 0.0.41 adds a destruction transaction for a fully detached,
  registered address space. It rejects destruction while mappings, guards, or
  intermediate page-table branches remain; preserves the registry record
  during page-table-frame reclamation; and removes the record only after every
  page-table frame token has been returned to the PMM. The maintainer confirms
  Build and QEMU boot-test CI passed.
- Accepted 0.0.42 adds a bounded, platform-neutral shared physical-frame
  registry. It owns each `PhysicalFrame` token, issues non-copyable reference
  tokens, and returns a frame to the PMM only after the final reference is
  released. If the PMM rejects final release, the frame and reference are
  restored for retry. The maintainer confirms Build and QEMU boot-test CI passed.
- Accepted 0.0.43 adds `RegisteredAddressSpace::map_shared_4k` and
  `unmap_shared_4k`. Each successful mapping receives a distinct reference
  token; failed maps roll back the temporary reference only after proving the
  leaf absent, otherwise returning the token for recovery. Unmaps verify the
  physical-frame identity before removing the leaf; a failed PMM release
  returns a retryable token with an explicit `mapping_removed` state.
- The QEMU test maps one registry-owned frame into two independent detached
  roots, verifies a failed-map rollback and mismatched-token rejection, removes
  aliases one at a time, and proves that the frame is returned only after the
  final owner reference is released.
- Active-root TLB shootdown, SMP synchronization, and context-switch integration
  remain outside this milestone.


## 0.0.44 accepted — local TLB invalidation planning

- Add a read-only CPU snapshot for CR3, CR4, PCID, INVPCID, PGE, and paging depth.
- Plan page invalidation, one-PCID invalidation, all-non-global invalidation,
  and all-including-global invalidation.
- Validate canonical linear addresses and 12-bit PCID bounds.
- Select INVLPG, INVPCID types 0–3, same-CR3 reload, or a PGE-toggle fallback
  only when the current CPU state supports the operation.
- Add an unsafe local executor that requires IF=0 and rejects stale CPU state.
- Add QEMU policy tests for supported, fallback, and fail-closed cases.

Safety boundary: normal boot runs pure planner tests and a local code-page
invalidation smoke test (INVLPG, plus INVPCID type 0 when supported). The
executor is local-CPU only; no IPI shootdown, SMP quiescence, active-root
mapping update, shared-frame release integration, or production process
isolation is included.


## 0.0.45 accepted — CPU feature and topology discovery

- Read CPUID identity and feature leaves for the bootstrap logical processor.
- Decode vendor, family, model, stepping, APIC ID, package/core/thread IDs,
  and logical-processor counts.
- Prefer topology leaf 0x1F, then 0x0B, with a legacy fallback.
- Report APIC/x2APIC, PCID/INVPCID, TSC, NX, page-size, FSGSBASE, SMEP, SMAP,
  LA57, random-number, and SSE2 capabilities.
- Add synthetic decoder contract tests and QEMU boot markers.

Safety boundary: CPUID only. No APIC activation, MMIO, MSR writes, external
interrupts, IPI, AP startup, or SMP behavior is implemented. QEMU remains
configured with one virtual CPU.


## 0.0.46 accepted — allocator identity and ELF segment hardening

- Physical-frame allocator IDs are allocated from a monotonically increasing
  atomic counter instead of being derived from the reuse-workspace pointer.
- ID allocation fails closed on exhaustion and does not wrap.
- A boot-time regression test uses two empty workspaces with the same aligned
  dangling pointer and verifies cross-allocator token rejection.
- CI rejects ELF `PT_LOAD` segments that are both writable and executable.
- The boot banner reads the version from Cargo package metadata.
- GitHub Actions #62 passed on commit `b8da991` (maintainer-provided result).

## 0.0.47 accepted — exclusive physical-memory domain ownership

- Add a non-cloneable `PhysicalMemoryDomain<S>` that owns the normalized
  memory-map source and borrows a one-shot `PhysicalMemoryDomainOwner`.
- Require the platform/boot layer to create the domain through the explicit
  unsafe `claim_exclusive` boundary; reject a second claim through the same owner.
- Change safe PMM constructors to consume the domain token rather than accept a
  raw `MemoryRegionSource`.
- Update the kernel boot path and synthetic allocator tests to make each claim
  explicit; the cross-allocator token test uses disjoint synthetic ranges.
- Keep the owner borrow alive through the allocator and frame tokens; failed
  allocator construction releases an untransferred claim for retry.
- Clarify that this is a linear type-level claim, not a dynamic global range
  registry. The unsafe caller must still prevent independently-created
  overlapping claims.

Validation: GitHub Actions #63 passed on commit `db3d6dd` (maintainer-provided result).


## Accepted milestone: 0.0.48 — bootstrap-stack watermark and canary-zone diagnostics

- The assembly entry trampoline fills all 64 KiB of the bootstrap stack with a
  known pattern before switching RSP.
- A volatile scan measures conservative high-water usage and checks the
  256-byte bottom canary zone.
- At least 2 KiB of headroom is required before reclaim and activation preflight.
- GitHub Actions #64 passed on commit `7183275` (maintainer-provided result).

Safety boundary: the canary and watermark are software diagnostics, not an
unmapped hardware guard page.

## Accepted milestone: 0.0.49 — platform-neutral memory-core extraction

- Extract `frame`, `map`, `reservation`, `shared_frame`, and `virtual_memory`
  implementations into `crates/zyros-memory-core`, a standalone `no_std` crate.
- Keep the existing `crate::memory::*` module paths through compatibility
  re-exports so architecture and boot code do not need a broad import rewrite.
- Keep `address_space` lifecycle bookkeeping and `reclaim` evidence admission
  in the kernel crate until their architecture-facing internal APIs are
  deliberately redesigned.
- Add host-side unit tests for page-size validation, W^X policy, mapping
  translation and alignment, reservation ordering/conflict handling, and
  one-shot physical-memory domain claims.
- Run these tests in CI on the host target before the kernel build and QEMU tests.

Safety boundary: extraction does not change physical-memory ownership semantics,
page-table operations, active CR3, TLB invalidation, APIC, SMP, interrupts, or
user-mode behavior. GitHub Actions #65 passed on commit `63ad8f2` (maintainer-provided result).


## Accepted milestone: 0.0.50 — fixed-capacity buddy allocator primitive

- Add a platform-neutral binary buddy allocator for one contiguous, naturally
  aligned, power-of-two-sized memory zone.
- Use caller-owned free-block metadata slots and an allocation bitmap; perform
  no heap allocation and do not dereference physical addresses.
- Return move-only allocation tokens, reject tokens from another allocator,
  validate allocation state, split larger blocks, and coalesce free buddies.
- Reserve one free-block metadata slot per live allocation token so all
  outstanding blocks can be returned even without coalescing.
- Keep the existing physical-frame allocator as the production boot allocator.
- GitHub Actions #66 passed on commit `7cbc801` (maintainer-provided result).

Safety boundary: construction is unsafe and requires the caller to guarantee
exclusive ownership of the complete physical range. The primitive does not
change the boot allocator, active page tables, CR3, TLB, APIC, SMP, interrupts,
or user-mode behavior.

## Accepted milestone: 0.0.51 — multi-zone buddy composition

- Compose multiple independently constructed buddy allocators with one common
  minimum frame size and disjoint physical ranges.
- Attach opaque caller-defined zone classes without imposing architecture-
  specific DMA or address-range semantics on the portable memory core.
- Select the global best-fit zone and use a deterministic physical-base tie-break.
- Skip a matching zone whose metadata workspace cannot satisfy the request if
  another matching zone has sufficient capacity.
- Route move-only allocation tokens back to their issuing zone and expose
  per-zone plus aggregate frame accounting.
- Keep the existing physical-frame allocator in the production boot path.

Safety boundary: the manager does not derive zones from the memory map. The
platform adapter must decompose ranges, supply separate metadata workspaces,
and establish exclusive ownership before constructing each underlying buddy
allocator. No boot-path, page-table, CR3, TLB, APIC, SMP, interrupt, or user-mode
behavior is changed.


## Accepted milestone: 0.0.52 — memory-map-to-zone planning

- Add a platform-neutral `MemoryMapZonePlanner` to `zyros-memory-core`.
- Validate normalized memory-map entries for non-zero lengths, checked ends,
  ordering, and non-overlap.
- Admit only `Usable` and already-audited `ReclaimedBootloader` ranges.
- Exclude physical frame zero; round memory-region bounds inward to complete
  frames and reservation bounds outward to exclude every touched frame.
- Reject different reservation owners that touch the same allocation frame,
  even when their original byte ranges are disjoint.
- Decompose free segments into naturally aligned power-of-two zone plans,
  capped by a caller-provided maximum buddy order.
- Assign opaque zone classes through a caller-provided policy.
- Use a two-pass plan operation so validation or capacity errors do not
  partially modify caller-owned output storage.
- Keep zone planning descriptive only: do not claim physical ownership,
  instantiate buddy allocators, or replace the production PMM.
- [x] Pass exact-commit host tests, freestanding check, kernel Build, and QEMU
      boot-test variants on commit `c362b64` (GitHub Actions #68,
      maintainer-provided result).

Safety boundary: plans are not ownership tokens. The platform adapter must
independently establish exclusive ownership and provide dedicated metadata
workspaces before calling the unsafe `BuddyAllocator` constructor. No boot
path, active page-table, CR3, TLB, APIC, SMP, interrupt, or user-mode behavior
is changed.


## Accepted milestone: 0.0.53 — Buddy/PMM integration validation

- Add metadata-sizing queries to `MemoryZonePlan`.
- Add an explicitly unsafe bridge from a validated plan to `BuddyAllocator`.
- Validate that the planned frame count exactly matches `2^order`.
- Add cross-component host tests comparing the exact frame-address set from
  reservation-aware PMM and a BuddyZoneManager built from the same plans.
- Exercise PMM and Buddy sequentially over synthetic ranges; never allow two
  live allocators to claim the same test range.
- Verify every unreserved frame is issued exactly once, reserved frames are
  excluded, and all Buddy allocations return successfully.
- Keep the existing PMM as the production boot allocator; no boot-path switch.
- [x] Pass exact-commit host tests, freestanding check, kernel Build, and QEMU
      boot-test variants on commit `b37b6d9` (GitHub Actions #69,
      maintainer-provided result).


## Accepted milestone: 0.0.54 — Buddy plan geometry hardening

- Store the exact frame size in every `MemoryZonePlan`.
- Reject byte-length and end-address calculations with a mismatched frame size.
- Reject plan-to-allocator construction with a mismatched frame size before
  touching the caller's Buddy metadata workspaces.
- Add `into_buddy_zone` to preserve the planner-assigned opaque class when
  constructing a manager-facing `BuddyZone`.
- Add regression tests for the frame-size mismatch and class-preserving bridge.
- Keep Buddy outside the production boot PMM path pending broader stress,
  fragmentation, and lifecycle validation.
- [x] Pass exact-commit host tests, freestanding check, kernel Build, and QEMU
      boot-test variants on commit `b0a5924` (GitHub Actions #70,
      maintainer-provided result).


## Accepted milestone: 0.0.55 — physical-address reachability zones

- Add `MemoryZoneAddressClassPolicy` with two exclusive physical-address
  boundaries and separate class triplets for usable and reclaimed memory.
- Require both boundaries to be strictly increasing, non-zero, and aligned to
  the planner's frame size.
- Split allocatable, reservation-filtered memory segments at each boundary
  before buddy decomposition.
- Add `BuddyZoneManager::allocate_below_address_limit`, filtering on the
  complete exclusive end address of a zone.
- Add `allocate_with_constraints` to combine an optional exact class and an
  exclusive physical-address ceiling.
- Add tests for boundary splitting, provenance-specific classes, invalid
  boundary alignment/order, exact exclusive-limit semantics, and preventing
  allocations from zones above a device address ceiling.
- Keep DMA cache coherency, IOMMU, pinning, bus translation, device ownership,
  device drivers, and production PMM activation out of scope.
- [x] Pass exact-commit host tests, freestanding check, kernel Build, and QEMU
      boot-test variants on commit `03588c5` (GitHub Actions #71,
      maintainer-provided result).

Safety boundary: the new address ceiling is a physical-address reachability
filter only. It is not a complete DMA API and does not authorize a device to
access memory.


## Accepted milestone: 0.0.56 — bounded DMA physical-allocation constraints

- Add `DmaAllocationConstraints` with validated start alignment, an exclusive
  physical-address ceiling, a non-crossing boundary, and maximum contiguous
  allocation size.
- Add allocation-level DMA constraint checking in individual Buddy allocators
  and the multi-zone manager.
- Check the requested allocation's end address, not the complete zone end.
- Preflight candidate geometry and metadata capacity before mutating allocator
  free lists or bitmaps.
- Keep cache coherency, IOMMU, bus translation, pinning, device ownership, and
  production PMM activation out of scope.
- [x] Pass GitHub Actions #72 on commit `25d55ff` (maintainer-provided result).

## Accepted milestone: 0.0.57 — DMA buffer ownership lifecycle

- [x] Add move-only CPU-owned and device-owned DMA buffer states.
- [x] Validate the complete Buddy physical range against DMA placement
      constraints and preserve the original token on failure.
- [x] Record device identity and transfer direction.
- [x] Expose a borrowed, non-copyable device view.
- [x] Require an unsafe completion transition before CPU ownership returns.
- [x] Pass GitHub Actions #73 on commit `7f3218d` (maintainer-provided result).

Safety boundary: ownership state only; no hardware cache operations, IOMMU,
bus translation, pinning, or device programming is implemented.

## Accepted milestone: 0.0.58 — DMA platform mapping contracts

- Distinguish device-visible `DmaBusAddress` from CPU physical addresses.
- Add `DmaBusConstraints` for bus alignment, exclusive address limit,
  non-crossing boundary, and maximum transfer size.
- Create lifetime-bound `DmaMapRequest` values from device-owned buffer views.
- Add validated `DmaPlatformMapping` metadata for direct, translated, and
  IOMMU mapping kinds, returning platform handles on construction failure.
- Define unsafe `DmaPlatformOps` methods for mapping, sync-for-device,
  sync-for-CPU, and retryable unmapping; sequencing-sensitive sync and unmap
  calls are themselves unsafe and require explicit device-state proofs.
- Add host tests for bus constraints, non-identity IOVA mapping, overflow,
  direct-map validation, and platform operation ordering.
- Keep all hardware backends, device drivers, production PMM activation, and
  boot-path changes out of scope.
- GitHub Actions #74 passed on commit `4fcdbc4` (maintainer-provided result).


## Accepted milestone: 0.0.59 — DMA mapping failure and recovery contracts

- Specify that failed map operations leave no partial platform mapping active.
- Require adapters to release a platform resource if
  `DmaPlatformMapping::new` rejects the mapping and return the validation
  reason separately from the resource handle.
- Specify that failed device/CPU synchronization preserves the active mapping
  and requires the caller to respect device quiescence.
- Add active-resource accounting to the mock platform.
- Inject map, mapping-validation, sync-for-device, sync-for-CPU, and unmap
  failures and test cleanup or retry behavior.
- Keep hardware backends, cache-maintenance implementation, device drivers,
  production PMM activation, and boot-path changes out of scope.
- GitHub Actions #75 passed on commit `a3d2657` (maintainer-provided result).


## Accepted milestone: 0.0.60 — Direction-aware DMA synchronization semantics

- Expose whether a transfer direction allows device reads and/or writes.
- Expose whether post-transfer CPU synchronization is required.
- Require pre-transfer device synchronization for all directions.
- Require post-transfer CPU synchronization only for `FromDevice` and
  `Bidirectional`; skip it for `ToDevice`.
- Expose direction and CPU-sync requirements from a validated mapping.
- Update mock platform behavior and tests to reject invalid `ToDevice`
  post-transfer CPU synchronization.
- Keep architecture cache instructions and hardware DMA backends out of scope.
- GitHub Actions #76 passed on commit `c5bdfb5` (maintainer-provided result).


## Accepted milestone: 0.0.61 — DMA mapping lifecycle state machine

- Add explicit mapping states: Mapped, DeviceReady, InFlight,
  DeviceComplete, and CpuVisible.
- Add checked transitions for pre-sync, device start, completion/quiescence,
  and post-transfer CPU synchronization.
- Reject unmap while a transfer is InFlight.
- Require CPU synchronization before unmapping FromDevice and Bidirectional
  mappings after completion.
- Permit ToDevice unmap after completion without unnecessary CPU sync.
- Preserve lifecycle state on failed sync and failed unmap.
- Document that state transitions are driver assertions, not hardware
  observation.
- GitHub Actions #78 passed on commit `95a4bd9` (maintainer-provided result).

## Accepted milestone: 0.0.62 — Boot contract-test modularization and implementation traceability

- Move the seven kernel-side portable contract-test functions and their
  synthetic memory-map fixtures into `src/boot/contract_tests.rs`.
- Preserve their existing test call order, boot-time execution, and diagnostic
  markers; this is a structural refactor, not a reduction in test coverage.
- Move normalized boot memory-map serial reporting into
  `src/boot/diagnostics.rs`.
- Add `docs/IMPLEMENTATION_MATRIX.md` to distinguish boot-path integration,
  detached implementations, host-tested contracts, and missing subsystems.
- Add a CI check for version/status/release-note consistency and whitespace.
- GitHub Actions #81 passed on commit `522f022` (maintainer-provided result).

## Accepted milestone: 0.0.63 — Live Buddy zone-planning audit

- Add an allocation-free summary API that validates and counts Buddy zone plans
  without requiring a descriptor workspace.
- Extend host integration tests to compare the summary with materialized plans
  and the reservation-aware PMM frame inventory.
- Run the summary during normal boot using the active PMM memory map and its
  reservation registry.
- Require exact parity for allocatable frame count and frame size; report zone
  count, largest zone, and maximum order over the serial diagnostic channel.
- Keep Buddy allocators detached: no physical ownership is transferred and the
  active PMM remains unchanged.
- GitHub Actions #83 passed on commit `6455fb6` and produced the 0.0.63 ISO plus
  boot diagnostics (maintainer-provided result).


## Accepted milestone: 0.0.64 — PMM accounting and token quiescence

- Add a read-only PMM accounting snapshot with the invariant
  `issued_frames == allocated_frames + reusable_frames`.
- Report never-issued frames and detect counter/workspace inconsistencies.
- Add host tests for initial, allocated, returned, and reused frame states.
- Extend the PMM/planner integration test with a quiescent accounting check.
- Add QEMU boot checks for both quiescent and live-token states.
- GitHub Actions #84 passed on commit `b856677` and produced the 0.0.64 ISO
  (1.42 MB) and boot diagnostics (23.2 KB), per maintainer-provided result.

## Accepted milestone: 0.0.65 — Checked PMM-to-domain handoff

- Add the explicitly unsafe PMM-to-domain handoff operation, gated by consistent
  accounting and zero outstanding PMM frame tokens.
- Return the original PMM on refusal and preserve the one-shot domain claim,
  memory-map source, reservation source, frame size, and accounting snapshot
  on success.
- Re-plan Buddy zones from the transferred sources and test PMM reconstruction
  plus sequential PMM/planner/Buddy inventory parity on synthetic memory.
- Pass GitHub Actions #85 on commit `6b51683`; the workflow produced the 0.0.65
  ISO (1.42 MB) and boot diagnostics (23.2 KB), per maintainer-provided result.

Safety boundary: the unsafe caller must still prove that page-table mappings,
aliases, shared references, DMA operations, and device accesses have ended.
This milestone does not provide a lifetime-bound, single-use Buddy-zone
ownership transfer, and the normal boot path continues to use the PMM.

## Accepted milestone: 0.0.66 — Exact source-derived Buddy zone-plan validation

- Add an allocation-free planner API that validates the exact ordered zone-plan
  descriptors against the source memory map, reservation source, frame size,
  maximum order, and zone-class policy.
- Add a handoff-domain audit that also requires the generated frame inventory
  to equal the PMM accounting total.
- Distinguish descriptor mismatch, plan-count mismatch, and PMM inventory mismatch.
- Extend host integration tests with exact-match, wrong-class, and truncated-plan
  cases before the synthetic Buddy construction phase.
- Keep validation read-only: it does not consume plans, prevent duplicate plan
  use, prove external CPU/device quiescence, or activate Buddy in normal boot.
- Pass GitHub Actions #86 on commit `5e86916`; the workflow produced the 0.0.66
  ISO (1.42 MB) and boot diagnostics (23.2 KB), per maintainer-provided result.

## Accepted milestone: 0.0.67 — Exclusive Buddy zone claims

- Add one active, source-validated claim set per physical-memory handoff domain.
- Use a caller-owned atomic bitset to reject duplicate claims for one plan index
  while permitting distinct planned zones to be claimed independently.
- Construct a `ClaimedBuddyAllocator` only from a successful plan claim and
  retain the claim-set borrow for the allocator wrapper's lifetime.
- Return `ClaimedBuddyAllocation` tokens that independently retain the domain
  borrow even if the allocator wrapper is dropped before a token.
- Commit the one-shot domain owner after successful Buddy construction; do not
  reopen the domain or permit PMM rollback after a committed zone claim.
- Release an uncommitted plan bit when Buddy construction fails so the caller
  can retry or return the uncommitted domain to a PMM.
- Test duplicate and distinct claims, invalid indices, dirty/undersized
  workspaces, failed-construction retry, cross-zone free rejection,
  allocation-token lifetime, and rollback refusal after commit.
- [x] Pass GitHub Actions #87 on commit `519fbf4`; the workflow produced the
      0.0.67 ISO (1.42 MB) and boot diagnostics (23.2 KB), per maintainer report.

Safety boundary: the unsafe PMM-to-domain handoff still requires external
mappings, aliases, shared references, DMA operations, and device accesses to be
quiescent. A committed claim is intentionally fail-closed; dropping a claimed
allocator does not release the physical-domain owner. Buddy is not activated in
normal boot.

## Accepted milestone: 0.0.68 — Domain-bound multi-zone Buddy manager

- Compose multiple `ClaimedBuddyAllocator` values only when they share one
  validated domain claim set, one frame size, and disjoint physical ranges.
- Preserve global best-fit selection across optional zone classes and DMA
  physical-placement constraints.
- Return move-only multi-zone allocation tokens that retain the domain claim.
- Route releases to the originating zone and preserve tokens on foreign or
  failed releases.
- Pass GitHub Actions #88 on commit `d62348d`; the workflow produced the
  0.0.68 ISO (1.42 MB) and boot diagnostics (23.2 KB), per maintainer report.

Safety boundary: the claimed multi-zone manager is not integrated into the
normal boot allocator path. It does not establish hardware DMA coherency, IOMMU
mappings, or external CPU/device quiescence.

## Accepted milestone: 0.0.69 — Buddy metadata and multi-zone accounting audit

- Add a bounded, read-only Buddy allocator audit for geometry, bitmap padding,
  allocated-frame counters, free-block alignment/range/overlap, complete
  free-frame coverage, and reserved return-metadata capacity.
- Add a claimed multi-zone audit for source-derived plan geometry, shared
  claim-set identity, disjoint ranges, and overflow-checked aggregate counts.
- Add host tests that audit the allocator after splitting, allocation, release,
  and full coalescing, plus deliberate metadata-corruption tests.
- Add a QEMU contract test for PMM handoff, two claimed Buddy zones, allocation,
  audit, and release using synthetic addresses only.
- Re-export `ClaimedBuddyZoneManager` through the kernel memory facade.
- Pass GitHub Actions #90 on commit `57e06e0`; the workflow produced the
  0.0.69 ISO (1.42 MB) and boot diagnostics (23.3 KB), per maintainer report.

Safety boundary: audits are read-only and require exclusive access; they are not
synchronization for concurrent allocators. Synthetic QEMU ranges are never
mapped or dereferenced. The normal boot allocator remains PMM; Buddy is not yet
activated for production allocations. DMA/device quiescence remains an unsafe
handoff precondition.

## Accepted milestone: 0.0.70 — Frame-granular claimed Buddy allocation API

- Add `ClaimedBuddyZoneManager::allocate_frame` as a typed order-zero adapter
  over the existing multi-zone allocation path.
- Add a move-only `ClaimedBuddyPhysicalFrame` token that retains the originating
  domain claim and reports its physical start address and frame size.
- Add `free_frame` and a failure type that preserves foreign or rejected frame
  tokens for retry through the originating manager.
- Re-export the new token and error types through `zyros-memory-core` and the
  kernel-facing `memory` facade.
- Test class filtering, order-zero extent, accounting transitions, foreign
  token rejection, and token recovery in host integration tests.
- Exercise the frame-granular API in the QEMU boot contract using synthetic
  addresses that are never mapped or dereferenced.
- Pass GitHub Actions #91 on commit `018141e`; the workflow produced the
  0.0.70 ISO (1.42 MB) and boot diagnostics (23.3 KB), per maintainer report.

Safety boundary: this is a typed allocation API over the detached claimed
multi-zone manager, not activation in the normal boot allocator. It returns
physical metadata only; it does not map, clear, pin, or zero frames, maintain
TLBs, synchronize DMA, or prove device quiescence. The normal boot allocator
remains PMM, and the unsafe PMM-to-domain handoff precondition remains in force.


## Current candidate: 0.0.71 — Common physical-frame backend contract

- Add `PhysicalFrameToken` as the minimal read-only physical-address contract.
- Add `PhysicalFrameReleaseFailure` so a failed backend release preserves the
  original move-only token for retry or recovery.
- Add `PhysicalFrameBackend` with associated token and error types, frame-size
  reporting, frame allocation/release, and normalized accounting audit.
- Implement the contract for the reservation-aware PMM and the detached
  `ClaimedBuddyZoneManager` without erasing their distinct token lifetimes.
- Normalize total, allocated, and immediately available frame counts. PMM
  availability includes never-issued and reusable frames; Buddy availability
  is its free-frame inventory.
- Exercise the same generic allocate/audit/release flow against both backends
  in host integration tests and in the QEMU boot contract using synthetic
  addresses only.
- Keep PMM as the normal boot allocator; do not activate Buddy or route page
  table allocations through the new interface in this milestone.
- Require exact-commit host tests, freestanding checks, kernel Build, ELF
  inspection, and QEMU boot-test variants before accepting this candidate.

Safety boundary: the trait requires exclusive mutable access and is not a lock
or synchronization mechanism. It does not map, zero, pin, or dereference frames,
perform TLB maintenance, establish DMA coherency or IOMMU mappings, or prove
external CPU/device quiescence. A successful audit is a read-only accounting
snapshot, not proof of external-reference retirement.


## 0.0.72 accepted — generic kernel frame provider

- Add `KernelFrameProvider<B: PhysicalFrameBackend>` as the kernel-facing
  adapter for allocation, release, and normalized backend accounting.
- Preserve backend-specific move-only tokens and release failures; reject zero
  or misaligned frame addresses while returning the invalid token for recovery.
- Generalize the HHDM `FrameWindow` to borrow any `PhysicalFrameToken`, not only
  the PMM's `PhysicalFrame` type.
- Add an explicit unsafe provider zero-fill operation with documented HHDM,
  physical-domain, exclusive-access, and device-quiescence preconditions.
- Add a QEMU boot contract that allocates a real PMM frame, zeroes and checks
  its first and last bytes through the active HHDM, releases it, and verifies
  that the backend accounting returns to its initial snapshot.
- Keep `DetachedPageTable`, `RegisteredAddressSpace`, and normal boot on PMM;
  Buddy remains detached and no CR3 activation is introduced.

The provider is a first integration seam, not yet a generic page-table builder.
The next gate is to parameterize detached page-table workspace ownership and
reclamation over a backend token without weakening HHDM, mapping, or release
proofs. Exact-commit Rust and QEMU validation remain pending.


## 0.0.73 candidate — generic detached page-table backend

- Parameterize `DetachedPageTable` over `PhysicalFrameToken`, with
  `PhysicalFrame<'allocator>` retained as the default type for compatibility.
- Generalize page-table construction, owned-frame mapping, and mapping
  verification over the concrete backend token.
- Add backend-neutral empty-workspace validation and an unsafe consuming
  handoff that returns still-owned tokens without freeing them.
- Add `KernelFrameProvider::free_frame_workspace` to release tokens through
  the exact backend and preserve the failed token and workspace index.
- Add a compile-time generic contract probe for construction, map, verify,
  unmap, and workspace handoff with an arbitrary `PhysicalFrameBackend`.
- Exercise workspace release against a real PMM frame and active HHDM in the
  QEMU boot contract.

Safety boundary: the generic builder trusts the caller to prove that every
token is a single 4 KiB frame from the same backend instance and physical
domain and that the complete frame is covered by the active HHDM. Buddy-backed
page-table construction is not run because Buddy ranges are not yet admitted
and audited in the active HHDM. `RegisteredAddressSpace`, PMM-specific
reclamation, normal boot allocation, CR3 activation, and TLB/SMP behavior are
unchanged. Exact-commit Rust, ELF, ISO, and QEMU validation remain pending.
