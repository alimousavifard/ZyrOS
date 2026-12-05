# ZyrOS Roadmap

## 0.0.1 — First kernel entry

- [x] Define the project identity and first target.
- [x] Create a minimal freestanding Rust kernel skeleton.
- [x] Add Limine boot protocol markers.
- [x] Add serial output for QEMU.
- [x] Build the kernel ELF in CI.
- [x] Build a bootable ISO in CI.
- [x] Confirm the expected boot messages in QEMU.

## 0.0.2 — Inspect the bootloader memory map

- [x] Add the Limine memory-map request.
- [x] Validate the response pointer and entry array.
- [x] Validate entry pointers, non-zero lengths, address overflow, ordering,
      and Limine alignment for usable/reclaimable regions.
- [x] Add a small allocation-free kernel-side memory-map view.
- [x] Print memory-map entries to the serial console.
- [x] Require memory-map validation in the QEMU smoke test.

## 0.0.3 — CPU exceptions and diagnostics

- [x] Implement an Interrupt Descriptor Table for CPU exception vectors 0-31.
- [x] Use the active CS selector; defer a new GDT until it is actually required.
- [x] Implement normalized exception stack frames in small assembly stubs.
- [x] Implement serial reporting for vector, error code, RIP, CS, and RFLAGS.
- [x] Implement CR2 reporting for page-fault exceptions.
- [x] Add a dedicated QEMU test build that triggers INT3 (vector 3).
- [x] Pass normal-boot and controlled-exception QEMU tests on the pushed commit.

## 0.0.4 — Minimal physical frame allocator

- [x] Add an allocation-free allocator over the validated boot memory map.
- [x] Allocate only from usable memory regions.
- [x] Skip physical address zero.
- [x] Return aligned physical frame addresses.
- [x] Keep bootloader-reclaimable and ACPI memory unavailable.
- [x] Add a QEMU smoke test for three distinct frame allocations.
- [x] Pass normal-boot and controlled-exception QEMU tests on the pushed commit.

## 0.0.5 — Separate memory core from boot and architecture details

- [x] Define ZyrOS-owned `MemoryRegion` and `MemoryRegionKind` types.
- [x] Define the minimal `MemoryRegionSource` input contract.
- [x] Move Limine ABI parsing and validation into the Limine boot adapter.
- [x] Translate Limine-specific numeric region kinds into ZyrOS-owned values.
- [x] Make the physical frame allocator consume `MemoryRegionSource`, not Limine.
- [x] Supply frame size from the active architecture backend.
- [x] Pass normal-boot and controlled-exception QEMU tests on the pushed commit.

## 0.0.6 — Physical frame release and reuse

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

## 0.0.7 — Access allocated frames through the boot-provided direct map

- [x] Request the HHDM offset through the Limine boot adapter.
- [x] Keep the HHDM ABI outside the generic memory core.
- [x] Add an x86-64-specific bounded view over allocated usable frames.
- [x] Validate address addition and CPU-reported canonical-address width.
- [x] Test volatile byte writes and reads at the beginning and end of a frame.
- [x] Pass normal-boot and controlled-exception QEMU tests on the pushed commit.

## 0.0.8 — Define portable virtual-memory mapping contracts

- [x] Add architecture-neutral virtual and physical address value types.
- [x] Add a page-size type that accepts non-zero power-of-two sizes.
- [x] Add logical read/write/execute permissions independent of hardware bits.
- [x] Reject empty permissions and writable-plus-executable combinations.
- [x] Validate page alignment and virtual/physical address-range overflow.
- [x] Add a one-page mapping descriptor with metadata-only offset translation.
- [x] Add QEMU checks for valid mappings and invalid descriptors.
- [x] Pass normal-boot and controlled-exception QEMU tests on the pushed commit.

## 0.0.9 — Inspect active x86-64 page tables

- [x] Read the active CR3 root without modifying it.
- [x] Detect four-level or five-level paging from the active CR4.LA57 state.
- [x] Detect the CPU physical-address width.
- [x] Walk present entries and support 4 KiB, 2 MiB, and 1 GiB translations.
- [x] Calculate effective writable, executable, and user-accessible permissions.
- [x] Verify an allocated usable frame through the active HHDM.
- [x] Verify the kernel entry is executable and supervisor-only.
- [x] Reject non-canonical virtual addresses.
- [x] Pass normal-boot and controlled-exception QEMU tests on the pushed commit.

## 0.0.10 — Construct a detached native x86-64 page-table mapping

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

