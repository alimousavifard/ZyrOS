# ZyrOS 0.0.24 — Complete linker-defined kernel image mapping set

## Goal

Move beyond a handful of kernel mapping sentinels. Construct a bounded,
detached candidate containing every 4 KiB page in the linker-defined kernel
image, while preserving explicit role-specific permissions.

## Changes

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

## Safety boundary

The candidate remains detached. This milestone does not include the full
bootstrap stack extent, all bootloader response objects, allocator metadata,
the complete HHDM, device mappings, or per-CPU state. It does not write CR3,
invalidate TLBs, or perform an address-space switch.

## Validation status

ZIP integrity, Cargo metadata, workflow YAML, shell syntax, role coverage,
iterator contract markers, and mandatory QEMU assertions are checked while
packaging. Rust compilation and normal/exception QEMU execution must be
confirmed by GitHub Actions.


## CI assertion correction

The QEMU script previously retained two assertions from the earlier sentinel-only
milestone after adding the new complete-image success assertions. Since the new
serial and debug markers were already checked earlier in the same script, the
stale assertions caused a false-negative CI result after the new preflight had
passed. The obsolete duplicate checks have been removed; no kernel code or
paging behavior is changed by this correction.
