# R-01D5 Runtime Allocator High-water Telemetry

## Purpose

R-01D5 adds operation-boundary high-water counters for the physical-frame
allocator (PMM) and claimed Buddy zone allocators. The counters are intended to
replace guesses based on cumulative issued frames or quiescent snapshots with
measured peak-concurrent allocator state during the existing QEMU boot and
validation workloads.

## Build isolation

All counters and serial reporters are guarded by the
`qemu-runtime-memory-telemetry` feature in `zyros-memory-core` and the kernel.
Per-zone counters are part of the claimed Buddy allocator descriptor in these
validation builds, so the prepared/committed descriptor byte requirement grows
by the measured type-size delta. The existing descriptor workspace capacity
remains fixed and the normal preflight/fallback checks continue to use actual
`size_of` values; no fixed byte requirement is hardcoded.
The feature is enabled for QEMU validation builds, including the normal QEMU
boot profile. The default production build does not enable it and therefore
contains neither the telemetry fields nor their update path.

`qemu-buddy-page-table-test` depends on the telemetry feature so all existing
specialized QEMU profiles retain the same telemetry instrumentation without
changing their individual feature selection.

## PMM counters

The PMM counters are stored on `PhysicalMemoryDomainOwner`, not on one
`PhysicalFrameAllocator` instance. The owner survives reversible
PMM-to-handoff-domain-to-PMM reconstruction, so a tested capacity fallback
does not reset earlier high-water observations. CI emits separate `boot_domain`
and `buddy_page_table_validation` PMM scopes: the latter is expected to be
quiescent before the reserved test range is transferred to Buddy and can
legitimately report zero PMM allocations, while its Buddy manager records the
actual page-table test allocations. Synthetic contract-test allocators that use
local fixture maps are deliberately excluded: their fake physical ranges are
not production RAM consumption and are not part of the `boot_domain` or
`buddy_page_table_validation` scopes.

- `peak_allocated_frames`: maximum number of simultaneously live PMM frame
tokens observed after a successful allocation or release.
- `peak_reusable_slots`: maximum occupied entries in the bounded PMM reuse
workspace.
- `peak_instance_issued_frames`: maximum `issued_frames` value seen in any
single PMM instance. This is not a sum across reconstructed instances.
- `allocations` / `releases`: cumulative successful PMM token operations for
the physical-domain owner.

The counters are updated only after the corresponding allocator operation has
committed successfully. Failed allocation and release attempts do not affect
them.

## Buddy counters

Each Buddy allocator tracks per-zone current and peak values. The claimed
multi-zone manager separately tracks aggregate current and peak values by
refreshing from per-zone telemetry after each successful manager allocation or
release. Aggregate peaks are therefore observed directly across the manager's
operations and are not produced by summing independent per-zone peaks.

- `peak_allocated_frames`: maximum live frames owned by Buddy allocations.
- `peak_allocated_blocks`: maximum live allocation-token count.
- `peak_free_block_slots`: maximum number of occupied free-list metadata slots.
- `allocations` / `releases`: successful manager or per-zone token operations.

Free-block slot occupancy is a count of metadata entries currently containing
free blocks. It is not the reserved workspace capacity and is not a byte
measurement. In telemetry builds, release-side occupancy is derived in O(1)
from the previous count, the number of coalesced buddy slots removed, and the
single resulting free block inserted; it does not add a full free-list scan to
every Buddy release.

## CI collection and acceptance

`runtime_allocator_telemetry.py` requires the `boot_domain` PMM scope in all
profiles and the `buddy_page_table_validation` PMM scope in the eight
specialized profiles. It requires the `boot_manager` Buddy scope in the normal profile; both `boot_manager` and
`page_table_validation` in the exception, IST, CR3 rollback and HHDM NX rollback
profiles; and `page_table_validation` alone in the four Buddy capacity-fallback
profiles. It validates every additional manager scope and all per-zone records
for the nine established QEMU profiles. It rejects missing records, invalid
telemetry, regressing PMM high-water/event counters across repeated snapshots,
non-quiescent Buddy managers, unbalanced token events, missing/duplicate zones,
inconsistent aggregate inventories, and aggregate peaks smaller than a
per-zone peak.

The collector emits:

- `runtime-allocator-telemetry.json` (complete machine-readable per-zone data)
- `runtime-allocator-telemetry.md` (cross-profile, per-manager, and per-zone tables)

The report is a runtime allocator observation, not a total-memory report. It
does not include static workspaces, stacks, page tables, firmware reservations,
DMA/device allocations, or untracked consumers. The current measurements are
single-BSP boot-path observations and do not establish future SMP, interrupt-
concurrent, user-mode, or steady-state workload bounds.

## Safety constraints

- No allocator algorithm, metadata capacity, allocation order, or ownership
  contract is changed by this workstream.
- No allocation is performed by the telemetry code.
- Telemetry is updated only after successful allocator state transitions.
- No counter is used as an allocation admission limit or reclamation signal.
- The default production image must remain free of telemetry symbols and
  telemetry update code.