## 0.0.11 — Walk and validate a detached native page-table hierarchy

- [x] Preflight all parent and leaf entries before writing the one test mapping.
- [x] Walk the detached hierarchy independently of the mapping writer.
- [x] Translate byte addresses with non-zero in-page offsets.
- [x] Report effective writable, executable, and user-accessible permissions.
- [x] Return no translation for an unmapped page.
- [x] Reject non-canonical virtual addresses.
- [x] Pass normal-boot and controlled-exception QEMU tests on the pushed commit.

## 0.0.12 — Support multiple 4 KiB mappings in a bounded detached hierarchy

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

## 0.0.13 — Unmap detached pages and reclaim empty page tables

- [x] Add caller-owned activity metadata for the bounded table-frame workspace.
- [x] Track active table frames without assuming active slots form a prefix.
- [x] Add 4 KiB leaf unmapping and return the removed translation.
- [x] Reclaim empty intermediate tables from leaf toward the root.
- [x] Preserve the root table and caller ownership of mapped backing frames.
- [x] Reuse reclaimed table-frame slots for later mappings.
- [x] Test missing-page unmap, mapping counters, branch reclamation, and reuse.
- [x] Pass normal-boot and controlled-exception QEMU tests on the pushed commit.

## 0.0.14 — Track portable address-space lifecycle

- [x] Add stable, monotonically increasing address-space identifiers.
- [x] Add Building, Ready, and Retired lifecycle states.
- [x] Use caller-provided bounded registry storage; do not require a heap.
- [x] Track mapping additions/removals reported after backend success.
- [x] Reject retirement while mappings remain.
- [x] Destroy only retired records and reuse slots without reusing identifiers.
- [x] Test capacity, transitions, accounting, retirement, destruction, and reuse.
- [x] Pass normal-boot and controlled-exception QEMU tests on the pushed commit.

## 0.0.15 — Connect address-space lifecycle to detached native page tables

- [x] Add an x86-64 adapter composing a portable registry record with a detached page table.
- [x] Require registry and native mapping counts to match before each operation.
- [x] Commit registry mapping additions only after native mapping succeeds.
- [x] Commit registry mapping removals only after a native leaf is removed.
- [x] Roll back a native mapping if its registry addition unexpectedly fails.
- [x] Reject new mappings after retirement.
- [x] Test duplicate-map failure, missing-page unmap, translation offsets, lifecycle transitions, and explicit frame return.
- [x] Pass normal-boot and controlled-exception QEMU tests on the pushed commit.

## 0.0.16 — Support concurrent isolated detached address spaces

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

## 0.0.17 — Read-only address-space activation preflight

- [x] Snapshot CR0, CR3, CR4, and EFER without modifying processor state.
- [x] Validate active paging prerequisites and root geometry.
- [x] Capture current IDTR and GDTR.
- [x] Define critical mapping roles for kernel code, stack, IDT, GDT, and HHDM.
- [x] Compare active and detached physical translations and effective permissions.
- [x] Test that an incomplete candidate root is rejected before activation.
- [x] Pass normal-boot and controlled-exception QEMU tests on the pushed commit.

## 0.0.18 — Add bounded shared kernel mappings across detached address spaces

- [x] Define a supervisor-only 4 KiB high-half shared-kernel mapping descriptor.
- [x] Validate canonical high-half placement for four- and five-level paging.
- [x] Apply the same virtual-to-physical mapping and permissions to two distinct roots.
- [x] Borrow one physical backing frame without transferring ownership.
- [x] Roll back the first install if the second address space rejects its mapping.
- [x] Remove the mapping from both roots with preflight and best-effort restoration.
- [x] Test identical physical translations and supervisor-only RX permissions.
- [x] Test rejection of low-half addresses and rollback after a second-root conflict.
- [x] Pass normal-boot and controlled-exception QEMU tests on the pushed commit.


## 0.0.19 — Manage bounded shared-kernel mapping regions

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

## 0.0.20 — Borrow existing supervisor physical pages into detached roots

- [x] Derive a non-owning 4 KiB physical-page proof from the active page-table inspector.
- [x] Accept 4 KiB sub-pages of larger active mappings.
- [x] Reject unmapped, non-canonical, user-accessible, zero, and out-of-range sources.
- [x] Map borrowed pages without manufacturing allocator ownership tokens.
- [x] Prevent writable or executable permission escalation beyond the active source mapping.
- [x] Reuse the same bounded page-table writer for owned and borrowed backing pages.
- [x] Test an actual active kernel-code page, translation, duplicate rejection, conditional permission escalation rejection, and unmap.
- [x] Pass normal-boot and controlled-exception QEMU tests on the pushed commit.

