# ADR-123: RAM sizes above 256 MiB (MEM-01)

Status: MEM-01 implemented locally on `6eeaa58`
(FAB-01 accepted on main); exact-commit CI is the
acceptance gate. ADR-122 is reserved by the parallel
FAB-02 package.

## Context

An external review reproduced a critical boot limit:
with 320 MiB or more RAM the kernel printed
`[RT-SKIP] class=buddy-capacity retained=1`, restored
the PMM, and never started init or the console. CI
did not see it because every profile boots 256 MiB.

Root cause: the Buddy metadata workspaces in
`src/boot/workspaces.rs` were sized for exactly
65,536 frames (256 MiB). The free-block slot array
held 65,536 slots and the bitmap 2,048 words, while
`full_capacity_free_block_slots()` requires one slot
per managed frame and `required_bitmap_words()`
requires one bit per frame. Any larger map failed
the final handoff preflight with `WorkspaceCapacity`.

## Decision: size static metadata for 4 GiB

- `BUDDY_FREE_BLOCK_STORAGE_CAPACITY`:
  65,536 -> 1,048,576 slots (16 MiB BSS).
- `BUDDY_BITMAP_STORAGE_CAPACITY`:
  2,048 -> 16,384 words.
- Coupled per-kernel-image-page capacities grow with
  the larger BSS: `MEMORY_RESERVATION_CAPACITY`
  1,024 -> 8,192 records and
  `CRITICAL_MAPPING_CAPACITY` 1,024 -> 8,192
  mappings (reservations and critical mappings are
  recorded one per kernel image page).
- `docs/resource-workspaces.json` capacities and the
  two Python pins follow the new sizes.
- The larger image also needs more active page-table
  frames (18 observed, previously 11), so the
  validation-only active-table NX transaction bound
  `MAX_ACTIVE_TABLE_NX_FRAMES` grows 16 -> 24. A
  bound of 32 pushed bootstrap-stack headroom to
  31,992 bytes in the unified-sched profile, below
  the 32 KiB gate; at 24 headroom is 33,336 bytes.

Supported RAM is now 64 MiB to 4 GiB on the QEMU
q35 profile. Above 4 GiB the same capacity fallback
still applies (PMM restored, runtime skipped); that
bound is explicit, not silent truncation. A dynamic
metadata arena sized from the memory map remains
the long-term fix and is deferred: it needs an
ownership/reservation design for arena frames that
does not weaken the PMM quiescence audit.

Trade-off: the kernel image BSS grows by about
15 MiB, so small-RAM boots have fewer usable frames
(64 MiB: 11,759 frames reported by `health`). That
is the honest cost of static full-capacity metadata
until the arena exists.

## Evidence

- Reproduced before the fix at 512 MiB:
  `[RT-SKIP] class=buddy-capacity`, no console.
- `scripts/test_memory_sizes.py` (new, local/manual
  until the manual `ci.yml` package adds RAM sizes):
  64M/256M/512M/4G all reach the console, answer
  `health` with growing frame counts
  (11,759 / 60,911 / 126,447 / 1,043,948), no
  `[RT-SKIP]`/`[RT-FAIL]`, `terminal=clean`,
  `power_shutdown=1`, QEMU exit 33.
- Python suite 851 OK; metadata checker pass;
  `cargo fmt --all -- --check` pass; serial
  production runtime clean at 256 MiB.
