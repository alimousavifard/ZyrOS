# ZyrOS 0.0.17 — Read-only address-space activation preflight

## Scope

Prepare for a future controlled address-space activation by inspecting the
active processor paging state and proving that an incomplete detached candidate
is rejected before any transition is attempted.

## Changes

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

## Safety boundary

The Limine protocol permits HHDM and identity mappings to be supervisor
read/write/execute. The candidate policy intentionally tightens the data
regions to NX rather than blindly preserving that permissive state.

This milestone does not write CR3, change CR0/CR4/EFER, invalidate TLB entries,
or activate a candidate root. A successful sentinel audit would still not be
sufficient proof for a real switch; all kernel, boot, allocator, device,
per-CPU, and other required mappings must be inventoried and validated first.

## Validation status

The source package is based on the 0.0.16 full-source tree. The 0.0.16 CI
result has not been provided in the current conversation, so it is not marked
as CI-verified here. Static source/package checks are performed during
packaging. Rust compilation and QEMU execution must be confirmed by GitHub
Actions on the pushed 0.0.17 commit.