## 0.0.21 — Build a bounded critical kernel mapping set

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

## Later milestones (not implementation commitments yet)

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


## 0.0.22 — Correct native page-table workspace exhaustion fixture

- [x] Reduce the native detached page-table test pool from 20 to 12 frames,
      matching the intended exhaustion scenario.
- [x] Verify fewer than three table frames remain before requesting a new
      branch that requires three intermediate tables.
- [x] Print the available table-frame count in QEMU diagnostics.
- [x] Retain the atomicity assertions: no new leaf, no mapping-count change,
      and no table-frame consumption after `TableWorkspaceExhausted`.
- [x] Pass normal-boot and controlled-exception QEMU tests on the pushed commit.


## 0.0.23 — Audit the complete linker-defined kernel image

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


## 0.0.24 — Build every linker-defined kernel image page in a detached root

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

## 0.0.25 — Replace the bootloader entry stack with a ZyrOS-owned bootstrap stack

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

## 0.0.26 — Capture a ZyrOS-owned boot information snapshot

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

## Next evaluation items

- Inventory allocator metadata, active page-table pages, and every direct-map
  range that the kernel will still need after a future address-space switch.
- Establish an explicit ownership and lifetime contract for bootloader-reclaimable
  memory before considering any reclamation.
- Keep address-space activation disabled until the full transition dependency
  inventory is complete and independently tested.


## 0.0.27 — Inventory active paging and runtime memory dependencies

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

## 0.0.28 — Define physical memory ownership and reservations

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

## 0.0.29 — Reclaim bootloader memory with an audited lifecycle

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

## 0.0.30 — Complete the independent kernel address space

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

## 0.0.31 — Evaluate address-space activation readiness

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


## 0.0.32 — Controlled post-switch CR3 rollback probe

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


## 0.0.33 — Kernel-owned GDT/TSS and Double Fault IST1 (accepted)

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


## 0.0.34 — Explicit physical-frame zeroing (accepted)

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


## 0.0.35 — Detached 4 KiB page protection (accepted)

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


## 0.0.36 — Detached guard-page reservation (accepted)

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


## 0.0.37 — Guarded shared kernel-region transactions (accepted)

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


## 0.0.38 — Portable address-space guard accounting (accepted)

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


## 0.0.39 — Account for intermediate page-table branches (accepted)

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


## 0.0.40 — Explicit detached page-table frame reclamation (candidate)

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


## 0.0.41 — Registered address-space destruction

- Add a read-only reclaim preflight for detached page-table hierarchies.
- Coordinate registry retirement with page-table frame reclamation.
- Keep the registry slot occupied until all table-frame tokens are returned.
- Preserve retryability on physical allocator release failures.
- Keep mapped data-frame ownership with the caller.
- Do not tear down the active root or perform TLB shootdowns in this milestone.


## 0.0.41 — Registered detached address-space destruction

- [x] Preflight mapping, guard, and intermediate page-table branch counts.
- [x] Reject destruction while any mapping or guard remains.
- [x] Keep the registry record occupied during page-table frame reclamation.
- [x] Preserve frame ownership tokens and permit retry after PMM release failure.
- [x] Remove the registry record only after all page-table frame tokens are returned.
- [x] Pass the maintainer-confirmed Build and QEMU boot-test workflow.

## 0.0.42 — Shared physical-frame reference management (accepted)

- [x] Add a bounded platform-neutral registry that owns physical-frame tokens.
- [x] Issue non-copyable reference tokens and require explicit retain operations.
- [x] Return a physical frame to the PMM only after its final reference is released.
- [x] Preserve the frame and reference if the PMM rejects final release; support retry.
- [x] Reject references from a different registry and validate slot generations.
- [x] Add QEMU coverage for reference counting, workspace exhaustion, rollback,
      retry, final release, and frame reuse.
- [x] Pass maintainer-confirmed Build and QEMU boot-test CI.

## 0.0.43 — Shared-frame mapping integration (accepted)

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

## 0.0.44 — Local TLB invalidation planning (accepted)

