# ZyrOS Project Manual

**Canonical documentation for the ZyrOS source repository.**

This manual consolidates the project's development status, implementation
matrix, architecture notes, product strategy, roadmap, release notes,
contribution rules, build environment guidance, and Limine dependency notes.
It replaces the former collection of overlapping status, architecture, roadmap,
strategy, release-note, and per-version instruction files.

## Document control and current snapshot

- **Current kernel package version:** 0.0.80 — latest accepted source milestone is Phase C1.3.4; GitHub Actions #136 passed.
- **Latest accepted source commit:** `7ae073619ba815432c6a5ceefbc3595268fd47b3`.
- **Accepted CI evidence:** GitHub Actions #136 passed for this exact commit and produced the 0.0.80 ISO (1.46 MB) and boot diagnostics (39.8 KB). The HHDM NX rollback profile injected a failure after five invalidations, restored all 16 original PTEs, executed all 16 rollback invalidations, verified the original alias audit, and then completed the ordinary NX commit with zero executable and zero W+X aliases in the reserved test zone.
- **Previous accepted milestone:** 0.0.79 — all-zone Buddy construction and audit rehearsal; GitHub Actions #113 passed on commit `4f8660288f0e030533ea1b0784a9bd385bca9b9f`.
- **Current validation boundary:** C1.3.4 is accepted for the bounded 64 KiB HHDM test zone. Normal, Exception, IST1, CR3 Rollback and HHDM NX Rollback QEMU profiles pass. Production CR3 activation remains disabled; the CR3 rollback probe still halts after the controlled exception and does not prove that execution can safely resume through `IRETQ`.
- **Target:** x86-64 in QEMU; freestanding Rust `no_std`; Limine is the current
  boot adapter, not a permanent architectural commitment.
- **Runtime boundary:** Buddy owns the transferred physical-memory inventory
  in the accepted Normal/IST/Exception boot path and passes a bounded one-frame
  allocate/free proof. The manager remains on the bootstrap stack and is not
  published as a synchronized system-wide allocator service. Detached
  page-table workspaces are not active address spaces, and the project does not
  yet provide process isolation.
- **Release status:** experimental development candidate, not a stable or
  generally usable desktop, mobile, or server operating system.

### Repository documentation policy

This file is the canonical source for kernel status, implementation evidence,
release history and contribution rules. The Master Architecture and RHELMA
Integration documents are the canonical sources for the expanded product and
platform architecture. The root `README.md` is the entry point and build
quick-start; `CONTRIBUTING.md` points to the contribution rules in this manual. Generated
patches, per-run fixes, per-version apply instructions, and build artifacts
belong outside the source repository and must not be committed into it.

### Quick build and test commands

Run these commands from Linux, WSL2, or the GitHub Actions environment with
the pinned project toolchain and required host tools installed:

```bash
bash scripts/build.sh
bash scripts/make-iso.sh
bash scripts/test-qemu.sh
```

The freestanding Rust target is `x86_64-unknown-none`. Host tests for the
platform-neutral memory core use:

```bash
cargo test -p zyros-memory-core --target x86_64-unknown-linux-gnu
cargo check -p zyros-memory-core --target x86_64-unknown-none
cargo test --manifest-path platform/Cargo.toml --workspace --target x86_64-unknown-linux-gnu
```

The build scripts target Linux/WSL2. On Windows, use WSL2 or GitHub Actions;
do not extract a source ZIP over an existing Git working tree or replace its
`.git` directory. Use a clean clone/branch and review `git status --short`
before committing.

### Core project rules

- Keep the kernel small and the boot path deterministic.
- Do not adopt UNIX/POSIX semantics as an architectural requirement.
- Keep boot-protocol details inside boot adapters and architecture details
  inside architecture backends.
- Do not add a universal abstraction layer before a second implementation
  or a concrete requirement exists.
- Do not reclaim active bootloader dependencies, executable modules, ACPI,
  NVS, device, reserved, or unknown memory.
- Do not modify active page tables or load a new CR3 without a separately
  reviewed design and tests. Detached operations are not active mappings.
- Keep address-space identity and lifecycle bookkeeping platform-neutral.
- Do not assume arbitrary physical addresses are mapped.
- Access only owned or explicitly borrowed frames through a validated mapping
  view, and release a frame only after all mappings and uses have ended.
- Do not put AI in the kernel or make boot depend on the internet, website,
  cloud control plane, RHELMA, or an AI model.
- Keep hosted platform crates in the separate `platform/` workspace; do not add
  them as Kernel dependencies.
- Signed messages must be verified against externally trusted identity keys;
  an embedded public key is not a trust anchor.
- Local ZyrOS policy must independently authorize operations requested by a
  RHELMA Agent.
- Every milestone must have reproducible tests, and unrun tests must not be
  reported as passing.

## Table of contents

1. [Development status](#development-status)
2. [Implementation matrix](#implementation-matrix)
3. [Architecture reference](#architecture-reference)
4. [Product strategy](#product-strategy)
5. [Roadmap](#roadmap)
6. [Release history](#release-history)
7. [Contribution guidelines](#contribution-guidelines)
8. [Limine dependency](#limine-dependency)
9. [Master Architecture](architecture/MASTER_ARCHITECTURE.md)
10. [RHELMA Integration](integration/RHELMA_INTEGRATION.md)



## Development status

**Current kernel candidate:** 0.0.80 (Phase C1.3.7 post-`IRETQ` retention diagnostic candidate based on failed C1.3.6 commit `1235ec2`; exact-commit CI pending; experimental, not a stable operating-system release)
**Previous accepted milestone:** 0.0.77 (full-capacity Buddy metadata workspace preflight; GitHub Actions #105 passed on commit `d393b41e71869a6448c478266c69fd38b6b628b1` and produced the 0.0.77 ISO (1.44 MB) and boot diagnostics (24.4 KB), per maintainer-provided result)
**Canonical status sources:** [README](../README.md), the Architecture and Roadmap sections of this manual, and [GitHub Actions](https://github.com/alimousavifard/ZyrOS/actions).

#### Platform and boot

- Kernel: freestanding Rust `no_std` / `no_main`.
- Current test target: x86-64 in QEMU.
- Current boot adapter: Limine.
- The kernel is experimental. It is not a desktop, mobile, or general-purpose operating system.

#### Implemented foundations in the source tree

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

#### Important boundaries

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

#### Not implemented

A general-purpose heap, scheduler, task/process and thread execution, system calls, filesystem, networking stack, graphics system, broad device-driver set, application runtime, and AI agent runtime are not implemented. The long-term AI coordination direction is outside the kernel and must not be required for boot.

#### How to verify current status

1. Read the Roadmap section of this manual.
2. Inspect the [latest GitHub Actions runs](https://github.com/alimousavifard/ZyrOS/actions).
3. Confirm that the relevant QEMU checks passed on the exact commit being evaluated.
4. Review the Architecture section of this manual before describing implementation boundaries.


#### 0.0.30 — complete detached kernel address space (accepted)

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

#### 0.0.31 candidate — address-space activation readiness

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


#### 0.0.32 — accepted controlled CR3 rollback probe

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


#### 0.0.33 — kernel-owned GDT/TSS and Double Fault IST1 (accepted)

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


#### 0.0.34 — explicit physical-frame zeroing (accepted)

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


#### 0.0.35 accepted — detached 4 KiB page protection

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


#### 0.0.36 accepted — detached guard-page reservations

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


#### 0.0.37 accepted — guarded shared kernel regions

- `KernelMappingRegion::with_guard_pages` can describe an optional leading and/or trailing 4 KiB guard around a contiguous mapped kernel region.
- Virtual-overlap checks include the complete reserved interval, so another kernel region cannot occupy either guard page.
- `map_into_two` reserves matching guard markers in both detached address spaces before installing region mappings. Partial guard reservation is rolled back; failed rollback marks the registry record `Inconsistent`.
- `unmap_from_two` verifies both guard markers in both roots before removing any mapped page. Only after every mapped page is removed are the paired guard markers released.
- Missing or mismatched guard markers stop unmap preflight without modifying mapped pages. Failed guard cleanup leaves the region record fail-closed.
- QEMU tests cover guarded interval overlap, marker presence in both roots, mapping rejection on a guard, mismatch preflight, successful unmap, and guard release.

Safety boundary: the guarded-region API operates only on detached roots. It does not install a live guard around the active bootstrap stack or IST1 stack, switch CR3, invalidate TLBs, enable interrupts, or enter CPL3. The project maintainer confirmed the Build and QEMU boot-test workflow succeeded on the pushed 0.0.37 commit.


#### 0.0.38 accepted — portable address-space guard accounting

- Extend the platform-neutral address-space record and `AddressSpaceInfo` with a separate guard-reservation count.
- Add checked guard add/remove operations to both the registry and exclusive record handles; reject overflow, underflow, and changes after retirement.
- Require both present mapping count and guard count to be zero before retirement or record destruction.
- Synchronize `RegisteredAddressSpace::reserve_guard_4k` and `release_guard_4k` with the portable registry only after native page-table success.
- Roll back native guard installation when registry commit fails; restore a released native marker when registry removal accounting fails.
- Verify mapping and guard counts on adapter attachment and before every registered operation.
- Extend the portable lifecycle test and registered QEMU guard-lifecycle checks to prove per-address-space guard accounting and retirement behavior.

Safety boundary: all changes remain detached. No CR3 switch, TLB invalidation, live stack guard, external interrupt enable, CPL3 transition, or production process-isolation claim is introduced.


#### Accepted milestone: 0.0.47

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


#### 0.0.44 accepted — local TLB invalidation planning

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


#### 0.0.45 accepted — CPU feature and topology discovery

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


#### 0.0.46 accepted — allocator identity and ELF segment hardening

- Physical-frame allocator IDs are allocated from a monotonically increasing
  atomic counter instead of being derived from the reuse-workspace pointer.
- ID allocation fails closed on exhaustion and does not wrap.
- A boot-time regression test uses two empty workspaces with the same aligned
  dangling pointer and verifies cross-allocator token rejection.
- CI rejects ELF `PT_LOAD` segments that are both writable and executable.
- The boot banner reads the version from Cargo package metadata.
- GitHub Actions #62 passed on commit `b8da991` (maintainer-provided result).

#### 0.0.47 accepted — exclusive physical-memory domain ownership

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


#### Accepted milestone: 0.0.48 — bootstrap-stack watermark and canary-zone diagnostics

- The assembly entry trampoline fills all 64 KiB of the bootstrap stack with a
  known pattern before switching RSP.
- A volatile scan measures conservative high-water usage and checks the
  256-byte bottom canary zone.
- At least 2 KiB of headroom is required before reclaim and activation preflight.
- GitHub Actions #64 passed on commit `7183275` (maintainer-provided result).

Safety boundary: the canary and watermark are software diagnostics, not an
unmapped hardware guard page.

#### Accepted milestone: 0.0.49 — platform-neutral memory-core extraction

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


#### Accepted milestone: 0.0.50 — fixed-capacity buddy allocator primitive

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

#### Accepted milestone: 0.0.51 — multi-zone buddy composition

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


#### Accepted milestone: 0.0.52 — memory-map-to-zone planning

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


#### Accepted milestone: 0.0.53 — Buddy/PMM integration validation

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


#### Accepted milestone: 0.0.54 — Buddy plan geometry hardening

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


#### Accepted milestone: 0.0.55 — physical-address reachability zones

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


#### Accepted milestone: 0.0.56 — bounded DMA physical-allocation constraints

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

#### Accepted milestone: 0.0.57 — DMA buffer ownership lifecycle

- [x] Add move-only CPU-owned and device-owned DMA buffer states.
- [x] Validate the complete Buddy physical range against DMA placement
      constraints and preserve the original token on failure.
- [x] Record device identity and transfer direction.
- [x] Expose a borrowed, non-copyable device view.
- [x] Require an unsafe completion transition before CPU ownership returns.
- [x] Pass GitHub Actions #73 on commit `7f3218d` (maintainer-provided result).

Safety boundary: ownership state only; no hardware cache operations, IOMMU,
bus translation, pinning, or device programming is implemented.

#### Accepted milestone: 0.0.58 — DMA platform mapping contracts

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


#### Accepted milestone: 0.0.59 — DMA mapping failure and recovery contracts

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


#### Accepted milestone: 0.0.60 — Direction-aware DMA synchronization semantics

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


#### Accepted milestone: 0.0.61 — DMA mapping lifecycle state machine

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

#### Accepted milestone: 0.0.62 — Boot contract-test modularization and implementation traceability

- Move the seven kernel-side portable contract-test functions and their
  synthetic memory-map fixtures into `src/boot/contract_tests.rs`.
- Preserve their existing test call order, boot-time execution, and diagnostic
  markers; this is a structural refactor, not a reduction in test coverage.
- Move normalized boot memory-map serial reporting into
  `src/boot/diagnostics.rs`.
- Add the Implementation matrix section of this manual to distinguish boot-path integration,
  detached implementations, host-tested contracts, and missing subsystems.
- Add a CI check for version/status/release-note consistency and whitespace.
- GitHub Actions #81 passed on commit `522f022` (maintainer-provided result).

#### Accepted milestone: 0.0.63 — Live Buddy zone-planning audit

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


#### Accepted milestone: 0.0.64 — PMM accounting and token quiescence

- Add a read-only PMM accounting snapshot with the invariant
  `issued_frames == allocated_frames + reusable_frames`.
- Report never-issued frames and detect counter/workspace inconsistencies.
- Add host tests for initial, allocated, returned, and reused frame states.
- Extend the PMM/planner integration test with a quiescent accounting check.
- Add QEMU boot checks for both quiescent and live-token states.
- GitHub Actions #84 passed on commit `b856677` and produced the 0.0.64 ISO
  (1.42 MB) and boot diagnostics (23.2 KB), per maintainer-provided result.

#### Accepted milestone: 0.0.65 — Checked PMM-to-domain handoff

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

#### Accepted milestone: 0.0.66 — Exact source-derived Buddy zone-plan validation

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

#### Accepted milestone: 0.0.67 — Exclusive Buddy zone claims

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

#### Accepted milestone: 0.0.68 — Domain-bound multi-zone Buddy manager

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

#### Accepted milestone: 0.0.69 — Buddy metadata and multi-zone accounting audit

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

#### Accepted milestone: 0.0.70 — Frame-granular claimed Buddy allocation API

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


#### Current candidate: 0.0.71 — Common physical-frame backend contract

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


#### 0.0.72 accepted — generic kernel frame provider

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


#### 0.0.73 accepted — generic detached page-table backend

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


#### Latest accepted validation note

Maintainer-reported GitHub Actions #138 passed on the exact 0.0.80 source
commit `f554f0631d45e1177cc3a04080856b60b3fcd463`, producing the 0.0.80 ISO
and boot diagnostics. Normal, Exception, IST1, CR3 Rollback and HHDM NX
Rollback QEMU profiles passed. The accepted C1.3.4 HHDM NX rollback result at
CI #136 restored all 16 original PTEs after a forced failure following five
local invalidations, executed all 16 rollback invalidations, verified the
original alias audit, and then repeated the successful NX commit. Production
CR3 readiness remains `NO-GO`.

The C1.3.5 continuation milestone was subsequently accepted at CI #138.
The C1.3.6 candidate based on commit `1235ec2` then passed build and the first
three QEMU boot profiles, but failed its post-`IRETQ` candidate-retention audit.
The diagnostics available from that run confirm old-CR3 restoration and
continuation through `IRETQ`, but do not expose the individual predicate values.
C1.3.7 therefore adds per-condition serial diagnostics without changing any
acceptance predicate. Production CR3 activation remains NO-GO; candidate
frames remain retained, and system-wide W^X, remote TLB shootdown and SMP
safety remain unproven.

## Implementation matrix

**Source baseline:** 0.0.80 Phase C1.3.4 accepted at commit `7ae073619ba815432c6a5ceefbc3595268fd47b3`; GitHub Actions #136 passed
**Current kernel candidate:** 0.0.80 (Phase C1.3.7 post-`IRETQ` retention diagnostics pending exact-commit CI; experimental; the Kernel is not a stable OS)
**Purpose:** distinguish implementation in source from integration and validation
level. A type, API, or unit test does not by itself mean a capability is active
in the normal kernel boot path.

#### Status definitions

| Status | Meaning |
|---|---|
| **Boot-integrated** | The normal kernel boot path initializes or uses the capability. |
| **QEMU-tested / detached** | The capability is exercised in QEMU, but its candidate resources remain detached from the active machine state. |
| **Host-tested contract** | Portable behavior is implemented and tested on the host; no hardware backend or normal boot integration is implied. |
| **Test-only** | A dedicated test build or controlled probe exercises a limited transition; it is not the normal runtime path. |
| **Not implemented** | No implementation is present in the current source baseline. |

#### Kernel and boot

| Area | Current implementation | Status | Boundary / missing proof |
|---|---|---|---|
| Boot protocol | Limine x86-64 adapter validates memory-map and HHDM responses. | Boot-integrated | Limine is the current development adapter, not a permanent portability commitment. |
| Boot information | Normalized regions and HHDM offset copied into a ZyrOS-owned snapshot; consumed Limine response pointers are cleared. | Boot-integrated; QEMU-tested | Snapshot capacity and protocol validation remain bounded. |
| Bootstrap stack | Assembly entry trampoline switches to a ZyrOS-owned 64 KiB stack before Rust entry. | Boot-integrated; QEMU-tested | Stack watermark/canary checks cover the current bootstrap path. |
| CPU discovery | Read-only CPUID identity, features, and topology capture. | Boot-integrated; QEMU-tested | APIC/x2APIC are not initialized and secondary processors are not started. |
| Exceptions | IDT for vectors 0–31, serial diagnostics, kernel-owned GDT/TSS, Double Fault IST1. | Boot-integrated; QEMU-tested | External interrupts remain disabled; this is not a complete interrupt subsystem. |

#### Memory management

| Area | Current implementation | Status | Boundary / missing proof |
|---|---|---|---|
| Physical frame allocator | Reservation-aware `PhysicalFrameAllocator` with explicit move-only frame tokens, bounded release/reuse, explicit zero-fill through the HHDM, read-only accounting, and a checked PMM-to-domain handoff API. | Boot-integrated; 0.0.64 accounting accepted; 0.0.65 handoff accepted; 0.0.66 plan validation accepted; 0.0.67 exclusive Buddy claims accepted; 0.0.68 multi-zone manager accepted | The handoff rejects inconsistent accounting or live PMM tokens and returns the original allocator on failure. Its unsafe caller must separately prove mappings, aliases, shared references, and DMA/device users are gone. The normal boot path still uses PMM; the handoff API is not wired to the global kernel inventory. Allocations are not automatically zeroed. |
| Buddy allocator | Fixed-capacity Buddy zones, domain-bound claims, multi-zone global best-fit allocation, token-routed release, per-zone metadata audit, overflow-checked aggregate audit, order-zero frame-token adapter, and two-phase prepared multi-zone manager. | Host-tested commit contract; QEMU synthetic contract; Phase C1.0 ownership commit and order-zero runtime proof accepted in CI #127; C1.1 adds simultaneous order 0–3 runtime stress, alignment, disjointness and coalescing checks | The committed manager remains on the bootstrap stack and is not yet a synchronized system-wide allocator API. Production CR3 activation remains a separate NO-GO decision. |
| Zone planner | Converts the PMM map and reservation ledger into aligned power-of-two plans; validates the exact ordered plan set and PMM frame inventory after handoff; reports aggregate per-zone bitmap, free-block, claim-workspace, and raw-byte requirements. | C1.0 final plan validation and 57-zone commit accepted in CI #127; C1.1 emits and verifies the full per-zone geometry against the batch and committed manager totals | `MemoryZonePlan` remains descriptive and copyable. Metadata requirements are sizing evidence, not storage or an ownership claim. External CPU/device quiescence remains an unsafe handoff precondition. |
| Physical-frame backend contract | Static `PhysicalFrameBackend` interface with associated move-only tokens and errors; common frame accounting; implementations for PMM and detached claimed Buddy. | Implemented and exercised by the accepted 0.0.72 provider milestone; exact-commit CI #95 passed | Does not switch the active boot allocator, provide synchronization, map or zero frames, maintain TLBs, or establish DMA/device quiescence. Backend access remains exclusive. |
| Kernel frame provider | `KernelFrameProvider<B>` wraps any `PhysicalFrameBackend`; validates accounting and frame geometry; routes release through the issuing backend; exposes explicit unsafe HHDM zero-fill. | Provider accepted in 0.0.72; HHDM admission accepted in 0.0.75 (#99); Buddy-backed detached page-table experiment accepted in CI #103; complete-set Buddy preflight accepted in CI #126; C1.0 ownership commit pending exact-commit CI | The provider is generic over PMM and claimed Buddy. C1.0 does not yet publish a synchronized system-wide provider; no SMP synchronization or DMA/device ownership is provided. |
| Page-table inspection | Read-only inspection and translation of the active x86-64 page-table hierarchy. | Boot-integrated; QEMU-tested | Inspection does not modify active mappings. |
| Detached page tables | Candidate hierarchy construction, mapping, independent walking, permission checks, guard markers, unmapping, and empty-workspace handoff. `DetachedPageTable` accepts generic `PhysicalFrameToken` workspace tokens while retaining PMM `PhysicalFrame` as its default. | 0.0.73 accepted; 0.0.75 HHDM admission accepted #99; 0.0.76 Buddy-token-backed detached construction/map/unmap/reclaim accepted in CI #103 | The experiment uses a dedicated 16-frame KernelImage-reserved test pool. It does not prove integration with the global allocatable-memory Buddy inventory, activate the candidate root, or change CR3. |
| Address-space registry | Bounded lifecycle records, mapping/guard/branch accounting, leases, and detached destruction flows. In 0.0.74, `RegisteredAddressSpace<T>` can begin a backend-neutral retirement transaction and release its table-token workspace through the issuing backend. | 0.0.74 accepted; GitHub Actions #98 passed | Caller must prove the root was never activated and tokens belong to the exact backend. This does not establish process isolation or own all mapped data frames. |
| CR3 transition | Controlled candidate-root switch followed by exception-triggered rollback in a dedicated build. | Test-only | Not enabled in normal boot; not a production activation path. |
| TLB management | Capability-gated local invalidation planning and execution. | QEMU-tested | No remote TLB shootdown or SMP synchronization. |

#### DMA and device access

| Area | Current implementation | Status | Boundary / missing proof |
|---|---|---|---|
| DMA placement constraints | Physical alignment, address ceilings, boundary, and maximum-size constraints for Buddy allocations. | Host-tested contract | No pinning, bus translation, or device programming. |
| DMA ownership lifecycle | CPU/device ownership tokens and explicit completion contract. | Host-tested contract | Driver assertions do not independently prove hardware quiescence. |
| DMA platform mapping | Distinct physical and bus address domains; map/sync/unmap platform contract with failure recovery. | Host-tested contract | No IOMMU or architecture-specific mapping implementation. |
| DMA lifecycle state | `Mapped`, `DeviceReady`, `InFlight`, `DeviceComplete`, and `CpuVisible` checked transitions. | Host-tested contract | No physical DMA engine, cache-maintenance backend, or real device driver. |
| PCI/device model | No production device discovery or driver framework is present. | Not implemented | A first driver should be introduced only after memory and interrupt contracts are ready. |

#### Execution and system services

| Area | Current implementation | Status | Boundary / missing proof |
|---|---|---|---|
| Heap allocator | No general-purpose kernel heap. | Not implemented | Current memory primitives are bounded and allocation-free. |
| Scheduler / threads | No scheduler, context switching, or kernel-thread runtime. | Not implemented | Single-CPU boot smoke tests only. |
| Processes / user mode | No process model, CPL3 transition, or user address-space isolation. | Not implemented | Detached address-space APIs are not process isolation. |
| System calls / IPC | No syscall ABI or inter-process communication layer. | Not implemented | Requires an execution and privilege model first. |
| Storage / filesystem | No block driver or filesystem implementation. | Not implemented | VirtIO Block is a possible future integration target, not present functionality. |
| Networking | No network driver or network stack. | Not implemented | Product/control-plane networking remains outside the kernel until implemented. |
| Graphics / desktop | No graphics stack or desktop environment. | Not implemented | ZyrOS is not currently a desktop/mobile operating system. |

#### Immediate engineering gates

1. Keep PMM as the bootstrap allocator until the 0.0.81 late-boot gate proves
   PMM quiescence, external CPU/device quiescence, complete source-plan coverage,
   reserved metadata backing, and successful full-set preparation. Commit the
   global Buddy manager exactly once; before commit, failures may restore PMM;
   after commit, PMM rollback is forbidden.
2. Complete a production-grade Address Space activation design before normal
   boot changes CR3. Include kernel mapping coverage, exception rollback,
   TLB behavior, and a clear single-CPU/SMP contract.
3. Add interrupt-controller and timer foundations before introducing a
   scheduler or claiming multi-processor support.
4. Add a hardware-backed DMA implementation only with a concrete device,
   cache-coherency rules, bus-address handling, and teardown tests.
5. Keep product readiness claims separate from kernel research milestones.


#### 0.0.64 accepted boundary

`PhysicalFrameAccounting` is a read-only consistency and PMM-token-quiescence
audit. GitHub Actions #84 passed on commit `b856677` and produced the 0.0.64 ISO
and boot diagnostics. The snapshot itself is not an ownership-transfer token.

#### 0.0.65 accepted boundary

The unsafe `PhysicalFrameAllocator::into_handoff_domain` operation consumes a
PMM only when accounting is consistent and no PMM-issued frame tokens remain
outstanding. Failure returns the original allocator for recovery. Success moves
the one-shot domain claim, memory-map source, reservation source, and frame size
into `PhysicalMemoryHandoffDomain`, which can regenerate zone plans or return
its parts for PMM reconstruction. Host integration tests exercise plan parity
and a sequential PMM-to-domain-to-Buddy test using synthetic, never-mapped
ranges. GitHub Actions #85 passed on commit `6b51683`.

This is not yet a production Buddy handoff. External mappings, direct-map
aliases, shared-frame references, DMA/device quiescence, metadata backing, and
single-use zone-plan consumption remain explicit safety obligations. The normal
boot path continues to use the PMM; Buddy is not activated there.


#### 0.0.66 accepted boundary

The accepted 0.0.66 milestone validates the complete ordered Buddy plan slice
against the exact source map and reservation ledger retained by the PMM handoff
domain, then checks that its frame inventory matches the PMM accounting total.
It distinguishes a wrong descriptor, a wrong plan count, and an accounting
mismatch. GitHub Actions #86 passed on commit `5e86916` and produced the 0.0.66
ISO and boot diagnostics. Validation itself remains read-only and does not
prevent duplicate plan consumption. The normal boot path remains PMM-backed.

#### 0.0.67 accepted boundary

The candidate adds one active claim set per handoff domain, a caller-owned
atomic claim bitset, move-only per-plan claims, and a `ClaimedBuddyAllocator`
wrapper. The API rejects duplicate claims, validates plans before claiming,
releases a claim when Buddy construction fails, and commits the one-shot domain
owner after successful construction. PMM rollback is refused after commitment.
This candidate does not yet build a multi-zone claimed manager or activate Buddy
in normal boot. External mappings, aliases, shared references, DMA activity, and
device accesses remain obligations of the unsafe PMM-to-domain handoff caller.


#### 0.0.69 accepted boundary

The accepted Buddy audits are read-only diagnostic operations. They do not make
the manager thread-safe, activate Buddy in normal boot, perform DMA
synchronization, or prove that mappings and device references have been retired.
The QEMU test uses a synthetic map and never dereferences physical addresses.
GitHub Actions #90 passed on commit `57e06e0` and produced the 0.0.69 ISO plus
boot diagnostics, per maintainer-provided result.


#### 0.0.71 candidate boundary

`PhysicalFrameBackend` is a static frame-granular contract implemented by the
reservation-aware PMM and the detached claimed multi-zone Buddy manager. Its
associated token and error types preserve backend-specific ownership; failed
release errors return the original token. The normalized accounting snapshot
compares frame size, total inventory, live allocations, and immediately
available frames. PMM availability includes never-issued and reusable frames;
Buddy availability is its free-frame count. Host and QEMU contract tests run
the same generic allocate/audit/release flow against both backends using
synthetic ranges for QEMU. The normal boot allocator remains PMM. The interface
is not synchronization and does not map, zero, pin, or dereference frames,
maintain TLBs, establish DMA coherency, or prove external device quiescence.
Exact-commit CI for 0.0.71 remains pending.


#### 0.0.72 accepted boundary

The generic kernel frame provider is an adapter over the already-tested backend
contract. The QEMU test exercises one real PMM frame through the active HHDM and
verifies accounting restoration. The generalized `FrameWindow` borrows the
backend-specific token exclusively while the window is alive. Zero-fill remains
unsafe and requires the caller to prove HHDM coverage, matching physical-domain
identity, token provenance, and the absence of concurrent aliases or device use.

GitHub Actions #95 passed on commit `5ac8b3a` and produced the 0.0.72 ISO
and boot diagnostics, per maintainer-provided result. The provider QEMU test
uses a real PMM frame through the active HHDM. At this milestone,
`DetachedPageTable` and `RegisteredAddressSpace` still use PMM `PhysicalFrame`
tokens. Buddy remains detached and is not assumed to be covered by the active
HHDM.


#### 0.0.73 accepted boundary

`DetachedPageTable` is parameterized over `T: PhysicalFrameToken`, with the
PMM `PhysicalFrame` retained as the compatibility default. Construction, owned
4 KiB mapping, and mapping verification accept the backend token type. The
empty-workspace validation and consuming handoff return tokens to the caller
without releasing them; `KernelFrameProvider::free_frame_workspace` routes
release through the issuing backend and preserves the failing token and slot
index. The compile-time probe checks the generic API, while the QEMU runtime
contract still exercises PMM tokens covered by the active HHDM.

Buddy-backed page-table construction is not yet a runtime-tested path. The
unsafe generic builder relies on caller proof of backend identity, frame
geometry, physical-domain identity, and HHDM coverage. `RegisteredAddressSpace`
and its retirement transaction remain PMM-specific. The normal boot allocator
remains PMM; Buddy is not activated. Run #96 stopped in metadata/whitespace
validation because of the obsolete tracked `ZyrOS_0.0.72.patch`; the issue was
resolved before Run #97. The maintainer reported that #97 passed and produced
the 0.0.73 ISO and boot diagnostics.



#### 0.0.74 accepted boundary

`RegisteredAddressSpace<T>` now supports backend-neutral detached teardown.
The teardown transaction checks registry and page-table state, audits the
selected backend, preflights bounded release capacity, and retains the exact
backend borrow and retryable frame tokens until reclamation completes. GitHub
Actions #98 passed on commit `1488371e73c77129957492f41c683a981425448d` and
produced the 0.0.74 ISO and boot diagnostics, per maintainer report. PMM remains
the normal-boot allocator; Buddy is still detached.

#### 0.0.75 accepted boundary

`audit_buddy_hhdm_admission` recomputes the Buddy zone summary from the
PMM-owned normalized memory map and reservation ledger, then exhaustively
audits the active and detached HHDM translations for the allocatable memory
ranges. GitHub Actions #99 passed on commit
`4a85e00cbc3da1cb370b04f05017a53d221fd04e` and produced the 0.0.75 ISO and boot
diagnostics, per maintainer report. This is admission evidence: it does not
claim the global Buddy zones, activate Buddy for normal boot, switch CR3, or
prove TLB/SMP/device quiescence.


## Architecture reference

### ZyrOS — Architecture Notes (0.0.81 Phase B accepted; Phase C candidate)

#### Current milestone

The accepted 0.0.77 milestone added a checked metadata-capacity summary to the
source-derived Buddy zone planner. GitHub Actions #105 passed on the exact
commit and produced the 0.0.77 ISO and boot diagnostics.

The accepted 0.0.79 source commit `4f8660288f0e030533ea1b0784a9bd385bca9b9f` passed maintainer-reported GitHub Actions #113. It constructed and audited every source-derived Buddy zone, ran a dedicated Buddy allocation/reclamation experiment, restored PMM, and passed the four QEMU scenarios.

The accepted 0.0.80 source commit `f39187f6e2de6143121f605f9431e2a164431b6c` passed GitHub Actions #114 and introduced the two-phase `PreparedClaimedBuddyZoneManager` contract.

The accepted 0.0.81 Phase B source commit `d3802279f8286e72ac875e9a62cb53ab219656d9` passed GitHub Actions #122. Its normal, IST1, exception, and CR3-rollback QEMU profiles all reached their expected terminal states. The diagnostics report 55 source-derived zones and 64,804 4 KiB frames. All 55 prepared slots were simultaneously live and audited; `PreparedClaimedBuddyZoneManager::new` accepted the complete batch. Prepared and committed descriptors each require 8,800 bytes (`160 × 55`) from separate 65,536-byte arenas. Free-block metadata requires 64,804 slots and the bitmap requires 1,048 words. The boot then dropped the uncommitted prepared batch and restored PMM (`manager_preflight=1 committed=0 restored=1`).

The same diagnostics confirm the dedicated Buddy page-table experiment allocated four table frames from a reserved 16-frame test zone and returned all four. Its active Limine HHDM alias reports 16 writable and 16 executable pages. The source explicitly permits reporting this executable active alias because Limine may supply RWX HHDM mappings; the detached candidate allocatable HHDM is separately audited RW/NX. This remains a permission-hardening item before production use of that access path.

Production CR3 readiness remains `NO-GO` with one blocker: the normal boot has not verified the rollback mechanism. The dedicated rollback profile did restore the old CR3 after its controlled fault, but that test-only path is not a production readiness certificate.

The Phase C candidate adds a final PMM token-quiescence checkpoint after every PMM-backed consumer has completed. This is necessary because the earlier `[PMM-AUDIT] quiescent=1` occurs before subsequent PMM allocations in the boot test sequence. The late checkpoint verifies consistent accounting, zero outstanding tokens, cleared Buddy claim bits, and disabled interrupts. It still does not prove the absence of every external mapping, alias, DMA/device user, or CPU client; those remain separate unsafe handoff preconditions. No ownership commit is performed in Phase C0.

The detailed design remains in `architecture/ZYROS_0.0.81-GLOBAL-BUDDY-RUNTIME-INTEGRATION.md`, ADR-019 and ADR-020. The current candidate does not enable CR3 activation, SMP, DMA, a scheduler, or a general heap.

0.0.34 added explicit physical-frame zeroing through the HHDM without
changing allocator ownership or active paging state. The accepted 0.0.35
milestone adds verified permission changes to detached 4 KiB page-table leaves.
The maintainer reports that 0.0.36 passed Build and QEMU boot-test CI; it adds
detached guard-page markers and reclamation without modifying active roots.
The accepted 0.0.37 milestone composes those markers with shared kernel-region
transactions across two detached address spaces. The accepted 0.0.38 milestone
extends the portable address-space lifecycle record to account for both present
mappings and non-present guard reservations. The accepted 0.0.39 milestone
adds an independently synchronized count of active intermediate page-table
frames below each detached root. The accepted 0.0.40 milestone adds a checked,
explicit reclamation handoff for a fully empty detached page-table frame
workspace. The accepted 0.0.41 milestone adds registered detached address-space
destruction with a retryable page-table-frame reclamation transaction. The
accepted 0.0.42 milestone adds a bounded shared-physical-frame reference
registry. The accepted 0.0.43 milestone connects that registry to registered detached
address spaces through explicit 4 KiB shared-map and shared-unmap operations.
Each successful mapping returns a non-copyable reference token that the caller
must retain until unmapping. These operations do not switch CR3, invalidate
TLBs, or provide SMP synchronization. The accepted 0.0.44 milestone adds a separate capability-gated local TLB
invalidation planner/executor; it does not wire invalidation into detached
mapping APIs or provide remote shootdown. The accepted 0.0.45 milestone adds
read-only CPUID identity, feature, and topology discovery without enabling
APIC/x2APIC. The accepted 0.0.46 milestone hardens physical-frame allocator
identity and adds an ELF load-segment W+X policy check in CI; GitHub Actions #62
passed on commit `b8da991`. The accepted 0.0.47 milestone introduces a
non-cloneable physical-memory domain claim consumed by one allocator; GitHub
Actions #63 passed on commit `db3d6dd`. The accepted 0.0.48 milestone adds bootstrap-stack watermark and canary-zone
diagnostics without modifying active page tables; GitHub Actions #64 passed on
commit `7183275` (maintainer-provided result). The accepted 0.0.49 milestone extracts
platform-neutral memory primitives into a separate `no_std` crate and adds
host-side unit tests; GitHub Actions #65 passed on commit `63ad8f2` (maintainer-provided result). The accepted 0.0.50 milestone adds an independent fixed-capacity buddy allocator primitive; GitHub Actions #66 passed on commit `7cbc801` (maintainer-provided result). The accepted 0.0.51 milestone composes multiple independent buddy zones; GitHub Actions #67 passed on commit `113b01c` (maintainer-provided result). The accepted 0.0.52 milestone adds a platform-neutral planner that decomposes validated memory-map ranges into aligned buddy-zone descriptors while excluding active reservations; GitHub Actions #68 passed on commit `c362b64` (maintainer-provided result). The accepted 0.0.53 milestone adds a plan-to-buddy constructor bridge, bounded metadata sizing, and sequential host-side parity tests between the reservation-aware PMM and Buddy zones; GitHub Actions #69 passed on commit `b37b6d9` (maintainer-provided result). The accepted 0.0.54 milestone binds the exact frame size into every zone plan and adds class-preserving BuddyZone construction; GitHub Actions #70 passed on commit `b0a5924` (maintainer-provided result). The accepted 0.0.55 milestone adds address-reachability band planning and allocation filters; GitHub Actions #71 passed on commit `03588c5` (maintainer-provided result). The accepted 0.0.56 milestone adds bounded DMA physical-allocation constraints; GitHub Actions #72 passed on commit `25d55ff` (maintainer-provided result). The accepted 0.0.57 milestone adds a platform-neutral DMA buffer ownership lifecycle contract; GitHub Actions #73 passed on commit `7f3218d` (maintainer-provided result). The accepted 0.0.58 milestone separates physical and bus-address domains and defines an unsafe platform DMA operations contract. The accepted 0.0.59 milestone hardens mapping and synchronization failure semantics; GitHub Actions #75 passed on commit `a3d2657` (maintainer-provided result). The accepted 0.0.60 milestone makes transfer-direction cache synchronization requirements explicit; GitHub Actions #76 passed on commit `c5bdfb5` (maintainer-provided result). The accepted 0.0.61 milestone introduces an explicit DMA mapping lifecycle state machine; GitHub Actions #78 passed on commit `95a4bd9` (maintainer-provided result). The accepted 0.0.62 milestone extracts boot contract tests and boot diagnostics into dedicated modules and adds an implementation-status matrix. GitHub Actions #81 passed on commit `522f022` (maintainer-provided result). This refactor does not change the active memory-management path.

The kernel currently boots through a Limine boot adapter on the x86-64 QEMU
development target. The adapter validates the memory-map and HHDM responses,
then copies their useful values into a ZyrOS-owned boot snapshot. The memory
core and physical frame allocator consume only that normalized snapshot and
retain no Limine response pointers.

#### What exists now

- A freestanding `no_std`, `no_main` Rust kernel.
- Limine protocol markers and base revision 5, isolated in the boot layer.
- A linker script with separate page-aligned ELF load segments; the Limine
  request page is writable so the bootloader can populate response pointers
  without sharing a page with executable code.
- A minimal 16550-compatible COM1 serial writer in the x86-64 backend.
- A QEMU debug-console marker for early boot diagnostics.
- Read-only CPUID identity and feature discovery for the bootstrap logical processor, including APIC/x2APIC capability and topology leaves 0x1F/0x0B with a legacy fallback. This inventory does not enable an interrupt controller or start secondary processors.
- A private Limine-specific boot adapter that validates the memory-map and
  HHDM response revisions, pointer alignment/ranges, nested memory-map entry
  pointers, lengths, address overflow, ordering, overlap, and reclaimable-range
  alignment.
- ZyrOS-owned `MemoryRegion`, `MemoryRegionKind`, and `MemoryRegionSource`
  definitions in the platform-neutral memory core.
- Translation of Limine numeric region types into ZyrOS-owned region kinds.
  Unknown source-specific values are preserved as `Unknown(value)` and are
  never considered allocatable.
- A one-shot `BootInfoSnapshot` that copies up to 1024 normalized memory
  regions into kernel-owned BSS and retains the HHDM offset as a scalar. No
  Limine response or entry pointer escapes the boot capture function.
- A minimal IDT with 32 exception gates. Gate selectors use the active CS
  value; ZyrOS does not install a new GDT in this milestone.
- Assembly exception stubs normalize error-code and no-error-code stack layouts
  before calling a non-returning Rust diagnostic handler.
- A separate `qemu-exception-test` build that deliberately triggers `INT3`
  (vector 3); the normal kernel does not deliberately raise exceptions.
- A physical frame allocator that depends only on `MemoryRegionSource`, a
  supplied `FrameSize`, and caller-owned reuse metadata; it does not import
  boot-protocol or CPU-specific types.
- Move-only `PhysicalFrame` ownership tokens. `free_frame` consumes a token,
  verifies that it belongs to the allocator, and returns it to the bounded reuse
  workspace without mapping or touching the frame contents.
- A checked detached page-table reclamation handle. It consumes an empty
  detached builder only after verifying zero mappings, zero guards, no active
  intermediate branches, an empty root, allocator ownership for every token,
  and sufficient bounded reuse capacity. The handle explicitly returns the root
  and all workspace frame tokens to the PMM; mapped data frames remain caller-owned.
- A QEMU smoke test that allocates, releases, reuses, and reallocates three
  distinct physical frames, plus a synthetic test for a full reuse workspace.
- A copied HHDM offset in `BootInfoSnapshot` and an x86-64 direct-map view that
  performs bounded volatile reads/writes and explicit full-frame zero-fill on an
  allocated `Usable` frame. The QEMU test seeds and verifies every byte. This
  consumes the bootloader's existing mapping; it does not create or modify
  page tables. Allocator-issued frames are not automatically zeroed.
- Architecture-neutral virtual-memory descriptors: `VirtualAddress`,
  `PhysicalAddress`, `PageSize`, `PagePermissions`, and `PageMapping`.
- Validation of page-size shape, address alignment, address-range overflow,
  non-empty permissions, and the common writable-plus-executable prohibition.
- A read-only x86-64 active page-table inspector that reads CR3, detects four- or
  five-level paging, walks 4 KiB/2 MiB/1 GiB mappings, and reports effective
  writable/executable/user permissions.
- A detached x86-64 page-table builder that uses a caller-provided bounded pool
  of allocator-owned 4 KiB table frames. It creates supervisor-only 4 KiB leaves
  and borrowed 2 MiB leaves, shares existing intermediate tables, and allocates
  new table branches only when needed. A caller-owned activity bitmap tracks
  active table frames. `unmap_4k` and `unmap_2m` remove leaves, then reclaim empty
  intermediate tables toward—but never including—the root. Reclaimed slots can
  be reused by later mappings. The independent walker verifies byte-address
  translations, effective permissions, unmapped pages, duplicate-map rejection,
  workspace exhaustion, and non-canonical addresses. It does not activate the
  hierarchy or modify the current CR3.
- QEMU checks that the active HHDM maps an allocated frame to its expected
  physical address, the kernel entry is executable and supervisor-only, and
  detached multi-mapping translations preserve offsets and effective
  permissions. Duplicate mappings and insufficient table-frame workspace are
  rejected. QEMU also removes all test mappings, checks mapping counters and
  missing-page behavior, verifies all empty intermediate tables are reclaimed,
  and reuses the reclaimed frames for a fresh mapping. No active page-table
  entry is modified.

#### Memory boundary

The memory core has one deliberately small input contract:

```rust
pub trait MemoryRegionSource {
    fn region_count(&self) -> usize;
    fn region_at(&self, index: usize) -> Option<MemoryRegion>;
}
```

A boot adapter or another future source can implement this contract. The
current Limine adapter is one implementation, not part of the memory core.

The architecture backend supplies the frame granularity. The current x86-64
backend uses 4 KiB base frames. A future architecture may select a different
supported granularity without changing the memory-region model or the allocator
algorithm.

`FrameSize` and `PageSize` are deliberately separate concepts. A physical
allocator issues allocation units; a mapping descriptor describes the granularity
of one virtual mapping. A backend must ensure that the physical range actually
covers the requested mapping size and that the hardware supports that page size.

The HHDM offset remains in the Limine boot adapter. The x86-64 backend turns
that offset into a bounded view over allocated usable frames. The generic memory
core does not know the HHDM ABI or page-table layout.

The virtual-memory contract uses ZyrOS-owned address and permission types. It
validates mapping descriptions but does not determine canonical-address rules,
physical address width, supported page sizes, cache attributes, or hardware page
table bits. Those checks belong to the architecture backend. Constructing a
`PageMapping` does not install a mapping or transfer ownership of physical memory.

The x86-64 inspector is deliberately read-only. It consumes the active CR3
hierarchy and the current Limine HHDM; it does not own the bootloader's page
tables, change CR3, or invalidate TLB entries.

The detached page-table builder is the first ZyrOS-owned page-table writer. It
writes only to allocator-owned table frames through the active HHDM. It constructs
4 KiB leaves and borrowed 2 MiB leaves in a separate hierarchy. Intermediate
tables are shared when mappings occupy the same virtual-address branch; new
branches consume frames from a caller-provided bounded pool. A parallel
caller-owned activity bitmap tracks which table-frame slots are currently
reachable. `unmap_4k` and `unmap_2m` clear their leaf entries and reclaim empty
intermediate tables from the leaf toward the root. The root is retained.
Reclaimed table frames remain owned by the builder's workspace and may be reused
for later mappings; backing physical memory remains owned by the caller and is
not freed by unmapping. The independent walker checks 4 KiB and 2 MiB
translations and effective permissions. A request that needs more table frames
than the pool contains is rejected before a new parent branch is published. It
does not activate the hierarchy, change CR3, invalidate TLBs, or alter any
active Limine mapping.

#### Address-space lifecycle boundary

The platform-neutral memory core now includes an `AddressSpaceRegistry` backed
by caller-provided `AddressSpaceSlot` storage. It assigns monotonically
increasing IDs, tracks `Building`, `Ready`, and `Retired` states, records
mapping-count changes reported by a backend, refuses retirement while mappings
remain, and allows a retired record to be destroyed. Registry slots can be
reused, but IDs are not. The QEMU smoke test covers bounded capacity, ID
monotonicity, mapping-count underflow, state-transition validation, retirement
guards, destruction, and slot reuse.

This is lifecycle bookkeeping only. It does not create or own page tables,
switch CR3, invalidate TLBs, release backing frames, or prove that reported
mapping counts match hardware state. An architecture backend must report a
mapping change only after the corresponding mapping operation succeeds.

No universal page-table backend trait is introduced. A second architecture
implementation will justify a shared interface only when a concrete need exists.

This milestone does not introduce a generic plugin system, a universal HAL,
or a new boot framework.

#### Physical frame allocator constraints

- Only regions normalized as `MemoryRegionKind::Usable` are eligible.
- Physical address zero is skipped.
- Region starts are rounded up and region ends down to the supplied frame size.
- Bootloader-reclaimable, ACPI-reclaimable, ACPI NVS, reserved, bad memory,
  executable/modules, framebuffer, reserved-mapped, and unknown regions remain
  unavailable.
- The allocator issues frames from usable regions and can reuse released
  frames from caller-provided metadata storage.
- The reuse workspace is bounded. If it is full, a failed release returns the
  still-owned frame token to the caller.
- `PhysicalFrame` is a move-only ownership token; its address is exposed for
  platform code, but it is not a dereferenceable virtual pointer.
- The caller must ensure all uses and mappings have ended before releasing a
  frame. The allocator does not map, clear, or dereference frame contents.
- The allocator takes ownership of its normalized memory-region source (the
  non-Copy boot snapshot cannot back a second PMM) and exclusively borrows the
  caller-owned reuse workspace and immutable reservation source. It does not
  reclaim or overwrite bootloader-owned structures.
- Ownership tokens carry the allocator's borrow lifetime and an allocator
  identity derived from the borrowed workspace, preventing tokens from being
  used with another live allocator instance.

The reuse workspace is supplied by the caller as a mutable slice of physical
address metadata. This avoids a heap dependency and avoids fixing the workspace
size in the memory core. The current kernel smoke test supplies a small stack buffer; a later
memory-management milestone may provide a larger workspace.

#### What does not exist yet

- A ZyrOS-owned active virtual-memory mapping engine, CR3 switch, or TLB
  shootdown. The current mapping/unmapping writer still operates on detached
  test hierarchies only.
- A heap allocator.
- A scheduler, processes, threads, or system calls.
- External IRQ routing, APIC/PIC setup, interrupt-controller drivers, or a
  general-purpose interrupt subsystem.
- Device discovery or general-purpose drivers.
- A filesystem, networking, graphics, user interface, or application runtime.
- An AI service or agent runtime.
- An AArch64, RISC-V, or embedded architecture backend.

The bootloader still provides the initial execution environment, including
long mode, initial page tables, a bootstrap stack, the active GDT, and (for the
current Limine target) the HHDM used by the x86-64 direct-map view. ZyrOS
reads the active CS selector for IDT gates and does not replace the GDT yet.

#### Design constraints

1. Keep the kernel small and the boot path deterministic.
2. Keep the kernel independent of UNIX/POSIX design assumptions.
3. Keep boot-protocol details inside boot adapters.
4. Keep CPU-specific details inside architecture backends.
5. Keep virtual-memory mapping descriptions platform-neutral and hardware
   page-table operations platform-specific.
6. Add abstractions only when they isolate a real dependency or enable a
   concrete second implementation.
7. Validate bootloader-provided structures before using them.
8. Never activate a newly built page-table hierarchy until the kernel can prove
   that required kernel, stack, direct-map, and device mappings are preserved.
9. Keep future services outside the kernel wherever practical.
10. Do not make boot or basic operation depend on the network, `zyros.ir`, or an
    AI model.

#### Detached page-table frame reclamation (0.0.40 candidate)

A detached hierarchy can be consumed for reclamation only after all present
mappings and guard reservations are removed, all intermediate branches have
been reclaimed, the root is empty, every workspace slot still contains an
allocator-issued token, and the PMM reuse workspace can accept the complete
batch. The unsafe handoff requires the caller to prove that the candidate root
was never loaded into CR3 and that no CPU or external code retains a reference
to its table frames. `ReclaimedPageTableFrames` then explicitly returns the root
and workspace tokens to the allocator. Mapped backing frames are not included.
This does not provide active-root teardown, TLB invalidation, or production
address-space destruction.

#### Portability strategy

The first target remains x86-64 in QEMU. Future ports will add separate
architecture backends (for example AArch64 or RISC-V) and boot adapters as
needed. Generic memory logic must not contain assumptions about a particular
boot protocol or CPU page size. A single binary is not expected to run on
incompatible CPU instruction sets.


#### Registered native address-space boundary

The x86-64 backend now provides `RegisteredAddressSpace`, which composes one
portable `AddressSpaceRegistry` record with one detached native
`DetachedPageTable`. The adapter holds an exclusive handle to its individual
registry slot while attached, checks that the registry mapping count matches
the native hierarchy, and commits count changes only after successful native
map/unmap operations.
A failed map commit attempts to remove the just-created leaf before returning.

The adapter supports `Building` and `Ready` records for mapping operations,
allows transition to `Ready`, and permits retirement only when the registry
reports zero mappings. A retired record rejects new mappings. Missing-page
unmaps do not change accounting. The QEMU test covers successful mapping,
duplicate-map rejection without count drift, byte-offset translation,
read-only/supervisor permissions, missing-page unmap, retirement guard,
successful removal, retirement, and rejection of a post-retirement map.

This is a backend composition boundary, not an active process address space.
The page-table root remains detached. The adapter does not write CR3, switch
address spaces, invalidate TLBs, own mapped backing frames, or free physical
frames. After the adapter is dropped, the caller still explicitly returns
page-table frame tokens to the physical allocator. The portable registry
continues to contain no x86-64 or Limine types.


#### Concurrent detached address spaces

The portable registry now supports exclusive mutable handles to individual
records. `lease_mut` borrows one record, while `lease_two_mut` safely borrows
two distinct records by splitting the caller-owned slot slice. Asking for the
same identifier twice is rejected. These handles permit two x86-64
`RegisteredAddressSpace` adapters to remain attached simultaneously without
requiring unsafe aliasing or a heap.

The QEMU test constructs two distinct detached page-table roots and attaches
them to two different registry records at the same time. It maps the same
virtual address in both roots, but uses different allocator-owned physical
backing frames. The independent walkers must return the corresponding
different physical addresses. The test then removes the mapping from the
first root and confirms that the second root's mapping and registry count
remain unchanged. Both records are independently transitioned through
`Building -> Ready -> Retired`, destroyed after their mappings reach zero, and
their page-table frame tokens are explicitly returned after the adapters drop.

This demonstrates independent detached translation structures and
bookkeeping. It is not yet active CPU-enforced process isolation: neither
root is loaded into CR3, no context switch occurs, and no TLB invalidation or
shootdown mechanism exists. The generic registry and record handles remain
platform-neutral; the native page-table roots remain owned by the x86-64
backend and caller-supplied frame workspaces.


#### Read-only address-space activation preflight

The x86-64 backend now snapshots CR0, CR3, CR4, and EFER. It validates the
currently active long-mode paging prerequisites, including protected mode,
paging, supervisor write-protect, PAE, long-mode-active, NX-enable, the active
root address, and the CPU-reported physical-address width. It also records
paging depth and whether PCID, global pages, SMEP, and SMAP are enabled.

The activation preflight compares a detached candidate against a small explicit
set of critical addresses in the active root: kernel entry code, the exception
dispatcher, the stack page containing the byte below current RSP, the beginning and end of the IDT and GDT, and
the HHDM mapping of the active page-table root. It checks physical targets and
effective writable/executable/user permissions. The active Limine HHDM may
be RWX under the boot protocol, so the candidate policy is intentionally
stricter: kernel code RX and stack/HHDM RW/NX. Descriptor-table sentinel
pages retain their active writability (they may share a page with other data)
but are forced NX and remain supervisor-only. Descriptor-table register
values are read with SIDT and SGDT; none of these instructions changes CPU
state.

Through 0.0.20 the QEMU test deliberately supplied an empty detached candidate
and expected the preflight to reject it. In 0.0.21 the test instead populates
the explicitly listed sentinel pages and requires the preflight to pass. This
still does not claim that the candidate is a complete kernel address space or
that a CR3 transition is safe. The sentinel list is not an exhaustive inventory
of kernel globals, all stack pages, boot responses, allocator mappings, device
mappings, per-CPU data, or all other state needed after a switch.

No CR3 write, CR0/CR4/EFER update, INVLPG, INVPCID, TLB shootdown, or address-space
activation is implemented in this milestone.


#### Shared kernel mapping contract (0.0.18)

The x86-64 backend defines `SharedKernelMapping` for one supervisor-only,
readable 4 KiB mapping in the canonical high half. Applying it to two distinct
`RegisteredAddressSpace` instances installs the same virtual-to-physical
mapping and logical permissions in both detached roots. The backing frame is
borrowed; the caller remains its owner until all participating mappings have
been removed.

The pair operation checks that both roots use the same paging depth and
physical-address width. The first mapping is rolled back if the second install
fails. Pair removal first verifies that both translations match the descriptor;
if the second removal fails, the adapter attempts to restore both mappings and
reports a rollback failure if it cannot re-establish the invariant.

This is shared mapping semantics and shared physical backing, not shared
intermediate page-table memory. Each address space owns its own page-table
frames and can be modified independently. Sharing mutable page-table branches
would require a separate ownership, synchronization, and invalidation design
and is intentionally out of scope. The roots remain detached: this module
does not write CR3, switch address spaces, or invalidate TLB entries.


#### Shared kernel region management (0.0.19)

The x86-64 backend now provides a bounded `KernelMappingRegionRegistry` over
caller-owned slots. A `KernelMappingRegion` describes a contiguous interval of
4 KiB supervisor pages with one permission policy. Regions are validated for
four- or five-level canonical high-half placement, alignment, non-empty size,
and address-range overflow. Virtual intervals may not overlap. Physical
aliases may overlap only when their permission policies are identical, which
prevents a read-only or executable alias from silently changing the policy of
the same backing bytes.

A region record moves through `Reserved -> Mapped -> Reserved`. Mapping and
unmapping operate page-by-page across two distinct detached address spaces.
The caller supplies the physical-frame ownership tokens in page order; the
frames must be contiguous and remain caller-owned. The region manager rolls
back previously installed or removed pages when a later page operation fails.
If rollback cannot restore both roots, the record becomes `Inconsistent` and
cannot be released or reused. A mapped region cannot be released.

The region registry does not allocate frames, own page tables, activate roots,
write CR3, or invalidate TLB entries. The two address spaces still have
independent intermediate page-table structures. This is transactional mapping
metadata and detached page-table composition, not an active kernel address
space shared by running tasks.


#### Borrowed active physical pages

The x86-64 backend provides `BorrowedPhysicalFrame`, a non-owning proof derived
from a 4 KiB sub-page of a supervisor-only mapping observed by the active
`PageTableInspector`. It records the source virtual page, physical page base,
and effective source permissions. The proof is lifetime-bound to the inspector
borrow but does not pin memory or prevent external page-table mutation.

`DetachedPageTable::map_borrowed_4k` installs a leaf using this proof without
requiring an allocator-issued `PhysicalFrame`. The requested writable and
executable permissions may not exceed the effective permissions of the active
source mapping. The normal W^X validation in `PageMapping` remains in force.
The page-table writer itself is shared with the owned-frame mapping path, so
both paths use the same bounded preflight, intermediate-table allocation,
commit ordering, and rollback behavior.

This is required to construct a realistic detached kernel candidate: kernel
text, the active stack, descriptor tables, and boot-provided direct-map pages
are existing physical memory and must not be falsely represented as newly
allocated frames. The caller remains responsible for keeping each source page
valid until all detached mappings have been removed. No page is activated and
no CR3 or TLB state is changed in this milestone.


#### Bounded critical kernel mapping construction (0.0.21)

The x86-64 activation module can populate an empty detached candidate with the
explicit critical sentinel pages supplied by the caller. It first validates
all active source mappings, checks role-specific policy conflicts for aliases,
and checks that the caller-provided page-address workspace can hold every
unique page. Only after this read-only pass does it derive non-owning physical
page proofs and install 4 KiB leaves. A short-workspace QEMU case verifies that
capacity rejection happens before the candidate is modified.

Candidate policy is intentionally stricter than a permissive boot mapping:
kernel code is RX, the stack page containing the byte below current RSP and the HHDM sentinel are RW/NX, and IDT/GDT
sentinels are NX while retaining the source page's writability. This avoids
making unrelated objects read-only when a descriptor table shares a 4 KiB page
with other data. Duplicate virtual addresses are installed once, and physical aliases with
conflicting permissions are rejected to preserve W^X. A failure rolls back
every leaf installed by the current call; if rollback itself fails, the caller
must discard the detached candidate and retain its table-frame tokens.

This is not a complete kernel address-space image. It covers only the listed
sentinel pages: selected code entry points, the stack page containing the byte below current RSP, first/last
IDT and GDT pages, and the HHDM page containing the active root. It does not
cover all kernel text/data/BSS, the full stack extent, bootloader responses,
allocator metadata, device mappings, or per-CPU state. The candidate remains
detached and no CR3, control-register, or TLB state is modified.


#### Native page-table workspace exhaustion regression (0.0.22)

The native multi-mapping QEMU fixture allocates a bounded pool of 12 page-table
frames. Its five initial mappings consume enough intermediate tables that
fewer than three frames remain. The next test mapping targets a new top-level
branch requiring three intermediate tables, so the builder must return
`TableWorkspaceExhausted` before writing any entry.

The 0.0.21 fixture accidentally allocated 20 frames while its comment and
assertion assumed a 12-frame pool. With 20 frames the requested branch could
be created, so the test's expected exhaustion result was invalid. Version
0.0.22 corrects the fixture and reports the available frame count before the
attempt. This change only repairs the detached page-table test; it does not
activate the candidate or write CR3.


#### Linker-defined kernel image audit (0.0.23)

The linker exports four half-open virtual ranges:
- `.text`: executable kernel code.
- `.limine_requests`: writable boot-protocol request/response storage.
- `.rodata`: read-only data.
- `.data` through `.bss`: the writable data/BSS load segment.

`KernelImageLayout::from_linker_symbols` builds a fixed-capacity description
from those symbols. `from_segments` validates the expected order, non-empty
ranges, 4 KiB-aligned starts, checked page rounding, and non-overlapping
page-rounded intervals.

`audit_active` translates every 4 KiB virtual page through the existing
read-only `PageTableInspector`. It accepts a 2 MiB or 1 GiB active mapping
when the 4 KiB sub-page is covered, verifies that each page is supervisor-only,
and checks the minimum permission required by its ELF segment. It reports
writable, executable, and W+X page counts per segment. Extra active permissions
are reported rather than silently treated as a candidate policy; a later
detached mapping builder must apply the intended stricter RX/R/NX/RW-NX policy.

This audit does not enumerate the current boot stack, bootloader response
objects, allocator metadata, every HHDM range, device mappings, or per-CPU
state. It does not create mappings, activate a detached root, write CR3, or
invalidate TLB entries.


#### Complete linker-defined image mappings (0.0.24)

`KernelImageLayout::pages()` is an allocation-free iterator over every 4 KiB
page in the four validated linker segments. The iterator preserves each
segment kind. The x86-64 activation adapter translates those kinds into
explicit critical mapping roles:

- text: supervisor RX;
- Limine request records: supervisor RO/NX after boot handoff;
- read-only data: supervisor RO/NX;
- writable data and BSS: supervisor RW/NX.

The runtime appends the current stack, IDT, GDT, kernel entry/exception entry
points, and one HHDM page for access to the active root, unless a virtual page
is already covered by the image. A separate bounded detached page-table pool
is used so the earlier 12-frame workspace-exhaustion regression fixture remains
unchanged. Candidate mappings are checked against the active source mappings
and are built transactionally with rollback on failure.

The candidate still is not activatable. It does not yet contain the complete
bootstrap stack extent, every bootloader response object, allocator metadata,
the full HHDM, device mappings, or per-CPU state. No CR3 write or TLB
invalidation is performed in this milestone.


#### Owned bootstrap stack and entry handoff (0.0.25)

The linker defines a dedicated 64 KiB `.bootstrap_stack` output section as
NOLOAD memory inside the writable kernel PT_LOAD segment. Its start and end
are 4 KiB aligned, and linker assertions require its exact size. The section
is backed by a `#[used]` Rust static with 4 KiB alignment.

The ELF entry symbol `_start` is a small assembly trampoline rather than a
Rust function. It executes `cli` and `cld`, loads RSP from
`__zyros_bootstrap_stack_top`, aligns RSP to 16 bytes, clears RBP, and calls
`zyros_kernel_main`. Thus the Rust kernel does not depend on Limine's temporary
entry stack. The call establishes the normal System V AMD64 function-entry
alignment for the Rust function.

`KernelImageLayout` now contains five ordered ranges: text, Limine requests,
read-only data, writable data/BSS, and the dedicated bootstrap stack. The stack
is audited separately and each of its pages receives the `KernelStack` role
when the detached candidate is built. The runtime verifies that the current
RSP lies strictly inside the linker-exported stack bounds and that the range
is exactly 64 KiB and page-aligned.

This is a single bootstrap stack only. ZyrOS does not yet have per-CPU stacks,
an IST stack policy, task stacks, guard-page growth, or a general stack
allocator. The candidate remains detached; no CR3 write or TLB invalidation
occurs.


#### Owned boot information snapshot (0.0.26)

A source inventory of the current kernel identifies exactly two Limine response
objects that are consumed after entry: the memory-map response and the HHDM
response. The memory-map response includes an array of entry pointers and the
individual entries. The Limine base-revision and request-boundary markers are
protocol requests/markers, not response objects. No framebuffer, module, RSDP,
SMP, or other Limine response is currently requested or consumed by ZyrOS code.

`BootInfoSnapshot::capture_from_limine` is the sole crate-level entry to this
protocol-specific capture path. The Limine module itself is private to the boot
module. Capture validates response revision zero, response pointer alignment
and range, memory-map array/entry pointers, count limits, non-empty ranges,
address overflow, sorted/non-overlapping ranges, and the HHDM offset's non-zero
4 KiB alignment. The x86-64 `DirectMapView` continues to validate canonicality
using the active CPU's linear-address width.

The memory map is normalized and copied into a fixed 1024-element
`MaybeUninit` buffer in the kernel image's BSS. The copy routine independently
checks capacity, missing entries, empty regions, overflow, and ordering/overlap.
Only after the complete copy succeeds is the storage published as an immutable
slice. The HHDM offset is copied by value. `BootInfoSnapshot` therefore holds
only a pointer to ZyrOS-owned static memory and a scalar. After the copy, both
response-pointer fields in the Limine request records are cleared and verified
null; no bootloader-owned response or nested entry pointer remains retained. The physical frame
allocator now consumes this snapshot through `MemoryRegionSource`.

The copy is one-shot and currently assumes the existing single-CPU early boot
phase. The two consumed request response-pointer slots are explicitly cleared
after the snapshot is complete, so the kernel image no longer stores those
bootloader addresses. This milestone does not reclaim, overwrite, or otherwise reuse the
bootloader response structures or their backing memory. It only removes the
need to dereference those structures after capture. The HHDM itself remains an
active mapping established by the bootloader. The detached candidate includes
the snapshot buffer as part of the linker-defined writable kernel image, but
remains inactive; no CR3 write or TLB invalidation occurs.


#### Runtime physical-memory dependency inventory (0.0.27)

`PageTableInspector::inventory_table_frames` walks the active hierarchy from
its CR3 root without allocation. The caller supplies a fixed record array.
Records contain a physical frame address and its paging level. The traversal
handles four- and five-level paging, skips 2 MiB/1 GiB leaves, deduplicates
same-level shared table references, and rejects cross-level aliases, invalid
child frames, or insufficient storage.

`memory_inventory` then:

- classifies every active table frame against the normalized boot memory map;
- rejects a table frame classified as `Usable`, because the PMM can issue it;
- verifies exact supervisor HHDM translations for all table frames;
- audits every `Usable` and `BootloaderReclaimable` HHDM region by mapping span;
- checks the PMM object and free-frame workspace remain inside the owned
  bootstrap stack and are mapped supervisor RW/NX.

The physical-frame allocator's memory-map input is now an immutable shared
borrow. It does not mutate the source map; only its caller-provided reuse
workspace is mutable. This allows the boot snapshot to be inspected while the
allocator is alive without weakening ownership of the metadata workspace.

No memory is reclaimed in this milestone. In particular, bootloader-reclaimable
pages containing the currently active page tables remain protected. No CR3
write, TLB invalidation, or address-space activation is performed.


#### Physical memory ownership and reservations (0.0.28)

The platform-neutral memory core now models physical reservations separately
from boot memory-map classifications. A reservation contains a stable ID, a
physical byte range, a purpose (`KernelImage`, `BootstrapStack`,
`BootInfoSnapshot`, `ActivePageTable`, `DescriptorTable`, `AllocatorMetadata`,
`BootloaderRuntime`, or another firmware/device-specific purpose), an owner,
and descriptive lifetime metadata. The lifetime field is
not a release permission: 0.0.28 has no reservation-release operation.

`MemoryReservationRegistry` uses caller-provided fixed-capacity storage and
keeps records in nondecreasing physical-base order. Nested claims are permitted
only when they have the same owner, such as the boot snapshot inside the kernel
image. The registry rejects byte-overlapping claims by different owners; the
allocator additionally rejects different-owner claims that touch the same
allocation frame after rounding. Same-owner claims are treated as a union, so
overlap does not double-subtract allocatable capacity. Any reservation touching
part of a frame excludes the complete frame.

The kernel builds the registry before initializing the physical frame
allocator. It translates every page in the linker-defined kernel image through
the active page tables, distinguishing the bootstrap stack; adds a specific
claim for the full boot snapshot backing store; reserves every active page-table
frame using its boot-map-derived owner until the old address space is retired;
reserves the current IDT and GDT pages with their existing owner; and reserves
the allocator's reuse-metadata workspace. The registry storage itself is in the
writable kernel image and is covered by the kernel-image claims. The PMM takes
the non-Copy boot snapshot by value, preventing the same boot snapshot from
being used to initialize multiple independent PMMs.

A read-only audit requires every reservation to be non-empty, non-overflowing,
ordered, and contained in the normalized boot memory map. The audit rejects
bad-memory ranges and byte-overlapping cross-owner claims; PMM construction also
rejects cross-owner claims that touch the same allocation frame after rounding.
Synthetic QEMU checks cover sorted insertion, stable IDs, same-owner nested
claims, byte-overlap and allocation-frame owner conflicts, partial-page
rounding, union accounting, allocator exclusion, frame reuse, capacity
exhaustion, and invalid ranges.

The reservation ledger is not a reclamation mechanism. Bootloader-reclaimable
memory remains unavailable, active page tables remain reserved, and no memory
is released or reused as a result of recording a claim. Active page tables are
not modified; CR3 and TLB state remain untouched.


#### Bootloader memory lifecycle (0.0.29)

Limine marks its response structures and related boot-time data as
`BOOTLOADER_RECLAIMABLE`, but the same class can also contain the currently
active page tables and boot-time descriptor structures. The class is therefore
not treated as immediately free RAM. The boot path first captures the memory
map and HHDM offset into the ZyrOS-owned snapshot and clears the consumed
Limine response pointers. The assembly entry trampoline has already moved RSP
to the kernel-owned bootstrap stack before Rust code runs.

`audit_bootloader_reclaim_readiness` then requires: (1) a complete active
page-table frame inventory; (2) an exact reservation for every active table
frame; (3) supervisor HHDM translations for all active table frames; (4) mapped,
supervisor-only, writable HHDM coverage for all `Usable` and
`BootloaderReclaimable` regions; (5) exact physical-page reservations for the
current IDT and GDT; (6) a reservation for the active 64-bit TSS if TR is
non-null; (7) no active LDT, which is not yet supported by the reclaim audit;
and (8) the kernel image, bootstrap stack, boot snapshot, and allocator
metadata reservation categories. Unknown-owner reservations intersecting a
bootloader-reclaimable region also fail the audit. The current exception IDT
uses IST index zero, RFLAGS.IF is verified clear, and no user-mode transition
is implemented; therefore this milestone does not rely on the
active TSS RSP/IST stack pointers. The TSS structure itself remains reserved.
The address-space activation-readiness milestone must inventory or replace all
privilege-transition and IST stacks before enabling those paths.

Only after those checks does `BootloaderReclaimMap` produce a view that changes
`BootloaderReclaimable` to the distinct internal `ReclaimedBootloader` kind.
The PMM accepts `Usable` and `ReclaimedBootloader` regions, but continues to
exclude the union of all reservation ranges. This keeps active page-table
frames, descriptor tables, and optional TSS pages out of circulation while
allowing unrelated, unreserved bootloader pages to be allocated. The PMM
reports firmware-declared usable frames, reclaimed bootloader frames, and
bootloader reservation-excluded frames separately. Allocation does not scrub
contents; every consumer must initialize the full frame before relying on it
or exposing it to another protection domain. The detached page-table builder
already clears every supplied table frame before writing entries.

No reservation record is deleted in this milestone. No page-table entry is
modified, CR3 is not written, and no TLB invalidation or AP startup occurs.
`ExecutableAndModules`, ACPI, ACPI NVS, reserved, bad-memory, framebuffer, and
unknown memory classes remain non-allocatable. The bootloader-provided HHDM
may still be executable according to the boot protocol; W^X enforcement for
the kernel's eventual active direct map remains a later address-space milestone.
A future SMP implementation must use a ZyrOS-owned AP trampoline or explicitly
retain any bootloader/firmware memory required for AP startup.


#### Complete detached kernel address space (accepted 0.0.30)

The 0.0.30 candidate extends the earlier critical-page prototype into a
complete detached supervisor root for the currently implemented kernel. The
linker-defined image is mapped page-by-page with segment-specific permissions:
text RX, immutable data and boot-request records RO/NX, and writable data plus
the bootstrap stack RW/NX. The dependency list additionally covers every page
touched by the active IDT/GDT, an optional real TSS, the boot snapshot backing
store, the allocator object, its reuse metadata, and any active page-table
frames that fall outside the allocatable HHDM ranges.

The candidate maps every `Usable` and `BootloaderReclaimable` physical range
through the HHDM. Aligned 2 MiB spans use Page Directory large-page leaves;
unaligned edges and spans containing a pre-existing critical mapping use 4 KiB
leaves. The source span is checked against the active page tables before a
large leaf is installed. The candidate is then audited at 4 KiB granularity
against the active root for physical identity, supervisor-only access, writable
data access, and NX. All page-table workspace frames, including unused reserve
frames, must also be reachable through the candidate HHDM.

Reserved, firmware, ACPI, framebuffer, MMIO/device, and unknown ranges are not
mapped merely because they appear in the physical memory map; they require an
explicit runtime dependency and cache-attribute policy. The current milestone
does not map ACPI or framebuffer memory because the kernel does not consume
them. The candidate is not activated: CR3, active page tables, TLB state,
interrupt state, and privilege level remain unchanged. One real 2 MiB mapping
is exercised through unmap, absence verification, remap, and first/middle/last
translation checks in QEMU.


#### 0.0.31 — Read-only activation readiness evaluation

The `activation_readiness` module turns the final transition assumptions into
explicit evidence and a bounded Go/No-Go report. It is a reporting interface,
not an activation token. It cannot write CR3, modify active page tables, flush
TLBs, enable interrupts, or change privilege level.

The rehearsal verifies:

- CR0/CR3/CR4/EFER and paging depth are unchanged across the audit.
- The live RSP is inside the linker-defined 64 KiB bootstrap stack and retains
  at least 2 KiB of headroom for exception entry. The complete stack range is
  compared between active and candidate roots.
- IDTR/GDTR and CS/SS/TR/LDTR remain unchanged. The current ring-0 code
  descriptor is checked for present, S=1, executable, DPL=0, L=1, and D=0.
- All 32 installed architectural exception gates are present ring-0 64-bit
  interrupt gates, use the current CS selector, contain no reserved bits, and
  have IST=0. Every handler target must be supervisor RX in the candidate.
- At the 0.0.31 milestone, the Limine base-revision-5+ no-TSS entry contract,
  inactive LDTR, and disabled maskable interrupts remained in force. Version
  0.0.33 replaces the runtime no-TSS assumption with a kernel-owned TSS and an
  audited IST1 stack; LDTR remains inactive and maskable interrupts stay disabled.
- The candidate root and the old root remain reachable through the candidate
  HHDM. This preserves the physical objects needed for a future switch and
  possible return to the old root.
- The allocator object, snapshot storage, allocator metadata, descriptor tables,
  kernel image, stack, and candidate table-frame workspace remain mapped.
- The paging depth is unchanged. If PCID is enabled, the proposed CR3 retains
  the current PCID and clears bit 63 so a future CR3 reload invalidates
  non-global entries for that PCID. If PGE is enabled, the report selects
  INVPCID type 2 when PCID and INVPCID are available; otherwise it records a
  CR4.PGE-toggle strategy for invalidating global translations. No TLB
  instruction or CR4 update is executed.
- The QEMU environment has one active BSP; no AP startup, scheduler, or
  cross-processor TLB-shootdown mechanism exists yet.

The expected 0.0.31 decision is **NO-GO**, with exactly one blocker:
`RollbackMechanismNotImplemented`. The candidate and old roots are both
reachable, but no tested post-switch rollback stub exists. This is a deliberate
safety stop, not a failed build. A future milestone must implement and test a
controlled switch/rollback path before any CR3 write is permitted.


#### 0.0.32 — Controlled CR3 rollback probe

The architecture backend now has a one-shot rollback guard for a controlled
address-space transition. Before a test switch, the caller stores the old CR3
and arms an atomic state machine. The candidate is already required to preserve
the complete kernel image, current stack, IDT, exception stubs, exception
handler, allocator metadata, and page-table roots.

If an architectural exception arrives while the guard is armed, the common
exception dispatcher restores the old CR3 before reading or printing further
diagnostics. The CR3 write clears bit 63 so non-global translations for the
current PCID are invalidated. If PGE is active, the backend uses INVPCID type 2
when PCID and INVPCID are supported; otherwise it toggles PGE off and restores
the original CR4 value to invalidate global translations. The dispatcher then
records the CR3 that was active immediately before rollback, reads CR3 back,
and compares the restored value with the saved root before reporting the
rollback result. The QEMU acceptance check requires proof that the candidate
was active before the controlled #UD, not merely that the old root was written
again while it was already active.

The `qemu-cr3-rollback-test` feature is deliberately separate from normal
boot. It arms rollback, loads the detached candidate CR3, and executes a
controlled `UD2`. The existing vector-6 gate and exception dispatcher must
restore the old CR3 and report an exact match. The test kernel then halts; it
does not continue normal operation under the restored root. Normal builds
still leave the candidate detached and keep activation readiness at NO-GO
until the dedicated rollback test has passed on the exact pushed commit.

This probe validates one controlled post-switch exception on the single QEMU
BSP. It does not establish recovery from double/triple faults, invalid stacks
or IDTs, SMP/TLB shootdown, enabled external interrupts, IST/TSS operation,
privilege transitions, or general process isolation. No production address
space activation is enabled by this milestone.


#### 0.0.33 — kernel-owned GDT, TSS, and IST1 (accepted)

The Limine base-revision-5+ entry contract still supplies a no-TSS task-register
cache at handoff. An IST0-only bootstrap IDT is installed first, preserving
ordinary exception reporting throughout the descriptor-table handoff. ZyrOS
then copies the complete active GDT into a 16-byte-aligned kernel-owned table.
The copy preserves existing selector indices and active CS/SS descriptors, so
the current code/data selectors and any still-live IDT selector references
remain valid across LGDT. If the old TR selector addresses bytes inside the
copied table, that obsolete no-TSS slot is cleared before the new TSS is
appended, preventing a stale descriptor from surviving bootloader-memory
reclamation.

The kernel appends a 16-byte 64-bit available-TSS descriptor after the copied
entries, reloads CS through a far return, and executes LTR. The processor marks
the descriptor busy; the runtime audit expects type 0xB. After LTR succeeds,
the final IDT is reloaded with the Double Fault IST1 gate.

The 104-byte TSS sets RSP0 to the top of the linker-owned 64 KiB bootstrap
stack. IST1 points to a separate 16 KiB, 16-byte-aligned kernel BSS stack. The
I/O-map base is 104, one byte beyond the descriptor's inclusive limit of 103,
so no I/O bitmap is present. The architectural Double Fault IDT gate uses
IST1. No user-mode transition or external interrupt enable is performed.

Before enabling the final IST1 IDT, the active-root audit verifies that the
bootstrap IDT, GDT, TSS, and IST1 backing pages are supervisor RW/NX. The
detached-root exception audit then verifies that the active GDT/TSS contract is
live, the TSS IST1 pointer equals the dedicated stack top, and every 4 KiB page
touched by the stack is supervisor RW/NX in the candidate. The test-only
`qemu-ist-test` build also routes INT3 through IST1 and checks that the saved
exception frame is located within the stack range. This is a safe test of the
IST stack-switch mechanism; it does not intentionally cause a Double Fault and
does not prove recovery from a Double Fault or triple fault.

The normal boot path continues to leave the detached candidate CR3 inactive.
External interrupts remain disabled, LDTR remains null, and CPL3 is not entered.


#### 0.0.34 — explicit physical-frame zeroing (accepted)

The x86-64 `FrameWindow` now provides `zero_fill`, which writes zero to every
byte through volatile stores while the caller holds the exclusive borrow of an
allocator-issued frame. The operation does not create a raw pointer API, mutate
page tables, or alter allocator ownership.

The physical-frame allocator intentionally remains non-zeroing: newly issued
and reused frames may contain prior data. Any future subsystem that exposes a
frame to less-trusted code must explicitly clear it first. The current QEMU
smoke test fills the entire frame with `0xA5`, calls `zero_fill`, verifies every
byte is zero, checks out-of-range access, and clears the test bytes again before
continuing.


#### 0.0.35 accepted — detached 4 KiB page protection

`DetachedPageTable::protect_4k` changes the writable and NX bits of one mapped
4 KiB leaf in a detached page-table hierarchy. It first walks and validates the
existing mapping, records its prior translation, changes only those two leaf
permission bits, and walks the hierarchy again to verify the physical address,
page size, effective W/X permissions, and supervisor-only status. If that
verification fails, it writes back the original leaf and verifies restoration;
a failed restoration is reported distinctly.

The operation does not change the mapping count or physical-frame ownership. A
missing mapping returns `None`; non-canonical addresses, malformed table paths,
NX-disabled non-executable requests, and 2 MiB leaves are rejected. The
registered-address-space adapter exposes the same operation but rejects retired
spaces and keeps registry accounting unchanged.

This is intentionally a detached-table operation. It does not perform INVLPG,
INVPCID, a CR3 reload, a TLB shootdown, or a live protection transition. The
API does not scan every address-space root for physical aliases, so the caller
must run the existing alias/W^X policy audit before granting executable access.
The QEMU test verifies RW/NX -> RO/NX -> RX -> RW/NX by walking the detached
page table; it does not execute the test backing frame.


#### 0.0.36 accepted — detached guard pages

A guard reservation occupies one aligned 4 KiB virtual page in a detached
x86-64 hierarchy without making that page present. The leaf contains only the
software-available bit 9 while PRESENT is clear. Hardware page walks therefore
continue to report a not-present page; the ZyrOS detached walker reports the
more specific `GuardPageEncountered` error so software cannot mistake a guard
for an ordinary empty slot.

Guard reservations are counted separately from present mappings. A mapping
request cannot replace a guard marker, and ordinary `protect_4k` or `unmap_4k`
operations cannot silently remove it. `release_guard_4k` is the explicit
release path: it clears the marker and prunes intermediate tables that become
empty, returning their owned frame slots to the bounded workspace.

`RegisteredAddressSpace` exposes guard reservation, release, and count
operations. Retirement is rejected until all guards have been released. Guard
reservations do not change the registry's present-mapping count.

The QEMU test reserves a guard in an existing page-table branch, checks
translation/protection/unmap/mapping rejection, releases it, and verifies
mapping-count stability. A second test creates a guard-only branch and proves
that releasing the guard returns every newly allocated intermediate table.
The registered-address-space test proves retirement is blocked while a guard
remains and succeeds after explicit release.

This is still a detached candidate-table feature. It does not install a guard
under the active bootstrap stack or IST stack, activate CR3, invalidate TLBs,
or deliberately dereference the guard to trigger a hardware page fault.


#### 0.0.37 accepted — guarded shared kernel regions

`KernelMappingRegion` can now be extended with an optional leading and/or
trailing 4 KiB guard page. The mapped interval remains the source of physical
backing and page descriptors, while the registry's virtual-overlap policy
reserves the larger interval including guards. Guard addresses are checked for
overflow and for canonical supervisor-high-half membership.

When mapping a guarded region into two detached address spaces, the registry
first installs matching non-present guard markers in both roots. It then
applies the existing per-page shared mapping transaction. If a page mapping
fails and prior pages are successfully rolled back, the guard markers are
released. If either mapping rollback or guard cleanup fails, the region record
is retained as `Inconsistent` and cannot be reused.

Before unmapping, the registry verifies every requested mapping and verifies
that each declared guard is still present in both roots. A missing or replaced
guard returns `GuardMismatch` before any mapped leaf is removed. After all
mapped leaves are removed successfully, the registry releases guard markers
from both roots and returns the region to `Reserved`.

The QEMU test checks both guard boundaries, overlap rejection against a guard,
mapping rejection at a guard address, mismatch preflight with no partial
unmap, and successful paired cleanup. All operations remain detached. No
active page-table root is changed and no TLB invalidation is performed.


#### 0.0.38 accepted — portable address-space guard accounting

The portable `AddressSpaceRecord` now tracks two independent leaf-resource
counts: present mappings and non-present guard reservations. `AddressSpaceInfo`
exposes both values without exposing mutable registry internals. Registry and
exclusive record-handle APIs provide checked guard-add and guard-remove
operations. Both reject changes after retirement and report overflow or
underflow distinctly.

Retirement now requires both counts to be zero, and record destruction also
checks both counts. This closes a lifecycle gap in which a caller using the
portable registry directly could previously retire a record while a detached
backend still held non-present guard markers.

`RegisteredAddressSpace` keeps the native page-table guard count synchronized
with the portable record. Guard installation is committed to the registry only
after the native leaf marker is installed; if registry commit fails, the native
marker is removed. Guard release follows the reverse sequence and attempts to
restore the marker if registry accounting fails. A failed rollback is reported
as `RegistryCommitFailed`; subsequent operations fail closed because the
portable/native counts no longer match.

Attachment and every registered operation verify both mapping and guard
counts. The QEMU guard lifecycle test checks that a reserved guard appears in
`AddressSpaceInfo`, blocks retirement, and disappears from the snapshot only
after successful native release. The portable lifecycle test independently
checks guard underflow, per-record accounting, retirement rejection, and
post-retirement immutability. Checked arithmetic also rejects guard-count
overflow, although reaching that bound is not part of the QEMU fixture.

This remains a detached-table lifecycle guarantee. It does not activate the
address space, invalidate TLB entries, prove CPU-level isolation, or install a
live guard around any running kernel stack.


#### 0.0.38 accepted — portable address-space guard accounting

The portable address-space record tracks present mappings and non-present
software guard reservations independently. The x86-64 registered adapter
synchronizes both values with its detached native page-table hierarchy.
Retirement and record destruction reject outstanding mappings or guards.
The project maintainer confirmed that Build and QEMU boot-test CI passed on
the pushed 0.0.38 commit.

#### 0.0.39 accepted — intermediate page-table branch accounting

The portable address-space record now includes a third independent resource
counter: active intermediate page-table frames below the root. The root frame
is deliberately excluded because it remains in the caller-owned table-frame
workspace until the registered adapter and its page-table borrow are dropped.
Mapped data frames are also excluded: `map_4k` borrows their ownership tokens
and does not transfer ownership to the address-space record.

`RegisteredAddressSpace` checks the portable branch count against
`DetachedPageTable::used_table_frames() - 1` at attachment and before every
registered operation. Successful map and guard installation commits branch
growth only after the native operation succeeds. Successful unmap and guard
release commit branch reclamation after the native hierarchy has pruned empty
tables. Failed map/guard registry commits attempt to roll back the native leaf
operation; rollback failures are reported as `RegistryCommitFailed`.

Retirement is rejected while any intermediate branch remains. The portable
registry also rejects direct retirement and destruction while its branch count
is non-zero. QEMU exercises branch growth on mapping and guard installation,
branch reclamation on unmap and guard release, count synchronization for two
independent roots, and the portable overflow/underflow/lifecycle rules.

This is explicit lifecycle accounting, not a transfer of all physical-frame
ownership into the address-space registry. The roots remain detached; no CR3
switch, TLB invalidation, active mapping change, or CPU-level process isolation
is introduced.


#### Registered detached address-space destruction (0.0.41 candidate)

The x86-64 `RegisteredAddressSpace::begin_destruction` API coordinates three
steps for a detached root: audit registry counts, preflight the empty page-table
workspace against the physical allocator, and retire the logical record. It
returns a `ReclaimedRegisteredAddressSpace` transaction. The registry slot
remains occupied until `release_all` has returned every page-table frame token
to the allocator; only then is the retired record removed.

If the page-table preflight fails, the original adapter is returned and the
record remains in its prior state. If frame release fails, the failed ownership
token remains in the caller-owned workspace and the transaction can be retried.
Mapped data frames are not owned by this operation.

This is only for detached roots. The unsafe caller contract requires proof that
the root has never been loaded into CR3 on any CPU and that no CPU or external
code retains references to its table frames. Active-root teardown, TLB
shootdown, SMP quiescence, and production process isolation are not included.


#### 0.0.44 accepted — local TLB invalidation planning

The x86-64 TLB module captures CR3/CR4 and CPU feature state, then plans
page-, PCID-, or all-context invalidation. The planner distinguishes INVLPG,
INVPCID types 0–3, same-CR3 CR3 reload, and a CR4.PGE-toggle fallback. It
rejects non-canonical addresses, invalid PCIDs, stale feature assumptions, and
requests for which the current CPU has no safe local strategy.

The unsafe executor is local to one logical processor. It requires maskable
interrupts to be disabled, recaptures the CPU state before execution, and
rejects a plan if CR3/CR4 changed. It does not send IPIs, wait for other CPUs,
or establish a safe point for shared-frame reclamation. The normal QEMU boot test runs the pure planner contract and a local
code-page invalidation smoke test (INVLPG, plus INVPCID type 0 when supported).
It does not write CR3/CR4 or perform remote shootdown.

This milestone is a policy and local primitive foundation, not an active
address-space update, TLB shootdown, scheduler, or process-isolation feature.


#### 0.0.45 accepted — CPU feature and topology discovery

The x86-64 CPU module captures CPUID leaves for the bootstrap logical processor.
It decodes vendor identity, family/model/stepping, architectural feature bits,
physical/linear address widths, and package/core/thread topology. The reported
logical-processor count is explicitly tied to the highest enumerated topology
level; it is not mislabeled as a package-wide count when a die/module level exists. It prefers
CPUID topology leaf 0x1F, falls back to 0x0B, and then uses the legacy leaf-1
initial APIC ID and logical-processor count with leaf-4 core count.

This is an inventory only. It does not enable APIC or x2APIC, access APIC MMIO
or MSRs, enable external interrupts, send IPIs, or start application processors.
The current QEMU job remains `-smp 1`; the reported topology is not a scheduler
CPU registry and does not imply that secondary processors are online.


#### 0.0.46 accepted — allocator identity and ELF segment hardening

Physical-frame allocator identities are allocated from a kernel-wide atomic
counter rather than being inferred from the address of the caller-owned reuse
workspace. This matters for empty slices, whose data pointers may be the same
well-aligned dangling pointer. Identity allocation fails closed on counter
exhaustion instead of wrapping. A boot-time regression test verifies that one
allocator rejects another allocator's frame token while the issuing allocator
still accepts it.

CI additionally inspects ELF program headers and rejects any PT_LOAD segment
that is both writable and executable. This complements the kernel's runtime
page-permission audits; it does not replace them. GitHub Actions #62 passed on
commit `b8da991` (maintainer-provided result).

#### 0.0.47 accepted — exclusive physical-memory domain ownership

The memory core now defines `PhysicalMemoryDomain<S>`, a non-cloneable value
that owns the normalized memory-map source, and `PhysicalMemoryDomainOwner`,
a one-shot claim authority. The unsafe `claim_exclusive` operation atomically
rejects a second claim through the same owner. Safe physical-frame allocator
constructors consume the domain value instead of accepting a raw memory-map
source. The allocator and every issued frame token retain the owner borrow, so
the owner cannot be dropped while the allocator or tokens remain alive. If
allocator construction fails before ownership transfer, the domain releases
the one-shot claim so the caller can retry.

This makes one claim linear in safe Rust: after a domain is consumed by one
allocator, that same value cannot be reused, and the same owner cannot issue a
second claim. It does not provide dynamic global range arbitration; creating
another owner for overlapping physical ranges and claiming it remains an unsafe
contract violation. The current boot path uses one static owner, creates one
domain from the verified Limine reclaim map, and consumes it into the single
boot-time PMM. Synthetic tests use separate owners for disjoint fake ranges
when testing cross-allocator token rejection.

No active page-table root is switched, no APIC is enabled, and no SMP or remote
TLB shootdown behavior is introduced. GitHub Actions #63 passed on commit
`db3d6dd` (maintainer-provided result).

#### 0.0.48 accepted — bootstrap-stack watermark and canary-zone diagnostics

The assembly entry trampoline paints the complete 64 KiB bootstrap stack with a
fixed 64-bit pattern before switching RSP. The x86-64 stack audit scans the
pattern with volatile reads, combines the first modified word with the current
RSP to produce a conservative high-water estimate, verifies a 256-byte bottom
canary zone, and requires at least 2 KiB of headroom. The audit runs before
bootloader-memory reclaim and again during activation preflight. A synthetic
contract test covers normal watermark calculation, canary-zone corruption, and an
RSP inside the reserved canary zone. QEMU requires explicit success markers.

This is a canary and watermark, not an unmapped hardware guard page. The current
Limine active page tables are not modified; a real guard page requires a verified
ELF segment mapping contract and a separately tested page-table transition.
The CI ISO artifact name is now generated from `Cargo.toml` so it follows the
actual kernel package version.


#### Platform-neutral memory-core crate (0.0.49 accepted)

The first extraction moves five implementation modules into
`crates/zyros-memory-core`: physical-frame ownership/allocation (`frame`),
normalized memory-map descriptions (`map`), physical reservations
(`reservation`), shared-frame reference bookkeeping (`shared_frame`), and
virtual-memory mapping descriptions (`virtual_memory`). The crate is `no_std`,
uses no external dependencies, and performs no page-table, direct-map, TLB, or
platform I/O operations.

The kernel facade at `src/memory` re-exports these modules so existing paths
remain stable. The address-space lifecycle registry remains in the kernel crate
for now because the x86-64 adapter currently uses crate-private lifecycle
rollback operations. Bootloader-reclaim admission also remains kernel-side
because its evidence constructor is intentionally restricted to the verified
architecture audit path.

The CI workflow runs host unit tests for the extracted crate before building
the freestanding x86-64 kernel. Tests cover mapping invariants, W^X rejection,
reservation ordering and conflicting ownership, and one-shot memory-domain
claim behavior.

This extraction is organizational and testability-focused: it does not alter
allocator algorithms or ownership semantics, and it does not introduce heap
allocation, active page-table changes, CR3 switching, TLB invalidation, APIC,
SMP, external interrupts, or user-mode execution. GitHub Actions #65 passed on
commit `63ad8f2` (maintainer-provided result).


#### Fixed-capacity buddy allocator primitive (0.0.50 accepted)

The memory-core crate now contains an additive binary buddy allocator for a
single contiguous zone whose frame count is a power of two and whose physical
base is aligned to the full zone size. It uses caller-owned free-block slots
and a bitmap of minimum-frame allocation state. Larger blocks are split on
allocation; on release, available buddies are coalesced up to the zone's maximum
order. Allocation tokens are move-only and carry an allocator identity. Free-block
lookup is a bounded linear scan, favoring auditability over large-zone lookup
performance at this experimental stage. Split/merge planning uses bounded stack
scratch for at most 64 order levels.

The implementation reserves one free-block metadata slot per live allocation
token so every outstanding block can be returned. If the caller supplies too little
metadata to split a requested block while preserving that reserve, allocation
fails before changing allocator state. The constructor is unsafe because the
caller must prove exclusive ownership of the complete physical range.

This is not yet the production boot allocator. The existing PMM remains in use
while the buddy primitive receives exact-commit host tests, freestanding-target
checks, fuzz/property-style coverage, and a future adapter for decomposing
arbitrary memory-map ranges into multiple zones. It does not access physical
memory, perform page-table operations, or introduce SMP synchronization.

#### Multi-zone buddy composition (0.0.51 accepted)

`BuddyZoneManager` composes a caller-owned slice of independently constructed
`BuddyZone` entries. Construction validates that every zone uses the same
`FrameSize`, that each computed end address is representable, and that no two
physical ranges overlap. A zone carries an opaque `BuddyZoneClass(u16)` value;
its meaning belongs to the platform adapter, so the portable core does not
hard-code x86 DMA32 or other architecture-specific memory classes.

Allocation performs a global best-fit search among matching zones. The
smallest available free-block order wins; equal-order candidates are resolved
by ascending physical base address. If one zone has a free block but lacks
metadata capacity for a safe split, the manager may select another matching
zone with sufficient metadata. A returned `BuddyAllocation` retains the
underlying allocator identity, and `free` routes it to the issuing zone.

The manager reports zone classes, base addresses, per-zone free/allocated
frames, and checked aggregate frame counts. It does not construct zones from
arbitrary memory-map ranges: the platform adapter must decompose each usable
range into naturally aligned power-of-two regions, provide independent
caller-owned workspaces, and establish exclusive ownership before calling the
unsafe underlying constructors. The manager is not yet wired into the boot PMM.


#### Memory-map-to-zone planning (0.0.52 accepted)

`MemoryMapZonePlanner` converts normalized memory-map ranges into caller-owned
`MemoryZonePlan` descriptors. It validates non-empty, ordered, non-overlapping
memory-map entries and validates the reservation source, including frame-level
conflicts between different reservation owners. Only `Usable` and
`ReclaimedBootloader` ranges are admitted; frame zero is excluded. Region
boundaries are rounded inward to complete frames, while reservation byte ranges
are rounded outward so every touched frame remains unavailable.

Free segments are greedily decomposed into the largest naturally aligned
power-of-two frame counts up to a caller-selected maximum order. The caller
supplies separate opaque classes for usable and reclaimed-bootloader memory.
Planning uses a count pass followed by a write pass, so validation failures and
insufficient output capacity leave the caller's output slice unchanged.

The planner does not create `BuddyAllocator` instances, claim a physical-memory
domain, allocate metadata workspaces, or dereference physical addresses. Its
descriptors are not ownership tokens. The platform adapter must establish
exclusive physical-range ownership and provide dedicated workspaces before
constructing each buddy allocator through its unsafe constructor. The existing
physical-frame allocator remains the production boot allocator; no boot path,
page-table, CR3, TLB, APIC, SMP, interrupt, or user-mode behavior is changed.


#### Buddy/PMM integration validation (0.0.53 accepted)

`MemoryZonePlan` reports the bitmap word count and a conservative full-capacity
free-block workspace bound. Its unsafe `into_buddy_allocator` method validates
the plan's order/frame-count relationship and forwards the planned range to
`BuddyAllocator::new`. A plan remains descriptive metadata, not a physical
ownership capability; callers must still establish exclusive ownership.

Host integration tests compare the exact set of allocatable frames produced by
the reservation-aware PMM and the multi-zone Buddy manager for the same
synthetic map and reservation ledger. The two allocators are exercised
sequentially, not concurrently, over the same fake addresses. The tests also
verify complete Buddy allocation/release round-trips and that no reserved frame
is ever issued.

No production PMM replacement or boot-path integration is performed in this
candidate. The existing physical-frame allocator remains the sole production
boot allocator. No CR3, page-table activation, TLB, APIC, SMP, interrupt, or
user-mode behavior changes.


#### Buddy plan geometry hardening (0.0.54 accepted)

`MemoryZonePlan` records the exact minimum frame size used during planning.
Its byte-length and end-address helpers return `None` for a different frame
size. `into_buddy_allocator` rejects a mismatched size with
`BuddyAllocatorError::FrameSizeMismatch` before invoking the unsafe Buddy
constructor or mutating its caller-owned metadata.

`into_buddy_zone` constructs a `BuddyZone` and carries the opaque class from
the plan into the manager-facing object. This makes the safe class association
harder to accidentally lose between planning and zone registration.

The bridge remains unsafe because the plan is descriptive, not an ownership
token. The platform adapter must still establish exclusive ownership of the
complete physical range and provide dedicated metadata workspaces. Buddy
remains outside the production boot PMM path.


#### Physical-address reachability zones (0.0.55 accepted)

`MemoryZoneAddressClassPolicy` defines two exclusive, frame-aligned address
limits and three caller-assigned `BuddyZoneClass` values for each admitted
memory provenance (`Usable` and `ReclaimedBootloader`). The new
`plan_with_address_classes` entry point splits each free segment at the limits
before applying the existing naturally aligned buddy decomposition. The
original `MemoryZoneClassPolicy` and `plan` API remain available unchanged.

`BuddyZoneManager::allocate_below_address_limit` selects only zones whose
complete physical end address is less than or equal to the supplied exclusive
ceiling. `allocate_with_constraints` combines this bound with an optional
exact zone class. This conservative whole-zone rule means a zone crossing a
device mask boundary is not eligible; platform code should plan zones at the
relevant address limits.

The feature expresses physical-address reachability, not complete DMA
suitability. Cache-coherency attributes, IOMMU/bus-address translation,
pinning, memory barriers, device ownership, and descriptor-ring lifecycle
remain platform/driver responsibilities. The production PMM and boot path
remain unchanged.


#### DMA physical-allocation constraints (0.0.56 accepted)

`DmaAllocationConstraints` describes physical placement requirements for one
contiguous power-of-two Buddy allocation: start alignment, an exclusive
physical-address ceiling checked against the allocation end, a non-crossing
power-of-two boundary, and a maximum contiguous allocation size. The manager
can combine these requirements with an optional exact `BuddyZoneClass`.

Candidate selection is performed before any free-list or bitmap mutation. A
free block is eligible only if its leftmost requested child satisfies every
physical constraint and the metadata reserve can commit the split. The manager
compares eligible candidates globally by best-fit order and then physical
address. The per-allocation address check can use the low portion of a zone
whose complete end lies above the device's address mask.

This remains a physical placement primitive, not a complete DMA API. It does
not configure cache coherency, IOMMU, bus-address translation, pinning,
scatter/gather, device ownership, or device programming. The production PMM
and boot path are unchanged.


#### DMA buffer ownership lifecycle (0.0.57 accepted)

The `zyros-memory-core` crate adds a move-only `DmaBuffer` wrapper around an
existing `BuddyAllocation`. Construction recomputes the complete physical
range from the allocation frame count and supplied `FrameSize`, then validates
that range against the caller's `DmaAllocationConstraints`. A failed
construction returns the original Buddy token.

The type-state transition is CPU-owned -> device-owned -> CPU-owned. Handoff
records a platform-defined device identifier and an explicit transfer
direction. A borrowed, non-copyable `DmaDeviceBufferView` exposes only physical
range metadata; it is not a bus address and does not map or dereference memory.
The device-owned token can return to CPU ownership only through an unsafe
completion operation. Its caller must prove that the device has stopped
accessing the range and that required completion checks, memory ordering,
cache maintenance, and relevant IOMMU/bus mapping teardown have occurred.

No cache maintenance, IOMMU setup, bus-address translation, pinning, hardware
programming, or production PMM integration is implemented. The existing boot
allocator and kernel boot path remain unchanged.


#### DMA platform mapping contracts (0.0.58 accepted)

The portable memory core now distinguishes `DmaBusAddress` from CPU physical
addresses. `DmaBusConstraints` independently describes device-visible
alignment, exclusive address ceiling, non-crossing boundary, and maximum
transfer size. These constraints do not replace the physical placement
constraints used by Buddy.

A `DmaDeviceBufferView` creates a lifetime-bound `DmaMapRequest` containing
the device ID, transfer direction, physical range, byte length, and bus
constraints. `DmaPlatformMapping` records the corresponding bus address,
exclusive bus end, mapping kind, and opaque platform handle. Its constructor
checks bus-range overflow, device-visible constraints, and identity semantics
for `Direct` mappings. A failed constructor returns the platform handle so
the adapter can clean up any resource it already created.

`DmaPlatformOps` is an unsafe platform contract for map, sync-for-device,
sync-for-CPU, and unmap operations. Implementations must guarantee exact
device/range association, direction-aware cache maintenance and ordering, and
that successful unmap removes device access. A failed unmap must return a
still-live mapping token so teardown can be retried. The sync and unmap calls
are themselves unsafe: callers must prove the device is in the required
pre-transfer or quiescent state.

This is an interface and host-side contract test only. There is no x86 DMA
backend, IOMMU driver, cache-maintenance implementation, bus-controller
integration, device driver, or hardware transfer. The existing PMM and boot
path remain unchanged.


#### DMA mapping failure and recovery contracts (0.0.59 accepted)

`DmaPlatformOps` now has explicit failure guarantees. A failed map operation
must leave no partial mapping or platform resource active. If validation in
`DmaPlatformMapping::new` fails after a platform resource has been created,
the adapter must recover the handle from `DmaMappingBuildError` and release
the resource before returning an error.

A failed pre-transfer synchronization leaves the mapping active and the
device must not be started. A failed post-transfer CPU synchronization also
leaves the mapping active; the device must remain quiescent while the caller
retries synchronization or performs safe teardown. Failed unmap preserves the
live mapping token for retry.

The mock platform tracks active mapping resources and injects failures in map,
constraint validation, sync-for-device, sync-for-CPU, and unmap paths. These
tests verify contract behavior only; they do not model real cache hardware or
a physical DMA engine.


#### Direction-aware DMA synchronization semantics (0.0.60 accepted)

`DmaTransferDirection` exposes whether the device reads the buffer, writes the
buffer, and whether post-transfer CPU synchronization is required. `ToDevice`
requires device-side visibility of CPU-produced bytes but no post-transfer
CPU synchronization. `FromDevice` requires preparation for device writes and
post-transfer CPU synchronization. `Bidirectional` requires both device
access capabilities and post-transfer CPU synchronization.

Pre-transfer `sync_for_device` is required for every direction. Platform
adapters must apply direction-appropriate cache maintenance and ordering.
Post-transfer `sync_for_cpu` is required only for `FromDevice` and
`Bidirectional`; callers must skip it for `ToDevice`. The mapping exposes its
direction and this requirement so drivers do not need to duplicate policy.

These are portable semantic requirements. The memory core does not prescribe
one universal cache instruction sequence and does not provide hardware cache
maintenance or a DMA engine implementation.


#### DMA mapping lifecycle state machine (0.0.61 accepted)

A validated mapping begins in `Mapped`. Successful pre-transfer
synchronization advances it to `DeviceReady`; confirmed device start advances
it to `InFlight`; observed completion and device quiescence advance it to
`DeviceComplete`. Device-write directions then require successful CPU
synchronization to reach `CpuVisible`.

Unmapping is forbidden in `InFlight`. After `DeviceComplete`, `FromDevice` and
`Bidirectional` mappings remain unmap-ineligible until CPU synchronization
succeeds. `ToDevice` mappings may be unmapped after completion without CPU
synchronization. A mapping may also be cancelled from `Mapped` or `DeviceReady`
provided the device has not been started.

The state machine is an explicit software contract. The driver remains
responsible for truthfully recording device start, completion, and quiescence;
the portable memory core cannot observe hardware state.


#### Boot contract-test modularization and implementation traceability (0.0.62 accepted)

The portable contract tests previously defined in `src/main.rs` now reside in
`src/boot/contract_tests.rs`. The kernel entry point calls the same seven test
functions in the same order and retains their existing serial/debug-console
markers. They still execute during the current QEMU boot smoke test; this change
does not convert them into host-only tests or change their hardware coverage.

The normalized boot memory-map report is now implemented in
`src/boot/diagnostics.rs`. It consumes the ZyrOS-owned `MemoryRegionSource`
interface and writes through the x86-64 serial backend. Limine ABI parsing stays
inside `src/boot/limine.rs`, while snapshot ownership remains in
`src/boot/info.rs`.

the Implementation matrix section of this manual is the status reference for the distinction
between active boot-path behavior, detached page-table construction, portable
host-tested contracts, test-only probes, and unimplemented operating-system
services. In particular, Buddy zones and the DMA lifecycle remain portable
contracts and are not represented as production PMM or hardware-driver paths.


#### Live Buddy zone-planning audit (0.0.63 accepted)

The active boot path now invokes `MemoryMapZonePlanner::summarize` with the
normalized map exposed by the active `PhysicalFrameAllocator` and the same
reservation registry used during PMM construction. The summary is allocation-free
and materializes no zone descriptors. It verifies that the planner and PMM
independently derive the same allocatable frame count and frame size.

The audit deliberately stops before `MemoryZonePlan::into_buddy_allocator`:
while the PMM owns the physical memory domain, constructing Buddy allocators
over those same ranges would create overlapping ownership. A future handoff must
first define a transactional transfer that accounts for outstanding PMM frame
tokens, reused frames, reservations, metadata backing, rollback, and allocator
identity. The accepted 0.0.63 milestone does not claim that handoff is implemented.


#### PMM accounting and token quiescence (0.0.64 accepted)

`PhysicalFrameAllocator::accounting_snapshot` returns a read-only
`PhysicalFrameAccounting` value. It checks that the PMM counters account for
the issued-frame count as live `PhysicalFrame` tokens plus entries in the
bounded reuse workspace:

`issued_frames == allocated_frames + reusable_frames`.

The snapshot also reports never-issued frames and whether its counters agree
with the reuse workspace capacity. `is_quiescent` means only that the snapshot
is consistent and no PMM-issued frame token remains with a caller. It does not
prove that page-table mappings, direct-map aliases, shared references, DMA
operations, or device accesses have been removed. It is diagnostic evidence,
not an ownership token or permission to construct a Buddy allocator over the
same ranges. The active PMM remains the sole allocator in normal boot.


#### Checked PMM-to-domain handoff (0.0.65 accepted)

`PhysicalFrameAllocator::into_handoff_domain` consumes the PMM only after its
read-only accounting snapshot is consistent and reports zero outstanding
`PhysicalFrame` tokens. If either condition fails, the operation returns a
`PhysicalFrameHandoffFailure` containing the unchanged allocator, so callers can
return outstanding tokens and retry. On success, the allocator's one-shot
`PhysicalMemoryDomainOwner` claim is moved into a
`PhysicalMemoryHandoffDomain` together with the original normalized memory map,
reservation source, frame size, and accounting snapshot.

The handoff domain can regenerate zone plans from the exact transferred sources
and can return the domain parts for a controlled PMM reconstruction. The host
integration test verifies that the regenerated plans match the pre-handoff plans
and that Buddy allocations cover the same synthetic frame set after the PMM has
been consumed. The domain claim is retained until after the Buddy test allocators
are dropped.

This remains a deliberately narrow handoff. The method is `unsafe`: token
quiescence does not prove that CPU mappings, HHDM aliases, shared-frame
references, DMA mappings/transfers, or device accesses have ended. The caller
must prove those external uses are quiescent and keep the returned domain alive
for every allocator using its ranges. The current Buddy plan is still descriptive
and copyable; preventing duplicate plan consumption and binding Buddy allocator
lifetimes directly to the domain are separate requirements for a later milestone.
The normal boot path continues to use `PhysicalFrameAllocator`.


#### Exact source-derived Buddy zone-plan validation (0.0.66 accepted)

`MemoryMapZonePlanner::validate_plans` replays the deterministic planner over a
normalized memory map and optional reservation source, then compares the
resulting descriptors in order with a caller-supplied slice. It reports a
separate error for plan-count mismatch and identifies the first descriptor
mismatch when counts agree. The returned summary includes the exact zone count,
frame inventory, largest zone, maximum order, and frame size.

`PhysicalMemoryHandoffDomain::validate_zone_plans` applies this validation to
the exact sources retained during PMM handoff and additionally requires the
planned frame count to equal the PMM accounting total. This prevents a stale,
truncated, reordered, or differently classified plan slice from passing the
inventory gate.

The operation is read-only and allocation-free. It is not a zone ownership
claim: `MemoryZonePlan` remains copyable, a caller can validate the same plan
more than once, and the validator cannot prove that mappings, aliases, shared
references, DMA operations, or device accesses are quiescent. The existing
unsafe Buddy constructor and its single-use/exclusive-range contract remain in
force. No Buddy allocator is activated in the normal boot path.

#### Exclusive Buddy zone claims (0.0.67 accepted)

`PhysicalMemoryHandoffDomain::claim_zone_plans` first revalidates the complete
ordered plan slice against the retained memory map, reservation source, frame
size, order limit, class policy, and PMM accounting inventory. It then acquires
one per-domain claim-set gate and exclusively borrows a caller-provided
`AtomicUsize` bitset. The workspace must be large enough for every plan and
must be zero-initialized.

`BuddyZonePlanClaimSet::claim(index)` atomically sets one plan bit. A second
claim for the same index is rejected while its claim bit is set, while distinct
indices can be claimed without aliasing. Dropping an uncommitted claim clears
its bit; successful construction leaves the bit permanently committed. A
move-only `BuddyZonePlanClaim` is required to construct a
`ClaimedBuddyAllocator`. Construction failure drops the uncommitted claim bit,
allowing retry. Successful construction marks the underlying one-shot physical
domain as transferred and leaves the claim bit committed. The claim-set drop
path reopens the domain only when every claim bit is clear; otherwise it fails
closed and keeps the owner claim committed.

`PhysicalMemoryHandoffDomain::into_domain_parts` now returns an error if a claim
set remains active or Buddy ownership has been committed. This prevents safe
PMM reconstruction after a successful Buddy construction. A committed
`ClaimedBuddyAllocator` deliberately does not expose a way to detach the
allocator from its claim or return an unwrapped allocation token. Its
`ClaimedBuddyAllocation` tokens independently retain the claim-set/domain
borrow, even if the allocator wrapper is dropped first. Dropping a committed
allocator cannot release the domain owner; this conservative policy may leak
capacity after an accidental drop, but cannot silently authorize a second
allocator over the same physical range.

The API is still a candidate and is not wired into normal boot. Its safety
relies on the caller's unsafe `into_handoff_domain` precondition: all external
CPU mappings, aliases, shared references, DMA operations, and device accesses
must already be quiescent. The claim bitset proves uniqueness only within this
one handoff domain; independently created overlapping domain owners remain an
unsafe caller violation. The next milestone must integrate multiple claimed
allocators into one manager and exercise full-domain allocation and release.


#### Domain-bound multi-zone Buddy manager (0.0.68 accepted)

`ClaimedBuddyZoneManager` composes a caller-owned slice of
`ClaimedBuddyAllocator` values. Construction verifies that every zone comes
from the same `BuddyZonePlanClaimSet`, uses the same minimum frame size, and
has a physical interval disjoint from every other zone in the manager. These
checks provide defense in depth over the source-derived plan and per-plan claim
contracts.

Allocation searches all matching zones before mutating any allocator. It uses
the smallest eligible source free-block order as the primary best-fit key and
physical start address as the deterministic tie-breaker. Optional zone-class
filtering and `DmaAllocationConstraints` are forwarded without changing the
underlying physical-placement semantics. If a matching zone reports metadata
exhaustion but another zone has a valid candidate, the manager can still
allocate from the latter.

`ClaimedBuddyZoneAllocation` wraps the domain-bound allocation token. Release
locates the containing zone by its checked physical interval and then delegates
to that zone's allocator identity check. A foreign or rejected release returns
the original move-only token in `ClaimedBuddyZoneFreeError`, allowing the
caller to retry through the correct manager. Aggregate and per-zone accounting
remain read-only.

This is a portable memory-core contract candidate, not normal-boot integration.
The manager does not establish external CPU/device quiescence, DMA cache
coherency, bus-address translation, or IOMMU mappings.


#### 0.0.69 accepted — Buddy metadata and multi-zone accounting audit

`BuddyAllocator::audit` provides a bounded, read-only consistency check over
the allocator's caller-owned bitmap and free-block metadata. It validates zone
geometry, bitmap padding, the recorded allocated-frame count, each free block's
order/alignment/range, pairwise free-block disjointness, absence of allocated
bitmap bits inside free blocks, complete free-frame coverage, and the reserved
metadata slots required to return outstanding allocations.

`ClaimedBuddyZoneManager::audit` composes those per-zone results. It rechecks
claim-set identity, source-derived plan geometry, frame-size agreement, and
non-overlapping physical ranges, then computes overflow-checked aggregate frame,
block, and metadata counts. The result is a diagnostic snapshot, not a lock or
proof of safety under concurrent mutation; callers must retain exclusive access
for the duration of the audit.

The candidate adds a host stress test that audits a two-zone synthetic domain
after each one-frame allocation and reverse-order release. It also adds a normal
QEMU boot contract test for PMM handoff and the claimed multi-zone manager using
synthetic ranges only. GitHub Actions #90 passed on commit `57e06e0` and produced the 0.0.69
ISO (1.42 MB) plus boot diagnostics (23.3 KB), per maintainer-provided result.
The test does not map or dereference those addresses. The normal kernel boot
path still uses the existing PMM, and no production Buddy allocation path is
activated.


#### 0.0.70 accepted — Frame-granular claimed Buddy allocation API

`ClaimedBuddyZoneManager::allocate_frame` is a typed convenience path for
order-zero allocations across the manager's already-claimed zones. It returns a
move-only `ClaimedBuddyPhysicalFrame` token that retains the source domain
claim and exposes the physical start address, frame size, order, and frame
count. `free_frame` routes the token through the existing manager release path.
If release fails or the token belongs to a different manager,
`ClaimedBuddyPhysicalFrameFreeError` preserves the original token for retry.

The API is exported through both the portable memory-core crate and the
kernel-facing memory facade. Host integration tests cover class-filtered
allocation, one-frame geometry, accounting changes, and foreign-token recovery.
The QEMU contract test uses synthetic addresses only. This does not activate
Buddy in normal boot: the active allocator remains PMM. The token is a physical
allocation description, not a CPU mapping or pointer; zeroing, mapping,
pinning, TLB maintenance, DMA coherency, and external device quiescence remain
separate platform responsibilities.


#### 0.0.71 candidate — common physical-frame backend contract

`PhysicalFrameBackend` defines a static, frame-granular interface shared by
the PMM and the detached claimed multi-zone Buddy manager. The associated
`FrameToken` type preserves each backend's distinct lifetime and ownership
model; `PhysicalFrameToken` exposes only the physical start address. A
`PhysicalFrameReleaseFailure` returns the original token after a rejected
release so a caller can retry through the same backend.

The normalized accounting snapshot contains frame size, total frames,
allocated frames, and immediately available frames. PMM availability includes
never-issued and reusable inventory, whereas Buddy availability is its free
frame count. Both implementations validate their native accounting before
returning the normalized snapshot.

This contract requires exclusive mutable access and is not a lock, scheduler
primitive, or concurrency guarantee. It does not unify page mapping, zeroing,
DMA pinning, bus translation, cache maintenance, IOMMU programming, or TLB
shootdown. The QEMU contract exercises PMM and Buddy against synthetic ranges
only. The normal boot allocator remains PMM; no production Buddy activation
or page-table allocation through this interface is implied. The common
allocation method is unconstrained; zone-class and DMA-placement requests remain
backend-specific rather than being silently flattened into the shared contract.


#### 0.0.72 accepted — generic kernel frame provider

`KernelFrameProvider<B>` is a kernel-side adapter over the portable
`PhysicalFrameBackend` contract. It retains the associated backend token and
error types, checks that normalized accounting is internally consistent,
rejects invalid frame addresses without discarding the token, and routes
release through the same backend that issued the token. A rejected release
continues to preserve the original token through
`PhysicalFrameReleaseFailure`.

The x86-64 `DirectMapView::view_frame` operation is generalized over
`PhysicalFrameToken`. Its returned `FrameWindow` carries an exclusive mutable
borrow of the concrete token, so the token cannot be released while the window
is live. The provider's zero-fill operation remains unsafe: the caller must
prove the token came from the exact backend instance, the active HHDM covers
the complete physical frame, the backend and view refer to the same validated
physical-memory domain, and no CPU alias or DMA/device reference can access
the frame concurrently.

The QEMU boot contract uses the provider with the normal PMM and active Limine
HHDM, verifies zero-fill at the beginning and end of one allocated frame, then
checks that release restores the normalized accounting snapshot. This does not
prove Buddy's physical ranges are HHDM-mapped. Buddy remains detached; the
normal boot allocator remains PMM. `DetachedPageTable` and
`RegisteredAddressSpace` still own PMM-specific `PhysicalFrame` tokens, so this
candidate does not yet provide backend-generic page-table construction or
reclamation, CR3 activation, TLB shootdown, or SMP synchronization.


#### 0.0.73 accepted — generic detached page-table workspace

`DetachedPageTable` now has a backend-token type parameter constrained by
`PhysicalFrameToken`. The default remains the PMM `PhysicalFrame` type, so the
existing x86-64 boot and address-space adapters continue to use their current
PMM-specific paths. The page-table constructor, owned 4 KiB map operation, and
mapping verifier accept the generic token type and access its bytes only
through the existing validated HHDM `DirectMapView`.

The builder can validate that a detached hierarchy is empty and transfer its
workspace borrow back to the caller without releasing the tokens. This generic
handoff deliberately does not decide which backend owns a token or free it.
`KernelFrameProvider::free_frame_workspace` is the matching release adapter;
it returns the failing token and slot index on a rejected release, leaving
previously released and not-yet-processed slots distinguishable.

The compile-time contract probe instantiates the builder API over the
associated token of any `PhysicalFrameBackend`. The QEMU runtime contract still
uses PMM tokens covered by the active HHDM. Buddy-backed table construction is
not executed until the Buddy domain has an independently verified HHDM
coverage proof. The `RegisteredAddressSpace` adapter and current page-table
reclamation transaction remain PMM-specific. No normal-boot allocator switch,
CR3 activation, TLB shootdown, or SMP synchronization is added.



## Expanded platform architecture

The current Kernel status above remains the source of truth for implemented
operating-system capabilities. The broader AI-Native Computing Platform
architecture is documented separately in
[Master Architecture](architecture/MASTER_ARCHITECTURE.md). The initial RHELMA
code reuse and integration boundary are documented in
[RHELMA Integration](integration/RHELMA_INTEGRATION.md). Hosted contracts live
in the separate `platform/` Cargo workspace and are not Kernel dependencies.

## Product strategy

**Status:** Product direction / planning document
**Scope:** Long-term product strategy; not an implementation commitment or release promise.

#### 1. Strategic direction

ZyrOS will pursue a **general-purpose, modular operating-system core with an initial focus on infrastructure products**.

The kernel should remain small, deterministic, secure, and independent of the network, cloud control plane, and AI services. Infrastructure capabilities belong in system services and product layers, not in the kernel.

The overall product is an **AI-Native Computing Platform** with an Intelligent Operating Environment as its user-facing experience. The first native product target remains **ZyrOS Node**: a managed node built on ZyrOS, intended to turn a supported physical or virtual machine into a reliable, remotely manageable infrastructure unit. A host-based Command Center prototype may validate Intelligence Core on Linux/Windows before native user-space services exist.

Hosting is one possible workload or commercial service built on the Node foundation. It is not the definition of ZyrOS and does not need to be the first native product.

#### 2. Product boundaries

Keep these layers separate:

1. **ZyrOS Core** — boot, architecture backends, memory safety and management, interrupt/exception foundations, and the minimum kernel primitives.
2. **System Services** — device management, networking, storage, identity, service lifecycle, observability, updates, and resource accounting as these capabilities are implemented.
3. **Product Runtime** — isolated execution and workload management, with explicit resource and security boundaries.
4. **Control Plane** — remote inventory, provisioning, policy, monitoring, licensing, and administration. It must not be required for local boot or basic operation.
5. **Products** — Node, Gateway, Edge, Cloud, Vault, AI Node, Desktop, Mobile and Hosting, composed from the capabilities above.
6. **Intelligence Plane** — model-independent reasoning, memory/context, Agent runtime, governance, execution and verification, outside the Kernel.
7. **Device Fabric** — authenticated device identity, discovery, capability exchange and controlled cross-Node coordination.
8. **RHELMA Integration** — optional user-space integration with its own human/workspace identity, network services and federation. RHELMA is not a Kernel or boot dependency.

Do not move billing, customer accounts, web panels, orchestration, or AI agents into the Kernel.

#### 3. Product portfolio

The following are candidate product directions, not promises that these capabilities exist today.

| Product | Purpose | Dependency / readiness gate |
|---|---|---|
| **ZyrOS Node** | A single managed infrastructure machine: installation, health, local administration, updates, and workload lifecycle | First product target; requires a reliable boot/update story, hardware inventory, service manager, networking, storage, security model, and supported workload runtime |
| **ZyrOS Gateway** | Network edge, firewall, VPN, DNS, and policy appliance | Requires stable network drivers, packet/network stack, configuration persistence, and security/update model |
| **ZyrOS Edge** | Remotely managed nodes at branches, sites, and industrial locations | Requires Node plus resilient offline operation, remote fleet management, and secure enrollment |
| **ZyrOS Vault** | Private storage, backup, restore, and replication | Requires storage drivers, filesystem or storage layer, integrity checks, encryption, and tested recovery |
| **ZyrOS Runtime** | A standard, isolated application/service execution environment | Requires process/task model, isolation, resource controls, IPC, and lifecycle supervision |
| **ZyrOS Cloud** | Multi-node infrastructure and private-cloud orchestration | Requires stable Node APIs, networking, storage, identity, scheduling, and failure handling |
| **ZyrOS AI Node** | Local model serving and managed AI workloads | Requires Runtime, hardware acceleration support, model lifecycle, resource isolation, and secure APIs |
| **ZyrOS Hosting** | Hosting workloads and managed hosting services | Requires Runtime, tenant isolation, networking, storage, quotas, metering, and operational automation |

Products may be delivered at different times and may have separate editions or commercial models. A product name does not imply that the corresponding feature is implemented.

#### 4. Why Node comes first

Node is the most useful first product boundary because it creates a concrete unit that later products can compose:

- one machine can be installed, enrolled, monitored, updated, and recovered;
- Gateway and Vault can become specialized Node profiles;
- Edge can add fleet operations and intermittent-connectivity behavior;
- Cloud can coordinate multiple Nodes;
- Hosting and AI workloads can run on a Node only after the runtime and isolation requirements are met.

The first Node milestone should be deliberately narrow. It should not attempt to be a cloud platform, hypervisor, container platform, or hosting control panel all at once.

#### 5. Phased delivery strategy

These are capability gates, not calendar promises.

##### Phase A — Kernel integrity

- Complete and keep reproducible the current boot and memory-management validation.
- Establish safe address-space activation only after the full dependency inventory and transition tests are complete.
- Define interrupt, exception, stack, and physical-memory ownership contracts.
- Preserve deterministic boot without network or AI dependencies.

##### Phase B — Minimum usable system

- Add a carefully scoped heap only when a concrete subsystem requires it.
- Define task/process and privilege boundaries.
- Add a minimal device model and selected drivers.
- Implement persistent storage and a filesystem only after ownership, crash behavior, and recovery are designed.
- Add networking with explicit security and test coverage.

##### Phase C — Node foundation

- Define a local service manager and declarative node configuration.
- Add local health reporting, logs, metrics, and resource accounting.
- Implement signed, recoverable system updates and rollback.
- Define secure remote enrollment and a local-first management API.
- Validate on a documented hardware compatibility set.

##### Phase D — First product release

Release ZyrOS Node only when installation, upgrade, rollback, recovery, security updates, supported hardware, and workload isolation have repeatable tests and documentation.

##### Phase E — Product expansion

Build Gateway, Edge, Vault, Runtime, Cloud, AI Node, and Hosting as compositions of proven shared capabilities. Avoid separate, duplicated foundations for each product.

#### 6. Commercial approach

Potential revenue streams include managed-node subscriptions, enterprise fleet management, support and maintenance, managed infrastructure services, and optional product modules.

The open-source/core and commercial boundaries should be decided separately from kernel architecture. Do not make the core depend on a paid account, license server, website, or remote control plane.

#### 7. Current reality and non-claims

At the time this strategy is written, ZyrOS is an experimental Rust `no_std` kernel tested on x86-64 in QEMU. The current kernel line is 0.0.78. A separate hosted `platform/` workspace now contains initial capability, device-protocol, intelligence-profile and model-routing contracts; these are not yet a production user-space or native OS services.

It is **not yet a usable server operating system**. In particular, a production-ready scheduler/process model, filesystem, networking stack, general driver set, service manager, application runtime, secure update system, and multi-node control plane must not be assumed to exist.

Therefore:

- ZyrOS Node is the first product target, not a currently shippable product.
- Existing Zyros hosting services must not be described as running on the ZyrOS kernel.
- Early Node control-plane prototypes may run on existing infrastructure, but must be labelled as prototypes and kept separate from claims about native kernel execution.
- No production workload should be moved onto ZyrOS until the relevant security, isolation, reliability, and recovery gates pass.

#### 8. Decision rule

Prefer the smallest kernel capability that enables a clearly specified, testable system service. Prefer shared services over product-specific duplication. Keep product strategy ambitious, but make public implementation and release claims match verified repository state and reproducible tests.



## Roadmap

#### 0.0.1 — First kernel entry

- [x] Define the project identity and first target.
- [x] Create a minimal freestanding Rust kernel skeleton.
- [x] Add Limine boot protocol markers.
- [x] Add serial output for QEMU.
- [x] Build the kernel ELF in CI.
- [x] Build a bootable ISO in CI.
- [x] Confirm the expected boot messages in QEMU.

#### 0.0.2 — Inspect the bootloader memory map

- [x] Add the Limine memory-map request.
- [x] Validate the response pointer and entry array.
- [x] Validate entry pointers, non-zero lengths, address overflow, ordering,
      and Limine alignment for usable/reclaimable regions.
- [x] Add a small allocation-free kernel-side memory-map view.
- [x] Print memory-map entries to the serial console.
- [x] Require memory-map validation in the QEMU smoke test.

#### 0.0.3 — CPU exceptions and diagnostics

- [x] Implement an Interrupt Descriptor Table for CPU exception vectors 0-31.
- [x] Use the active CS selector; defer a new GDT until it is actually required.
- [x] Implement normalized exception stack frames in small assembly stubs.
- [x] Implement serial reporting for vector, error code, RIP, CS, and RFLAGS.
- [x] Implement CR2 reporting for page-fault exceptions.
- [x] Add a dedicated QEMU test build that triggers INT3 (vector 3).
- [x] Pass normal-boot and controlled-exception QEMU tests on the pushed commit.

#### 0.0.4 — Minimal physical frame allocator

- [x] Add an allocation-free allocator over the validated boot memory map.
- [x] Allocate only from usable memory regions.
- [x] Skip physical address zero.
- [x] Return aligned physical frame addresses.
- [x] Keep bootloader-reclaimable and ACPI memory unavailable.
- [x] Add a QEMU smoke test for three distinct frame allocations.
- [x] Pass normal-boot and controlled-exception QEMU tests on the pushed commit.

#### 0.0.5 — Separate memory core from boot and architecture details

- [x] Define ZyrOS-owned `MemoryRegion` and `MemoryRegionKind` types.
- [x] Define the minimal `MemoryRegionSource` input contract.
- [x] Move Limine ABI parsing and validation into the Limine boot adapter.
- [x] Translate Limine-specific numeric region kinds into ZyrOS-owned values.
- [x] Make the physical frame allocator consume `MemoryRegionSource`, not Limine.
- [x] Supply frame size from the active architecture backend.
- [x] Pass normal-boot and controlled-exception QEMU tests on the pushed commit.

#### 0.0.6 — Physical frame release and reuse

- [x] Represent allocated frames as move-only ownership tokens.
- [x] Require the allocator to exclusively borrow its memory-region source.
- [x] Accept caller-provided reuse metadata; do not require a heap.
- [x] Release frames only when their ownership token is returned.
- [x] Validate allocator ownership, frame alignment, usable-region membership,
      and whether the frame was previously issued.
- [x] Return the ownership token when release fails.
- [x] Reuse released frames before issuing new frames from the memory map.
- [x] Test release, reuse, uniqueness, counters, and bounded workspace exhaustion.
- [x] Pass normal-boot and controlled-exception QEMU tests on the pushed commit.

#### 0.0.7 — Access allocated frames through the boot-provided direct map

- [x] Request the HHDM offset through the Limine boot adapter.
- [x] Keep the HHDM ABI outside the generic memory core.
- [x] Add an x86-64-specific bounded view over allocated usable frames.
- [x] Validate address addition and CPU-reported canonical-address width.
- [x] Test volatile byte writes and reads at the beginning and end of a frame.
- [x] Pass normal-boot and controlled-exception QEMU tests on the pushed commit.

#### 0.0.8 — Define portable virtual-memory mapping contracts

- [x] Add architecture-neutral virtual and physical address value types.
- [x] Add a page-size type that accepts non-zero power-of-two sizes.
- [x] Add logical read/write/execute permissions independent of hardware bits.
- [x] Reject empty permissions and writable-plus-executable combinations.
- [x] Validate page alignment and virtual/physical address-range overflow.
- [x] Add a one-page mapping descriptor with metadata-only offset translation.
- [x] Add QEMU checks for valid mappings and invalid descriptors.
- [x] Pass normal-boot and controlled-exception QEMU tests on the pushed commit.

#### 0.0.9 — Inspect active x86-64 page tables

- [x] Read the active CR3 root without modifying it.
- [x] Detect four-level or five-level paging from the active CR4.LA57 state.
- [x] Detect the CPU physical-address width.
- [x] Walk present entries and support 4 KiB, 2 MiB, and 1 GiB translations.
- [x] Calculate effective writable, executable, and user-accessible permissions.
- [x] Verify an allocated usable frame through the active HHDM.
- [x] Verify the kernel entry is executable and supervisor-only.
- [x] Reject non-canonical virtual addresses.
- [x] Pass normal-boot and controlled-exception QEMU tests on the pushed commit.

#### 0.0.10 — Construct a detached native x86-64 page-table mapping

- [x] Add bounded, aligned 64-bit entry access to allocated frame windows.
- [x] Allocate one table frame per active paging level (four or five).
- [x] Zero the allocator-owned table frames before writing entries.
- [x] Construct supervisor-only parent entries and one 4 KiB leaf mapping.
- [x] Validate canonical virtual addresses and CPU physical-address width.
- [x] Enforce readable mappings and W^X-compatible logical permissions.
- [x] Require NX support and active NXE for non-executable mappings.
- [x] Verify the detached hierarchy's parent and leaf entries through HHDM.
- [x] Keep the detached root inactive; do not write CR3 or invalidate TLBs.
- [x] Pass normal-boot and controlled-exception QEMU tests on the pushed commit.

#### 0.0.11 — Walk and validate a detached native page-table hierarchy

- [x] Preflight all parent and leaf entries before writing the one test mapping.
- [x] Walk the detached hierarchy independently of the mapping writer.
- [x] Translate byte addresses with non-zero in-page offsets.
- [x] Report effective writable, executable, and user-accessible permissions.
- [x] Return no translation for an unmapped page.
- [x] Reject non-canonical virtual addresses.
- [x] Pass normal-boot and controlled-exception QEMU tests on the pushed commit.

#### 0.0.12 — Support multiple 4 KiB mappings in a bounded detached hierarchy

- [x] Replace the one-mapping flag with an explicit mapping count.
- [x] Accept a caller-provided table-frame pool larger than the minimum root path.
- [x] Reuse existing intermediate tables for mappings in the same branch.
- [x] Allocate new intermediate tables only for missing branches.
- [x] Keep all mapping and table metadata bounded and heap-free.
- [x] Verify multiple mappings with read/write, read-only, and read/execute leaves.
- [x] Reject duplicate virtual pages.
- [x] Reject workspace exhaustion during preflight without changing the hierarchy.
- [x] Keep the detached root inactive; do not write CR3 or invalidate TLBs.
- [x] Pass normal-boot and controlled-exception QEMU tests on the pushed commit.

#### 0.0.13 — Unmap detached pages and reclaim empty page tables

- [x] Add caller-owned activity metadata for the bounded table-frame workspace.
- [x] Track active table frames without assuming active slots form a prefix.
- [x] Add 4 KiB leaf unmapping and return the removed translation.
- [x] Reclaim empty intermediate tables from leaf toward the root.
- [x] Preserve the root table and caller ownership of mapped backing frames.
- [x] Reuse reclaimed table-frame slots for later mappings.
- [x] Test missing-page unmap, mapping counters, branch reclamation, and reuse.
- [x] Pass normal-boot and controlled-exception QEMU tests on the pushed commit.

#### 0.0.14 — Track portable address-space lifecycle

- [x] Add stable, monotonically increasing address-space identifiers.
- [x] Add Building, Ready, and Retired lifecycle states.
- [x] Use caller-provided bounded registry storage; do not require a heap.
- [x] Track mapping additions/removals reported after backend success.
- [x] Reject retirement while mappings remain.
- [x] Destroy only retired records and reuse slots without reusing identifiers.
- [x] Test capacity, transitions, accounting, retirement, destruction, and reuse.
- [x] Pass normal-boot and controlled-exception QEMU tests on the pushed commit.

#### 0.0.15 — Connect address-space lifecycle to detached native page tables

- [x] Add an x86-64 adapter composing a portable registry record with a detached page table.
- [x] Require registry and native mapping counts to match before each operation.
- [x] Commit registry mapping additions only after native mapping succeeds.
- [x] Commit registry mapping removals only after a native leaf is removed.
- [x] Roll back a native mapping if its registry addition unexpectedly fails.
- [x] Reject new mappings after retirement.
- [x] Test duplicate-map failure, missing-page unmap, translation offsets, lifecycle transitions, and explicit frame return.
- [x] Pass normal-boot and controlled-exception QEMU tests on the pushed commit.

#### 0.0.16 — Support concurrent isolated detached address spaces

- [x] Add exclusive handles to individual portable address-space registry slots.
- [x] Add safe simultaneous mutable leases for two distinct records.
- [x] Reject attempts to lease the same record twice.
- [x] Allow two `RegisteredAddressSpace` adapters to remain attached simultaneously.
- [x] Construct two distinct detached native page-table roots.
- [x] Map the same virtual address to different physical backing frames in each root.
- [x] Verify independent translations and independent mapping counts.
- [x] Verify unmapping one space does not alter the other.
- [x] Retire and destroy each record independently after removing its mappings.
- [x] Return both page-table workspaces explicitly after the adapters are dropped.
- [x] Pass normal-boot and controlled-exception QEMU tests on the pushed commit.

#### 0.0.17 — Read-only address-space activation preflight

- [x] Snapshot CR0, CR3, CR4, and EFER without modifying processor state.
- [x] Validate active paging prerequisites and root geometry.
- [x] Capture current IDTR and GDTR.
- [x] Define critical mapping roles for kernel code, stack, IDT, GDT, and HHDM.
- [x] Compare active and detached physical translations and effective permissions.
- [x] Test that an incomplete candidate root is rejected before activation.
- [x] Pass normal-boot and controlled-exception QEMU tests on the pushed commit.

#### 0.0.18 — Add bounded shared kernel mappings across detached address spaces

- [x] Define a supervisor-only 4 KiB high-half shared-kernel mapping descriptor.
- [x] Validate canonical high-half placement for four- and five-level paging.
- [x] Apply the same virtual-to-physical mapping and permissions to two distinct roots.
- [x] Borrow one physical backing frame without transferring ownership.
- [x] Roll back the first install if the second address space rejects its mapping.
- [x] Remove the mapping from both roots with preflight and best-effort restoration.
- [x] Test identical physical translations and supervisor-only RX permissions.
- [x] Test rejection of low-half addresses and rollback after a second-root conflict.
- [x] Pass normal-boot and controlled-exception QEMU tests on the pushed commit.


#### 0.0.19 — Manage bounded shared-kernel mapping regions

- [x] Describe contiguous 4 KiB high-half regions with one permission policy.
- [x] Validate canonical range boundaries, alignment, and address overflow.
- [x] Reserve non-overlapping virtual intervals in caller-owned bounded storage.
- [x] Reject physical aliases with conflicting permission policies.
- [x] Map a complete region into two distinct detached address spaces.
- [x] Roll back earlier pages when a later mapping fails.
- [x] Preflight every page before region unmapping and restore on later failure.
- [x] Retain an Inconsistent reservation if rollback cannot restore both roots.
- [x] Test overlap, alias policy, capacity, two-page mapping, permissions, unmap, and release.
- [x] Pass normal-boot and controlled-exception QEMU tests on the pushed commit.

#### 0.0.20 — Borrow existing supervisor physical pages into detached roots

- [x] Derive a non-owning 4 KiB physical-page proof from the active page-table inspector.
- [x] Accept 4 KiB sub-pages of larger active mappings.
- [x] Reject unmapped, non-canonical, user-accessible, zero, and out-of-range sources.
- [x] Map borrowed pages without manufacturing allocator ownership tokens.
- [x] Prevent writable or executable permission escalation beyond the active source mapping.
- [x] Reuse the same bounded page-table writer for owned and borrowed backing pages.
- [x] Test an actual active kernel-code page, translation, duplicate rejection, conditional permission escalation rejection, and unmap.
- [x] Pass normal-boot and controlled-exception QEMU tests on the pushed commit.

#### 0.0.21 — Build a bounded critical kernel mapping set

- [x] Assign role-specific candidate permissions to kernel code, stack, IDT, GDT, and HHDM sentinels.
- [x] Validate every active source mapping before writing the candidate.
- [x] Detect conflicting target permissions for same-page roles and physical aliases.
- [x] Require caller-provided bounded storage for unique mapped page addresses.
- [x] Test that an undersized workspace is rejected without modifying the candidate.
- [x] Borrow existing ordinary-RAM pages without transferring frame ownership.
- [x] Map each unique critical page once into an empty detached candidate.
- [x] Roll back all pages installed by a failed build operation.
- [x] Run activation preflight against the populated candidate and verify every supplied sentinel.
- [x] Pass normal-boot and controlled-exception QEMU tests on the pushed commit.

The resulting candidate is still a bounded sentinel set, not a complete kernel address space; do not load it into CR3.

#### Later milestones (not implementation commitments yet)

- A larger reusable-frame metadata workspace, once the kernel has a suitable memory backing facility.
- A ZyrOS-owned active virtual-memory mapping engine; the bounded critical kernel mapping set is installed into detached roots only, and activation preflight remains read-only.
- A small heap allocator, only when required by a kernel service.
- A minimal execution/task model.
- Communication between isolated services.
- Device abstraction and selected drivers.
- A modular service manager.
- An AI coordination service outside the kernel.
- An adaptive user interface and application compatibility layers.
- Additional architecture and boot-adapter ports.

A milestone is complete only after the corresponding GitHub Actions build and
QEMU tests pass on the pushed commit. Later items are directions for evaluation,
not commitments to implement every listed subsystem.


#### 0.0.22 — Correct native page-table workspace exhaustion fixture

- [x] Reduce the native detached page-table test pool from 20 to 12 frames,
      matching the intended exhaustion scenario.
- [x] Verify fewer than three table frames remain before requesting a new
      branch that requires three intermediate tables.
- [x] Print the available table-frame count in QEMU diagnostics.
- [x] Retain the atomicity assertions: no new leaf, no mapping-count change,
      and no table-frame consumption after `TableWorkspaceExhausted`.
- [x] Pass normal-boot and controlled-exception QEMU tests on the pushed commit.


#### 0.0.23 — Audit the complete linker-defined kernel image

- [x] Export page-aligned linker boundaries for text, Limine requests, rodata,
      and the combined writable data/BSS load segment.
- [x] Validate segment order, non-empty ranges, 4 KiB start alignment, and
      non-overlapping page-rounded ranges.
- [x] Walk every 4 KiB page in every linker-defined segment through the active
      page-table inspector, accepting larger active page mappings.
- [x] Require supervisor-only mappings and the minimum access required by each
      ELF segment (execute for text, write for requests and writable data).
- [x] Report per-segment writable, executable, and W+X page counts.
- [x] Add QEMU checks for valid/invalid synthetic ranges and a live audit that
      rejects missing pages, user mappings, and missing required permissions.
- [x] Pass normal-boot and controlled-exception QEMU tests on the pushed commit.

This is an image inventory and audit, not a complete replacement address space.
It does not cover the full boot stack, bootloader response objects, allocator
metadata, all HHDM ranges, device mappings, or per-CPU state. Do not activate
the detached candidate or write CR3.


#### 0.0.24 — Build every linker-defined kernel image page in a detached root

- [x] Add an allocation-free iterator over all validated image pages.
- [x] Extend critical mapping roles to text, boot requests, read-only data,
      and writable data/BSS.
- [x] Build the candidate from every linker-defined image page.
- [x] Enforce RX text, RO/NX immutable image pages, and RW/NX writable data.
- [x] Add current stack, IDT, GDT, code-entry, and HHDM-root sentinels when
      they are not already covered by an image page.
- [x] Keep the 12-frame native workspace-exhaustion regression test isolated
      from the larger complete-image candidate workspace.
- [x] Preflight every required mapping in the detached candidate.
- [x] Pass normal-boot and controlled-exception QEMU tests on the pushed commit.

The candidate covers the complete linker-defined kernel image, not every
runtime dependency. Do not activate it or write CR3.

#### 0.0.25 — Replace the bootloader entry stack with a ZyrOS-owned bootstrap stack

- [x] Add a small assembly `_start` trampoline and call Rust only after switching stacks.
- [x] Reserve a dedicated 64 KiB page-aligned NOLOAD bootstrap stack.
- [x] Export and assert the stack start, end, top, alignment, and exact size in the linker script.
- [x] Add the bootstrap stack as a fifth linker-defined kernel image segment.
- [x] Assign every bootstrap-stack page the explicit supervisor RW/NX `KernelStack` role.
- [x] Validate that the active RSP lies inside the exported stack bounds.
- [x] Add mandatory QEMU checks for stack validation in normal and controlled-exception boots.
- [x] Pass Rust build, ELF inspection, normal QEMU boot, and controlled-exception QEMU tests on the pushed commit.

This milestone replaces the temporary Limine entry stack before Rust executes.
It does not add per-CPU stacks, IST stacks, task stacks, or stack growth.
The detached candidate remains inactive; do not write CR3.

#### 0.0.26 — Capture a ZyrOS-owned boot information snapshot

- [x] Inventory the Limine responses currently consumed by kernel code.
- [x] Confirm the current inventory is limited to memory map and HHDM.
- [x] Validate memory-map and HHDM response revisions.
- [x] Validate HHDM offset non-zero and 4 KiB alignment.
- [x] Copy normalized memory regions into fixed kernel-owned storage without
      heap allocation.
- [x] Copy the HHDM offset as a scalar.
- [x] Clear and verify the consumed response-pointer fields in the request records.
- [x] Revalidate copied memory-region capacity, length, overflow, ordering,
      and overlap.
- [x] Keep Limine ABI types private to the boot module.
- [x] Make the physical frame allocator consume `BootInfoSnapshot`.
- [x] Add synthetic copy-contract tests and mandatory QEMU markers.
- [x] Pass Rust build, ELF inspection, normal QEMU boot, and controlled-
      exception QEMU tests on the pushed commit.

The snapshot does not reclaim or overwrite Limine response memory. The HHDM
remains an active mapping supplied by the bootloader. No CR3 switch or TLB
operation is introduced.

#### Next evaluation items

- Inventory allocator metadata, active page-table pages, and every direct-map
  range that the kernel will still need after a future address-space switch.
- Establish an explicit ownership and lifetime contract for bootloader-reclaimable
  memory before considering any reclamation.
- Keep address-space activation disabled until the full transition dependency
  inventory is complete and independently tested.


#### 0.0.27 — Inventory active paging and runtime memory dependencies

- [x] Add a bounded, allocation-free traversal of every distinct active
      x86-64 page-table frame reachable from CR3.
- [x] Record each table frame's physical address and paging level.
- [x] Handle four- and five-level paging and skip large-page leaves.
- [x] Deduplicate same-level references and reject cross-level aliases.
- [x] Reject insufficient inventory storage and malformed child-table frames.
- [x] Classify active page-table frames against the normalized boot memory map.
- [x] Reject active page-table frames classified as Usable/allocatable.
- [x] Verify exact supervisor HHDM translations for all active table frames.
- [x] Audit every Usable and BootloaderReclaimable HHDM range by actual mapping
      span (4 KiB, 2 MiB, or 1 GiB).
- [x] Verify the allocator object and free-frame metadata workspace are inside
      the owned bootstrap stack with supervisor RW/NX mappings.
- [x] Pass Rust build, ELF inspection, normal QEMU boot, and controlled-
      exception QEMU tests on the pushed commit (`e30a456`, GitHub Actions #36).

This is a read-only inventory. It does not reclaim bootloader memory or modify
active paging state. The old CR3 remains active.

#### 0.0.28 — Define physical memory ownership and reservations

- [x] Add platform-neutral reservation records with stable identifiers,
      physical ranges, owner, purpose, and descriptive lifetime metadata.
- [x] Add a fixed-capacity, ordered reservation registry with caller-owned
      storage and explicit capacity/overflow failures.
- [x] Permit nested claims by the same owner; reject byte-overlapping claims
      from different owners and cross-owner claims sharing an allocation frame.
      Keep allocator exclusion based on the union of accepted ranges.
- [x] Make the physical frame allocator exclude every frame touched by a
      reservation, including partial-page overlaps.
- [x] Record physical pages for the linker-defined kernel image and bootstrap
      stack before enabling the allocator.
- [x] Record the full kernel-owned boot snapshot backing store.
- [x] Record all active page-table frames using ownership inferred from the
      normalized boot map until the old address space is retired.
- [x] Record the current IDT and GDT descriptor-table pages with their existing
      owner and appropriate lifetime metadata.
- [x] Record the allocator reuse-metadata workspace.
- [x] Audit every reservation against the normalized boot memory map and
      reject missing or bad-memory coverage.
- [x] Add synthetic tests for ordering, stable IDs, same-owner nested claims,
      byte-overlap and allocation-frame owner rejection, overlap-union accounting,
      partial-page rounding,
      allocator exclusion, reuse, capacity, and overflow.
- [x] Pass Rust build, ELF inspection, normal QEMU boot, and controlled-
      exception QEMU tests on the exact pushed commit (success confirmed by the
      project maintainer).

This milestone records ownership only. It does not release reservations or
reclaim bootloader memory. The old CR3 remains active and no TLB operation is
introduced.

#### 0.0.29 — Reclaim bootloader memory with an audited lifecycle

- [x] Preserve the original `BootloaderReclaimable` map classification until
      the complete handoff-readiness audit succeeds.
- [x] Add a distinct `ReclaimedBootloader` classification so PMM can report
      reclaimed frames separately from firmware-declared usable RAM.
- [x] Require every active page-table frame to have a matching reservation and
      a supervisor HHDM mapping.
- [x] Require all bootloader-reclaimable HHDM spans to be mapped, supervisor-only,
      and writable before those frames can enter PMM.
- [x] Require exact reservations for the current IDT/GDT pages and, when a
      real TSS is present, its active 64-bit backing pages.
- [x] Follow Limine base revision 5+ TR base=0/limit=0 no-TSS machine-state
      guarantee after verifying the bootloader's revision acknowledgement;
      do not infer or dereference a TSS from a GDT slot.
- [x] Keep strict effective-limit, I/O-map, mapping, and reservation checks for
      any real TSS descriptor.
- [x] Fail closed when an active LDT or an unknown-owner reservation exists in
      bootloader-reclaimable memory; verify RFLAGS.IF remains clear.
- [x] Require kernel image, bootstrap stack, boot snapshot, active page tables,
      descriptor tables, and allocator metadata to be represented in the ledger.
- [x] Admit only unreserved `BootloaderReclaimable` frames to the PMM; keep active
      page tables, GDT/IDT, and optional TSS frames excluded.
- [x] Keep `ExecutableAndModules`, ACPI, NVS, reserved, bad-memory, framebuffer,
      and unknown regions non-allocatable.
- [x] Report usable, reclaimed-bootloader, and reservation-excluded frame counts
      separately.
- [x] Document that PMM frames are not zeroed and require full initialization
      before use or exposure to another protection domain.
- [x] Add synthetic tests for selective map conversion, reservation exclusion,
      non-reclaimable map preservation, and unknown-owner fail-closed behavior.
- [x] Add normal and controlled-exception QEMU acceptance checks for the new
      reclaim lifecycle markers.
- [x] Pass Rust build, ELF inspection, normal QEMU boot, and controlled-
      exception QEMU tests on the exact corrected 0.0.29 commit (success
      confirmed by the project maintainer).

Safety boundary: this milestone does not release any active page-table frame,
change CR3, modify active page tables, invalidate TLBs, start APs, or reclaim
`ExecutableAndModules`/ACPI/firmware/device memory. The current bootloader GDT
remains reserved until replaced. Limine base revision 5+ specifies that no TSS
is present at entry (TR base=0, limit=0); this is accepted only after checking
the acknowledged base revision. The current exception IDT uses IST=0,
RFLAGS.IF is verified clear, and no user-mode transition exists. Before any
privilege/IST path is enabled, ZyrOS must install its own GDT/TSS and reserve
its RSP0/IST backing. A future SMP implementation must provide and own its AP
startup trampoline before related bootloader memory is considered reclaimable.

#### 0.0.30 — Complete the independent kernel address space

- [x] Build a detached candidate from every linker-defined kernel-image page.
- [x] Include every page touched by the active IDT/GDT and any real TSS (or the
      verified Limine base-revision-5+ no-TSS entry state).
- [x] Include the bootstrap stack, boot snapshot storage, allocator object, and
      allocator metadata workspace in the explicit dependency list.
- [x] Populate every `Usable` and `BootloaderReclaimable` HHDM range. Use 2 MiB
      leaves where both virtual and physical alignment permit; use 4 KiB leaves
      for range edges and pre-existing critical pages.
- [x] Keep firmware, ACPI, framebuffer, MMIO/device, reserved, and unknown ranges
      outside the candidate unless a separate runtime dependency explicitly
      requires them.
- [x] Audit every 4 KiB sub-page in allocatable HHDM ranges against the active
      root for identity translation, writable access, supervisor-only access,
      and NX in the candidate.
- [x] Reject writable HHDM aliases of executable or intentionally read-only
      critical pages before candidate construction.
- [x] Verify every candidate page-table workspace frame, including unused reserve
      frames, is reachable through the candidate HHDM.
- [x] Explicitly include active page-table frames outside the allocatable HHDM
      ranges, preserving their source writability and forcing NX.
- [x] Define explicit ownership and lifetime for every candidate page-table frame
      through the existing move-only `PhysicalFrame` tokens.
- [x] Exercise a real 2 MiB candidate leaf through unmap, absence verification,
      remap, and first/middle/last translation checks.
- [x] Preserve the detached-only boundary: no CR3 write, active table mutation,
      TLB invalidation, privilege transition, or interrupt enable.
- [x] Pass Rust build, ELF inspection, normal QEMU boot, and controlled-exception
      QEMU tests on the exact pushed 0.0.30 commit (success confirmed by the
      project maintainer).

#### 0.0.31 — Evaluate address-space activation readiness

- [x] Compare the active and candidate roots across the complete runtime
      dependency set established by 0.0.30.
- [x] Verify the current RSP, complete 64 KiB bootstrap-stack coverage, and
      at least 2 KiB of exception-entry headroom in the candidate.
- [x] Verify IDTR/GDTR and CS/SS/TR/LDTR remain unchanged during the rehearsal.
- [x] Audit the active ring-0 64-bit code descriptor in the current GDT.
- [x] Audit all 32 exception gates, selectors, attributes, reserved bits, IST
      fields, and candidate handler RX mappings.
- [x] Require Limine base-revision-5+ no-TSS entry state, IST=0, inactive LDT,
      and disabled maskable interrupts.
- [x] Verify candidate-root and rollback-root physical reachability through the
      candidate HHDM; retain allocator and page-table ownership dependencies.
- [x] Evaluate unchanged 4-/5-level paging depth, PCID-preserving CR3 encoding,
      non-global TLB invalidation semantics, and the CR4.PGE global-flush plan.
- [x] Perform a read-only transition rehearsal and prove CR0/CR3/CR4/EFER and
      descriptor state are unchanged; do not write CR3 or execute TLB operations.
- [x] Publish a Go/No-Go report with explicit blockers. Expected result is
      NO-GO solely because no tested post-switch rollback mechanism exists.
- [x] Keep actual CR3 activation disabled.
- [x] Pass Rust build, ELF inspection, normal QEMU boot, and controlled-exception
      QEMU tests on the exact pushed 0.0.31 commit `4e7c13c` (maintainer-confirmed).

Safety boundary: the proposed CR3 value is diagnostic only. The rehearsal does
not execute MOV CR3, INVLPG, INVPCID, change CR4.PGE, enable interrupts, start
APs, or perform a privilege transition. Do not activate the candidate until a
separate milestone implements and tests both the switch and rollback paths.


#### 0.0.32 — Controlled post-switch CR3 rollback probe

- [x] Add a one-shot atomic rollback guard that captures the old CR3 before a
      controlled transition and rejects repeated arming.
- [x] Restore the saved CR3 from the common architectural exception dispatcher
      before serial diagnostics when an exception occurs while the guard is armed.
- [x] Clear CR3 no-flush on rollback to invalidate non-global translations;
      invalidate global translations with INVPCID type 2 when supported, or a
      CR4.PGE toggle otherwise.
- [x] Read CR3 back after rollback and compare the exact saved root and PCID/
      cache-control bits.
- [x] Add a dedicated `qemu-cr3-rollback-test` feature that loads the detached
      candidate and deliberately raises #UD through the existing IDT.
- [x] Add a separate CI build/ISO/QEMU test for the post-switch rollback path.
- [x] Pass normal build, ELF inspection, normal QEMU boot, controlled exception,
      and post-switch rollback tests; success confirmed by the project maintainer.

Safety boundary: normal boot still does not load the candidate into CR3. This
is a single-BSP, controlled-exception probe, not production activation. It does
not establish recovery from double/triple faults, invalid exception-entry
mappings, SMP/TLB shootdown, external interrupts, CPL3, or process isolation.


#### 0.0.33 — Kernel-owned GDT/TSS and Double Fault IST1 (accepted)

- [x] Install an IST0 bootstrap IDT, then copy the active bootloader GDT into
      aligned kernel-owned storage while preserving active CS/SS descriptors
      and selector indices; clear an obsolete in-table TR slot when present.
- [x] Append a 64-bit available-TSS descriptor, load the new GDTR, reload the
      active CS selector, and execute LTR.
- [x] Initialize a 104-byte TSS with RSP0, IST1, and no I/O bitmap.
- [x] Route the architectural Double Fault gate through IST1 after auditing
      active IDT/GDT/TSS/IST1 backing pages as supervisor RW/NX.
- [x] Extend candidate-root exception auditing to include the TSS contract and
      every page of the dedicated IST1 stack.
- [x] Add a QEMU-only INT3-through-IST1 test that verifies the exception frame
      lies inside the dedicated stack.
- [x] Preserve disabled external interrupts, inactive LDTR, no CPL3 transition,
      and detached-only candidate address spaces.
- [x] Pass Rust build, ELF inspection, normal QEMU boot, controlled exception,
      IST1 stack-switch, and CR3 rollback tests on the exact pushed commit
      (success confirmed by the maintainer).

Safety boundary: the INT3 test verifies IST stack switching but does not
intentionally trigger a Double Fault. It does not establish Double Fault or
triple-fault recovery, external IRQ handling, SMP, CPL3, or production CR3
activation.


#### 0.0.34 — Explicit physical-frame zeroing (accepted)

- [x] Add an explicit volatile zero-fill operation to an exclusively borrowed
      HHDM frame window; do not expose a raw pointer.
- [x] Preserve the allocator contract: allocations and reused frames are not
      implicitly zeroed; callers must initialize memory before less-trusted use.
- [x] Extend the live QEMU direct-map test to write a non-zero pattern to every
      byte, zero the complete frame, verify every byte, and leave it clean.
- [x] Require serial and debug-console markers for the zero-fill test in every
      normal, exception, IST1, and CR3 rollback QEMU run.
- [x] Pass Build and QEMU boot-test GitHub Actions workflow on the exact pushed commit (success confirmed by the project maintainer).

Safety boundary: no automatic zero-on-allocation/release, no active page-table
mutation, no CR3 write, no TLB operation, no interrupt enable, and no CPL3.


#### 0.0.35 — Detached 4 KiB page protection (accepted)

- [x] Add a bounded `protect_4k` operation to the detached x86-64 page-table
      builder; change only the leaf writable and NX bits.
- [x] Preserve the physical frame and unrelated leaf flags, and keep mapping
      accounting unchanged.
- [x] Verify the updated effective permissions; restore and re-verify the old
      leaf if the post-write check fails.
- [x] Return `None` for missing pages; reject non-canonical addresses, unsupported
      2 MiB leaves, unreadable policies, and NX-disabled non-executable requests.
- [x] Expose detached permission updates through `RegisteredAddressSpace`
      without changing its mapping count or allowing updates after retirement.
- [x] Add QEMU lifecycle checks for RW/NX -> RO/NX -> RX -> RW/NX and for
      missing-page, non-canonical, and 2 MiB fail-closed behavior.
- [x] Pass Rust build, ELF inspection, normal boot, controlled exception, IST1,
      and CR3 rollback QEMU tests on the exact pushed commit (success confirmed by the project maintainer).

Safety boundary: no active page-table mutation, CR3 write, TLB invalidation,
interrupt enable, or CPL3 transition. The API does not discover all aliases of a
physical frame; callers must complete an alias/W^X audit before granting execute
permission.


#### 0.0.36 — Detached guard-page reservation (accepted)

- [x] Add a canonical, page-aligned 4 KiB guard reservation to detached x86-64
      page tables using a software marker in a non-present leaf entry.
- [x] Keep guard reservations separate from present mapping counts and report
      guard encounters distinctly from ordinary unmapped pages.
- [x] Reject duplicate guards, mappings over guards, and ordinary protection or
      unmapping operations that target a guard page.
- [x] Add explicit guard release and reclaim empty intermediate page-table
      frames when the final leaf in a branch is removed.
- [x] Expose guard operations through `RegisteredAddressSpace` and reject
      retirement while guard reservations remain.
- [x] Add QEMU checks for guard reservation, collision, release, accounting,
      non-canonical/misaligned input, and branch reclamation.
- [x] Pass Rust build, ELF inspection, normal boot, controlled exception, IST1,
      CR3 rollback, and guard-page lifecycle QEMU tests on the exact pushed commit
      (success confirmed by the project maintainer).

Safety boundary: guard markers exist only in detached candidate page tables.
The normal active root, CR3, TLB state, interrupt state, and privilege level
remain unchanged. This milestone does not install a live stack guard or test a
hardware fault caused by dereferencing a guard page.


#### 0.0.37 — Guarded shared kernel-region transactions (accepted)

- [x] Extend a shared kernel region with optional leading and trailing guard pages.
- [x] Validate guard address overflow and canonical supervisor-high-half bounds.
- [x] Include guard pages in the region registry's virtual-overlap reservations.
- [x] Install paired non-present guard markers in both detached roots before
      mapping the region pages.
- [x] Verify both guard markers during unmap preflight before removing any page.
- [x] Release paired guards only after successful removal of all mapped pages.
- [x] Retain an `Inconsistent` region record if mapping or guard rollback cannot
      restore both roots.
- [x] Add QEMU checks for guard overlap, mapping collision, mismatched-guard
      preflight, successful unmap, and paired guard release.
- [x] Pass Rust build, ELF inspection, normal boot, controlled exception, IST1,
      CR3 rollback, and guarded shared-region QEMU tests on the exact pushed commit
      (success confirmed by the project maintainer).

Safety boundary: all guarded-region operations remain in detached page tables.
No active CR3 change, TLB invalidation, live bootstrap/IST stack guard, external
interrupt enable, or CPL3 transition is introduced.


#### 0.0.38 — Portable address-space guard accounting (accepted)

- [x] Add a separate guard-reservation count to portable address-space records
      and read-only `AddressSpaceInfo` snapshots.
- [x] Add checked guard add/remove accounting to the registry and exclusive
      record handles, including overflow, underflow, and retired-state checks.
- [x] Reject address-space retirement while present mappings or guard
      reservations remain; require both counts to be zero before destruction.
- [x] Synchronize registered x86-64 guard reservation/release with the portable
      record only after native page-table operations succeed.
- [x] Roll back native guard installation on registry-commit failure and
      restore a released marker if registry accounting cannot be committed.
- [x] Verify mapping and guard counts during adapter attachment and before each
      registered operation.
- [x] Extend portable lifecycle and QEMU guard-lifecycle assertions.
- [x] Pass Rust build, ELF inspection, normal boot, controlled exception, IST1,
      CR3 rollback, and all address-space/guard QEMU tests on the exact pushed
      commit (successful workflow confirmed by the project maintainer).

Safety boundary: the registry remains descriptive bookkeeping for detached
address spaces. No active CR3 change, TLB invalidation, live stack guard,
external interrupt enable, CPL3 transition, or production process isolation is
introduced.


#### 0.0.39 — Account for intermediate page-table branches (accepted)

- [x] Add a separate intermediate page-table branch count to portable
      address-space records and read-only snapshots; exclude the root and mapped
      data frames explicitly.
- [x] Add checked branch add/remove operations to the registry and exclusive
      record handles, including overflow, underflow, and retired-state checks.
- [x] Synchronize registered x86-64 branch accounting with the detached native
      hierarchy on attachment and before each registered operation.
- [x] Commit branch growth after successful mapping/guard installation and
      branch reclamation after successful unmap/guard release.
- [x] Reject retirement and destruction while intermediate page-table branches
      remain.
- [x] Extend portable lifecycle and QEMU tests for branch-count underflow,
      retirement blocking, two-root synchronization, and full branch reclaim.
- [x] Pass Rust build, ELF inspection, normal boot, controlled exception, IST1,
      CR3 rollback, and all registered address-space QEMU tests on the exact
      pushed commit (success confirmed by the project maintainer).

Safety boundary: this is lifecycle accounting for detached page-table branches.
It does not transfer mapped data-frame ownership, release the root frame,
activate an address space, invalidate TLBs, or establish production process
isolation.


#### 0.0.40 — Explicit detached page-table frame reclamation (candidate)

- [x] Add allocator-side validation for a live `PhysicalFrame` ownership token
      and expose the remaining bounded reuse capacity.
- [x] Add an explicit handoff that consumes a detached page-table builder only
      when mapping and guard counts are zero, no intermediate branch is active,
      and the retained root is empty.
- [x] Verify every root/workspace token belongs to the supplied physical-frame
      allocator and that the reuse workspace can accept the complete batch.
- [x] Return a reclamation handle that explicitly frees the root and all
      inactive page-table workspace tokens while preserving any token whose
      release fails.
- [x] Add a QEMU lifecycle test that maps and unmaps a page, reclaims the empty
      root/workspace, reallocates the same frames, and returns the test frames.
- [x] Require the new serial and debug-console markers in the normal QEMU test.
- [ ] Pass Rust build, ELF inspection, normal boot, controlled exception, IST1,
      CR3 rollback, and page-table frame-reclamation QEMU tests on the exact
      pushed commit.

Safety boundary: the reclamation handoff is unsafe because the caller must
guarantee that the detached root was never loaded into CR3 and that no CPU or
external code retains a reference to its table frames. The handoff does not
release mapped data frames, activate a new root, invalidate TLBs, or reclaim
active Limine page tables.


#### 0.0.41 — Registered address-space destruction

- Add a read-only reclaim preflight for detached page-table hierarchies.
- Coordinate registry retirement with page-table frame reclamation.
- Keep the registry slot occupied until all table-frame tokens are returned.
- Preserve retryability on physical allocator release failures.
- Keep mapped data-frame ownership with the caller.
- Do not tear down the active root or perform TLB shootdowns in this milestone.


#### 0.0.41 — Registered detached address-space destruction

- [x] Preflight mapping, guard, and intermediate page-table branch counts.
- [x] Reject destruction while any mapping or guard remains.
- [x] Keep the registry record occupied during page-table frame reclamation.
- [x] Preserve frame ownership tokens and permit retry after PMM release failure.
- [x] Remove the registry record only after all page-table frame tokens are returned.
- [x] Pass the maintainer-confirmed Build and QEMU boot-test workflow.

#### 0.0.42 — Shared physical-frame reference management (accepted)

- [x] Add a bounded platform-neutral registry that owns physical-frame tokens.
- [x] Issue non-copyable reference tokens and require explicit retain operations.
- [x] Return a physical frame to the PMM only after its final reference is released.
- [x] Preserve the frame and reference if the PMM rejects final release; support retry.
- [x] Reject references from a different registry and validate slot generations.
- [x] Add QEMU coverage for reference counting, workspace exhaustion, rollback,
      retry, final release, and frame reuse.
- [x] Pass maintainer-confirmed Build and QEMU boot-test CI.

#### 0.0.43 — Shared-frame mapping integration (accepted)

- [x] Add a registered-address-space API that retains a frame reference before
      installing a 4 KiB shared mapping.
- [x] Roll back the retained reference when the page-table mapping fails.
- [x] Return a distinct, non-copyable mapping token for each successful alias.
- [x] Verify physical-frame identity before removing a shared mapping.
- [x] Release the mapping token after unmapping; preserve it on failure and
      report whether the mapping was already removed.
- [x] Add QEMU coverage for two independent roots, failed-map rollback,
      mismatched-token rejection, staged unmapping, and final-owner release.
- [x] Pass Build and QEMU boot-test CI on the pushed commit (confirmed by the project maintainer).
- [ ] Add TLB and SMP-safe lifetime rules before any active-root sharing.

#### 0.0.44 — Local TLB invalidation planning (accepted)

- [x] Capture CR3/CR4 and PCID/INVPCID/PGE capability state.
- [x] Plan page, single-PCID, all-non-global, and all-including-global flushes.
- [x] Validate canonical linear addresses and PCID bounds.
- [x] Add capability-gated INVLPG, INVPCID, CR3-reload, and PGE-toggle execution.
- [x] Require IF=0 and reject stale CPU state before local execution.
- [x] Add normal-boot QEMU contract tests for planning and fail-closed fallbacks.
- [x] Pass Build and QEMU boot-test CI on commit `35f1bb0` (GitHub Actions #60, confirmed by the project maintainer).
- [ ] Add remote CPU shootdown and lifetime coordination before active-root
      mapping mutation or shared-frame reclamation.


#### 0.0.45 — CPU feature and topology discovery (accepted)

- [x] Add read-only CPUID identity and feature inventory.
- [x] Decode family, model, stepping, address widths, and topology identifiers.
- [x] Prefer topology leaf 0x1F, then 0x0B, then legacy CPUID fallback; test each path.
- [x] Detect APIC/x2APIC, PCID/INVPCID, NX, SMEP/SMAP, LA57, and TSC features.
- [x] Add deterministic decoder contract tests and QEMU diagnostics.
- [x] Pass Build and QEMU boot-test CI on commit `470b164` (maintainer-provided result).
- [ ] Add APIC discovery and mapping only after the CPU inventory is accepted.
- [ ] Add Limine SMP handoff and per-CPU execution state before IPI shootdown.


#### 0.0.46 — Allocator identity and ELF segment hardening (accepted)

- [x] Replace workspace-pointer-derived allocator identities with monotonically
      unique atomic identities.
- [x] Fail closed when the allocator identity counter is exhausted.
- [x] Add a regression test for two allocators using the same zero-length
      workspace pointer; reject cross-allocator frame-token validation.
- [x] Require the QEMU test script to observe the allocator-identity success
      line and debug marker.
- [x] Verify the boot banner version against Cargo package metadata in QEMU.
- [x] Document the remaining caller obligation to prevent overlapping live
      physical-memory allocator domains.
- [x] Add a CI check rejecting writable+executable ELF PT_LOAD segments.
- [x] Pass Rust Build and QEMU boot-test CI on commit `b8da991` (GitHub Actions #62, maintainer-provided result).


#### 0.0.47 — Exclusive physical-memory domain ownership (accepted)

- [x] Introduce a non-cloneable `PhysicalMemoryDomain<S>` that owns the
      normalized memory-map source and borrows a one-shot owner.
- [x] Add the explicit unsafe `claim_exclusive` boundary; reject repeated
      claims through the same owner and document the non-overlap contract.
- [x] Change safe physical-frame allocator constructors to consume the domain
      token rather than accept a raw memory-map source.
- [x] Update the boot path and synthetic tests to make domain claims explicit.
- [x] Use disjoint synthetic ranges in the cross-allocator token test.
- [x] Retain the owner borrow through allocator and frame-token lifetimes; release
      an untransferred claim if allocator construction fails.
- [x] Pass Rust Build and all QEMU boot-test variants on commit `db3d6dd` (GitHub Actions #63, maintainer-provided result).

Safety boundary: this is a linear type-level claim, not a dynamic global range
arbitration registry. The platform/boot layer must not independently create
overlapping claims. No active-root switch, SMP, APIC, or remote TLB shootdown is
introduced.


#### 0.0.48 — Bootstrap-stack watermark and canary-zone diagnostics (accepted)

- [x] Initialize the complete bootstrap stack with a known pattern in the
      assembly entry trampoline before switching RSP.
- [x] Add a volatile high-water scan that combines overwritten words with the
      current RSP for a conservative usage estimate.
- [x] Reserve and verify a 256-byte bottom canary-zone canary.
- [x] Require at least 2 KiB of stack headroom before bootloader-memory reclaim
      and again during activation preflight.
- [x] Add deterministic contract tests for watermark arithmetic, canary damage,
      and an RSP inside the reserved canary zone.
- [x] Require QEMU success markers for the stack contract and runtime audit.
- [x] Derive the uploaded ISO artifact name from Cargo package version.
- [x] Pass exact-commit Rust Build and all QEMU variants on commit `7183275` (GitHub Actions #64, maintainer-provided result).

Safety boundary: this is a software canary and diagnostic watermark, not an
unmapped hardware guard page. No active page-table root, CR3, APIC, interrupt,
SMP, or remote TLB behavior is changed.


#### 0.0.49 — Platform-neutral memory-core extraction (accepted)

- [x] Create a standalone `no_std` crate at `crates/zyros-memory-core`.
- [x] Move physical-frame allocation, memory-map descriptions, reservation
      registry, shared-frame registry, and virtual-memory mapping descriptions
      into the new crate.
- [x] Preserve existing kernel-facing `crate::memory` module paths with
      compatibility re-exports.
- [x] Keep address-space lifecycle bookkeeping and bootloader-reclaim evidence
      admission kernel-side until their architecture-facing APIs are redesigned.
- [x] Add host unit tests for mapping, permission, reservation, and domain-claim
      contracts.
- [x] Add the host target and memory-core test step to GitHub Actions.
- [x] Pass exact-commit host unit tests, freestanding Rust Build, and all QEMU
      boot-test variants on commit `63ad8f2` (GitHub Actions #65, maintainer-provided result).

Safety boundary: this is a crate boundary and testability improvement only. It
does not change allocator behavior, page-table construction, CR3, TLB, APIC,
SMP, interrupt, or user-mode behavior.


#### 0.0.50 — Fixed-capacity buddy allocator primitive (accepted)

- [x] Add an allocation-free binary buddy allocator for one aligned
      power-of-two-sized memory zone.
- [x] Use caller-owned free-block slots and an allocation bitmap.
- [x] Return move-only allocation tokens and reject cross-allocator releases.
- [x] Split larger blocks and coalesce free buddies.
- [x] Reserve one return slot per live allocation token; fail allocation before
      mutation if split metadata or outstanding return capacity is insufficient.
- [x] Keep the existing physical-frame allocator in the production boot path.
- [x] Add host unit tests for splitting, coalescing, metadata exhaustion,
      cross-allocator rejection, and stale duplicate tokens.
- [x] Add a standalone freestanding-target check for `zyros-memory-core`.
- [x] Pass exact-commit host tests, freestanding check, kernel Build, and all
      QEMU boot-test variants on commit `7cbc801` (GitHub Actions #66, maintainer-provided result).

Safety boundary: the constructor is unsafe and the caller must guarantee that
the entire physical zone is exclusively owned. The buddy primitive only manages
metadata; it does not map, clear, or dereference physical addresses. It does not
replace the production PMM or introduce active paging, TLB, APIC, SMP, interrupts,
or user-mode behavior.

#### 0.0.51 — Multi-zone buddy composition (accepted)

- [x] Add an opaque, caller-defined zone-class identifier.
- [x] Compose multiple independent buddy allocators with a common frame size.
- [x] Validate disjoint physical ranges and checked range ends.
- [x] Select a global best-fit zone with deterministic tie-breaking.
- [x] Skip metadata-exhausted zones when another matching zone can satisfy a request.
- [x] Route allocation tokens to their issuing allocator during release.
- [x] Expose per-zone and aggregate frame accounting.
- [x] Add host tests for best-fit selection, class filtering, release routing,
      metadata fallback, frame-size mismatch, and range-overlap arithmetic.
- [x] Pass exact-commit host tests, freestanding check, kernel Build, and all
      QEMU boot-test variants on commit `113b01c` (GitHub Actions #67,
      maintainer-provided result).

Safety boundary: the manager composes already-created buddy allocators; it does
not split memory-map ranges or establish physical ownership. Each underlying
unsafe constructor still requires the caller to prove exclusive ownership.
The existing PMM remains the production boot allocator.


#### 0.0.52 — Memory-map-to-zone planning (accepted)

- [x] Add a platform-neutral planner for normalized physical memory maps.
- [x] Validate ordered, non-overlapping memory-map entries and checked ends.
- [x] Admit only usable and verified reclaimed-bootloader regions.
- [x] Exclude frame zero and round region boundaries inward to complete frames.
- [x] Round reservations outward and compute their union without double-counting.
- [x] Reject different reservation owners that touch the same allocation frame.
- [x] Decompose free segments into naturally aligned power-of-two zone plans,
      bounded by a caller-selected maximum buddy order.
- [x] Assign opaque zone classes through a caller-provided class policy.
- [x] Make output-capacity failure transactional: do not partially modify output.
- [x] Pass exact-commit host tests, freestanding check, kernel Build, and all
      QEMU boot-test variants on commit `c362b64` (GitHub Actions #68,
      maintainer-provided result).

Safety boundary: the planner emits descriptive zone plans only. It does not
claim physical ownership, construct BuddyAllocator instances, allocate their
metadata workspaces, or replace the production PMM. The platform adapter must
still prove exclusive physical-range ownership before invoking the unsafe
buddy constructor.


#### 0.0.53 — Buddy/PMM integration validation (accepted)

- [x] Add metadata-sizing queries to `MemoryZonePlan`.
- [x] Add an explicitly unsafe plan-to-`BuddyAllocator` constructor bridge.
- [x] Validate the plan order/frame-count invariant before construction.
- [x] Compare PMM and Buddy exact frame-address sets using the same synthetic
      memory map and reservation ledger.
- [x] Run the PMM and Buddy phases sequentially so no two live allocators own
      the same synthetic physical range.
- [x] Verify all unreserved frames are issued once and the reserved frame is
      never returned.
- [x] Verify Buddy allocations can all be released and fully coalesce.
- [x] Pass exact-commit host tests, freestanding check, kernel Build, and all
      QEMU boot-test variants on commit `b37b6d9` (GitHub Actions #69,
      maintainer-provided result).

Safety boundary: this is an integration-validation layer, not production PMM
replacement. The current boot path continues to use PhysicalFrameAllocator.
The unsafe bridge does not turn a MemoryZonePlan into an ownership token.


#### 0.0.54 — Buddy plan geometry hardening (accepted)

- [x] Bind each `MemoryZonePlan` to the exact `FrameSize` used by the planner.
- [x] Reject mismatched frame sizes in byte-length and end-address helpers.
- [x] Reject mismatched frame sizes before Buddy metadata is touched.
- [x] Add a class-preserving `into_buddy_zone` bridge.
- [x] Add regression tests for wrong-frame-size construction and class retention.
- [x] Pass exact-commit host tests, freestanding check, kernel Build, and all
      QEMU boot-test variants on commit `b0a5924` (GitHub Actions #70,
      maintainer-provided result).

Safety boundary: the plan remains descriptive only. The unsafe bridge still
requires exclusive ownership of the complete physical range and dedicated
metadata workspaces. The production PMM and boot path are unchanged.


#### 0.0.55 — Physical-address reachability zones (accepted)

- [x] Add two-boundary, three-band address-class policy.
- [x] Preserve separate class assignments for usable and reclaimed memory.
- [x] Split reservation-filtered memory ranges at frame-aligned address limits.
- [x] Add manager allocation constrained by an exclusive physical-address end.
- [x] Combine optional exact zone class and physical-address ceiling filters.
- [x] Test address-band decomposition and exact exclusive-boundary behavior.
- [x] Test that high-address zones are never selected below a narrower limit.
- [x] Pass exact-commit host tests, freestanding check, kernel Build, and all
      QEMU boot-test variants on commit `03588c5` (GitHub Actions #71,
      maintainer-provided result).

Safety boundary: this is address-reachability classification and filtering,
not a complete DMA implementation. It does not set cache attributes, pin
buffers, configure an IOMMU, translate bus addresses, or transfer device
ownership. The production PMM and boot path are unchanged.


#### 0.0.56 — DMA physical-allocation constraints (accepted)

- [x] Add validated power-of-two physical start alignment.
- [x] Add an exclusive physical-address ceiling checked against each allocation
      end rather than the complete zone end.
- [x] Add a power-of-two non-crossing boundary requirement.
- [x] Add a maximum contiguous allocation-size requirement.
- [x] Combine constraints with an optional exact zone class in the manager.
- [x] Preflight candidate free-block geometry and metadata capacity before
      committing any allocator state changes.
- [x] Add regression tests for constraint validation and combined selection.
- [x] Pass GitHub Actions #72 on commit `25d55ff` (maintainer-provided result).

Safety boundary: these APIs constrain physical placement only. They do not
provide cache coherency, IOMMU setup, bus-address translation, pinning,
scatter/gather, device ownership, or hardware DMA. The production PMM and boot
path remain unchanged.


#### 0.0.57 — DMA buffer ownership lifecycle (accepted)

- [x] Add a move-only DMA buffer wrapper around a Buddy allocation token.
- [x] Revalidate the full physical range against DMA allocation constraints.
- [x] Return the original Buddy token if wrapping validation fails.
- [x] Model CPU-owned and device-owned states with Rust type-state.
- [x] Record a platform-defined device ID and transfer direction.
- [x] Expose a borrowed, non-copyable device view of physical-range metadata.
- [x] Require an unsafe completion transition before CPU ownership is restored.
- [x] Add tests for CPU/device/CPU round-trip, constraint rejection, token
      preservation, transfer directions, and manager-routed release.
- [x] Pass GitHub Actions #73 on commit `7f3218d` (maintainer-provided result).

Safety boundary: this is a software ownership contract only. The platform
adapter must perform cache maintenance, device completion checks, memory
ordering, and relevant IOMMU/bus mapping setup and teardown. No hardware DMA
or production PMM/boot-path integration is performed.


#### 0.0.58 — DMA platform mapping contracts (accepted)

- [x] Add a distinct `DmaBusAddress` type; never treat a physical address as
      a device bus address implicitly.
- [x] Add bus-domain constraints for alignment, exclusive address ceiling,
      non-crossing boundary, and maximum transfer size.
- [x] Tie `DmaMapRequest` and `DmaPlatformMapping` lifetimes to the borrowed
      device-owned buffer view.
- [x] Validate bus-range overflow, bus constraints, and identity mapping rules.
- [x] Preserve the platform handle when mapping construction fails.
- [x] Define unsafe `DmaPlatformOps` contracts for mapping, direction-aware
      cache/order synchronization, and retryable unmapping. Sequencing-sensitive
      sync and unmap calls are themselves unsafe and require explicit
      device-state proofs.
- [x] Add tests for bus-domain constraints, IOVA translation, direct mapping,
      overflow, and platform operation ordering.
- [x] Pass GitHub Actions #74 on commit `4fcdbc4` (maintainer-provided result).

Safety boundary: the platform trait has no hardware implementation. No IOMMU,
cache-maintenance backend, bus-controller integration, device driver, actual
DMA transfer, production PMM activation, or boot-path change is included.


#### 0.0.59 — DMA mapping failure and recovery contracts (accepted)

- [x] Specify no-leak semantics for failed platform map operations.
- [x] Expose both validation reason and platform handle from
      `DmaMappingBuildError`.
- [x] Specify that sync failures preserve a live mapping and define caller
      obligations before retry or teardown.
- [x] Track active mock mappings and inject failures in map, mapping
      validation, sync-for-device, sync-for-CPU, and unmap operations.
- [x] Pass GitHub Actions #75 on commit `a3d2657` (maintainer-provided result).

Safety boundary: these are portable contracts and host tests only. No actual
cache maintenance, IOMMU backend, device driver, hardware DMA, production PMM
activation, or boot-path integration is included.


#### 0.0.60 — Direction-aware DMA synchronization semantics (accepted)

- [x] Expose device-read and device-write capabilities on transfer directions.
- [x] Expose the post-transfer CPU synchronization requirement.
- [x] Require pre-transfer device synchronization for all directions.
- [x] Require post-transfer CPU synchronization only for device-write directions.
- [x] Expose direction and CPU-sync requirement on validated mappings.
- [x] Update mock platform and tests for the direction policy.
- [x] Pass GitHub Actions #76 on commit `c5bdfb5` (maintainer-provided result).

Safety boundary: this is a portable semantic contract only. No architecture-
specific cache instructions, IOMMU backend, device driver, hardware DMA,
production PMM activation, or boot-path integration is included.


#### 0.0.61 — DMA mapping lifecycle state machine (accepted)

- [x] Add explicit mapping lifecycle states and checked transition methods.
- [x] Track successful pre-transfer synchronization and device start.
- [x] Track confirmed device completion and quiescence.
- [x] Require post-transfer CPU synchronization for device-write directions.
- [x] Reject unmapping while the transfer is InFlight.
- [x] Preserve state on failed synchronization and failed unmap.
- [x] Pass GitHub Actions #78 on commit `95a4bd9` (maintainer-provided result).

Safety boundary: lifecycle state is a software contract. It cannot independently
observe hardware completion or replace driver/device quiescence checks.


#### 0.0.62 — Boot contract-test modularization and implementation traceability (accepted)

- [x] Move the seven portable kernel contract-test functions and synthetic
      memory-map fixtures into `src/boot/contract_tests.rs`.
- [x] Preserve their existing boot-time call order and diagnostic markers.
- [x] Move normalized memory-map serial reporting into
      `src/boot/diagnostics.rs`.
- [x] Add an implementation matrix documenting active, detached, contract-only,
      test-only, and not-yet-implemented capabilities.
- [x] Add a CI metadata consistency and whitespace check.
- [x] Pass exact-commit host tests, freestanding check, kernel Build, and all
      QEMU boot-test variants in GitHub Actions #81 on commit `522f022`
      (maintainer-provided result).

Safety boundary: this milestone is a structural and traceability improvement.
It does not activate detached page tables, replace the boot PMM with Buddy,
add hardware DMA, or introduce task/process execution.


#### 0.0.63 — Live Buddy zone-planning audit (accepted)

- [x] Add an allocation-free summary API for planned Buddy zones.
- [x] Verify summary output against materialized plans in host integration tests.
- [x] Run the planner during normal boot against the active PMM memory map and
      the same reservation registry.
- [x] Compare planned frame count and frame size with the active PMM; halt with
      explicit diagnostics if parity fails.
- [x] Pass GitHub Actions #83 on commit `6455fb6`; the workflow produced the
      0.0.63 ISO and boot diagnostics (maintainer-provided result).

Safety boundary: this is a live planning/parity audit only. It does not create
Buddy allocators over PMM-owned ranges, transfer physical ownership, or replace
the active `PhysicalFrameAllocator`. A transactional ownership handoff remains
a separate future milestone.


#### 0.0.64 — PMM accounting and token-quiescence audit (accepted)

- [x] Add a read-only `PhysicalFrameAccounting` snapshot to the portable PMM.
- [x] Check the invariant `issued_frames == allocated_frames + reusable_frames`.
- [x] Report never-issued frames and validate reuse-workspace bounds.
- [x] Add host tests for initial, allocated, returned, and reused frame states.
- [x] Extend the PMM/planner integration test with a quiescent accounting check.
- [x] Add QEMU boot checks for both returned-token and live-token states.
- [x] Pass GitHub Actions #84 on commit `b856677`; the workflow produced the
      0.0.64 ISO (1.42 MB) and boot diagnostics (23.2 KB), per maintainer report.

Safety boundary: token quiescence does not prove that mappings, aliases, shared
references, DMA operations, or device accesses have ended. The snapshot alone
does not transfer physical-memory ownership.


#### 0.0.65 — Checked PMM-to-domain handoff (accepted)

- [x] Add `PhysicalFrameAllocator::into_handoff_domain` with a documented unsafe
      contract for external CPU/device references.
- [x] Refuse handoff when accounting is inconsistent or PMM frame tokens remain
      outstanding; return the original PMM on refusal.
- [x] Preserve the one-shot domain claim, normalized map, reservation source,
      frame size, and accounting snapshot in `PhysicalMemoryHandoffDomain`.
- [x] Add a zone-replanning API and test live-token refusal, recovery, successful
      handoff, PMM reconstruction, and PMM/planner/Buddy parity on synthetic memory.
- [x] Pass GitHub Actions #85 on commit `6b51683`; the workflow produced the
      0.0.65 ISO (1.42 MB) and boot diagnostics (23.2 KB), per maintainer report.

Safety boundary: the unsafe caller must prove external mappings, aliases, shared
references, and DMA/device activity are quiescent. Buddy plans remain copyable
and their single-use/exclusive-range contract remains unsafe; the normal boot
path continues to use the PMM.


#### 0.0.66 — Exact source-derived Buddy zone-plan validation (accepted)

- [x] Add allocation-free validation of an exact ordered zone-plan slice against
      the source memory map, reservations, frame size, order limit, and classes.
- [x] Add handoff-domain validation requiring planned frames to equal the PMM
      accounting inventory.
- [x] Report descriptor mismatch, plan-count mismatch, and accounting mismatch
      distinctly.
- [x] Test exact plan sets, wrong classes, and truncated plan slices.
- [x] Pass GitHub Actions #86 on commit `5e86916`; the workflow produced the
      0.0.66 ISO (1.42 MB) and boot diagnostics (23.2 KB), per maintainer report.

Safety boundary: validation is read-only and does not consume plans, prevent
duplicate construction, prove external CPU/device quiescence, or activate Buddy
in normal boot.

#### 0.0.67 — Exclusive, domain-bound Buddy zone claims (accepted)

- [x] Add one active claim-set gate per `PhysicalMemoryHandoffDomain`.
- [x] Add a caller-owned atomic bitset and move-only per-plan claim tokens.
- [x] Reject duplicate plan claims and invalid plan indices.
- [x] Construct a `ClaimedBuddyAllocator` only from a source-validated claim.
- [x] Return allocation tokens that retain the domain claim if the allocator
      wrapper is dropped before the token.
- [x] Commit the one-shot domain owner after successful Buddy construction.
- [x] Release uncommitted claims on constructor failure and preserve PMM rollback.
- [x] Refuse PMM rollback after any successful Buddy construction.
- [x] Add tests for duplicate/distinct claims, retry after construction failure,
      workspace validation, cross-zone free rejection, allocation-token lifetime,
      and rollback refusal after commit.
- [x] Pass GitHub Actions #87 on commit `519fbf4`; the workflow produced the
      0.0.67 ISO (1.42 MB) and boot diagnostics (23.2 KB), per maintainer report.

Safety boundary: the unsafe PMM-to-domain handoff still requires external CPU
and device quiescence. The claim API is not integrated into normal boot.
Committed claims are fail-closed and are not released when the wrapper is dropped.

#### 0.0.68 — Domain-bound multi-zone Buddy manager (accepted)

- [x] Compose multiple `ClaimedBuddyAllocator` values from one validated
      `BuddyZonePlanClaimSet`.
- [x] Reject mixed claim sets, mismatched frame sizes, address overflow, and
      overlapping physical zone ranges.
- [x] Implement global best-fit allocation across optional zone classes.
- [x] Preserve `DmaAllocationConstraints` across the multi-zone selection path.
- [x] Route move-only allocation tokens to the originating zone and return
      tokens unchanged after foreign or failed release.
- [x] Add aggregate and per-zone accounting and host integration tests.
- [x] Pass GitHub Actions #88 on commit `d62348d`; the workflow produced the
      0.0.68 ISO (1.42 MB) and boot diagnostics (23.2 KB), per maintainer report.

Safety boundary: the manager is not wired into normal boot and does not
implement hardware DMA coherency, IOMMU translation, or external CPU/device
quiescence. The unsafe PMM-to-domain handoff contract remains in force.

#### 0.0.69 — Buddy metadata and multi-zone accounting audit (accepted)

- [x] Add a bounded read-only Buddy allocator audit for geometry, bitmap
      padding, allocated-frame counters, free-block alignment/range/overlap,
      complete free-frame coverage, and reserved return-metadata capacity.
- [x] Add a claimed multi-zone audit for source-derived plan geometry, shared
      claim-set identity, disjoint ranges, and overflow-checked aggregate counts.
- [x] Add host tests that audit the allocator after splitting, allocation,
      release, and full coalescing, plus deliberate metadata-corruption tests.
- [x] Stress a two-zone synthetic domain through allocation of every frame and
      reverse-order release, auditing after every operation.
- [x] Add a QEMU contract test for PMM handoff, two claimed Buddy zones,
      allocation, audit, and release using synthetic addresses only.
- [x] Re-export `ClaimedBuddyZoneManager` through the kernel memory facade.
- [x] Pass GitHub Actions #90 on commit `57e06e0`; the workflow produced the
      0.0.69 ISO (1.42 MB) and boot diagnostics (23.3 KB), per maintainer report.

Safety boundary: audits are read-only and require exclusive access; they are
not synchronization for concurrent use. Synthetic QEMU addresses are never
mapped or dereferenced. The normal boot allocator remains PMM; Buddy is not yet
activated for production allocations. External CPU/device quiescence remains
an unsafe handoff precondition.

#### 0.0.70 — Frame-granular claimed Buddy allocation API (accepted)

- [x] Add `ClaimedBuddyZoneManager::allocate_frame` as a typed order-zero
      adapter over the existing multi-zone allocation path.
- [x] Add a move-only `ClaimedBuddyPhysicalFrame` token retaining the domain
      claim and exposing its physical start address and frame size.
- [x] Add `free_frame` and a failure type preserving foreign/rejected tokens for
      retry through the originating manager.
- [x] Re-export the new token and error through the memory-core and kernel
      memory facade.
- [x] Test class filtering, one-frame geometry, accounting transitions, and
      foreign-token rejection/recovery in host integration tests.
- [x] Exercise the frame-granular API in the QEMU contract using synthetic
      addresses only; do not map or dereference them.
- [x] Pass GitHub Actions #91 on commit `018141e`; the workflow produced the
      0.0.70 ISO (1.42 MB) and boot diagnostics (23.3 KB), per maintainer report.

Safety boundary: this is an API over the detached claimed multi-zone manager,
not activation in the normal boot allocator. It returns physical metadata only;
it does not map, clear, pin, or zero frames, maintain TLBs, synchronize DMA, or
prove device quiescence. PMM remains the active boot allocator and the unsafe
PMM-to-domain handoff precondition remains in force.


#### 0.0.71 — Common physical-frame backend contract (candidate)

- [ ] Add `PhysicalFrameToken` for the shared read-only physical start address.
- [ ] Add `PhysicalFrameReleaseFailure` to preserve rejected move-only tokens.
- [ ] Define `PhysicalFrameBackend` with associated token/error types,
      allocation, release, frame-size, and normalized accounting operations.
- [ ] Implement the contract for PMM and the detached claimed multi-zone Buddy
      manager while preserving each backend's ownership lifetimes.
- [ ] Normalize total, allocated, and immediately available frame counts and
      validate each backend's native accounting before returning a snapshot.
- [ ] Add generic host integration coverage for both backend implementations.
- [ ] Extend the QEMU synthetic contract to run the same generic allocation,
      audit, and release flow against PMM and Buddy.
- [ ] Keep PMM active in normal boot; do not route page-table allocations
      through Buddy or activate the Buddy backend in this milestone.
- [ ] Pass exact-commit host tests, freestanding checks, kernel Build, ELF
      inspection, and QEMU boot-test variants before accepting this candidate.

Safety boundary: this interface is statically dispatched and requires exclusive
mutable access. It is not a synchronization primitive and does not map, zero,
pin, or dereference frames; perform TLB maintenance; establish DMA/IOMMU
coherency; or prove external CPU/device quiescence.


#### 0.0.72 — Generic kernel frame provider (accepted)

- [x] Add a kernel-side `KernelFrameProvider` over `PhysicalFrameBackend`.
- [x] Preserve backend-specific ownership tokens and release-failure recovery.
- [x] Validate backend accounting and one-frame address geometry.
- [x] Generalize the HHDM frame window over `PhysicalFrameToken`.
- [x] Add explicit unsafe zero-fill through the provider with documented
      physical-domain, HHDM, alias, and device-quiescence preconditions.
- [x] Exercise allocation, zero-fill, release, and accounting restoration
      against a real PMM frame in the QEMU boot contract.
- [ ] Generalize detached page-table frame workspaces and reclamation over a
      backend token while preserving mapping and release safety.
- [ ] Prove HHDM coverage for any Buddy-backed frame before using it for
      page-table construction; do not assume synthetic Buddy ranges are mapped.
- [x] Pass exact-commit host tests, freestanding checks, kernel Build, ELF
      inspection, ISO generation, and all QEMU boot-test variants. GitHub Actions
      #95 passed on commit `5ac8b3a`; the workflow produced the 0.0.72 ISO
      (1.43 MB) and boot diagnostics (23.4 KB), per maintainer report.

Safety boundary: PMM remains the normal boot allocator. Buddy remains detached.
The page-table builder and address-space reclamation still require PMM tokens.
No CR3 activation, TLB shootdown, DMA coherency, or SMP guarantee is added.


#### 0.0.73 — Generic detached page-table backend (accepted)

- [x] Parameterize `DetachedPageTable` over `PhysicalFrameToken` while keeping
      the PMM `PhysicalFrame` type as the compatibility default.
- [x] Generalize page-table workspace construction, owned-frame mapping, and
      mapping verification over the backend token type.
- [x] Add backend-neutral empty-workspace validation and a consuming handoff
      that returns tokens to the caller without releasing them.
- [x] Add `KernelFrameProvider::free_frame_workspace` with exact-backend
      release routing and failure-token recovery.
- [x] Add a compile-time generic page-table API probe and exercise workspace
      release against the real PMM/HHDM in the QEMU boot contract.
- [ ] Add an independently verified HHDM coverage admission for Buddy ranges
      before attempting runtime Buddy-backed page-table construction.
- [ ] Generalize `RegisteredAddressSpace` and its retirement transaction over
      backend tokens without weakening ownership or rollback guarantees.
- [x] Pass exact-commit host tests, freestanding checks, kernel Build, ELF
      inspection, ISO generation, and all QEMU boot-test variants. GitHub
      Actions #107 passed on commit `5225d4a32b457ca4b16ae5efc66355d70cf1ac8e`
      (maintainer-reported result).

Safety boundary: the generic builder does not prove token provenance, frame
size, physical-domain identity, or HHDM coverage; these remain unsafe caller
preconditions. Workspace handoff does not free tokens. The normal boot path
remains PMM-backed, Buddy remains detached, and CR3 activation, TLB shootdown,
SMP, and production address-space isolation are not introduced.



#### 0.0.74 — Generic registered address-space teardown (accepted)

- [x] Parameterize `RegisteredAddressSpace` over its page-table workspace token
      type while retaining the PMM token as the compatibility default.
- [x] Add backend-neutral destruction preflight and a retryable reclamation
      transaction that returns tokens to the exact issuing backend.
- [x] Preserve rejected tokens and their original workspace slots for retry.
- [x] Exercise the generic teardown path with PMM in the QEMU contract.
- [x] Pass the configured CI workflow. GitHub Actions #98 passed on commit
      `1488371e73c77129957492f41c683a981425448d` and produced the 0.0.74 ISO
      (1.43 MB) and boot diagnostics (23.4 KB), per maintainer report.

Safety boundary: this proves the PMM-backed QEMU teardown path and the generic
API contract. It does not mean Buddy is active in normal boot or that any
address space has been activated with CR3.

#### 0.0.75 accepted — Buddy HHDM admission audit

- [x] Recompute the Buddy zone summary from the PMM's exact normalized memory
      map and reservation ledger.
- [x] Compare the recomputed summary with the earlier PMM/Buddy inventory
      parity summary to detect source drift.
- [x] Audit every allocatable physical page in both the active and detached
      HHDM views, checking physical identity and supervisor RW/NX candidate
      permissions.
- [x] Require the planned Buddy frame inventory and byte count to fit within
      the exhaustively audited HHDM coverage.
- [x] Add boot diagnostics for zone count, planned frame count, frame size,
      and audited HHDM page count.
- [x] Pass exact-commit CI. GitHub Actions #99 passed on commit
      `4a85e00cbc3da1cb370b04f05017a53d221fd04e` and produced the 0.0.75 ISO
      (1.43 MB) and boot diagnostics (23.6 KB), per maintainer report.

Safety boundary: this is admission evidence only. It does not claim physical
zone ownership, construct or activate the global Buddy allocator, change CR3,
invalidate TLBs, provide SMP synchronization, or establish DMA/device
quiescence. PMM remains the normal-boot allocator.

#### 0.0.76 accepted — Buddy-backed detached page-table experiment

- [x] Reserve a dedicated aligned test pool inside the KernelImage reservation.
- [x] Verify the kernel-image alias is contiguous, writable,
      supervisor-only, and NX.
- [x] Verify the still-active Limine HHDM alias preserves physical identity
      and is writable/supervisor-only; report its executable-page count because
      the bootloader's active HHDM may legitimately remain RWX.
- [x] Keep the detached candidate's HHDM policy independently RW/NX; do not
      confuse active-root permissions with candidate-root permissions.
- [x] Build a claimed Buddy manager over the isolated 16-frame subdomain.
- [x] Allocate and zero page-table and backing frames through the generic
      `KernelFrameProvider`.
- [x] Build a detached page-table hierarchy with Buddy-issued tokens.
- [x] Map, independently translate, unmap, and verify the test mapping.
- [x] Return every table and backing token to the issuing Buddy manager and
      require all 16 frames to be free in the final audit.
- [x] Pass exact-commit CI. GitHub Actions #103 passed on commit
      `7078cbbe2a984a05312c9dcbb93e06c95415e037` and produced the 0.0.76 ISO
      (1.44 MB) and boot diagnostics (24.1 KB), per maintainer report.

Safety boundary: the experiment uses a dedicated KernelImage-reserved test
subdomain. It does not use the global PMM inventory, activate the detached
root, load CR3, or replace PMM in normal boot.

#### 0.0.77 accepted — Buddy metadata workspace preflight

- [x] Aggregate each planned zone's required allocation-bitmap words.
- [x] Aggregate the conservative full-capacity free-block slot requirement.
- [x] Calculate the atomic per-zone claim-bitmap word requirement.
- [x] Include plan descriptors and all bounded workspaces in a checked raw-byte
      sizing report.
- [x] Validate that the aggregate free-block slots cover every planned frame.
- [x] Emit `[BUDDY-METADATA]` and require the QEMU diagnostic marker.
- [x] Add host coverage proving per-zone bitmap rounding is not collapsed into
      one global bitmap calculation.
- [x] Pass exact-commit CI. GitHub Actions #105 passed on commit
      `d393b41e71869a6448c478266c69fd38b6b628b1` and produced the 0.0.77 ISO
      (1.44 MB) and boot diagnostics (24.4 KB), per maintainer report.

Safety boundary: this is a read-only sizing preflight. It does not allocate
metadata, construct the global Buddy manager, transfer the PMM's global
physical-memory domain, or enable Buddy in normal boot.

#### 0.0.78 CI-validated candidate — reversible PMM-to-Buddy handoff rehearsal

- [x] Require a quiescent PMM with zero outstanding frame tokens before
      entering the handoff domain.
- [x] Consume the PMM into `PhysicalMemoryHandoffDomain` under an explicit
      single-BSP/no-DMA/no-competing-client safety contract.
- [x] Regenerate and validate the exact zone-plan slice against the same
      memory map, reservation ledger, frame size, and PMM accounting.
- [x] Create the exclusive single-use claim set for all planned zones.
- [x] Verify duplicate plan claims are rejected and every uncommitted claim
      releases its bit.
- [x] Replay every plan claim and require the claim workspace to return to zero.
- [x] Return the uncommitted domain parts and reconstruct the PMM with the
      original reservation source.
- [x] Require restored PMM frame count, frame size, reservation count, and
      quiescent accounting to match the pre-handoff inventory.
- [x] Pass exact-commit host tests, freestanding checks, kernel Build, ELF
      inspection, ISO generation, and all QEMU boot-test variants. GitHub
      Actions #107 passed on commit `5225d4a32b457ca4b16ae5efc66355d70cf1ac8e`
      (maintainer-reported result).

Safety boundary: this rehearsal does not call `into_buddy_allocator`, create
`ClaimedBuddyAllocator` instances for the global inventory, or commit any
physical range to Buddy ownership. PMM is restored before the first allocation.
Production CR3 activation remains disabled.

#### 0.0.79 accepted — all-zone Buddy construction and audit rehearsal

- [x] Add `PreparedClaimedBuddyAllocator`, separating construction from the
      one-way physical-domain ownership commit.
- [x] Preserve the existing single-zone convenience API by implementing it as
      prepare followed by commit.
- [x] Add host coverage that prepares and audits every source-derived synthetic
      zone, drops each uncommitted allocator, and successfully restores PMM.
- [x] Reserve bounded free-block and bitmap workspaces in the linker-owned
      kernel-image BSS; the existing KernelImage reservation excludes them from
      the PMM inventory.
- [x] Move the critical-mapping descriptor workspace into KernelImage BSS
      and raise its bounded capacity to 1,024 entries so the enlarged image can
      be audited without consuming additional bootstrap-stack space.
- [x] Partition the static workspaces into checked, disjoint per-zone slices.
- [x] Construct and audit each planned Buddy allocator sequentially, then drop
      it before preparing the next zone. Require exact aggregate slot and bitmap
      cursor parity and restore the original PMM.
- [x] Preserve a safe PMM-only fallback when a memory map exceeds the bounded
      bootstrap workspace capacities.
- [x] Pass exact-commit hosted tests, freestanding checks, Kernel build, ELF
      inspection, ISO generation, and all QEMU boot-test variants. GitHub
      Actions #113 passed on commit
      `4f8660288f0e030533ea1b0784a9bd385bca9b9f` (maintainer-reported result).

Safety boundary: this is a construction rehearsal, not global activation. It
does not retain all zones simultaneously, create a live
`ClaimedBuddyZoneManager`, commit any zone to Buddy ownership, allocate normal
frames through Buddy, or enable production CR3 switching. The PMM remains the
normal-boot allocator.

#### 0.0.80 accepted — atomic multi-zone Buddy manager contract

- [x] Track the exact source-plan index inside every exclusive Buddy plan claim.
- [x] Add `PreparedClaimedBuddyZoneManager` with a separate committed-output
      workspace.
- [x] Require exactly one prepared allocator for every source-derived plan
      index; reject missing, duplicate, out-of-range or mixed-claim-set zones.
- [x] Audit every prepared allocator and require zero allocated frames before
      activation.
- [x] Validate common frame size, source-derived geometry, address overflow,
      pairwise non-overlap and aggregate frame parity.
- [x] Validate output capacity before consuming any prepared value.
- [x] Convert every prepared allocator into committed output storage without
      publishing the domain transfer during the per-zone conversion.
- [x] Publish the domain-wide transferred flag exactly once after the complete
      committed output prefix has been initialized.
- [x] Preserve the existing single-zone `into_buddy_allocator` API and
      `ClaimedBuddyZoneManager::new` compatibility path.
- [x] Add host coverage for full-set commit, global allocation/release,
      aggregate audit and rejection of an incomplete batch followed by PMM
      restoration.
- [x] Pass exact-commit hosted tests, freestanding checks, Kernel build, ELF
      inspection, ISO generation and all QEMU boot-test variants. GitHub
      Actions #114 passed on commit
      `f39187f6e2de6143121f605f9431e2a164431b6c`.

Safety boundary: 0.0.80 delivers the two-phase batch-manager API, not normal-boot
global Buddy activation. The boot path still reports `committed=0 restored=1`
and uses PMM for general allocation. Caller-owned `MaybeUninit` output slots
must be initially uninitialized, and the caller must drop each committed
allocator after the manager is dropped. Production CR3 activation, TLB
shootdown and SMP synchronization remain separate work.

#### 0.0.81 Phase B accepted; Phase C0 candidate — late-boot ownership readiness

- [x] Reserve bounded KernelImage BSS storage for zone plans, claim words,
      prepared descriptors and committed descriptors.
- [x] Prepare all 55 source-derived zones simultaneously with disjoint
      per-zone metadata slices.
- [x] Validate the complete prepared set with
      `PreparedClaimedBuddyZoneManager::new`; CI #122 passed on exact commit
      `d3802279f8286e72ac875e9a62cb53ab219656d9`.
- [x] Drop all prepared allocators and restore PMM without ownership commit.
- [ ] Reclaim the 21 PMM-backed paging test-fixture tokens after their final use.
- [ ] In normal/IST/exception profiles, prove the detached candidate root was never active, zero its 512-frame workspace, return all tokens, then pass the strict PMM gate.
- [ ] In the CR3 rollback-only profile, retain the candidate root and explicitly defer the zero-token gate until the controlled rollback test; this profile is not a handoff authorization.
- [ ] Separately prove external CPU/device/mapping quiescence and harden the
      active HHDM W+X alias before authorizing the irreversible handoff.
- [ ] Revalidate the exact memory map, reservations, source-derived plan and
      HHDM coverage immediately before handoff.
- [ ] Reserve bounded plan, claim, prepared-zone and committed-zone descriptor
      storage in KernelImage BSS; never place the full descriptor batch on the
      bootstrap stack without a measured stack budget.
- [ ] Prepare all zones simultaneously using disjoint free-block and bitmap
      slices; do not drop each zone after auditing it.
- [ ] Validate the complete prepared set with
      `PreparedClaimedBuddyZoneManager::new`.
- [ ] Commit once, publish the domain transfer after every output slot is
      initialized, and make the global Buddy manager the sole owner.
- [ ] Use the existing `PhysicalFrameBackend` and `KernelFrameProvider` path to
      test audit, unique allocations, HHDM zero-fill, release, reuse,
      fragmentation/coalescing and final inventory quiescence.
- [ ] Add a forced-capacity-fallback test proving PMM remains active before
      commit when any bounded workspace is insufficient.
- [ ] Pass hosted tests, freestanding checks, Kernel/ELF/ISO validation and all
      QEMU variants, including the capacity-fallback path.

Safety boundary: the handoff is irreversible after commit. A pre-commit failure
must release all prepared claims and restore PMM; a post-commit failure must
halt fail-closed and must never reconstruct PMM over Buddy-owned ranges. The
initial activation is single-BSP only. No SMP, DMA, scheduler, dynamic metadata
arena or production CR3 activation is included. See the 0.0.81 design and
ADRs 019–020.

## Release history

The following entries preserve the per-version technical notes in one place.



### 0.0.12

#### Scope

This milestone extends the x86-64 detached page-table builder from one mapping
per hierarchy to multiple 4 KiB mappings in a caller-provided, bounded table-frame
pool.

#### Changes

- Reuses existing intermediate tables when mappings share virtual-address branches.
- Allocates additional intermediate tables only when a new branch is required.
- Keeps table-frame and mapping metadata allocation-free and bounded.
- Supports independent read/write, read-only, and read/execute leaf permissions.
- Rejects duplicate virtual pages.
- Rejects insufficient table-frame workspace during preflight, before modifying
  the hierarchy.
- Keeps the detached root inactive; CR3 and active Limine page tables are not
  changed.
- Extends QEMU checks to exercise five mappings across multiple page-table
  branches, byte offsets, effective permissions, duplicate rejection, and
  workspace exhaustion.

#### Validation status

GitHub Actions CI #13 completed successfully. The kernel build, ISO creation,
normal QEMU boot test, controlled-exception QEMU test, diagnostics upload, and
ISO artifact upload passed on the pushed 0.0.12 commit.



### 0.0.13

#### Scope

Extend the bounded detached x86-64 page-table builder with removal of 4 KiB
mappings and reclamation/reuse of empty intermediate table frames. The active
Limine page tables and CR3 remain unchanged.

#### Changes

- Add caller-owned activity metadata parallel to the table-frame workspace.
- Track active table frames independently of their slot positions.
- Add `unmap_4k` and return the removed translation without releasing its
  backing physical frame.
- Walk upward after leaf removal and detach only fully empty intermediate tables.
- Return reclaimed table-frame slots to the builder's bounded workspace.
- Reuse reclaimed slots for subsequent mappings.
- Keep the root table permanently owned by the detached hierarchy.
- Add QEMU tests for removal, missing-page behavior, mapping counts, full branch
  reclamation, and subsequent reuse.
- Keep all operations detached; no CR3 switch or TLB invalidation is performed.

#### Safety boundary

The unmap operation only removes page-table entries from this detached
hierarchy. It does not free the physical frame mapped by the leaf. The caller
retains ownership of that backing frame and may release it through the physical
frame allocator only after all references and mappings have ended.

#### Validation status

GitHub Actions CI run #17 succeeded. The normal kernel build and QEMU boot test
completed, and both the boot-diagnostics artifact and bootable ISO were uploaded.



### 0.0.14

#### Scope

Add a minimal, architecture-neutral registry for the identity and lifecycle of
logical address spaces. The registry is bounded by caller-provided storage and
does not require a heap.

#### Changes

- Add stable, monotonically increasing `AddressSpaceId` values.
- Add `Building`, `Ready`, and `Retired` lifecycle states.
- Add caller-owned `AddressSpaceSlot` workspace entries.
- Track successful mapping additions and removals reported by a backend.
- Reject retirement while reported mappings remain.
- Permit destruction only after retirement and a zero mapping count.
- Reuse registry slots without reusing old identifiers.
- Add QEMU smoke coverage for capacity, ID monotonicity, state transitions,
  mapping accounting, underflow, retirement guards, destruction, and slot reuse.

#### Architecture boundary

This registry is bookkeeping only. It does not create or destroy page tables,
change CR3, invalidate TLB entries, own backing frames, or prove that a logical
mapping count matches hardware state. A platform backend must report a mapping
change only after the corresponding operation succeeds. The current detached
x86-64 page-table builder remains detached and is not connected to an active
address-space switch.

#### Validation status

GitHub Actions CI #18 completed successfully for the pushed 0.0.14 commit,
including the kernel build and QEMU boot-test job. The successful CI result was
reported by the project owner on 2026-12-02.



### 0.0.15

#### Scope

Connect the portable address-space lifecycle registry to the existing detached
x86-64 page-table builder without putting architecture-specific details in the
generic memory core.

#### Changes

- Add `arch::x86_64::address_space::RegisteredAddressSpace`.
- Attach only a fresh native page-table hierarchy to a `Building` registry entry.
- Verify registry and native mapping counts remain synchronized.
- Commit mapping additions only after `map_4k` succeeds.
- Roll back the new leaf if a registry addition unexpectedly fails.
- Commit mapping removals only after `unmap_4k` returns a removed mapping.
- Preserve backing-frame ownership with the caller.
- Support `Building -> Ready -> Retired` lifecycle transitions.
- Reject mapping additions after retirement.
- Explicitly return page-table frame ownership tokens after the adapter is dropped.
- Add normal and controlled-exception QEMU acceptance markers.

#### Architecture boundary

The x86-64 adapter composes the generic registry with the native detached
page-table implementation. The generic memory core remains platform-neutral.
The hierarchy is still detached: this release does not write CR3, switch
address spaces, invalidate TLBs, or create processes.

#### Validation status

GitHub Actions CI #19 completed successfully for the pushed 0.0.15 commit,
including the kernel build and QEMU boot-test job. The successful result was
reported by the project owner on 2026-12-02.



### 0.0.16

#### Scope

Allow multiple logical address spaces to remain attached to separate native
x86-64 detached page-table hierarchies at the same time, without adding unsafe
aliasing, heap allocation, or architecture details to the portable memory
registry.

#### Changes

- Add `AddressSpaceRecordHandle`, an exclusive handle to one registry slot.
- Add `AddressSpaceRegistry::lease_mut` for one record.
- Add `AddressSpaceRegistry::lease_two_mut` for two distinct records using
  safe disjoint slice borrowing.
- Reject a request to lease the same identifier twice.
- Refactor `RegisteredAddressSpace` to own a record handle rather than an
  exclusive borrow of the entire registry.
- Keep the previous single-space `attach` convenience constructor.
- Add `attach_record` for pre-leased records.
- Construct two distinct detached x86-64 page-table roots in QEMU.
- Map the same virtual address to two different physical backing frames.
- Verify that each detached root returns its own physical translation.
- Verify that unmapping one address space does not alter the other.
- Independently retire and destroy both records.
- Explicitly return each page-table workspace after both adapters are dropped.

#### Architectural boundary

The memory registry and record handles remain platform-neutral. The
`RegisteredAddressSpace` adapter and page-table roots remain x86-64-specific.
Both roots remain detached. This milestone does not load CR3, switch address
spaces, invalidate TLBs, create tasks/processes, or provide active CPU-enforced
isolation.

#### Validation status

The source package was prepared from the successful 0.0.15 source tree.
Static source, TOML, YAML, shell, and archive checks are performed during
packaging. Rust compilation and QEMU execution must be confirmed by GitHub
Actions on the pushed 0.0.16 commit.



### 0.0.17

#### Scope

Prepare for a future controlled address-space activation by inspecting the
active processor paging state and proving that an incomplete detached candidate
is rejected before any transition is attempted.

#### Changes

- Read CR0, CR3, CR4, and EFER without modifying them.
- Validate protected mode, paging, write-protect, PAE, long-mode-active,
  NX-enable, active CR3 root alignment, and physical-address width.
- Record four-level/five-level mode and PCID, PGE, SMEP, and SMAP state.
- Read the current IDTR and GDTR using SIDT and SGDT.
- Define explicit critical-mapping roles.
- Compare active and detached translations for physical target and effective
  writable/executable/user permissions.
- Check kernel code, exception dispatcher, current stack, IDT, GDT, and the
  HHDM page containing the active root.
- Add a QEMU fail-closed test: the intentionally empty candidate must be
  rejected at the missing kernel-code mapping.
- Add serial and debug-console acceptance markers.

#### Safety boundary

The Limine protocol permits HHDM and identity mappings to be supervisor
read/write/execute. The candidate policy intentionally tightens the data
regions to NX rather than blindly preserving that permissive state.

This milestone does not write CR3, change CR0/CR4/EFER, invalidate TLB entries,
or activate a candidate root. A successful sentinel audit would still not be
sufficient proof for a real switch; all kernel, boot, allocator, device,
per-CPU, and other required mappings must be inventoried and validated first.

#### Validation status

The source package is based on the 0.0.16 full-source tree. The 0.0.16 CI
result has not been provided in the current conversation, so it is not marked
as CI-verified here. Static source/package checks are performed during
packaging. Rust compilation and QEMU execution must be confirmed by GitHub
Actions on the pushed 0.0.17 commit.



### 0.0.18

#### Scope

Establish a bounded, architecture-specific contract for installing the same
supervisor kernel mapping into two independent detached x86-64 address spaces.

#### Changes

- Add `SharedKernelMapping` for readable, supervisor-only, 4 KiB mappings in
  the canonical high half.
- Validate four-level and five-level canonical address placement.
- Require both address spaces to have matching paging depth and physical
  address width.
- Map the same virtual address to the same physical backing frame with the
  same effective permissions in both roots.
- Roll back the first mapping if the second mapping fails.
- Verify both translations before pair removal.
- Attempt to restore both mappings if the second removal fails.
- Add QEMU tests for identical translations, RX permission policy, low-half
  rejection, rollback after a second-root collision, and pair removal.

#### Ownership and architecture boundary

The backing physical frame remains owned by the caller. It must remain allocated
until both mappings have been removed. Each address space retains independent
page-table frames. This release does not share mutable intermediate page-table
structures, activate a root, write CR3, or invalidate TLB entries.

The generic memory core remains architecture-neutral; the shared kernel-half
policy lives in the x86-64 backend.

#### Validation status

The package is assembled from the 0.0.17 full-source tree. Static package,
configuration, and shell checks are performed during packaging. Rust
compilation and QEMU execution must be confirmed by GitHub Actions.



### 0.0.19

#### Scope

Manage contiguous shared-kernel mapping regions across two independent detached
x86-64 address spaces, while retaining bounded storage and explicit frame ownership.

#### Changes

- Add `KernelMappingRegion` for contiguous 4 KiB high-half regions.
- Add a caller-owned fixed-capacity `KernelMappingRegionRegistry`.
- Reject overlapping virtual reservations.
- Reject overlapping physical aliases with conflicting permission policies.
- Require backing-frame tokens to match the region's contiguous physical range.
- Map every page into two detached address spaces as a batch.
- Roll back earlier page mappings if a later page fails.
- Preflight every translation before beginning batch unmap.
- Restore earlier removed pages if a later unmap fails.
- Poison a region reservation if rollback cannot restore a consistent state.
- Prevent releasing a mapped or inconsistent region.
- Add QEMU coverage for two-page RX mappings, capacity, overlap, aliases,
  mapping counts, failed-map rollback, fail-closed unmap preflight, unmapping,
  and release.

#### Ownership and architecture boundary

Backing frames remain owned by the caller and must remain allocated until the
region is unmapped from both address spaces. Each root retains independent
page-table structures. The region registry does not own page tables, switch
CR3, invalidate TLB entries, or activate a root. The generic memory core
remains platform-neutral; this region policy remains in the x86-64 backend.

#### Validation status

The package is assembled from the prepared 0.0.18 full-source tree. ZIP
integrity and static configuration/shell checks are performed during packaging.
Rust compilation and normal/exception QEMU tests must be confirmed by GitHub
Actions. The preceding 0.0.18 CI result has not yet been supplied in this chat.



### 0.0.20

#### Scope

Allow detached x86-64 page tables to map existing supervisor physical pages
without incorrectly transferring allocator ownership to the page-table builder.

#### Changes

- Add `BorrowedPhysicalFrame`, derived from the active page-table inspector.
- Align a source virtual address down to its containing 4 KiB sub-page.
- Support 4 KiB sub-pages of active 2 MiB and 1 GiB mappings.
- Reject non-canonical, unmapped, user-accessible, zero, and out-of-range sources.
- Add `DetachedPageTable::map_borrowed_4k`.
- Share the same page-table writer between owned and borrowed backing paths.
- Reject writable or executable permission escalation beyond the source mapping.
- Add QEMU coverage using the actual active kernel entry-code page.
- Verify translation, supervisor RX permissions, duplicate rejection,
  conditional write-escalation rejection, non-canonical source rejection,
  and clean unmapping.

#### Ownership and safety boundary

A borrowed proof is non-owning and does not pin the physical page. The mapping
operation is unsafe: the caller must keep the source mapping and backing memory
valid until all detached mappings using it have been removed, and must ensure
the source is ordinary RAM with compatible cache attributes. MMIO/device pages
are excluded because PAT/PCD/PWT attributes are not captured by this proof. The
API does not claim to prevent external page-table mutation. The detached root remains inactive; no CR3 switch or TLB
invalidation is performed.

#### Validation status

The package is assembled from the prepared 0.0.19 source tree. ZIP integrity,
Cargo metadata, CI YAML, required-file checks, and shell syntax are checked
during packaging. Rust compilation and normal/exception QEMU tests must be
confirmed by GitHub Actions.


The next milestone (0.0.21) adds bounded construction of selected critical sentinel pages; it does not make the detached root safe to activate.



### 0.0.21

#### Scope

Populate an empty detached x86-64 page-table root with the explicitly supplied
critical kernel sentinel pages, then verify them with the existing read-only
activation preflight. No active address-space change is performed.

#### Changes

- Add role-specific candidate permission policies: code RX, stack/HHDM RW-NX,
  descriptor-table pages NX while retaining source writability.
- Validate active source translations and required source permissions before
  modifying the candidate.
- Detect conflicting policies for duplicate virtual pages and physical aliases.
- Use caller-provided bounded storage for unique mapped virtual page addresses.
- Derive non-owning physical-page proofs from active supervisor mappings.
- Map each unique sentinel page once into the detached candidate.
- Roll back mappings installed by the current operation on any later failure.
- Run the existing activation preflight against the populated candidate.
- Require the QEMU script to observe the new success marker.

#### Safety boundary

This is not a complete kernel address-space image. It maps only the explicit
sentinel pages currently listed by the boot test: selected code addresses,
the stack page containing the byte immediately below the current RSP,
first/last IDT and GDT pages, and the HHDM page containing
the active root. Full kernel text/data/BSS, the full stack, boot responses,
allocator metadata, device mappings, and per-CPU state remain out of scope.
The candidate remains detached; no CR3 write, TLB invalidation, or processor
paging-control change is performed.

#### Validation status

Package metadata, workflow YAML, shell syntax, source marker consistency, and
ZIP integrity are checked during packaging. Rust compilation and normal plus
controlled-exception QEMU tests must be confirmed by GitHub Actions.



### 0.0.22

#### Root cause

The native detached page-table test expected an attempted mapping to fail with
`TableWorkspaceExhausted`, because the new virtual-address branch requires
three intermediate page-table frames. However, the test allocated
`TABLE_FRAME_CAPACITY = 20`, while its comment and expected behavior assumed a
12-frame pool. The workspace therefore had enough spare frames and the expected
failure could not occur.

#### Changes

- Reduce the native detached page-table test workspace from 20 to 12 frames.
- Keep the existing five initial mappings and their multi-level coverage.
- Before the exhaustion attempt, report the remaining frame count.
- Assert that fewer than three frames remain before requesting the new branch.
- Retain the atomicity checks for used table frames, mapping count, and
  translation after the expected failure.
- Update the kernel banner, package metadata, workflow artifact name, README,
  roadmap, and architecture notes to 0.0.22.

#### Safety boundary

This is a test-fixture correction only. The detached hierarchy remains
inactive. No CR3 write, TLB invalidation, or active address-space transition is
introduced.

#### Validation status

ZIP integrity, Cargo metadata, workflow YAML, required source markers, and
shell syntax are checked during packaging. Rust compilation and QEMU execution
must be confirmed by GitHub Actions.



### 0.0.23

#### Goal

Make the complete kernel ELF image layout explicit and inspect every mapped
page before attempting to build a replacement address space.

#### Changes

- Export linker symbols for `.text`, `.limine_requests`, `.rodata`, and the
  combined `.data`/`.bss` writable segment.
- Add a fixed-capacity x86-64 kernel image layout descriptor.
- Validate expected segment order, non-empty ranges, page-aligned starts,
  checked end rounding, and non-overlapping page-rounded intervals.
- Audit every 4 KiB page through the active page-table inspector.
- Require supervisor-only mappings and the minimum access required by each
  ELF segment.
- Report writable, executable, and W+X counts for each segment.
- Add synthetic layout-contract tests and mandatory QEMU success markers.

#### Safety boundary

This milestone is read-only with respect to active hardware page tables. It
does not activate the detached candidate, write CR3, invalidate TLBs, map the
full boot stack, clone all boot responses, or claim that a complete replacement
address space exists.

#### Validation status

ZIP integrity, Cargo metadata, CI YAML, linker symbol declarations, source
markers, and shell syntax are checked during packaging. Rust compilation and
normal/exception QEMU runs must be confirmed by GitHub Actions.



### 0.0.24

#### Goal

Move beyond a handful of kernel mapping sentinels. Construct a bounded,
detached candidate containing every 4 KiB page in the linker-defined kernel
image, while preserving explicit role-specific permissions.

#### Changes

- Add an allocation-free iterator over every page in the validated linker
  segments: text, Limine requests, read-only data, and writable data/BSS.
- Add critical mapping roles for boot requests, read-only image data, and
  writable image data.
- Map text as supervisor RX.
- Map Limine request records and read-only data as supervisor RO/NX after
  bootloader handoff.
- Map writable data/BSS and the current stack as supervisor RW/NX.
- Preserve descriptor-table source writability while enforcing NX.
- Add runtime sentinels for stack, IDT, GDT, kernel entry points, and one HHDM
  page-table-access page when not already covered by an image page.
- Deduplicate virtual pages already represented by the image inventory.
- Use a separate bounded page-table frame workspace so the 12-frame regression
  fixture for atomic workspace exhaustion remains unchanged.
- Verify the entire required list against the candidate during preflight.
- Add QEMU markers for page planning and full candidate construction.

#### Safety boundary

The candidate remains detached. This milestone does not include the full
bootstrap stack extent, all bootloader response objects, allocator metadata,
the complete HHDM, device mappings, or per-CPU state. It does not write CR3,
invalidate TLBs, or perform an address-space switch.

#### Validation status

ZIP integrity, Cargo metadata, workflow YAML, shell syntax, role coverage,
iterator contract markers, and mandatory QEMU assertions are checked while
packaging. Rust compilation and normal/exception QEMU execution must be
confirmed by GitHub Actions.


#### CI assertion correction

The QEMU script previously retained two assertions from the earlier sentinel-only
milestone after adding the new complete-image success assertions. Since the new
serial and debug markers were already checked earlier in the same script, the
stale assertions caused a false-negative CI result after the new preflight had
passed. The obsolete duplicate checks have been removed; no kernel code or
paging behavior is changed by this correction.



### 0.0.25

#### Goal

Stop relying on the bootloader-provided temporary stack after entry. Establish
a small, explicitly bounded kernel-owned stack before entering Rust.

#### Changes

- Replace the Rust `_start` function with a minimal assembly entry trampoline.
- Disable maskable interrupts and clear the direction flag before the handoff.
- Load RSP from the linker-exported bootstrap-stack top.
- Align RSP to 16 bytes and call the Rust `zyros_kernel_main` entry.
- Reserve a dedicated 64 KiB page-aligned `.bootstrap_stack` NOLOAD section.
- Add linker assertions for stack size and page alignment.
- Add linker symbols for stack start, end, and top.
- Add `BootstrapStack` as a fifth linker-defined kernel image segment.
- Audit every stack page and map it as supervisor RW/NX with `KernelStack`.
- Verify the current RSP is inside the exact exported stack bounds.
- Require the stack validation markers in normal and controlled-exception QEMU tests.

#### Safety boundary

The stack is a single-CPU bootstrap stack. There is no per-CPU stack setup,
interrupt stack table (IST), task stack allocator, guard-page growth, or
stack switching for tasks. Limine remains the boot adapter and is still used
to enter the kernel, but Rust no longer runs on Limine's temporary stack.

The detached address-space candidate remains inactive. This release does not
write CR3, invalidate TLBs, or claim that all future runtime dependencies are
mapped.

#### Validation

Static source checks, linker-script validation with a synthetic ELF, shell
syntax, Cargo metadata, and workflow YAML are checked during packaging.
Rust compilation and both QEMU runs must be confirmed by GitHub Actions.



### 0.0.26

#### Goal

Inventory the Limine response objects actually consumed by the current kernel
and stop retaining bootloader-owned response pointers after early boot.

#### Current response inventory

1. Memory-map response, its entry pointer array, and each memory-map entry.
2. HHDM response and its offset.

The Limine base-revision and request-boundary markers are requests/markers, not
response objects. The current source does not request or consume framebuffer,
module, RSDP, SMP, or other Limine responses.

#### Changes

- Validate memory-map and HHDM response revision zero.
- Validate HHDM offset is non-zero and 4 KiB aligned; the x86-64 direct-map
  adapter additionally checks canonicality against the active CPU.
- Copy normalized memory regions into a fixed 1024-entry `MaybeUninit` array
  in kernel-owned BSS without heap allocation.
- Copy the HHDM offset as a scalar.
- Clear and verify the two consumed response-pointer fields in the request
  records after the snapshot copy succeeds.
- Revalidate copy capacity, missing entries, non-empty regions, address
  overflow, sorted order, and non-overlap.
- Add a one-shot immutable `BootInfoSnapshot` implementing
  `MemoryRegionSource`.
- Make the Limine ABI adapter private to `boot`; kernel code consumes only the
  ZyrOS-owned snapshot.
- Add synthetic tests for valid copying, undersized storage, empty regions,
  overflow, and overlapping regions.
- Require snapshot and copy-test markers in normal and exception QEMU runs.

#### Safety boundary

No Limine response pointer escapes the capture function; both consumed request
pointer fields are cleared and verified null after copying. The copied memory map
and HHDM scalar are owned by ZyrOS. This does not reclaim or overwrite the
bootloader response structures or their backing memory. The HHDM remains an
active mapping supplied by Limine. The detached candidate remains inactive;
there is no CR3 write or TLB invalidation.

#### Validation status

ZIP integrity, Cargo metadata, workflow YAML, shell syntax, and source-level
contract checks are performed while packaging. Rust compilation and normal /
controlled-exception QEMU execution must be confirmed by GitHub Actions.



### 0.0.27

#### Goal

Establish a read-only, bounded inventory of the physical memory still required
by the active boot address space before any future CR3 transition is considered.

#### Changes

- Add a bounded breadth-first traversal of all distinct active x86-64 page-table
  frames reachable from CR3, including the root and per-frame paging level.
- Support four- and five-level paging and skip 2 MiB/1 GiB leaf mappings.
- Deduplicate same-level table references; reject cross-level aliases, invalid
  child frame addresses, and insufficient record storage.
- Classify active page-table frames against the ZyrOS-owned boot memory map.
- Reject any active page-table frame marked `Usable`, preventing the PMM from
  treating an active table as allocatable RAM.
- Verify exact supervisor HHDM translations for all active page-table frames.
- Audit HHDM coverage across every `Usable` and `BootloaderReclaimable` region,
  advancing by the active mapping size rather than every 4 KiB page.
- Verify the allocator object and its reusable-frame metadata workspace reside
  inside the ZyrOS-owned bootstrap stack with supervisor RW/NX permissions.
- Change the generic physical-frame allocator's memory-map input to an
  immutable shared borrow; its caller-provided reuse workspace remains mutable.
- Add mandatory normal and controlled-exception QEMU assertions for the
  runtime-memory inventory result.

#### Safety boundary

This is inventory and validation only. No bootloader-reclaimable memory is
freed or reused. Active page tables are never modified. CR3 is not written,
TLBs are not invalidated, and no detached address space is activated.

#### Validation status

GitHub Actions run #36 passed on commit `e30a456` on 2026-12-03.
The workflow completed successfully, including the kernel build, ELF
inspection, normal QEMU boot test, and controlled-exception QEMU test.



### 0.0.28

#### Goal

Define explicit ownership claims for physical memory required by the current
kernel and make the physical frame allocator respect those claims before any
bootloader-memory reclamation is considered.

#### Changes

- Add platform-neutral reservation records with stable IDs, physical byte
  ranges, purpose, owner, and descriptive lifetime metadata.
- Add a fixed-capacity ordered registry backed by caller-owned storage.
- Permit nested claims by the same owner; reject byte-overlapping claims from
  different owners and reject cross-owner claims sharing an allocation frame.
  Allocator exclusion uses the union of accepted claims.
- Exclude every frame touched by a reservation, rounding partial-page claims
  outward to the allocator's frame size; reject cross-owner claims that share
  an allocation frame after rounding.
- Move the non-Copy `BootInfoSnapshot` into the PMM so one captured snapshot
  cannot initialize multiple independent allocators.
- Register the physical pages backing the complete linker-defined kernel image,
  bootstrap stack, full boot snapshot storage, active page-table frames, current
  IDT/GDT descriptor tables, and allocator reuse-metadata workspace before PMM
  initialization.
- Audit each record against the normalized boot memory map; reject empty,
  overflowing, unordered, unmapped, bad-memory, or conflicting-owner claims.
- Add synthetic tests for sorted insertion, stable IDs, same-owner nested
  claims, conflicting-owner rejection, overlap-union accounting, partial-page
  rounding, allocation exclusion, reuse, capacity, and overflow.

#### Safety boundary

This is reservation bookkeeping only. No reservation is released, no
BootloaderReclaimable memory becomes allocatable, active page tables are not
modified, CR3 is not written, and TLBs are not invalidated. The active Limine
address space remains in use.

#### Validation status

Pending: Rust build, ELF inspection, normal QEMU boot, and controlled-exception
QEMU execution must pass in GitHub Actions on the exact pushed commit before
this milestone is considered complete.



### 0.0.29

#### Goal

Admit only bootloader-reclaimable RAM that is no longer referenced by the
current boot path, while preserving every active hardware and kernel dependency.

#### Changes

- Add a distinct `ReclaimedBootloader` memory-region classification.
- Add an evidence-gated `BootloaderReclaimMap` that converts only Limine
  `BootloaderReclaimable` entries after map, reservation, and readiness checks.
- Verify that every active page-table frame has an exact reservation and a
  supervisor HHDM translation.
- Verify HHDM coverage is supervisor-only and writable for every usable and
  bootloader-reclaimable region before reclaimed frames can be allocated.
- Require physical reservations for the current IDT/GDT pages and, when a
  real TSS is present, its active 64-bit backing pages. Recognize Limine base
  revision 5+ machine state: after verifying the bootloader's revision
  acknowledgement, rely on the specified TR cached base=0/limit=0 state and
  do not infer or dereference a TSS from its GDT slot. A real TSS descriptor
  on older protocol paths still receives effective-limit, I/O-map, mapping,
  and ownership validation.
  A non-null LDTR fails closed.
- Emit TR/GDTR/IDTR and optional real-TSS backing diagnostics to serial output.
- Make QEMU report explicit kernel failure markers before reporting a missing
  later-stage success marker; check the bootstrap-stack marker at its actual
  point in the boot sequence.
- Keep the no-TSS boundary explicit: current exception gates use IST=0,
  RFLAGS.IF is verified clear, and the kernel remains CPL0 with no user-mode
  transition. The active bootloader GDT remains reserved until replaced.
  Before any privilege-level transition or non-zero IST use, ZyrOS must install
  and own a valid GDT/TSS and inventory its RSP0/IST backing.
- Require kernel image, bootstrap stack, boot snapshot, active page tables,
  descriptor tables, and allocator metadata reservation categories.
- Reject unknown-owner reservations intersecting bootloader-reclaimable memory.
- Make the PMM allocate from original `Usable` plus verified
  `ReclaimedBootloader` regions, excluding the union of active reservations.
- Report original usable frames, reclaimed bootloader frames, and reserved
  bootloader frames separately.
- Keep allocation content semantics explicit: PMM frames are not automatically
  zeroed; consumers must initialize them, and the detached page-table builder
  clears all supplied table frames before use.
- Add synthetic selective-reclaim tests and normal/controlled-exception QEMU
  acceptance markers.

#### Safety boundary

No reservation record is deleted. Active page-table frames and IDT/GDT pages
remain reserved. A real active TSS backing range is reserved when present; the
Limine base-revision-5 no-TSS state has no TSS backing range to reserve. Active
LDT state is unsupported and blocks the reclaim transition. `ExecutableAndModules`, ACPI, NVS, reserved, bad-memory,
framebuffer, and unknown regions remain non-allocatable. No active page-table
entry is changed, CR3 is not written, no TLB invalidation occurs, and no AP is
started. W^X enforcement for the kernel-owned active direct map remains a later
address-space milestone.

#### Validation status

The uploaded QEMU diagnostics provide the raw active descriptor:

```text
TR=0x38
GDTR.base=0xffff8000000193f8
GDTR.limit=0x47
TSS descriptor low=0x00008b0000000000
TSS descriptor high=0x0000000000000000
```

The descriptor is a busy 64-bit TSS descriptor, but its base and effective
limit are both zero. This is not a malformed TSS for this boot path: Limine's
official x86-64 machine-state contract for base revision 5 or newer explicitly
loads TR with base 0 and limit 0 and states that no TSS is present. The log
also reports base revision 5. The prior implementation incorrectly treated
that protocol-defined state as a real TSS and rejected its zero effective
limit before any TSS backing memory or I/O-map field was read.

The correction verifies that Limine actually acknowledged base revision 5 or
newer and then follows the protocol's machine-state guarantee directly: TR is
loaded with cached base=0 and limit=0, and no TSS is present. It does not infer
a TSS from the GDT slot or dereference a TSS at address zero. The active GDT
pages remain reserved until they are replaced. The descriptor decoder retains
strict validation for any future boot path that supplies a real TSS. The current IDT uses IST=0, maskable
interrupts remain disabled, and no CPL3 transition is implemented. A future
privilege/IST path must install a ZyrOS-owned GDT/TSS first.

Pending: Rust build, ELF inspection, normal QEMU boot, and controlled-exception
QEMU execution must pass in GitHub Actions on the exact corrected commit.



### 0.0.30

Status: development candidate; exact-commit CI acceptance pending.

#### Added

- Added 2 MiB leaf mapping support to the detached x86-64 page-table builder,
  including translation and unmap support.
- Added complete allocatable HHDM population for `Usable` and
  `BootloaderReclaimable` memory regions. Aligned spans use 2 MiB mappings;
  unaligned edges and spans with pre-existing critical mappings use 4 KiB leaves.
- Added full HHDM coverage auditing at 4 KiB granularity against the active root.
- Added candidate page-table workspace reachability auditing through the
  candidate HHDM, including unused reserved workspace frames.
- Expanded the explicit runtime dependency list to every page touched by IDT,
  GDT, optional TSS, boot snapshot storage, allocator object, allocator
  metadata workspace, and active page-table frames outside allocatable HHDM
  regions.
- Added QEMU acceptance markers for complete HHDM population, coverage, and
  candidate page-table-frame reachability.

#### Security and compatibility boundaries

- Candidate data and HHDM mappings are supervisor-only RW/NX. Kernel text remains
  RX; read-only image data and boot request records remain RO/NX.
- No firmware, ACPI, framebuffer, MMIO/device, reserved, or unknown memory range
  is mapped merely because it appears in the physical memory map.
- The candidate remains detached. No CR3 write, TLB invalidation, active page-table
  modification, privilege transition, or interrupt enabling is performed.
- 1 GiB page mappings are not constructed in this milestone.

#### Acceptance

Rust compilation, ELF inspection, normal QEMU boot, and controlled-exception QEMU
tests must pass on the exact pushed commit before this milestone is accepted.



### 0.0.31

#### Purpose

Evaluate whether the complete detached kernel address space from 0.0.30 can be
activated safely. This release does not activate it.

#### Implemented

- Read-only before/after snapshots of CR0, CR3, CR4, EFER, descriptor registers,
  CS/SS/TR/LDTR, and current stack location.
- Full current bootstrap-stack bounds and headroom validation.
- GDT audit for the active ring-0 64-bit code descriptor.
- Live IDT audit for all 32 exception gates, including selectors, attributes,
  reserved fields, IST=0, and candidate handler RX mappings.
- Candidate and rollback-root reachability through candidate HHDM.
- Allocator, HHDM, page-table workspace, descriptor, and stack dependency checks.
- Candidate CR3 proposal with current PCID retained and no-flush bit cleared.
- TLB strategy report: CR3 reload for non-global entries; INVPCID type 2
  when PCID and INVPCID are available, otherwise CR4.PGE toggle for global pages.
- Pure contract tests for Go/No-Go decisions and CR3 encoding.
- QEMU acceptance checks for the read-only rehearsal and expected NO-GO result.

#### Expected readiness decision

`NO-GO`

The only expected blocker is `RollbackMechanismNotImplemented`. The old root is
kept reachable through the candidate HHDM, but no tested post-switch rollback
stub exists. This is an intentional safety boundary.

#### Explicitly not performed

- No MOV CR3.
- No active page-table modification.
- No INVLPG or INVPCID.
- No CR4.PGE toggle.
- No interrupt enable or privilege transition.
- No AP startup or TLB shootdown.

#### Acceptance

Rust build, ELF inspection, normal QEMU boot, and controlled-exception QEMU
tests must pass on the exact pushed commit before 0.0.31 is accepted.



### 0.0.32

#### Purpose

Implement and test the first post-switch exception rollback path without
activating the detached candidate during ordinary kernel boot.

#### Implemented

- One-shot atomic rollback state and saved-CR3 storage.
- Exception-dispatch rollback before serial diagnostics.
- CR3 reload with bit 63 clear for non-global translation invalidation.
- Global translation invalidation using INVPCID type 2 when PCID and INVPCID
  are available, otherwise a CR4.PGE toggle that restores the original CR4.
- Record the CR3 active immediately before rollback and exact read-back
  comparison of the restored CR3 value; the QEMU check requires the candidate
  root to have been active before the injected exception.
- Dedicated `qemu-cr3-rollback-test` feature: switch to the candidate root,
  deliberately raise #UD, restore the old root in the existing exception path,
  report the result, and halt.
- Separate CI build, ISO creation, and QEMU acceptance test.

#### Explicitly not performed in normal boot

- No candidate CR3 load or address-space switch.
- No production activation or process isolation.
- No AP startup, SMP/TLB shootdown, or external interrupt enable.
- No IST/TSS or CPL3 transition.

#### Acceptance

The normal build, ELF inspection, normal QEMU boot, controlled exception test,
and post-switch CR3 rollback test must all pass on the exact pushed commit
before 0.0.32 is accepted.



### 0.0.33

#### Purpose

Replace the Limine entry-time no-TSS runtime assumption with a kernel-owned
Global Descriptor Table and Task State Segment, then establish and test an
independent IST1 stack for Double Fault entry.

#### Implemented

- Install an IST0-only bootstrap IDT before changing GDTR so ordinary
  exception reporting remains available during the descriptor handoff.
- Copy the active Limine GDT to a 16-byte-aligned kernel-owned table. Preserve
  active CS/SS descriptors and selector indices; clear an obsolete in-table
  Limine TR slot when present so it cannot outlive bootloader-memory reclaim.
- Append a 16-byte 64-bit available-TSS descriptor after the copied entries.
- Reload CS through a far return, load the new TSS selector with LTR, then
  reload the final IDT with the Double Fault IST1 gate.
- Initialize the fixed 104-byte TSS with RSP0 at the ZyrOS bootstrap stack top,
  IST1 at the top of a dedicated 16 KiB stack, and no I/O bitmap.
- Assign IST1 to the architectural Double Fault IDT gate.
- Before installing the final IST1 IDT, audit the active IDT/GDT/TSS/IST1
  backing pages as supervisor RW/NX.
- Audit the live GDT/TSS contract and every candidate mapping page touched by
  the IST1 stack.
- Add a separate `qemu-ist-test` build that routes INT3 through IST1 and
  verifies the saved exception frame lies within the dedicated stack.
- Keep normal boot's detached candidate CR3 inactive; keep external interrupts
  disabled and do not enter CPL3.

#### CI acceptance gate

The maintainer confirmed that the exact pushed commit passed the complete GitHub
Actions workflow: normal Rust build, ELF inspection, normal QEMU boot, controlled
exception test, dedicated IST1 stack-switch test, and CR3 rollback test.

#### Explicit limitations

The INT3 test exercises the IST stack-switch mechanism but does not deliberately
induce a Double Fault. It does not prove recovery from Double Fault/triple fault,
external IRQ handling, SMP/TLB shootdown, CPL3, scheduler operation, or
production address-space activation.



### 0.0.34

#### Purpose

Provide a small, explicit initialization primitive for allocator-issued
physical frames before future subsystems expose their contents to less-trusted
consumers.

#### Changes

- Add `FrameWindow::zero_fill`, which volatile-writes zero to every byte in the
  exclusively borrowed frame window.
- Keep the physical-frame allocator non-zeroing; allocation and reuse do not
  imply initialized or cleared contents.
- Extend the live QEMU HHDM test to seed every byte with `0xA5`, zero the full
  frame, verify every byte, retain the existing bounds checks, and leave the
  frame clean for subsequent paging tests.
- Require serial and debug-console zero-fill success markers in all QEMU runs.
- Update the package version and CI artifact name to 0.0.34.

#### Validation status

The project maintainer reported that the GitHub Actions Build and QEMU boot-test
workflow succeeded on the pushed 0.0.34 commit.

#### Boundaries

This is explicit zero-fill, not automatic zero-on-allocation or zero-on-release.
It does not modify active page tables, CR3, TLB state, interrupt state, or
privilege level. CPL3, scheduler, and production address-space activation remain
disabled.



### 0.0.35

#### Purpose

Add a verified permission-update operation to detached x86-64 page tables.
The milestone is limited to page-table construction and inspection; it does not
modify the active CR3 hierarchy or perform a live protection transition.

#### Changes

- Add `DetachedPageTable::protect_4k` to update the writable and NX bits of an
  existing 4 KiB leaf while preserving its physical address and unrelated flags.
- Validate the current mapping before writing and verify the effective physical
  translation, page size, W/X permissions, and supervisor-only state afterward.
- Attempt to restore the original PTE and verify restoration if the post-write
  check fails; report a distinct rollback error if restoration cannot be proven.
- Return the previous translation and keep mapping counts and backing-frame
  ownership unchanged.
- Return `None` for missing pages; reject non-canonical addresses, 2 MiB leaves,
  unreadable permission requests, and non-executable requests when NX is not
  enabled.
- Expose the operation through `RegisteredAddressSpace`, rejecting retired
  spaces without changing registry mapping accounting.
- Add QEMU checks for RW/NX -> RO/NX -> RX -> RW/NX, missing and non-canonical
  pages, mapping-count stability, registered-adapter accounting, retired-space
  rejection, and fail-closed handling of 2 MiB leaves.

#### Validation status

Patch application and static repository checks passed in the preparation
environment. The project maintainer subsequently confirmed that the pushed
0.0.35 commit passed the GitHub Actions Build and QEMU boot-test job.

#### Boundaries

- The operation is for detached page tables only.
- No active page-table mutation, CR3 write, INVLPG, INVPCID, or TLB shootdown.
- No CPL3 transition or external interrupt enable.
- 2 MiB leaf protection updates are not implemented.
- The method does not scan every root for physical aliases; callers must audit
  aliases and W^X policy before granting executable permissions.
- The QEMU test walks the detached page table and does not execute its test frame.



### 0.0.36

#### Purpose

Add explicit guard-page reservations to detached x86-64 page-table hierarchies.
A guard page is represented by a non-present leaf entry with a software marker.
The hardware still treats the leaf as not present; ZyrOS's detached walker
distinguishes the marker from an ordinary unmapped page.

#### Changes

- Add `DetachedPageTable::reserve_guard_4k` for canonical, page-aligned 4 KiB
  virtual pages.
- Store a software-only marker in bit 9 of a non-present leaf entry. The marker
  is never combined with PRESENT and is never installed in the active root.
- Track guard reservations separately from present mapping counts.
- Return a distinct `GuardPageEncountered` error from translation, protection,
  and ordinary unmapping when a guard marker is reached.
- Reject mapping over a guard page and reject duplicate guard reservations.
- Add `release_guard_4k`; clear the marker and reclaim newly empty intermediate
  tables into the bounded page-table workspace.
- Expose reserve/release/count operations through `RegisteredAddressSpace`.
- Refuse to retire a registered address space while guard pages remain.
- Add QEMU tests for guard collision, duplicate reservation, misalignment,
  non-canonical input, mapping/protection/unmap rejection, release, accounting,
  branch reclamation, and registered-address-space retirement.

#### Validation status

The project maintainer reported that the complete 0.0.36 GitHub Actions
workflow completed successfully. The workflow's normal QEMU smoke test includes
the detached guard-page reservation, collision, release, accounting,
page-table reclamation, and registered-address-space lifecycle assertions.

#### Boundaries

- Guard pages are metadata in detached page tables only.
- The current normal boot does not activate the candidate hierarchy.
- No active page-table mutation, TLB invalidation, CR3 switch, CPL3 transition,
  or external interrupt enable is introduced.
- The milestone does not install a live guard page under the active bootstrap
  stack or IST stack, and does not claim to test a hardware page fault caused by
  accessing a guard page.



### 0.0.37

#### Purpose

Compose the detached guard-page primitive from 0.0.36 with the existing
transactional shared-kernel-region mapper. A kernel region may now reserve a
leading and/or trailing guard page and install matching guard markers in two
distinct detached address spaces.

#### Changes

- Add `KernelMappingRegion::with_guard_pages` with optional leading/trailing
  4 KiB guards and canonical supervisor-high-half validation.
- Expose leading/trailing guard addresses and the complete reserved virtual
  interval.
- Include guard pages in virtual-overlap checks while keeping physical alias
  checks limited to the actual mapped backing interval.
- Install both guard markers in both detached roots before mapping region pages.
- Roll back partial guard installation and mapped-page batches; mark the region
  `Inconsistent` if rollback cannot restore both roots.
- Verify guard markers in both roots during unmap preflight before any mapped
  leaf is removed.
- Release guard markers only after all mapped pages have been removed.
- Add QEMU tests for guarded interval bounds, overlap with a guard, marker
  presence in both roots, map collision, guard mismatch preflight, successful
  unmap, and paired cleanup.
- Require the normal QEMU smoke test to find the guarded-region success marker.

#### Validation status

The maintainer confirmed that the Build kernel and boot-test in QEMU GitHub
Actions job succeeded on the pushed 0.0.37 commit. The workflow's successful
completion is the acceptance evidence for the build, ELF inspection, normal
boot, exception, IST1, CR3 rollback, and guarded-region tests.

#### Boundaries

- All new guard and mapping operations target detached candidate roots.
- The normal active root, CR3, TLB state, interrupt state, and privilege level
  remain unchanged.
- This does not install a live guard under the bootstrap or IST stack and does
  not claim production process isolation.



### 0.0.38

#### Purpose

Make non-present guard reservations part of the platform-neutral address-space
lifecycle contract. Previously, the x86-64 adapter knew about guard counts,
but the portable registry's retirement invariant only counted present mappings.

#### Changes

- Add `guard_count` to `AddressSpaceRecord` and `AddressSpaceInfo`.
- Expose `AddressSpaceInfo::guard_count()` for read-only lifecycle inspection.
- Add checked `record_guard_added` and `record_guard_removed` operations to the
  portable registry and exclusive record handles.
- Add distinct overflow, underflow, and outstanding-guard errors.
- Reject retirement while either mappings or guards remain.
- Reject destruction unless the record is retired and both counts are zero.
- Synchronize registered x86-64 guard reservation and release with portable
  accounting using rollback on failed commits.
- Check native and portable mapping/guard counts during attachment and before
  every registered operation.
- Extend the portable lifecycle and QEMU guard lifecycle tests.

#### Validation status

The project maintainer confirmed that the Build kernel and boot-test in
QEMU GitHub Actions job succeeded on the pushed 0.0.38 commit. This confirms
the configured build and boot workflow, not production address-space activation.

#### Boundaries

- Address-space roots remain detached.
- No active CR3 switch, TLB invalidation, live stack guard, or external
  interrupt enable is introduced.
- CPL3 and production process isolation remain unimplemented.



### 0.0.39

#### Summary

The portable address-space lifecycle record now accounts for active
intermediate page-table frames below the detached root, independently of
present mappings and non-present guard reservations.

#### Changes

- Add `page_table_branch_count` to `AddressSpaceInfo` and internal records.
- Add checked branch add/remove operations to the registry and exclusive
  record handles.
- Synchronize the count with `DetachedPageTable::used_table_frames() - 1`
  when attaching and before every registered operation.
- Update accounting after successful mapping, unmapping, guard reservation,
  and guard release.
- Reject retirement and destruction while intermediate branches remain.
- Extend portable and QEMU tests to cover underflow, retirement guards,
  independent roots, branch growth, and reclamation.

#### Ownership boundary

The count excludes the root table frame and mapped data frames. The root token
remains in the caller-owned page-table workspace until the adapter is dropped.
Mapped data-frame ownership remains with the caller; `map_4k` only borrows its
token. This milestone does not introduce a complete address-space-owned frame
ledger or automatic frame release.

#### Validation

Structural checks and patch application were performed during preparation.
Rust compilation and QEMU execution must be confirmed by GitHub Actions on the
exact pushed commit. The page-table roots remain detached; no active CR3 or TLB
state is modified.



### 0.0.40

#### Added

- `PhysicalFrameAllocator::validate_owned_frame` verifies allocator identity,
  issued-range membership, frame alignment, and that a token is not already in
  the allocator's reuse workspace.
- `PhysicalFrameAllocator::free_storage_remaining` exposes bounded return
  capacity without exposing the workspace itself.
- `DetachedPageTable::into_reclaimable_frames` consumes a detached hierarchy
  only when mapping and guard counts are zero, no intermediate branches remain,
  the root is empty, all workspace tokens are present and allocator-owned, and
  the PMM can accept the complete batch.
- `ReclaimedPageTableFrames` provides explicit, retryable release of root and
  workspace tokens. A failed release restores the token to its original slot.

#### Validation

- Added a QEMU smoke test that maps and unmaps a 4 KiB page, reclaims the empty
  detached table workspace, allocates the same table frames again, and returns
  the test frames.
- Added serial and debug-console marker checks to `scripts/test-qemu.sh`.

#### Safety boundary

The handoff is unsafe because callers must guarantee that the detached root was
never loaded into CR3 on any CPU and that no external reference to its table
frames remains. Mapped data frames remain caller-owned and are not released.
Normal boot does not activate a candidate root. No TLB invalidation, active-root
teardown, CPL3 transition, external interrupt enable, or production process
isolation is introduced.

Build and QEMU status: the project maintainer confirms the corrected commit passed the complete GitHub Actions workflow.

#### CI follow-up

- Fixed ownership handling in `ReclaimedPageTableFrames::release_all` by
  copying the allocator error reason before consuming `FrameFreeError` to
  recover its frame token.
- Removed unnecessary `unsafe` blocks around `addr_of!` references to the
  linker-provided bootstrap stack symbol.
- These changes address the Rust compiler error E0382 and the two
  `unused_unsafe` warnings reported by CI. The project maintainer confirms the
  corrected commit subsequently passed Build and QEMU.



### 0.0.41

#### Added

- `DetachedPageTable::validate_reclaimable` provides a read-only preflight for
  empty-root state, zero mappings/guards/branches, complete frame workspace,
  allocator identity, and allocator return capacity.
- `RegisteredAddressSpace::begin_destruction` composes registry retirement
  with detached page-table reclamation preflight. Failed preflight returns the
  original adapter and leaves its record state unchanged.
- `ReclaimedRegisteredAddressSpace` keeps the retired registry record occupied
  while page-table frames are being returned. It destroys the registry slot
  only after all frame tokens have been accepted by the physical allocator.
- `AddressSpaceRecordHandle::destroy_retired` centralizes the invariant checks
  required to clear a retired registry slot.
- The existing registry `destroy` method now delegates to the same checked
  record-handle operation.
- Retryable release errors preserve the failed frame token and do not clear the
  registry slot prematurely.

#### Ownership boundary

- Only page-table frame tokens in the detached table workspace are reclaimed.
- Mapped data frames remain caller-owned and must be unmapped/released by their
  owner separately.
- The destruction entry point is unsafe: the caller must prove that the root
  has never been loaded into CR3 on any CPU and no CPU or external code retains
  references to its page-table frames.
- This does not implement active-root teardown, TLB shootdown, SMP quiescence,
  process isolation, or production context switching.
- Normal boot continues to use the existing active address space.

#### Validation

- Added read-only page-table reclaim preflight and integrated lifecycle tests.
- Rust Build and QEMU results are pending CI on the exact pushed commit.

#### CI follow-up: mutable reclaimability preflight

- Changed `DetachedPageTable::validate_reclaimable` to take `&mut self`,
  matching `table_is_empty` and `read_entry`, which require exclusive access
  while inspecting the detached page-table workspace through the direct map.
- Changed `RegisteredAddressSpace::begin_destruction` to take `mut self` so it
  can perform that preflight before consuming the registered address space.
- This resolves E0596 without changing destruction preconditions, ownership
  transfer, or rollback behavior. Build and QEMU remain pending until the
  corrected commit passes GitHub Actions.



### 0.0.42

#### Scope

- Add a bounded, platform-neutral registry that owns physical-frame tokens
  while one or more address-space mappings or external users reference them.
- Issue non-copyable reference tokens and require an explicit retain operation
  to create each additional reference.
- Return a frame to the physical-frame allocator only when its final reference
  is released.
- Preserve the registry record, frame token, and reference token if the PMM
  rejects final release, allowing an exact retry.
- Reject foreign/stale references and return failed-release tokens unchanged.
- Keep storage caller-owned and fixed-capacity; no heap allocation is introduced.

#### Safety and integration boundaries

- Callers must acquire one reference for every additional live mapping or
  external use, and release it only after that mapping/use has been removed.
- The registry provides frame ownership/reference accounting; it does not
  automatically modify page tables or couple reference tokens to
  `RegisteredAddressSpace::map_4k`/`unmap_4k` yet.
- No active-root teardown, TLB shootdown, SMP synchronization, or context
  switching is implemented by this milestone.
- The QEMU contract test exercises reference counts, foreign-registry
  rejection, PMM-full rollback/retry, final release, and physical-frame reuse.

#### Validation status

The project maintainer confirms that the pushed 0.0.42 commit passed the
GitHub Actions Build and QEMU boot-test workflow. This milestone is accepted.



### 0.0.43

#### Scope

- Connect the bounded `SharedPhysicalFrameRegistry` to the registered x86-64
  detached address-space adapter.
- Add `RegisteredAddressSpace::map_shared_4k`, which retains one independent
  reference before installing a mapping and rolls that reference back when a
  failed operation proves the leaf absent. If the leaf may remain or rollback
  fails, the error returns the still-live reference for caller recovery.
- Return one non-copyable reference token for every successful shared mapping.
  The caller must preserve that token until the corresponding mapping is
  removed.
- Add `RegisteredAddressSpace::unmap_shared_4k`, which verifies that the
  supplied reference identifies the physical frame currently mapped at the
  requested virtual address before removing the leaf.
- Release the mapping reference after successful unmapping. If PMM release
  fails after the leaf has been removed, return the reference and explicitly
  report `mapping_removed == true` so the caller can retry the registry release
  without attempting a second unmap.
- Keep the implementation bounded and allocation-free.

#### QEMU coverage

- Attempt a shared mapping at an occupied leaf and verify the temporary
  reference is rolled back.
- Map one registry-owned physical frame into two independent detached roots at
  the same virtual address.
- Verify both translations resolve to the same physical frame and the registry
  count includes the owner plus both mapping references.
- Pass one mapping token to a different physical mapping and verify the
  operation rejects it without removing the mapping or consuming the token.
- Remove the first alias and verify the frame remains allocated.
- Remove the second alias and verify only the explicit owner reference remains.
- Release the owner reference and verify the frame returns to the PMM and the
  registry becomes empty.

#### Safety and integration boundaries

- The page-table roots remain detached. No active CR3 operation or TLB
  invalidation is performed.
- The caller owns each returned mapping-reference token and must not drop or
  lose it before unmapping. Losing a token leaks a reference safely rather
  than permitting premature frame reclamation.
- A failed map returns a token when the page-table walk cannot prove the leaf
  absent. The caller must inspect `mapping_may_be_installed()` before deciding
  whether to unmap or release that token.
- The API covers 4 KiB mappings only. Large-page sharing is not included.
  Unmapping rejects a translation that is not a 4 KiB leaf.
- No SMP synchronization, TLB shootdown, context switching, process execution,
  or production isolation guarantee is introduced.
- The shared-frame registry remains caller-owned fixed-capacity storage; no
  heap allocation is added.

#### Validation status

The project maintainer confirmed that the corrected 0.0.43 commit passed the
Build kernel and boot-test in QEMU GitHub Actions workflow. The 0.0.43 milestone
is accepted; its active-root, TLB shootdown, and SMP limitations remain as
listed above.



### 0.0.44

#### Scope

- Add an x86-64 TLB CPU-state snapshot that records CR3, CR4, PCID support,
  INVPCID support, and the active paging depth.
- Add a pure planner for page, address-space, all-non-global, and
  all-including-global invalidation requests.
- Select INVLPG for current-PCID page invalidation when appropriate.
- Select INVPCID types 0, 1, 2, and 3 only when the CPU advertises support.
- Use a same-value CR3 reload only for the current PCID, or for all contexts
  when PCID is disabled.
- Use a CR4.PGE toggle as a safe all-local-context fallback when PGE is active
  and INVPCID is unavailable; this intentionally over-invalidates.
- Fail closed when an inactive PCID or all-context request cannot be safely
  handled by the available local instructions.
- Add an unsafe local executor that requires RFLAGS.IF=0, recaptures CR3/CR4
  before execution, and rejects stale plans.
- Add QEMU contract tests for canonical addresses, PCID bounds, INVPCID paths,
  CR3 reload fallback, PGE-toggle fallback, and unsupported configurations.

#### Safety boundaries

- The executor invalidates only the current logical processor's TLB state.
  It does not send IPIs or perform remote TLB shootdown.
- The executor does not make page-table writes, shared-frame release, active
  root teardown, or process isolation safe on its own.
- Callers must ensure page-table stores are visible and no other CPU can keep
  using an affected translation before reclaiming backing frames.
- Normal boot executes pure planner tests plus a local code-page invalidation
  smoke test: INVLPG always, and INVPCID type 0 when supported. It does not
  execute CR3 reload or CR4 writes from this new module.
- Existing detached address-space mapping APIs remain detached and unchanged.
- The existing CR3 transition/rollback path remains separate and unchanged.

#### Validation

The project maintainer confirmed that GitHub Actions #60 passed on commit
`35f1bb0` (Build kernel and boot-test in QEMU, 3m 20s). The 0.0.44 milestone
is accepted, subject to the safety boundaries above.



### 0.0.45

#### Scope

- Add a read-only x86-64 CPUID inventory for the bootstrap logical processor.
- Decode the CPU vendor string, maximum CPUID leaves, family, model, and stepping.
- Detect APIC and x2APIC capability without enabling or mapping either controller.
- Detect PCID, INVPCID, TSC, TSC-deadline, invariant TSC, NX, 1 GiB pages,
  RDTSCP, long mode, FSGSBASE, SMEP, SMAP, LA57, RDRAND, RDSEED, and SSE2.
- Read physical and linear address widths when the extended CPUID leaf exists.
- Prefer deterministic topology leaf 0x1F, then 0x0B, with the legacy leaf-1
  initial-APIC-ID/logical-count fallback.
- Report package, core, thread, APIC ID, logical processors at the highest enumerated topology level, and logical processors per core.
- Add synthetic contract tests for vendor ordering, family/model decoding,
  feature bits, CPUID.1F and CPUID.0B topology, legacy fallback, and x2APIC dependency.
- Add QEMU serial/debugcon assertions for successful CPU discovery.
- Keep the QEMU machine at `-smp 1`; this release does not claim multi-CPU operation.

#### Safety boundaries

- CPUID discovery is read-only. It does not write CR0/CR3/CR4, MSRs, or APIC
  registers; it does not map MMIO, enable interrupts, send IPIs, or start APs.
- Topology values are hardware-reported descriptors, not scheduler CPU IDs.
- The QEMU job still uses one virtual CPU. No SMP behavior is claimed.
- APIC interrupt routing, Limine SMP handoff, per-CPU stacks/GDT/TSS/IDT,
  remote TLB shootdown, and CPU hotplug remain future work.

#### Validation

The maintainer-provided GitHub Actions result confirms that Build and QEMU
boot-test passed on commit `470b164`. The 0.0.45 milestone is accepted. The CI
job uses one virtual CPU and does not validate SMP, APIC activation, or
production address-space switching.



### 0.0.46

#### Changes

- Physical-frame allocator identities now come from a monotonically unique
  atomic counter instead of the caller-owned `free_storage` pointer.
- Allocator identity allocation fails closed if the counter is exhausted; it
  never wraps and reuses an existing identity.
- Added a boot-time regression test using two zero-length workspaces with the
  same aligned dangling pointer. A frame token issued by one allocator must
  be rejected by the other and remain valid for its issuing allocator. The
  QEMU test script now requires both the serial success line and debug marker.
- Clarified that unique allocator identities protect token ownership checks but
  do not globally prevent overlapping physical-memory allocator domains.
- Added a CI ELF program-header check that rejects writable+executable
  `PT_LOAD` segments.
- The boot banner now reads the package version from `CARGO_PKG_VERSION`,
  avoiding stale hard-coded version text; QEMU verifies it against Cargo.toml.

#### Safety boundaries

- This change does not add global physical-range arbitration. Callers must still
  ensure that no two live allocators manage overlapping allocatable ranges.
- No active page-table root is switched, no APIC is enabled, and no SMP or
  remote TLB shootdown behavior is introduced.
- The ELF check supplements, but does not replace, runtime mapping audits.

#### Validation

- Shell syntax checks passed for the new ELF-check script and existing build/test
  scripts.
- The ELF-check script passed against a normal system ELF and correctly rejected
  a synthetic writable+executable load segment.
- The CI YAML parsed successfully.
- Rust compilation and QEMU execution remain pending because the current editing
  environment does not have the Rust toolchain or QEMU installed.



### 0.0.47

#### Changes

- Added `PhysicalMemoryDomain<S>`, a non-cloneable owner of a normalized
  physical-memory map, and `PhysicalMemoryDomainOwner`, a one-shot claim authority.
- Added `PhysicalMemoryDomain::claim_exclusive`, the explicit unsafe boundary
  for claiming allocatable physical ranges. A second claim through the same owner
  is rejected; the unsafe contract still requires that no independently-created
  owner or allocator owns overlapping ranges.
- Changed safe `PhysicalFrameAllocator::new` and
  `new_with_reservations` constructors to consume a domain token. A consumed
  token cannot be reused to create another allocator through safe Rust. The
  allocator and issued frame tokens retain the owner borrow.
- Updated the normal Limine boot path to claim the verified reclaim map once and
  move that claim into the boot-time PMM.
- Updated synthetic allocator tests to create explicit domains; cross-allocator
  token validation now uses disjoint synthetic physical ranges.
- Clarified the `MemoryRegionSource` contract and documented the remaining
  unsafe obligation for independently-created domains. Failed allocator
  construction releases an untransferred claim so it can be retried.

#### Safety boundaries

- This is a type-level linear ownership boundary, not a runtime global range
  arbitration registry. Callers must not create overlapping domains.
- No active page-table root is switched, no APIC is enabled, and no SMP or
  remote TLB shootdown behavior is introduced.

#### Validation

- Source call sites were updated to consume `PhysicalMemoryDomain` values.
- Shell, CI, and source-diff checks are performed during preparation.
- GitHub Actions #63 passed on commit `db3d6dd` (maintainer-provided result).
- The workflow produced the bootable ISO and boot diagnostics. At that run the
  artifact label still read `zyros-0.0.46-iso`; 0.0.48 corrects this by deriving
  the artifact label from Cargo package metadata.



### 0.0.48

#### Changes

- The assembly entry trampoline fills the full 64 KiB bootstrap stack with a
  known 64-bit pattern before switching from the Limine handoff stack.
- Added a volatile watermark scan that combines the lowest modified pattern word
  with the current RSP to estimate conservative high-water usage.
- Added a 256-byte bottom canary-zone canary and a 2 KiB minimum headroom policy.
- Run the stack audit before bootloader-memory reclaim and during activation
  preflight.
- Added deterministic contract coverage for watermark arithmetic, canary-zone
  corruption, and an RSP that enters the reserved canary zone.
- Require QEMU debug markers for the stack contract and runtime audit.
- Generate the uploaded ISO artifact name from the Cargo package version rather
  than a hard-coded historical version.

#### Safety boundaries

- The watermark is diagnostic and conservative; it is not a precise compiler
  stack-usage proof.
- The bottom canary zone is a software canary, not a hardware-unmapped guard page.
- The active Limine page tables are not modified.
- No CR3 switch, APIC enablement, SMP, remote TLB shootdown, external interrupt
  enablement, or user-mode transition is introduced.

#### Validation

Exact-commit Rust Build, ELF inspection, normal QEMU boot, exception, IST1, and
CR3 rollback tests passed in GitHub Actions #64 on commit `7183275` (maintainer-
provided result). The workflow produced `zyros-0.0.48-iso` and
`zyros-boot-diagnostics` artifacts.



### 0.0.49

#### Changes

- Create the standalone `zyros-memory-core` Rust crate as a `no_std`,
  dependency-free library.
- Move the physical-frame allocator and physical-memory domain types into the
  crate (`frame`).
- Move normalized physical-memory map descriptions into the crate (`map`).
- Move the fixed-capacity physical reservation registry into the crate
  (`reservation`).
- Move shared-physical-frame reference bookkeeping into the crate
  (`shared_frame`).
- Move virtual-address, physical-address, page-size, permission, and mapping
  descriptions into the crate (`virtual_memory`).
- Preserve the kernel's existing `crate::memory` module paths through small
  compatibility re-exports.
- Keep address-space lifecycle bookkeeping and bootloader-reclaim evidence
  admission in the kernel crate for now; their internal state transitions and
  verified-audit construction remain coupled to kernel/architecture flows.
- Add host-side unit tests for page-size validation, W^X rejection, mapping
  alignment and translation, reservation ordering/conflicting owners, and
  one-shot physical-memory domain claim behavior.
- Add a host-target test step to GitHub Actions before the freestanding kernel
  build and QEMU test matrix.

#### Safety boundaries

- No allocator algorithm or physical-memory ownership contract is intentionally
  changed by this extraction.
- The unsafe exclusive-domain claim still relies on the platform layer to avoid
  independently-created overlapping owners.
- The crate does not map or dereference physical addresses and does not perform
  page-table operations, direct-map access, TLB invalidation, or SMP
  synchronization.
- Normal boot still does not activate a detached candidate page-table root.
- No CR3 switch, APIC enablement, SMP, external interrupt enablement, or
  user-mode transition is introduced.

#### Validation

Exact-commit host unit tests, freestanding Rust Build, ELF inspection, and all
QEMU boot-test variants are pending GitHub Actions for this candidate.



### 0.0.50

#### Added

- Added `zyros-memory-core::buddy`, an allocation-free binary buddy allocator
  for one contiguous, naturally aligned, power-of-two-sized zone.
- Added caller-owned free-block metadata slots and an allocation bitmap.
- Added move-only allocation tokens with allocator identity validation.
- Added best-fit block selection, splitting, and buddy coalescing. Free-block
  lookup is a bounded linear scan over caller-owned slots.
- Reserved one free-block metadata slot per live allocation token; split requests
  that cannot preserve all outstanding return slots fail before state changes.
- Added host tests for constructor validation, splitting/coalescing, metadata
  exhaustion, cross-allocator token rejection, and stale duplicate-token
  rejection by the allocation bitmap.
- Added a standalone `cargo check` for the freestanding `x86_64-unknown-none`
  target in CI.

#### Safety and scope

- The constructor is unsafe; callers must guarantee exclusive ownership of the
  complete physical zone and prevent overlap with other live allocators.
- The allocator never maps, clears, or dereferences physical addresses.
- The existing `PhysicalFrameAllocator` remains the production boot allocator.
- No active page-table changes, CR3 switch, TLB invalidation, APIC, SMP,
  interrupt enablement, or user-mode transition is introduced.

#### Validation

GitHub Actions #66 passed on commit `7cbc801` according to the maintainer-provided
result. The run produced the `zyros-0.0.50-iso` and `zyros-boot-diagnostics`
artifacts. This confirms the configured host tests, freestanding check, kernel
Build, and QEMU boot-test jobs passed for that commit.



### 0.0.51

#### Added

- Add `BuddyZoneClass`, an opaque caller-defined class identifier that keeps
  architecture-specific zone semantics outside the portable memory core.
- Add `BuddyZone` and `BuddyZoneManager` to compose independently constructed
  fixed-capacity buddy allocators.
- Validate a common minimum frame size, checked physical range ends, and
  non-overlapping zone ranges before manager construction succeeds.
- Add global best-fit allocation across matching zones, with ascending physical
  base address as a deterministic tie-breaker.
- Skip a matching zone whose free-block metadata cannot satisfy the request when
  another matching zone has enough metadata capacity.
- Route move-only allocation tokens to the allocator that issued them.
- Expose per-zone class/base/free/allocated counts and checked aggregate counts.
- Add host tests for global best-fit, class filtering, release routing,
  metadata-exhaustion fallback, frame-size mismatch, invalid-order behavior,
  and range-overlap arithmetic.

#### Safety and scope

- The manager composes already-constructed zones; it does not decompose raw
  memory-map regions or allocate metadata workspaces.
- Every underlying `BuddyAllocator::new` remains unsafe. The caller must
  establish exclusive ownership of each physical range before construction.
- The manager validates disjoint ranges but does not replace the caller's
  physical-ownership proof or create a global physical-range registry.
- The existing `PhysicalFrameAllocator` remains the production boot allocator.
- No boot-path integration, page-table mutation, CR3 switch, TLB operation,
  APIC, SMP, interrupt, or user-mode behavior is introduced.

#### Validation

Host tests, freestanding-target check, kernel Build, and QEMU boot tests are
pending exact-commit GitHub Actions validation.



### 0.0.52

#### Added

- `MemoryMapZonePlanner` in `zyros-memory-core`.
- `MemoryZonePlan` descriptors for naturally aligned, power-of-two physical
  ranges suitable for independent buddy zones.
- `MemoryZoneClassPolicy` for caller-defined classes for usable and verified
  reclaimed-bootloader memory.
- Fixed-capacity, two-pass output planning with no partial writes on validation
  or capacity errors.

#### Safety and validation rules

- Validate memory-map entries for non-zero lengths, checked ends, ordering,
  and non-overlap.
- Admit only `Usable` and `ReclaimedBootloader` memory kinds.
- Exclude physical frame zero.
- Round memory-region bounds inward to complete frames.
- Round reservation bounds outward so every touched frame is excluded.
- Reject distinct reservation owners that touch the same allocation frame.
- Decompose free segments into naturally aligned power-of-two zones, capped by
  the requested maximum order.

#### Explicit non-goals

This candidate does not instantiate `BuddyAllocator`, claim physical-memory
ownership, create metadata workspaces, integrate Buddy with the production PMM,
or change the boot path, active page tables, CR3, TLB, APIC, SMP, interrupts, or
user-mode behavior.

Exact-commit host tests, freestanding checks, kernel Build, and QEMU boot tests
must pass before this candidate is accepted.



### 0.0.53

#### Added

- `MemoryZonePlan::required_bitmap_words` for exact allocation-bitmap sizing.
- `MemoryZonePlan::full_capacity_free_block_slots` for a conservative
  full-return-capacity free-block workspace bound.
- An explicitly unsafe `MemoryZonePlan::into_buddy_allocator` bridge that
  validates the plan's order/frame-count invariant before construction.
- Cross-component host tests that compare exact PMM and Buddy frame-address
  sets for the same synthetic map and reservation ledger.
- Sequential PMM and Buddy test phases, preventing simultaneous ownership of
  the same synthetic physical range.
- Tests for reserved-frame exclusion, full allocation coverage, release, and
  complete coalescing.

#### Explicit non-goals

The production boot path continues to use `PhysicalFrameAllocator`. Buddy is
not enabled as the production PMM. This candidate does not alter active page
tables, CR3, TLB behavior, APIC, SMP, interrupt handling, or user mode.

The plan-to-buddy bridge is unsafe because a `MemoryZonePlan` is descriptive,
not an ownership capability. The caller must independently guarantee exclusive
physical-range ownership and dedicated metadata workspaces.



### 0.0.54

#### Added

- Store the exact frame size in `MemoryZonePlan`.
- Make plan byte-length and end-address helpers reject a mismatched frame size.
- Add `BuddyAllocatorError::FrameSizeMismatch`.
- Reject a frame-size mismatch before the unsafe Buddy constructor can mutate
  caller-owned free-block or allocation-bitmap workspaces.
- Add `MemoryZonePlan::into_buddy_zone`, preserving the planner-assigned
  `BuddyZoneClass` through construction.

#### Regression tests

- A plan generated with 4 KiB frames cannot be built using 8 KiB frames, even
  when the base address is aligned to both sizes.
- Mismatch rejection leaves caller-provided Buddy metadata unchanged.
- The class and physical geometry survive the plan-to-BuddyZone bridge.

#### Safety boundary

This candidate does not transfer physical-memory ownership, replace the
production PMM, or enable Buddy in the kernel boot path. The unsafe bridge still
requires the caller to prove exclusive ownership of the complete physical
range and to provide dedicated metadata workspaces.

Exact-commit host tests, freestanding checks, kernel Build, and QEMU boot tests
must pass before acceptance.



### 0.0.55

#### Added

- `MemoryZoneAddressClassPolicy` with two exclusive physical-address limits.
- Separate three-band class mappings for `Usable` and
  `ReclaimedBootloader` memory.
- `MemoryMapZonePlanner::plan_with_address_classes`, which splits free ranges
  at the configured address boundaries before buddy decomposition.
- `BuddyZoneManager::allocate_below_address_limit`, which filters on the
  complete exclusive physical end of each zone.
- `BuddyZoneManager::allocate_with_constraints`, combining an optional exact
  class with an exclusive address ceiling.

#### Validation added

- Address-band decomposition at both boundaries.
- Separate class mapping for reclaimed-bootloader memory.
- Rejection of non-increasing and non-frame-aligned address limits.
- Exact exclusive-ceiling behavior.
- Proof that a narrower address limit never selects a zone above that limit.

#### Explicit non-goals

This candidate does not implement DMA buffers, cache-coherency management,
IOMMU setup, bus-address translation, pinning, device ownership, or device
drivers. It does not replace the production PMM or change the boot path.
Physical-address reachability alone does not establish DMA safety.

Exact-commit host tests, freestanding checks, kernel Build, and QEMU boot tests
must pass before acceptance.


#### Example policy

A platform can set the first exclusive boundary to `1 << 24` (16 MiB) and the
second to `1 << 32` (4 GiB). It may assign separate classes to each address
band and memory provenance. A 24-bit device requests allocations below the
first limit; a 32-bit device requests allocations below the second limit and
can therefore use zones from both lower bands.



### 0.0.56

#### Added

- `DmaAllocationConstraints` with a validated power-of-two start alignment.
- An exclusive physical-address ceiling checked against the actual allocation
  end, allowing a low-address allocation from a larger zone.
- A validated power-of-two non-crossing boundary.
- A maximum contiguous allocation-size requirement.
- `BuddyAllocator::allocate_with_dma_constraints`.
- `BuddyZoneManager::allocate_with_dma_constraints`, combining physical
  requirements with an optional exact zone class.

#### Safety and state guarantees

- Candidate blocks are checked before free-list and bitmap mutation.
- Metadata capacity is preflighted before a candidate is selected.
- The manager uses global best-fit among candidates satisfying all constraints.
- Existing unconstrained and address-reachability APIs remain available.

#### Explicit non-goals

This candidate does not implement cache coherency, IOMMU setup, bus-address
translation, pinning, scatter/gather, device ownership, hardware DMA engines,
or production PMM/boot-path activation. Exact-commit host tests, freestanding
checks, kernel Build, and QEMU boot tests must pass before acceptance.



### 0.0.57

#### Added

- `DmaBuffer` as a move-only wrapper around an existing `BuddyAllocation`.
- CPU-owned and device-owned states represented by Rust type-state.
- Validation of the complete physical range against `DmaAllocationConstraints`
  when constructing a DMA buffer.
- A recoverable build error that returns the original Buddy allocation token.
- Platform-defined `DmaDeviceId` and `DmaTransferDirection` metadata.
- A borrowed, non-copyable `DmaDeviceBufferView` for driver-facing physical
  range metadata.
- An unsafe device-completion transition that restores CPU ownership only
  under an explicit hardware and cache-coherency safety contract.

#### Tests

- CPU -> device -> CPU ownership round-trip and Buddy release.
- Constraint mismatch returns the original allocation token.
- To-device, from-device, and bidirectional direction metadata.
- Multi-zone manager allocation and release routing through the lifecycle.

#### Safety boundary

This candidate does not map or dereference physical memory, perform cache
maintenance, configure an IOMMU, translate physical to bus addresses, pin
buffers, program a device, or enable hardware DMA. The unsafe completion
operation requires the caller to establish device quiescence and perform all
required completion checks, memory ordering, cache maintenance, and relevant
mapping teardown. The production PMM and boot path remain unchanged.

Exact-commit host tests, freestanding checks, kernel Build, and QEMU boot tests
must pass before acceptance.



### 0.0.58

#### Added

- `DmaBusAddress`, a distinct type for device-visible bus addresses.
- `DmaBusConstraints`, covering bus alignment, exclusive address ceiling,
  non-crossing boundary, and maximum transfer size.
- Lifetime-bound `DmaMapRequest` values generated from device-owned buffer
  views.
- `DmaMappingKind` values for identity direct mapping, bus-translated mapping,
  and IOMMU mapping.
- `DmaPlatformMapping`, which validates bus-range overflow and all requested
  bus constraints. Identity mappings must preserve the physical start address.
- `DmaMappingBuildError`, which returns the platform handle when validation
  fails so the adapter can release a resource it already created.
- Unsafe `DmaPlatformOps` contract for map, sync-for-device, sync-for-CPU, and
  retryable unmap operations; sequencing-sensitive sync and unmap calls are
  themselves unsafe and document their quiescence requirements.
- `DmaPlatformUnmapError`, which preserves the still-live mapping token after
  an unmap failure.

#### Tests

- Bus-constraint builder validation and boundary/limit checks.
- Physical and bus address domains remain distinct.
- Non-identity IOVA mapping metadata.
- Bus-address overflow returns the platform handle.
- Invalid bus alignment and non-identity direct mapping are rejected.
- Mock platform operation ordering: map, sync for device, sync for CPU, unmap.

#### Safety boundary

This is a platform-neutral contract and host-side test layer only. The
`DmaPlatformOps` trait is unsafe to implement because an incorrect mapping or
cache-synchronization implementation can corrupt memory. No x86 DMA backend,
IOMMU driver, cache maintenance implementation, bus-controller integration,
device driver, or hardware DMA transfer is provided. The production PMM and
kernel boot path remain unchanged.

Exact-commit host tests, freestanding checks, kernel Build, and QEMU boot tests
must pass before acceptance.



### 0.0.59

#### Added

- `DmaMappingBuildError::into_parts` returns both the validation reason and
  platform resource token so an adapter can clean up a rejected mapping.
- `DmaPlatformOps` now specifies failure semantics for map and synchronization
  operations, not only successful paths.
- Failed map operations must leave no partial mapping or platform resource
  active.
- Failed device/CPU synchronization must preserve the mapping for safe retry
  or teardown; callers must respect the documented device-state requirements.
- Mock platform active-resource accounting and failure injection.

#### Tests

- Platform map failure creates no active mapping.
- Bus-constraint rejection after synthetic resource creation cleans up the
  recovered handle.
- Failed sync-for-device preserves the mapping; retry succeeds.
- Failed sync-for-CPU preserves the mapping; retry succeeds.
- Existing failed-unmap retry behavior continues to verify that the live
  mapping token is retained.

#### Safety boundary

This is a portable contract and host-test improvement only. No x86 DMA backend,
IOMMU driver, architecture cache maintenance, bus-controller integration,
device driver, hardware DMA transfer, production PMM activation, or boot-path
change is included. Exact-commit CI remains required for acceptance.



### 0.0.60

#### Added

- `DmaTransferDirection::device_reads_buffer()`.
- `DmaTransferDirection::device_writes_buffer()`.
- `DmaTransferDirection::requires_sync_for_cpu()`.
- `DmaPlatformMapping::direction()` and
  `DmaPlatformMapping::requires_sync_for_cpu()`.
- Explicit platform contract for pre-transfer synchronization in all
  directions and post-transfer CPU synchronization only for directions where
  the device writes buffer contents.

#### Corrected test semantics

- `ToDevice` tests no longer perform a post-transfer CPU cache synchronization.
- The mock rejects CPU synchronization for `ToDevice`.
- `Bidirectional` tests exercise both pre-device and post-device synchronization.
- Added a direction capability matrix test.

#### Safety boundary

This is a portable semantic/API improvement only. No architecture-specific
cache instruction sequence, IOMMU backend, device driver, hardware DMA engine,
production PMM activation, or boot-path integration is included. Exact-commit
CI remains required for acceptance.



### 0.0.61

#### Test fixture correction

- Use the aligned, non-overlapping synthetic BuddyAllocator range `0x5_C000` in the ToDevice lifecycle test. The previous `0x5_6000` base was not aligned to the 16 KiB four-frame region requirement.

#### Added

- `DmaMappingState`: `Mapped`, `DeviceReady`, `InFlight`,
  `DeviceComplete`, and `CpuVisible`.
- `DmaMappingStateError` for invalid transitions and unnecessary CPU sync.
- Checked transition methods on `DmaPlatformMapping`.
- `can_unmap()` to reject release while a transfer is in flight or before
  required post-transfer CPU synchronization.
- Mutable mapping references in synchronization operations so successful
  platform synchronization can advance the lifecycle state.

#### Lifecycle rules

- Pre-transfer synchronization: `Mapped` -> `DeviceReady`.
- Device start: `DeviceReady` -> `InFlight`.
- Confirmed completion/quiescence: `InFlight` -> `DeviceComplete`.
- Post-transfer CPU sync for `FromDevice` / `Bidirectional`:
  `DeviceComplete` -> `CpuVisible`.
- `ToDevice` does not require post-transfer CPU sync.
- Unmap is rejected while `InFlight`; device-write directions require
  `CpuVisible` after completion.
- Failed synchronization or unmap preserves the previous state.

#### Safety boundary

This is a portable software state machine and contract improvement. State
transitions are driver assertions; they do not independently observe hardware
completion or prove device quiescence. No architecture-specific cache
instructions, IOMMU backend, hardware DMA engine, device driver, production
PMM activation, or boot-path integration is included. Exact-commit CI remains
required for acceptance.



### 0.0.62

#### Changed

- Move seven kernel-side portable contract-test functions and their synthetic
  memory-map fixtures from `src/main.rs` into `src/boot/contract_tests.rs`.
- Preserve the existing call order, boot-time execution, and serial/debug-console
  diagnostic markers. The tests still execute during the current QEMU boot smoke
  path; this is a source-organization change, not a reduction in coverage.
- Move normalized ZyrOS-owned memory-map serial reporting into
  `src/boot/diagnostics.rs`.
- Add the Implementation matrix section of this manual to distinguish boot-integrated behavior,
  detached page-table features, host-tested contracts, test-only probes, and
  unimplemented subsystems.
- Add `scripts/check-project-metadata.py` and run it in CI to detect drift among
  Cargo package versions, candidate status, roadmap, architecture notes, and
  release notes.
- Add a CI whitespace/error check using `git show --check --oneline HEAD`.
- Record 0.0.61 as accepted based on the maintainer-provided GitHub Actions #78
  result for commit `95a4bd9`.

#### Not changed

- The active boot allocator remains `PhysicalFrameAllocator`.
- Buddy zones and the zone planner remain portable components; they are not
  activated in the normal boot PMM.
- Detached page-table candidates remain detached during normal boot.
- The DMA APIs remain contracts without a hardware backend.
- No scheduler, process model, user mode, system calls, filesystem, networking,
  or general device-driver framework is added.

#### Validation status

GitHub Actions #81 passed on commit `522f022` in 3m 52s and produced the
`zyros-0.0.62-iso` and `zyros-boot-diagnostics` artifacts (maintainer-provided
result). This satisfies the exact-commit CI gate for 0.0.62. The packaging
environment used to prepare the subsequent 0.0.63 candidate does not have the
Rust toolchain, so its local validation is limited to source, metadata, and
patch-integrity checks; 0.0.63 still requires its own exact-commit CI run.



### 0.0.63

#### Changed

- Add `MemoryZonePlanSummary`, an allocation-free aggregate view of planned
  Buddy zones, including zone count, total frames, largest zone, maximum order,
  and frame size.
- Add `MemoryMapZonePlanner::summarize`, which uses the same memory-map,
  reservation, alignment, and address-range validation as materialized planning
  without requiring an output descriptor array.
- Extend the host integration test to compare the summary with materialized
  plans and the reservation-aware physical-frame allocator.
- Run the summary in the normal boot path using the active PMM's normalized map
  and the same reservation registry. The kernel checks exact frame-count and
  frame-size parity and emits a `[BUDDY-PLAN]` diagnostic.

#### Not changed

- The active boot allocator remains `PhysicalFrameAllocator`.
- No `BuddyAllocator` or `BuddyZoneManager` is constructed over PMM-owned ranges.
- No physical-memory ownership transfer, rollback transaction, or allocator
  replacement is implemented.
- DMA, page-table activation, SMP, scheduling, drivers, and system services are
  unchanged.

#### Validation status

GitHub Actions #83 passed on commit `6455fb6674fddcb361467d64031061e7f62f5f0b`
(maintainer-provided result). The workflow completed successfully and produced
the `zyros-0.0.63-iso` artifact (1.41 MB) and `zyros-boot-diagnostics` artifact
(22.9 KB). This acceptance applies to the 0.0.63 planning-audit milestone only;
it does not imply that Buddy replaces the active PMM or that ownership handoff
has been implemented.



### 0.0.64

#### Changed

- Add `PhysicalFrameAccounting`, a read-only snapshot of the physical-frame
  allocator's total, issued, allocated, reusable, and never-issued frame counts.
- Check the invariant `issued_frames == allocated_frames + reusable_frames`.
- Detect an issued-frame count beyond the allocator inventory and reuse-workspace
  count inconsistencies.
- Add host tests covering initial, live-token, returned-token, and reused-token
  states.
- Extend the PMM/planner integration test to verify accounting consistency
  and token quiescence before the synthetic memory range is assigned to Buddy.
- Add QEMU boot checks for a quiescent state after token return and a
  non-quiescent state while tokens are live.

#### Not changed

- `PhysicalFrameAllocator` remains the active boot PMM.
- No Buddy allocator is constructed over PMM-owned physical ranges during boot.
- No physical-memory ownership transfer, rollback transaction, or allocator
  replacement is implemented.
- A quiescent PMM-token snapshot does not prove that page-table mappings,
  direct-map aliases, shared references, DMA operations, or device accesses
  have ended. Those require separate platform-level audits.
- DMA hardware, page-table activation, SMP, scheduling, drivers, and system
  services are unchanged.

#### Validation status

The maintainer reports that GitHub Actions #84 passed on commit `b856677`
in 3m 38s and produced `zyros-0.0.64-iso` (1.42 MB) and
`zyros-boot-diagnostics` (23.2 KB). This acceptance applies to the 0.0.64
accounting-audit milestone; it does not claim that Buddy is active in normal boot
or that a production ownership handoff has been completed.



### 0.0.65

#### Changed

- Add `PhysicalFrameHandoffError` and `PhysicalFrameHandoffFailure`.
- Add unsafe `PhysicalFrameAllocator::into_handoff_domain`, which checks the
  PMM accounting snapshot before consuming the allocator.
- Refuse handoff when counters/workspace accounting are inconsistent or any
  PMM-issued `PhysicalFrame` token remains outstanding.
- Preserve the original allocator in the failure value so callers can recover,
  return outstanding tokens, and retry.
- Add `PhysicalMemoryHandoffDomain` to retain the original one-shot domain
  claim, normalized memory map, reservation source, frame size, and accounting.
- Add zone replanning from the exact transferred memory-map and reservation
  sources, plus a parts-returning path for controlled PMM reconstruction.
- Extend host integration tests to exercise PMM-to-domain handoff, exact zone
  plan parity, sequential Buddy allocation/release, and explicit teardown order.

#### Not changed

- The normal boot path continues to use `PhysicalFrameAllocator`.
- No Buddy allocator is activated during normal boot.
- This is not yet a lifetime-bound or single-use Buddy-zone ownership transfer.
- The unsafe caller must independently prove that page-table mappings,
  direct-map aliases, shared-frame references, DMA operations, and device
  accesses have ended and remain quiescent through the handoff.
- Buddy zone plans remain descriptive/copyable; duplicate plan use and metadata
  backing remain caller obligations under the existing unsafe constructor.
- DMA hardware, active page-table switching, SMP, scheduling, drivers, and
  system services are unchanged.

#### Validation status

GitHub Actions #85 passed on commit `6b51683` (full commit:
`6b516839c31be17523f3348333f5226981f71799`) and produced the 0.0.65 ISO
(1.42 MB) and boot diagnostics (23.2 KB), according to the maintainer-provided
run result. This accepted milestone does not imply normal-boot Buddy activation
or eliminate the documented unsafe caller obligations.



### 0.0.66

#### Changed

- Add `MemoryMapZonePlanner::validate_plans` to replay the planner and validate
  a caller-supplied plan slice against the exact ordered output derived from
  the memory map, reservation source, frame size, maximum order, and classes.
- Add distinct errors for descriptor mismatch, plan-count mismatch, and PMM
  accounting frame-count mismatch.
- Add `PhysicalMemoryHandoffDomain::validate_zone_plans`, which validates the
  exact source-derived plan set and requires its frame inventory to match the
  PMM accounting snapshot.
- Extend host integration tests with successful exact validation, wrong-class
  rejection, and truncated-plan rejection before Buddy construction.
- Update package versions and project status documents to 0.0.66; record 0.0.65
  as accepted based on maintainer-provided GitHub Actions #85 result.

#### Not changed

- Validation is allocation-free and read-only. It does not claim or transfer
  individual zone ownership.
- `MemoryZonePlan` remains copyable; duplicate plan construction is not
  prevented by this validator.
- The caller remains responsible for external mapping, alias, shared-frame,
  DMA, and device quiescence required by the unsafe ownership contract.
- The normal boot path continues to use `PhysicalFrameAllocator`; Buddy is not
  activated during normal boot.
- No IOMMU, hardware DMA backend, SMP, scheduler, or process model is added.

#### Validation status

The maintainer reports that GitHub Actions #86 passed on commit
`5e86916bca5093552b98f47d1cfa63947e17ad63` in 2m 47s and produced the
0.0.66 ISO (1.42 MB; SHA-256
`a3f20ce9d3ab07baa87809b41ef2a163edc50d92e426a3d6a84adb6690c46bd5`) and boot
diagnostics (23.2 KB; SHA-256
`b42e01d14fc01be677ff6fe6ab3a70c2599449c726a72adb89d6131d9c833a76`).
This milestone is accepted based on that maintainer-provided exact-commit CI
result. The normal boot path remains PMM-backed.



### 0.0.67

#### Changed

- Add a per-domain active claim-set gate to `PhysicalMemoryHandoffDomain`.
- Add caller-owned `AtomicUsize` claim words with capacity and zero-state checks.
- Add move-only `BuddyZonePlanClaim` tokens and reject duplicate plan indices.
- Add `ClaimedBuddyAllocator` with domain-bound allocation and release methods,
  forwarding physical DMA-placement constraints and exposing explicit
  read-only inspection without exposing the underlying allocator.
- Add `ClaimedBuddyAllocation` tokens that keep the domain borrow alive even if
  the allocator wrapper is dropped before the allocation token.
- Commit the one-shot physical-domain owner after successful Buddy construction.
- Release a plan bit when Buddy construction fails, allowing retry.
- Change `PhysicalMemoryHandoffDomain::into_domain_parts` to refuse rollback while
  a claim set is active or after Buddy ownership has been committed.
- Add host integration tests for duplicate claims, distinct plan claims,
  out-of-range indices, workspace sizing/initialization, failed-construction
  retry, cross-zone free rejection, allocation-token lifetime, and rollback
  refusal after a successful Buddy construction.
- Update package versions and project status documents to 0.0.67; record 0.0.66
  as accepted based on the maintainer-reported GitHub Actions #86 result.

#### Safety boundary

- The API is not wired into normal kernel boot and does not yet compose claimed
  allocators into a multi-zone manager.
- The unsafe PMM-to-domain handoff still requires proof that external CPU and
  device references, mappings, aliases, shared references, and DMA activity are
  quiescent.
- A successful Buddy construction permanently commits the one-shot domain
  owner. Dropping the claimed allocator does not release the physical range;
  this intentionally fails closed and can leak capacity after accidental drop.
- The atomic claim workspace must remain valid and unmodified outside the claim
  API for the claim-set lifetime. Independently created overlapping domain
  owners remain an unsafe caller violation.

#### Validation status

Development candidate. Static metadata, TOML, whitespace, patch, and archive
checks are performed during packaging. Rust/Cargo compilation, host tests,
freestanding checks, ELF inspection, and QEMU boot tests must pass on the exact
pushed commit in GitHub Actions before this candidate is accepted.


Acceptance record:
- GitHub Actions #87 passed on commit `519fbf4`.
- The workflow produced `zyros-0.0.67-iso` (1.42 MB) and
  `zyros-boot-diagnostics` (23.2 KB), per maintainer-provided result.



### 0.0.68

#### Summary

Add a portable multi-zone manager for `ClaimedBuddyAllocator` values. The
manager composes only zones that share one validated domain claim set, use the
same frame size, and cover disjoint physical ranges. It searches all eligible
zones before allocating, uses global best fit, forwards DMA physical-placement
constraints, and routes move-only allocation tokens back to their originating
zone.

#### Implementation

- Add a read-only per-zone best-candidate summary to `BuddyAllocator` for
  multi-zone selection without mutating allocator state.
- Add `ClaimedBuddyZoneManager` with same-claim-set, frame-size, overflow, and
  overlap validation.
- Add global best-fit allocation, optional class filtering, and constrained
  allocation across claimed zones.
- Add `ClaimedBuddyZoneAllocation` and a failure type that preserves the token
  when a release is foreign or rejected.
- Add per-zone and aggregate accounting accessors.
- Add host integration coverage for manager composition, best-fit selection,
  class filtering, foreign-token rejection, and release through the origin.
- Update package versions and status documents to 0.0.68; record 0.0.67 as
  accepted based on the maintainer-reported GitHub Actions #87 result.

#### Safety and scope boundaries

- This is a development candidate, not a stable OS release.
- The manager is not wired into the normal boot path.
- All zones must be created through the source-validated domain claim API.
- The unsafe PMM-to-domain handoff still requires external CPU mappings,
  aliases, shared references, DMA operations, and device accesses to be
  quiescent.
- Physical DMA constraints do not provide cache coherency, bus-address
  translation, IOMMU mappings, pinning, or device ownership.
- A committed Buddy domain claim remains fail-closed if wrappers are dropped.

#### Validation status

Packaging checks and static source checks are performed in the packaging
environment. Rust/Cargo compilation, host tests, freestanding checks, ELF
inspection, and QEMU boot tests must pass on the exact pushed commit before
this candidate can be accepted.



### 0.0.69

#### Summary

Add read-only invariant audits for one Buddy allocator and for the
`ClaimedBuddyZoneManager`, then exercise the audits across split, allocation,
release, and coalescing transitions.

#### Implementation

- Add `BuddyAccounting` and `BuddyAuditError`.
- Add `BuddyAllocator::audit` to validate allocator geometry, bitmap padding,
  allocated-frame counters, free-block order/alignment/range, pairwise free
  block disjointness, free-block/bitmap separation, complete free-frame
  coverage, and reserved metadata capacity for outstanding allocation tokens.
- Expose the per-zone audit through `ClaimedBuddyAllocator`.
- Add `ClaimedBuddyZoneAccounting` and `ClaimedBuddyZoneAuditError`.
- Make `ClaimedBuddyZoneManager::new` reject a zone whose initial audit fails.
- Add `ClaimedBuddyZoneManager::audit` to revalidate source-derived plan
  geometry, common claim-set identity, frame-size agreement, disjoint physical
  ranges, per-zone invariants, and overflow-checked aggregate counters.
- Add host tests for allocator split/merge accounting, fully allocated-zone
  metadata reserve, bitmap padding rejection, overlapping free-block rejection,
  and a complete 16-frame two-zone allocation
  and reverse-order release cycle with an audit after every operation.
- Add a QEMU-executed boot contract test for PMM handoff, two source-derived
  zone claims, manager construction, allocation, audit, and release using
  synthetic physical ranges that are never mapped or dereferenced.

#### Safety and scope boundaries

- Accepted development milestone; this is not a stable OS release.
- Audits are read-only diagnostics and require exclusive access to the manager;
  they are not locks and do not make concurrent access safe.
- The QEMU contract test uses synthetic ranges only and never dereferences them.
- The normal boot allocator remains `PhysicalFrameAllocator`; production Buddy
  allocation is not activated by this candidate.
- The unsafe PMM-to-domain handoff still requires external mappings, aliases,
  shared references, DMA operations, and device accesses to be quiescent.
- DMA placement constraints do not implement cache coherency, bus translation,
  IOMMU mappings, or device ownership.

#### Kernel facade integration fix

- Re-export `ClaimedBuddyZoneManager` from the kernel-facing `memory` module.
  The portable `zyros-memory-core` crate already exports this type; exposing it
  through `src/memory/mod.rs` allows boot contract tests and kernel modules to
  import it through the same facade as the other memory primitives.
- This is an API visibility fix only. It does not change Buddy allocation,
  zone ownership, accounting, or runtime boot behavior.

#### Validation status

GitHub Actions #90 passed on exact commit `57e06e0`. The workflow produced the
0.0.69 ISO (1.42 MB) and boot diagnostics (23.3 KB), per the maintainer-provided
result. This is an accepted development milestone, not a stable OS release.



### 0.0.70

#### Summary

Add a typed order-zero frame allocation and release interface over the existing
`ClaimedBuddyZoneManager`, then expose it through the portable memory-core crate
and kernel-facing memory facade. This provides a frame-shaped API for future
kernel consumers without switching the normal boot allocator from PMM.

#### Implementation

- Add `ClaimedBuddyZoneManager::allocate_frame`, implemented through the
  existing global best-fit order-zero allocation path and optional zone-class
  filter.
- Add the move-only `ClaimedBuddyPhysicalFrame` token, retaining the underlying
  domain-bound allocation and exposing start address, frame size, frame count,
  and order.
- Add `ClaimedBuddyZoneManager::free_frame` and
  `ClaimedBuddyPhysicalFrameFreeError`; failed or foreign releases preserve the
  original token for retry through the correct manager.
- Export the token and error through `zyros-memory-core` and `src/memory/mod.rs`.
- Extend host integration coverage for class filtering, order-zero extent,
  accounting changes, foreign-manager rejection, and token recovery.
- Update the QEMU boot contract to exercise the frame-granular API against
  synthetic physical ranges only.

#### Safety and scope boundaries

- This is a development candidate, not a stable OS release.
- The manager remains detached from normal boot allocations; the active boot
  allocator is still `PhysicalFrameAllocator`.
- The token reports physical metadata only. It does not map, clear, zero, pin,
  or dereference physical memory.
- TLB maintenance, page-table lifetime, DMA coherency, bus translation, IOMMU
  mappings, and external device quiescence remain separate responsibilities.
- The unsafe PMM-to-domain handoff still requires the caller to prove that all
  external CPU and device references have been retired.
- Host and QEMU tests use synthetic addresses and never map or dereference them.

#### Validation status

Packaging and static checks are performed in the packaging workspace. Rust/Cargo
host tests, the freestanding check, kernel Build, ELF inspection, and QEMU
boot-test variants must pass on the exact pushed commit before this candidate
can be accepted.



### 0.0.71

#### Summary

Introduce a static, frame-granular contract implemented by both the current
physical memory manager (PMM) and the detached claimed multi-zone Buddy manager.
The contract retains each backend's concrete token and error types instead of
erasing their ownership and lifetime semantics.

#### API additions

- `PhysicalFrameToken`: shared read-only access to a frame's physical start
  address.
- `PhysicalFrameReleaseFailure`: a common recovery contract that returns the
  original token after a failed release.
- `PhysicalFrameBackend`: associated token/error types plus frame-size,
  allocate, release, and audit operations.
- `PhysicalFrameBackendAccounting`: normalized frame size, total inventory,
  allocated frames, and immediately available frames.
- `PhysicalFrameBackendAuditError`: normalized PMM and Buddy audit failures.

#### Implementations

- `PhysicalFrameAllocator` implements the backend contract using its existing
  `PhysicalFrame` token and PMM accounting snapshot. PMM available inventory
  includes never-issued and reusable frames.
- `ClaimedBuddyZoneManager` implements the same contract using its existing
  `ClaimedBuddyPhysicalFrame` token. Buddy available inventory is its audited
  free-frame count.
- Both implementations validate that normalized allocated plus available
  frames equal the total inventory.

#### Tests

- A generic host integration helper exercises audit, one-frame allocation,
  token geometry, release, and restored accounting for both implementations.
- The QEMU boot contract runs the same helper against PMM and Buddy using
  synthetic physical addresses only. No synthetic address is mapped or
  dereferenced.

#### Safety boundary

This is an abstraction and parity milestone, not a production allocator switch.
PMM remains the normal boot allocator and Buddy remains detached. The trait
requires exclusive mutable access and is not a lock or synchronization
mechanism. It does not map, zero, pin, or dereference frames; maintain TLBs;
establish DMA coherency or IOMMU mappings; or prove external CPU/device
quiescence. The shared allocation method is unconstrained; zone-class and
DMA-placement requests remain backend-specific. A successful accounting audit
is not proof that external references have been retired. Exact-commit
Rust/Cargo, freestanding, kernel Build, ELF, and
QEMU checks remain pending until CI runs on the pushed commit.



### 0.0.72

#### ZyrOS 0.0.72 — Generic kernel frame provider (accepted)

#### Summary

Start the first kernel-side integration stage for the shared physical-frame
backend contract. This candidate introduces a small provider adapter and
generalizes bounded HHDM frame access to backend-specific ownership tokens.

#### API and implementation changes

- Add `KernelFrameProvider<B: PhysicalFrameBackend>` for backend audit, frame
  allocation, release, and explicit zero-fill through the active HHDM.
- Keep concrete associated token and error types; no raw-address ownership
  erasure is introduced.
- Reject zero and misaligned allocated frame addresses while returning the
  original token to the caller for recovery.
- Validate normalized backend accounting against the backend frame size.
- Generalize `DirectMapView::view_frame` and `FrameWindow` over
  `PhysicalFrameToken`; the mutable borrow prevents token release while the
  exclusive frame window is alive.
- Add a QEMU boot contract using the real PMM and active Limine HHDM. It
  allocates one frame, zeroes it through the provider, checks the first and
  last bytes, releases it, and verifies that accounting is restored.
- Fix the missing `PhysicalFrameToken` import in
  `src/boot/contract_tests.rs` reported by CI #93.

#### Validation status

GitHub Actions #97 passed on commit `a5d55b8a36f6cb797b2153bf21a3d5b4e3d32284`
and produced the 0.0.73 ISO (1.43 MB) and boot diagnostics (23.4 KB), per
maintainer-provided result. Run #96's stale-patch whitespace failure was
resolved by the documentation consolidation and stale-artifact removal.

#### Safety boundary

PMM remains the normal boot allocator. Buddy is not activated for normal boot,
and no claim is made that its physical ranges are covered by the active HHDM.
`DetachedPageTable` accepts generic `PhysicalFrameToken` workspace tokens, and
0.0.74 introduces a generic `RegisteredAddressSpace<T>` teardown path. The
existing PMM-specific destruction API remains for compatibility. The generic
retirement API still relies on the caller's unsafe proof of exact backend
identity, detached-root status, physical-domain identity, and HHDM coverage.
The provider's zero-fill operation remains unsafe and requires exclusive CPU
access and no concurrent DMA/device reference. This candidate does not activate
CR3, implement TLB shootdown, or add SMP synchronization. Buddy is not yet used
by normal boot and has no proven active-HHDM admission.



### 0.0.73

#### ZyrOS 0.0.73 — Generic detached page-table backend (accepted)

#### Summary

This candidate begins the transition from PMM-specific detached page-table
workspaces to backend-token-generic page-table construction. The normal boot
path remains PMM-backed.

#### API and implementation changes

- Parameterize `DetachedPageTable` over `T: PhysicalFrameToken`, retaining
  `PhysicalFrame<'allocator>` as the default type for existing callers.
- Generalize the page-table constructor, `map_4k`, and `verify_mapping` over
  the concrete backend token.
- Add `validate_empty_workspace` for backend-neutral empty-root and workspace
  checks.
- Add unsafe `into_empty_frame_workspace`, which transfers the still-owned
  token slice back to the caller without freeing or changing token ownership.
- Keep `validate_reclaimable` and `into_reclaimable_frames` specialized for
  PMM until a backend-neutral retirement transaction is designed.
- Add `KernelFrameProvider::free_frame_workspace`; a rejected release returns
  the slot index and backend error containing the original move-only token.
- Add a generic compile-time page-table contract probe for any
  `PhysicalFrameBackend`.
- Extend the real PMM/HHDM QEMU smoke test to exercise workspace release.

#### Validation status

The source-level metadata, patch, and archive checks are expected to run
locally. Rust compilation, freestanding checks, ELF inspection, ISO generation,
and QEMU validation remain pending until the exact candidate is pushed.

#### Safety boundary

The generic builder trusts unsafe caller proof that all supplied tokens come
from the same backend instance and validated physical-memory domain, each
represents one 4 KiB frame, and the complete frame is covered by the active
HHDM. The builder does not prove Buddy HHDM coverage. The generic workspace
handoff does not release tokens; the caller must return each token to the exact
backend that issued it. `RegisteredAddressSpace` and PMM-specific reclamation
remain unchanged. Buddy is not activated for normal boot. No CR3 activation,
TLB shootdown, SMP synchronization, DMA coherency, or production process
isolation is introduced.



### 0.0.74 accepted — generic registered address-space backend

- Parameterize `RegisteredAddressSpace` over its page-table workspace token
  type, retaining `PhysicalFrame<'allocator>` as the default for existing PMM
  callers.
- Keep page-table leaf backing tokens independent from page-table workspace
  tokens by accepting any `PhysicalFrameToken` for map and verify operations.
- Add `begin_backend_destruction`, which checks registry counts, validates the
  empty detached workspace, audits the selected backend, checks frame-size and
  accounting consistency, and preflights bounded release capacity before
  retiring the registry record.
- Add `BackendReclaimedRegisteredAddressSpace`, which holds the exact backend
  borrow and workspace tokens until every release succeeds and the retired
  registry slot can be destroyed.
- On a rejected release, restore the returned token to its original workspace
  slot and preserve the retired record for a retry; do not double-free earlier
  successfully released slots.
- Exercise the generic teardown path with PMM in the existing QEMU destruction
  contract and add a compile-time probe over arbitrary `PhysicalFrameBackend`
  implementations.

Safety boundary: this is a candidate API, not evidence that Buddy is ready for
normal boot. The caller must prove the root was never loaded into CR3, the
workspace tokens came from the exact backend instance, and the active HHDM
covers the complete frames. Backend release-capacity checks are conservative
and do not replace token provenance or CPU/device quiescence proofs. PMM remains
the normal boot allocator; Buddy remains detached. No active CR3 switch, TLB
shootdown, SMP synchronization, user-mode isolation, or process execution is
introduced.

Validation boundary: GitHub Actions #98 passed on commit
`1488371e73c77129957492f41c683a981425448d` and produced the 0.0.74 ISO
(1.43 MB) and boot diagnostics (23.4 KB), per maintainer-provided result.


### 0.0.74 accepted — generic registered address-space teardown

GitHub Actions #98 passed on commit `1488371e73c77129957492f41c683a981425448d`
and produced the 0.0.74 ISO (1.43 MB) and boot diagnostics (23.4 KB), per
maintainer-provided result. The release generalizes registered address-space
workspace ownership and destruction over `PhysicalFrameBackend` tokens while
retaining PMM compatibility. Its retryable teardown preserves rejected tokens
and registry state until all page-table workspace frames have been returned.
PMM remains the normal-boot allocator; Buddy remains detached.

### 0.0.75 accepted — Buddy HHDM admission audit

GitHub Actions #99 passed on commit `4a85e00cbc3da1cb370b04f05017a53d221fd04e`
and produced the 0.0.75 ISO (1.43 MB) and boot diagnostics (23.6 KB), per
maintainer-provided result. The release recomputes the source-derived Buddy
inventory and verifies its active/detached HHDM coverage. It does not construct
the global Buddy manager or activate Buddy in normal boot.

### 0.0.76 accepted — Buddy-backed detached page-table experiment

The accepted milestone exercises a real claimed Buddy manager over a dedicated,
16-frame subrange of the kernel's own reserved BSS test pool. It verifies the
kernel-image alias is supervisor RW/NX and the active Limine HHDM alias
preserves physical identity and is writable/supervisor-only. The active HHDM
may remain executable under the bootloader contract, so its executable-page
count is reported rather than incorrectly rejected. The detached candidate
continues to enforce RW/NX for its HHDM mappings. The experiment allocates and
zeroes table/backing frames through `KernelFrameProvider`, constructs a
detached generic page table, installs and verifies a 4 KiB RW/NX mapping,
unmaps it, and returns all tokens to Buddy. The final audit requires all 16
frames to be free again.

GitHub Actions #103 passed on commit
`7078cbbe2a984a05312c9dcbb93e06c95415e037` and produced the 0.0.76 ISO
(1.44 MB) and boot diagnostics (24.1 KB), per maintainer-provided result.
The experiment does not use the global PMM inventory, activate the detached
root, load CR3, or replace PMM in normal boot.

### 0.0.77 accepted — Buddy metadata workspace preflight

The source-derived planner reports the full-capacity metadata budget across
all Buddy zones: per-zone allocation bitmap words, free-block slots, single-use
claim words, plan descriptors, and a checked aggregate raw-byte count. The
kernel emits the budget and QEMU requires the diagnostic marker. A host test
verifies that each zone's bitmap is rounded independently.

GitHub Actions #105 passed on commit
`d393b41e71869a6448c478266c69fd38b6b628b1` and produced the 0.0.77 ISO
(1.44 MB) and boot diagnostics (24.4 KB), per maintainer-provided result.
This remains a sizing preflight; it does not instantiate the global Buddy
manager or transfer global PMM ownership.

### 0.0.78 CI-validated candidate — reversible PMM-to-Buddy handoff rehearsal

The kernel now exercises the real PMM handoff-domain API while the allocator is
quiescent and before any frame token is issued. It regenerates and validates
the source-derived zone plans, checks that duplicate plan claims are rejected,
replays every single-use claim, releases all uncommitted claim bits, and
restores the PMM using the same memory-map and reservation sources. The QEMU
diagnostics report the zone count, frame count, claim-word count, duplicate
rejection, and successful PMM restoration.

This is a reversible rehearsal only. It does not construct global Buddy
allocators, commit physical ranges to Buddy ownership, allocate metadata, or
activate CR3. Maintainer-reported exact-commit GitHub Actions #107 passed on commit
`5225d4a32b457ca4b16ae5efc66355d70cf1ac8e`; the milestone remains an
experimental candidate, not a stable OS release.


### 0.0.79 accepted — all-zone Buddy construction and audit rehearsal

The accepted 0.0.79 source commit `4f8660288f0e030533ea1b0784a9bd385bca9b9f`
passed maintainer-reported GitHub Actions #113 and produced the 0.0.79 ISO and
boot diagnostics. The normal boot path constructs and audits every
source-derived Buddy zone using bounded KernelImage BSS workspaces, drops each
prepared allocator without committing ownership, verifies exact aggregate
workspace and frame accounting, and restores PMM.

The same CI run exercised the dedicated Buddy-backed page-table experiment:
four table frames were allocated and then released, restoring all sixteen
frames in its reserved test zone. Normal Boot, IST1 Stack, Exception Handling
and CR3 Rollback QEMU scenarios passed. The run does not activate Buddy for
normal RAM; PMM remains the normal-boot allocator.

### 0.0.80 accepted — atomic multi-zone Buddy manager contract

The accepted 0.0.80 source commit
`f39187f6e2de6143121f605f9431e2a164431b6c` passed maintainer-reported GitHub
Actions #114 and produced the 0.0.80 ISO and boot diagnostics.

The release adds a two-phase `PreparedClaimedBuddyZoneManager` API to the
platform-neutral memory core. Preparation validates complete source-plan
coverage, claim-set identity, frame-size consistency, source-derived zone
geometry, each zone's Buddy metadata, pairwise physical-range disjointness and
aggregate frame totals. It verifies committed-output capacity before consuming
any prepared zone.

Commit moves all prepared allocators into caller-owned `MaybeUninit` output
slots without publishing domain ownership during the per-zone conversions.
Only after every output slot is initialized does the batch publish the
physical-domain transferred flag once and construct the committed
`ClaimedBuddyZoneManager` without repeating fallible validation. The existing
single-zone commit API remains compatible.

Host tests cover successful two-zone commit, global allocation and release,
aggregate accounting, and rejection of an incomplete prepared set while
preserving PMM rollback. All configured CI and QEMU variants passed. The normal
boot path still performs the reversible all-zone construction rehearsal and
restores PMM; it does not yet activate the complete global Buddy manager.


### 0.0.81 Phase B accepted; Phase C0 candidate

GitHub Actions #122 passed on commit
`d3802279f8286e72ac875e9a62cb53ab219656d9`. The diagnostics show that all 55
source-derived Buddy zones were simultaneously prepared and accepted by the
complete-set manager preflight. The run reports 64,804 4 KiB frames, 1,048
bitmap words, 64,804 free-block slots, and 8,800 required bytes in each of the
prepared and committed descriptor arenas. All four configured QEMU profiles
passed their expected terminal-state checks. The prepared batch was dropped,
all claim bits were cleared, and PMM was restored (`committed=0 restored=1`).

Phase C0 adds a final PMM token-quiescence checkpoint after all PMM-backed
consumers have completed. It checks accounting consistency, zero outstanding
PMM tokens, cleared Buddy claim bits, and disabled interrupts. This is not an
ownership commit and does not prove external mapping/alias or device quiescence.
The active Limine HHDM still reports 16 writable+executable pages in the
reserved Buddy page-table test pool; that access path needs hardening before
production use. Production CR3 activation remains NO-GO.

The later ownership-commit phase remains a separate proposal: complete the
external quiescence proof, revalidate the exact map/reservations/HHDM, prepare
the full batch, and publish the domain transfer once. Before commit, failures
must restore PMM; after commit, PMM rollback is forbidden. SMP, DMA, scheduler,
and production CR3 activation remain out of scope.

### 0.0.81 Phase C0 candidate — final PMM quiescence checkpoint

The Phase C0 candidate adds a final accounting checkpoint after the detached
Buddy page-table experiment and after every PMM-backed boot consumer. It checks
that PMM accounting is consistent, no PMM-issued frame token remains
outstanding, the Buddy zone-claim bitset is clear, and maskable interrupts
remain disabled. The QEMU test script requires the new serial and debugcon
markers in every configured boot profile.

This is deliberately a token-quiescence checkpoint, not an ownership handoff
authorization. The earlier PMM audit in the boot sequence occurs before later
PMM allocations, so it cannot serve as the final gate. Even the late audit
cannot prove external mapping/alias, DMA/device, pin, or CPU-client quiescence.
Those obligations remain separate and must be established before the unsafe
handoff call. The 16-page reserved Buddy experiment also reports an active
Limine HHDM alias that is writable and executable; candidate HHDM mappings are
RW/NX, but the active alias remains a hardening item.

This Phase C0 candidate has not yet passed exact-commit CI or QEMU. It does not
call `into_handoff_domain`, does not commit Buddy ownership, and leaves PMM as
the normal-boot allocator.

## Contribution guidelines

ZyrOS is an experimental operating-system research project. Contributions should be small, reviewable, and explicit about what is implemented versus what remains a proposal.

#### Before starting

1. Read the [README](../README.md), [Architecture reference](#architecture-reference), and [Roadmap](#roadmap).
2. Search existing [issues](https://github.com/alimousavifard/ZyrOS/issues) before opening a new one.
3. For a substantial change, open an issue first to agree on scope and safety constraints.
4. Do not claim a roadmap milestone is complete until its required CI and QEMU checks pass on the pushed commit.

#### Development workflow

1. Fork the repository and create a focused branch.
2. Keep changes scoped to one bug, test, or design improvement.
3. Run the relevant checks locally where the required Linux/WSL and QEMU tools are available:
   ```bash
   bash scripts/build.sh
   bash scripts/make-iso.sh
   bash scripts/test-qemu.sh
   ```
4. Explain which commands were run and include their results in the pull request.
5. Open a pull request against `main`, describing the motivation, design, tests, and any known limitations.

If a local environment cannot run QEMU, state that clearly. Do not report an unrun test as passing; let GitHub Actions provide the pushed-commit result.

#### Kernel safety and architecture boundaries

- Preserve the freestanding Rust `no_std` kernel boundary.
- Keep boot-protocol-specific parsing inside the boot adapter rather than leaking it into platform-neutral core modules.
- Treat physical frames and page-table workspaces as explicitly owned resources.
- Do not activate detached page-table roots, write CR3, change paging controls, or invalidate TLBs without a separately reviewed design and tests.
- Do not describe address-space bookkeeping or detached mappings as process isolation.
- Keep any future AI coordination service outside the kernel and optional for boot.
- Prefer bounded, testable interfaces and failure-safe preflight checks.

#### Security and disclosure

- Never commit credentials, private keys, access tokens, personal data, or production secrets.
- Do not include exploit payloads or sensitive operational details in public issues. For a suspected security vulnerability, avoid publishing weaponizable details in an issue; contact the maintainers privately through the repository's available contact channel.

#### Pull request checklist

- [ ] The change has a focused scope and clear rationale.
- [ ] Documentation describes actual behavior, not intended future behavior.
- [ ] Relevant build and QEMU checks were run, or unavailable checks are explicitly identified.
- [ ] No secrets or unrelated generated artifacts are included.
- [ ] Roadmap checkboxes are changed only when their stated evidence requirements are met.


#### Platform-neutral memory core

The `crates/zyros-memory-core` package is a standalone `no_std` crate. Keep it
free of bootloader, architecture, direct-map, page-table, and operating-system
ABI dependencies. When adding a generic memory primitive, prefer caller-owned
storage and explicit ownership contracts; do not introduce heap allocation or
platform I/O into this crate.

Run its host-side tests with:

```bash
cargo test -p zyros-memory-core --target x86_64-unknown-linux-gnu
```

Architecture-specific page-table, TLB, boot-protocol, and verified-reclaim
logic remains in the kernel crate until it has a deliberate portable contract.



## Limine dependency

ZyrOS uses Limine as a temporary bootloader. Limine is not part of the ZyrOS
kernel and can be replaced later without changing the kernel's core design.

The repository intentionally does not commit Limine's binary files.
`scripts/fetch-limine.sh` downloads the official Limine binary release, verifies
its SHA-256 checksum, builds the host-side `limine` utility, and places the
required files in this directory.

Pinned release: `v12.11.3`

Official release:
https://github.com/Limine-Bootloader/Limine/releases/tag/v12.11.3

To provision manually:

```bash
./scripts/fetch-limine.sh
```

Do not download boot files from unofficial mirrors.


### 0.0.81 Phase C0.1 diagnostic candidate — PMM gate inputs

The failed #123 normal QEMU boot reached the final PMM quiescence gate after
the Rust build, ELF inspection and ISO creation had succeeded. Source review
identified a lifecycle conflict: the gate is evaluated while the detached
critical candidate page table is still live. Its 512-frame workspace was
allocated from PMM and is retained for the later test-only CR3 rollback path.
Earlier smoke-test `reused_frames` and native detached paging fixtures also
need explicit release after their final use.

This C0.1 candidate adds a `[PMM-LATE-CHECK]` serial record containing every
gate input, the PMM issued/reusable counts, candidate table capacity/use, and
a six-bit failure mask. Bit 0 is accounting consistency, bit 1 token
quiescence, bit 2 nonzero allocated tokens, bit 3 total-frame mismatch, bit 4
uncleared Buddy claims, and bit 5 interrupts enabled. The gate remains
fail-closed and no condition is weakened. This is diagnostic instrumentation,
not a resource-lifecycle fix and not an ownership commit.


### 0.0.81 Phase C0.2 candidate — reclaim PMM test fixtures before the final gate

The failed normal QEMU run `47672836317` on source commit `5d55e55` reported
`consistent=1`, `quiescent=0`, `allocated=533`, `total=64804`, and
`failed_mask=6`. The source inventory now accounts for all 533 tokens:

- 512 frames in the detached critical candidate page-table workspace
  (`CRITICAL_TABLE_FRAME_CAPACITY=512`; the QEMU candidate used 10).
- 12 frames in the native detached page-table test workspace.
- 6 native mapping backing frames used by the detached and registered
  address-space tests.
- 3 reused frames retained by the earlier frame allocator smoke test.

The latter three groups total 21. Phase C0.2 returns the three reused tokens
after their final HHDM inspection, reclaims the empty native page-table
workspace through `into_reclaimable_frames`, and returns the six native backing
tokens only after both registered address spaces and their mappings have been
destroyed.

For normal, IST1 and exception QEMU profiles, the candidate root has never been
loaded into CR3. The code rechecks the active root, drops the detached builder,
zeroes every frame in its 512-slot workspace, and returns all 512 tokens to
PMM. Only then does it evaluate the unchanged fail-closed quiescence gate.
The gate still requires consistent accounting, zero allocated tokens, exact
frame inventory, clear Buddy claims and disabled interrupts.

The CR3 rollback-only profile is intentionally different: it must retain and
load the candidate root before provoking the controlled #UD. It therefore
checks that exactly the candidate workspace remains allocated and emits an
explicit `quiescence=deferred` marker instead of claiming PMM is quiescent.
The QEMU script enforces this test-only exception separately. This does not
authorize PMM-to-Buddy ownership transfer.

This is a source candidate, not yet a CI-validated result. Rust compilation,
ELF inspection, ISO creation and all QEMU profiles must pass on the exact
pushed commit before this milestone is accepted.


### 0.0.81 Phase C0.3 candidate — size PMM reuse workspaces for bounded reclamation

The first Phase C0.2 QEMU attempt on commit `47212d2` passed compilation,
Memory Core, freestanding, platform, ELF and ISO stages. Normal boot then
failed while returning the detached critical page-table workspace:
`FreeStorageFull` (`frame reuse workspace is full`).

The failure exposed a capacity mismatch, not a page-table ownership defect.
Both `free_storage` and `restored_free_storage` were fixed at 64 entries, but
the normal boot path can return 512 critical candidate page-table tokens after
the 21 earlier native paging test-fixture tokens have already been returned.
The reuse workspace therefore needs capacity for at least 533 simultaneous
free tokens.

Phase C0.3 sets both caller-owned metadata arrays to 640 `u64` entries. This
covers the known maximum 512 + 21 release batch with 107 entries of bounded
headroom. The rollback workspace is sized equally because it is the separate
metadata store used to reconstruct PMM after a failed pre-commit rehearsal.
Both ranges remain explicitly reserved and audited as bootstrap-stack
allocator metadata; the stack is 64 KiB and the two arrays occupy 10 KiB
combined. The runtime reports the capacity from `free_storage.len()`, so
diagnostics and reservation lengths continue to follow the actual array size.

No allocator semantics, free-list checks, frame ownership rules, or
quiescence conditions are weakened. This is an unvalidated source candidate
until exact-commit CI and all configured QEMU profiles pass.


### 0.0.80 Phase C1.0 accepted — final PMM-to-Buddy ownership commit

Accepted baseline CI #127 (`2ab034e`) passed the four QEMU profiles. Normal,
IST and Exception profiles consumed PMM into a `PhysicalMemoryHandoffDomain`,
revalidated the exact source-derived zone plans, acquired exclusive claims,
and prepared all 57 zones in disjoint KernelImage metadata slices.

`PreparedClaimedBuddyZoneManager::commit()` moved all prepared allocators into
the committed output prefix and published the domain transferred bit exactly
once after the full prefix was initialized. PMM restoration is forbidden after
that boundary. The committed manager audit proved all 64,790 frames free, and
a real order-zero frame was allocated and returned through the same manager.
The manager, claim set, handoff domain and metadata borrows remain alive on the
non-returning bootstrap stack; no synchronized system-wide allocator API is
published yet.

The CR3 rollback-only profile intentionally does not commit Buddy because it
retains the PMM-owned candidate page-table workspace for its controlled CR3
transition. Pre-commit errors remain fail-stop rather than reconstructing a
fallback PMM. Post-commit failures are fail-stop under Buddy ownership and must
never attempt PMM rollback.


### 0.0.80 Phase C1.0 accepted — global Buddy ownership at boot (CI #127)

Commit `2ab034e52a7f5da63d404ed627e0576ae44734a5` passed GitHub Actions #127.
Normal, IST and Exception QEMU profiles committed 57 zones containing 64,790
4 KiB frames to the claimed multi-zone Buddy manager. Post-commit accounting
reported the complete inventory free, and an order-zero frame was allocated
and returned through that same manager. The dedicated CR3 rollback profile
remained PMM-owned and did not perform the ownership commit.

This establishes late-boot Buddy ownership and a bounded single-frame runtime
exercise. It does not establish an SMP-safe global allocator service, production
CR3 activation, user-mode address-space isolation, or full HHDM W^X compliance.

### 0.0.80 Phase C1.1 candidate — Buddy runtime hardening and inventory parity

The C1.1 candidate adds four simultaneous multi-order allocations (orders
0, 1, 2 and 3; 15 frames total). It checks each returned order, frame count,
physical alignment, pairwise non-overlap, aggregate live allocation accounting,
reverse-order release, final zero allocated frames, and restoration of the
original largest free order after coalescing. The QEMU gate requires these
runtime markers on Normal, IST and Exception profiles.

The candidate also emits every source-derived `MemoryZonePlan` in every boot
profile, and every committed zone's post-stress base, free count, allocated
count and class. QEMU validates that the plan count and frame sum equal the
Buddy batch preflight, and that the committed-zone free sum equals the committed
manager total. This makes profile-specific differences reproducible from exact
zone geometry rather than aggregate counts alone.

CI #127 showed 57 zones / 64,790 frames in Normal, IST and Exception, versus
56 zones / 64,805 frames in the CR3 rollback profile. Kernel image load pages
also differed by 16 pages (583 versus 567). The net 15-frame inventory change
is plausibly related to image reservation and zone alignment, but is not
considered explained until the per-zone ranges and reservations are compared.
The new inventory output is intended to establish that exact cause.

The active Limine HHDM alias for the dedicated 16-page Buddy test zone is
reported as writable, supervisor-only and executable on the current boot root.
C1.1 counts the actual writable-and-executable intersection and labels its
provenance as a Limine-inherited reserved-test-zone mapping. This is an explicit
known W+X condition, not a W^X pass. The detached candidate HHDM for allocatable
ranges is separately audited RW/NX. C1.1 does not mutate the active bootloader
root or claim production W^X compliance. A later activation phase must create
and validate a complete replacement root, switch safely, invalidate aliases,
and prove that no executable writable direct-map alias remains.

This is a source candidate, not a CI-validated result. Exact-commit Rust build,
ELF checks, ISO creation and all four QEMU profiles must pass before C1.1 is
accepted.


### Phase C1.1.1 — fix Buddy stress allocation type inference

The first C1.1 CI attempt (`30f2f70`) passed Memory Core host tests,
freestanding compatibility and Platform Contracts, but Kernel Build failed
with Rust E0284 at `src/main.rs` where four `None` values initialized
`stress_allocations`. The compiler could not infer the `Option` payload type
before later indexed assignments and `as_ref`/`take` use.

The C1.1.1 candidate explicitly types the workspace as
`[Option<memory::BuddyAllocation<'_>>; 4]`. This uses the kernel memory facade's
public re-export of `BuddyAllocation` and leaves allocation, alignment,
overlap, reverse-release and coalescing logic unchanged. The metadata guard
now checks that the explicit type remains present.

This is a source-level correction only. Rust compilation and QEMU runtime
have not yet been verified; accept the candidate only after exact-commit CI.


### Phase C1.1.2 — use the claimed-zone allocation token

The C1.1.1 candidate fixed the unconstrained `None` array type but selected
`BuddyAllocation`, which belongs to the single-zone allocator API. The boot
runtime manager is a `ClaimedBuddyZoneManager`; its `allocate(order, class)`
method returns `ClaimedBuddyZoneAllocation<'claim, 'workspace, 'set, 'source, S>`,
and its `free` method consumes that exact token type.

The corrected stress workspace uses
`memory::ClaimedBuddyZoneAllocation<'_, '_, '_, '_, _>`. The kernel memory
facade re-exports this public type from `zyros-memory-core`, and the metadata
guard verifies both the annotation and the re-export. Allocation and release
logic remains unchanged.

The generic source parameter is inferred by Rust from the manager's concrete
`BootloaderReclaimMap<S>` type. Rust compilation and QEMU runtime remain
unverified until exact-commit CI.


### Phase C1.2 candidate — bounded-metadata failure semantics

Accepted baseline: commit `bad54aa67562af037646dcb9f75adb6343a89c5b`
(CI #130). Normal/IST/Exception profiles committed 58 claimed Buddy zones
covering 64,792 frames. The runtime multi-order stress test allocated Orders
0–3 simultaneously (15 frames), verified alignment and disjointness, freed
all four tokens, and restored the complete free inventory.

C1.2 adds a host integration test using one 32-frame claimed zone with a
deliberately bounded three-slot free-block metadata workspace. It:
- rejects an order above the zone maximum with `InvalidOrder`;
- returns `Ok(None)` for a class with no matching zone;
- successfully allocates two Order-3 blocks;
- rejects a third Order-3 allocation with `MetadataFull`;
- verifies aggregate accounting is unchanged by that failed allocation;
- releases both live tokens and verifies full coalescing to Order 5.

A compile-fail doctest documents the move-only contract: safe Rust cannot
submit one `ClaimedBuddyZoneAllocation` token to the manager's `free` method
twice. Existing tests continue to cover foreign-token rejection and
preservation, stale duplicate-token rejection at the underlying Buddy
allocator, and pre-commit PMM rollback after incomplete prepared batches.

This candidate does not change the boot-time allocator algorithm, active
HHDM permissions, or CR3 activation policy. The CI #130 active Limine-inherited
reserved test-zone alias still reports 16 RWX pages, and production CR3
activation remains NO-GO until a separately reviewed alias-removal, TLB,
and rollback sequence is proven. Exact-commit Rust tests, freestanding check,
kernel build and QEMU profiles are required before accepting C1.2.


### Phase C1.3 diagnostic candidate — HHDM alias geometry

Accepted baseline: CI #131, commit `cca1273e9999cc03382cd82a63c21f7227ce61e8`.
The accepted run still reports 16 writable+executable HHDM pages in the
reserved Buddy test zone. The kernel-image virtual alias for the same backing
storage is checked as writable, supervisor-only and NX.

This candidate adds `[BUDDY-HHDM-RANGE]` diagnostics for physical base, HHDM
virtual base, byte length, number of distinct active page-table leaf entries,
and minimum/maximum leaf size. The audit remains read-only. It does not mutate
the active root, split large pages, invalidate TLB entries, or enable
production CR3 activation. The purpose is to establish exact active mapping
geometry before designing a safe permission transition. See ADR-022.


### Phase C1.3.1 candidate — NX transition preflight

Accepted baseline: CI #132, commit `970bbff19832a6665185a816dd53c0ed88887172`.
The active HHDM alias is 16 distinct 4 KiB leaves over a 64 KiB reserved
test-zone range. This candidate performs a read-only preflight of the future
NX transition: NXE enabled, interrupts disabled, unchanged physical mapping
identity, expected current RW/supervisor/executable permissions, and one
global-safe current-PCID local TLB invalidation plan per page.

The preflight does not mutate page-table entries or execute INVLPG/INVPCID.
This is intentional: active PTE mutation remains a separate transaction
requiring a reviewed rollback/fail-stop strategy and complete alias accounting.
See ADR-023.


### Phase C1.3.2 candidate — complete active physical-alias inventory

Baseline: C1.3.1 accepted at CI #133, commit `34c7265`.

The C1.3.2 candidate extends the active page-table inspector with a read-only
walk that collects every leaf mapping overlapping the dedicated 16-frame
Buddy test zone. Each record preserves the leaf's virtual and physical bases,
page size, effective permissions, owning page-table frame, entry index, and
exact raw entry.

The boot audit verifies complete coverage through both the kernel-image and
HHDM aliases, rejects user-accessible aliases, rejects executable large-page
leaves and shared executable leaf slots, and proves that every page-table page
containing an executable leaf has writable supervisor HHDM access with the
expected physical identity. Fixed inventory capacity is fail-closed; a partial
alias list is never accepted.

The new `[BUDDY-PHYSICAL-ALIASES]` serial record and QEMU gate report and check
alias-entry count, HHDM/kernel-image coverage, executable/W+X entries, and the
number of distinct writable leaf-table pages. This remains a diagnostic-only
phase: C1.3.2 itself does not write active PTEs or execute TLB instructions.
The accepted C1.3.3 phase adds the narrowly scoped NX-only transaction and
complete post-transition alias audit; forced rollback validation is tracked
separately in C1.3.4. See ADR-024, ADR-025 and ADR-026.

### Phase C1.3.3 accepted — transactional NX remediation for the reserved HHDM zone

Accepted at GitHub Actions CI #135, commit
`179af8419bbf9a90219f5300b205ab3bff36527d`.

The transaction changes only the NX bit in the 16 active 4 KiB HHDM leaf
entries covering the reserved 64 KiB Buddy test zone. It retains exact PTE
snapshots and local global-safe TLB plans, revalidates CPU paging state and
entry values before mutation, publishes the NX changes, invalidates all 16
addresses, and verifies the resulting translations and complete 32-record
physical-alias inventory.

CI #135 diagnostics report:

- `pages=16`, `ptes_updated=16`, `tlb_invalidations=16`;
- `post_executable_aliases=0`, `post_wx_aliases=0`;
- post-audit `entries=32`, `hhdm_pages=16`, `kernel_image_pages=16`,
  `executable_entries=0`, `wx_entries=0`;
- Normal Boot reaches `ZyrOS is alive`; the Exception and CR3 rollback profiles
  intentionally trigger their controlled exception paths; IST1 confirms the
  exception frame is on the dedicated IST1 stack.

The failure/rollback implementation exists, but CI #135 exercises the
successful commit path only. The reserved-zone scope does not establish
system-wide HHDM W^X or SMP shootdown safety. Production CR3 activation remains
NO-GO. See ADR-025.

### Phase C1.3.4 accepted — forced rollback after partial HHDM NX publication

Accepted at GitHub Actions CI #136, commit
`7ae073619ba815432c6a5ceefbc3595268fd47b3`.

The `qemu-hhdm-nx-rollback-test` profile injects a recoverable failure after
all 16 target PTEs have been published with NX and five local TLB invalidations
have executed. It exercises the same transaction rollback routine used for
recoverable errors: all 16 original PTEs are restored, all 16 affected
addresses are invalidated again, and the original alias audit is recovered.
Verification masks only hardware-maintained Accessed/Dirty bits.

After rollback is verified, the profile runs the ordinary NX transaction again
and finishes with zero executable and zero W+X aliases in the reserved 64 KiB
test zone. This is a bounded test-zone result, not system-wide HHDM W^X or SMP
shootdown proof. See ADR-026.

### Phase C1.3.5 accepted — resumable test-only CR3 rollback

Accepted at GitHub Actions CI #138, commit
`f554f0631d45e1177cc3a04080856b60b3fcd463`.

The dedicated `qemu-cr3-rollback-test` profile observes the candidate CR3
active before the controlled `#UD`, restores the exact old CR3 in the exception
path, validates the exact two-byte `UD2`, advances the saved RIP, and returns
through `IRETQ`. The resumed caller independently verifies the old root and
interrupt state. Candidate page-table frames remain retained until the test
profile halts. This acceptance does not enable production CR3 activation or
establish SMP safety. See ADR-027.

### Phase C1.3.6 candidate — post-resume candidate retention audit (validation failed)

Baseline: C1.3.5 accepted at CI #138, commit
`f554f0631d45e1177cc3a04080856b60b3fcd463`. Candidate commit `1235ec2`
passed metadata, host tests, kernel build, ELF, ISO, and the Normal, Exception
and IST1 boot profiles. The dedicated CR3 rollback profile verified candidate
activation, restoration of the old CR3, and the `IRETQ` continuation, then
failed the combined post-resume retention predicate. Its serial output did not
report the individual root, workspace, translation, or PMM predicate values.
The candidate is therefore not accepted. See ADR-028.

### Phase C1.3.7 candidate — per-condition post-resume retention diagnostics

Baseline: failed C1.3.6 candidate commit `1235ec2`.

This diagnostic-only candidate emits independent results and actual/expected
values for the post-`IRETQ` root identity, workspace capacity/usage/availability,
mapping count, token-slot count, active slots, frame uniqueness/alignment,
kernel-entry and stack translations/permissions, PMM consistency and frame
accounting, Buddy claim state, and interrupt state. It also emits a bitmask
identifying each failed top-level predicate. The QEMU test script prints these
records when the audit fails, while preserving the same fail-closed acceptance
gate. No condition is removed or weakened, candidate frames remain retained,
and production CR3 activation remains NO-GO. See ADR-029.
