# ZyrOS static resource workspace inventory

- **Status:** accepted static inventory; R-01D2A cross-profile reporting is accepted and revalidated by CI #242; R-01D3 compact Buddy slots is the next candidate.
- **Baseline:** CI #235 (`47a99f74d80e5cbf7d418b902d67923e8789158e`).

## Scope

This inventory attributes significant static kernel BSS/data objects to their
owner, purpose, capacity, lifecycle, criticality and review priority. It is
generated from the exact release ELF symbol table and the curated registry in
`resource-workspaces.json`.

The report is intentionally read-only. It does not change Kernel behavior,
allocator capacity, page-table ownership, stack size or reclamation policy.

## Baseline: CI #235

The exact source commit was
`47a99f74d80e5cbf7d418b902d67923e8789158e`.

| Metric | Value |
|---|---:|
| Registered static objects | 23 |
| Tracked symbol bytes | 2,080,424 |
| Allocator metadata category | 1,752,592 bytes |
| Boot-validation category | 139,264 bytes |
| Architecture core category | 94,320 bytes |
| Boot metadata category | 94,248 bytes |
| All named BSS symbols | 2,080,326 bytes |
| Allocated NOBITS sections | 2,134,016 bytes |
| Named BSS symbol coverage | 97.48% |

The figures are separate views and must not be added to ELF PT_LOAD or section
totals.

## Highest-priority review candidates

1. **Buddy free-block slots — 1.5 MiB.** 65,536 × 24-byte slots account for
   75.6% of the 23 tracked objects and 84.2% of the allocator-metadata category.
   If this fixed capacity were carried unchanged onto a 16 MiB device, it would
   consume 9.375% of nominal RAM before other Kernel reservations. This is an
   illustration of why device-aware budgeting matters, not a claim that such a
   device is currently supported. Investigate a compact representation and
   profile-aware metadata budgeting, but retain worst-case correctness and
   deterministic fallback.
2. **Buddy page-table test pool and alias inventory — 136 KiB.** These support
   a one-shot integration experiment that currently runs in the ordinary boot
   path. Evaluate separating production and validation builds while keeping
   the experiment fully covered in CI.
3. **Prepared and committed Buddy descriptors — 128 KiB combined.** Measure
   peak counts and prove whether the prepared buffer has a safe post-commit
   release point.
4. **BootInfo and reservation snapshots — approximately 66.0 KiB combined.**
   Measure actual memory-map, ACPI and reservation counts before considering
   smaller capacities.
5. **Bootstrap and IST stacks — 80 KiB combined.** Keep their current sizes
   until nested exception, rollback and worst-case boot paths have dedicated
   high-water evidence.

## Runtime observations remain partial

The symbol table reports reserved static capacity, not how many entries are
occupied. The R-01C accepted report adds read-only observations where the existing
normal-boot diagnostics already expose counts or preflight requirements. It
still does not provide a complete peak-occupancy profile. R-01D2 may add
bounded allocator high-water observations only after a separate safety review.
R-01D1 reports the existing Bootstrap Stack high-water evidence across all
nine profiles. Remaining measurements include:

- Buddy free-block metadata occupancy and peak fragmentation beyond the current source-derived slot requirement;
- PMM free, restored and fallback workspace high-water across normal and capacity-fallback profiles;
- reservation, critical mapping/page and page-table token high-water across all profiles;
- stack high-water under nested exception, interrupt and rollback paths beyond the current nine QEMU profiles;
- unique reservation-byte union where a safe, allocation-free audit can be added.

Counters must not allocate, introduce unbounded logging, or change ownership
semantics. Where occupancy cannot be observed safely, it remains `unknown`.

See [RESOURCE_PHYSICAL_MEMORY_ACCOUNTING.md](RESOURCE_PHYSICAL_MEMORY_ACCOUNTING.md) for the R-01C physical-memory baseline, reconciliation equations and current workspace observations.

The next read-only extension is [RESOURCE_CROSS_PROFILE_WORKSPACES.md](RESOURCE_CROSS_PROFILE_WORKSPACES.md).
It aggregates existing diagnostics from all nine QEMU profiles and keeps
reservation snapshots, source-derived Buddy requirements, preflight descriptor
bytes, candidate-token counts and quiescent PMM snapshots semantically
separate. It does not add Kernel counters and does not turn these observations
into temporal high-water claims. Exact-commit CI acceptance is pending.

## CI enforcement

`scripts/resource_workspace_inventory.py`:

- matches every registry entry to exactly one sized BSS/data symbol;
- checks capacity × element size against the linked symbol size;
- rejects overlapping registered symbol ranges;
- rejects unregistered BSS/data symbols at or above 4 KiB;
- emits JSON and Markdown into `build/resource-footprint/`.

This is an accounting guardrail, not a minimum-RAM claim or a memory-pressure
test.


## Candidate R-01D3 — compact Buddy free-block slots

The accepted CI #242 report confirms that `BuddyFreeBlockSlot` is 24 bytes in
the current baseline. The next candidate replaces the `Option<FreeBlock>`
payload with an explicit occupied flag while preserving the same `u64` frame
index and `u8` order fields.

- Slot layout: `#[repr(C)] { start_frame: u64, order: u8, occupied: bool }`.
- Compile-time size guard: exactly 16 bytes; alignment remains 8 bytes.
- Static capacity remains 65,536 slots; no capacity reduction is proposed.
- Static array size falls from 1,572,864 bytes (1.5 MiB) to 1,048,576 bytes
  (1 MiB), saving 524,288 bytes (512 KiB).
- The CI #242 source-derived requirement is 64,769 slots. At 16 bytes per slot,
  the required free-block storage is 1,036,304 bytes. Including the current
  1,052 bitmap words, 60 zone plans and one claim word, the Buddy metadata
  requirement becomes 1,046,648 bytes (approximately 0.998 MiB).
- Slot-count utilization remains 98.83%, with 767 spare slots. This is a
  representation-size optimization, not a proof that the capacity can be
  reduced.

The explicit occupancy field keeps every `order` value representable, so an
invalid order remains visible to the allocator's existing range checks instead
of colliding with an empty sentinel. Split/merge preflight, corruption checks,
allocator ownership and the deterministic PMM fallback remain unchanged.

**Status:** candidate pending exact-commit CI. The local environment does not
contain Rust/Cargo/Rustfmt/QEMU; no Rust compilation or QEMU result is claimed.