- [x] Capture CR3/CR4 and PCID/INVPCID/PGE capability state.
- [x] Plan page, single-PCID, all-non-global, and all-including-global flushes.
- [x] Validate canonical linear addresses and PCID bounds.
- [x] Add capability-gated INVLPG, INVPCID, CR3-reload, and PGE-toggle execution.
- [x] Require IF=0 and reject stale CPU state before local execution.
- [x] Add normal-boot QEMU contract tests for planning and fail-closed fallbacks.
- [x] Pass Build and QEMU boot-test CI on commit `35f1bb0` (GitHub Actions #60, confirmed by the project maintainer).
- [ ] Add remote CPU shootdown and lifetime coordination before active-root
      mapping mutation or shared-frame reclamation.


## 0.0.45 — CPU feature and topology discovery (accepted)

- [x] Add read-only CPUID identity and feature inventory.
- [x] Decode family, model, stepping, address widths, and topology identifiers.
- [x] Prefer topology leaf 0x1F, then 0x0B, then legacy CPUID fallback; test each path.
- [x] Detect APIC/x2APIC, PCID/INVPCID, NX, SMEP/SMAP, LA57, and TSC features.
- [x] Add deterministic decoder contract tests and QEMU diagnostics.
- [x] Pass Build and QEMU boot-test CI on commit `470b164` (maintainer-provided result).
- [ ] Add APIC discovery and mapping only after the CPU inventory is accepted.
- [ ] Add Limine SMP handoff and per-CPU execution state before IPI shootdown.


## 0.0.46 — Allocator identity and ELF segment hardening (accepted)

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


## 0.0.47 — Exclusive physical-memory domain ownership (accepted)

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


## 0.0.48 — Bootstrap-stack watermark and canary-zone diagnostics (accepted)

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


## 0.0.49 — Platform-neutral memory-core extraction (accepted)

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


## 0.0.50 — Fixed-capacity buddy allocator primitive (accepted)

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

## 0.0.51 — Multi-zone buddy composition (accepted)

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


## 0.0.52 — Memory-map-to-zone planning (accepted)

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


## 0.0.53 — Buddy/PMM integration validation (accepted)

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


## 0.0.54 — Buddy plan geometry hardening (accepted)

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


## 0.0.55 — Physical-address reachability zones (accepted)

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


## 0.0.56 — DMA physical-allocation constraints (accepted)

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


## 0.0.57 — DMA buffer ownership lifecycle (accepted)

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


## 0.0.58 — DMA platform mapping contracts (accepted)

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


## 0.0.59 — DMA mapping failure and recovery contracts (accepted)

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


## 0.0.60 — Direction-aware DMA synchronization semantics (accepted)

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


## 0.0.61 — DMA mapping lifecycle state machine (accepted)

- [x] Add explicit mapping lifecycle states and checked transition methods.
- [x] Track successful pre-transfer synchronization and device start.
- [x] Track confirmed device completion and quiescence.
- [x] Require post-transfer CPU synchronization for device-write directions.
- [x] Reject unmapping while the transfer is InFlight.
- [x] Preserve state on failed synchronization and failed unmap.
- [x] Pass GitHub Actions #78 on commit `95a4bd9` (maintainer-provided result).

Safety boundary: lifecycle state is a software contract. It cannot independently
observe hardware completion or replace driver/device quiescence checks.


## 0.0.62 — Boot contract-test modularization and implementation traceability (accepted)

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


## 0.0.63 — Live Buddy zone-planning audit (accepted)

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


## 0.0.64 — PMM accounting and token-quiescence audit (accepted)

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


## 0.0.65 — Checked PMM-to-domain handoff (accepted)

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


## 0.0.66 — Exact source-derived Buddy zone-plan validation (accepted)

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

## 0.0.67 — Exclusive, domain-bound Buddy zone claims (accepted)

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

## 0.0.68 — Domain-bound multi-zone Buddy manager (accepted)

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

## 0.0.69 — Buddy metadata and multi-zone accounting audit (accepted)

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

## 0.0.70 — Frame-granular claimed Buddy allocation API (accepted)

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


## 0.0.71 — Common physical-frame backend contract (candidate)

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


## 0.0.72 — Generic kernel frame provider (accepted)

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


## 0.0.73 — Generic detached page-table backend (candidate)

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
- [ ] Pass exact-commit host tests, freestanding checks, kernel Build, ELF
      inspection, ISO generation, and all QEMU boot-test variants.

Safety boundary: the generic builder does not prove token provenance, frame
size, physical-domain identity, or HHDM coverage; these remain unsafe caller
preconditions. Workspace handoff does not free tokens. The normal boot path
remains PMM-backed, Buddy remains detached, and CR3 activation, TLB shootdown,
SMP, and production address-space isolation are not introduced.
