# ZyrOS 0.0.44 — Local TLB invalidation planning

## Scope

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

## Safety boundaries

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

## Validation

The patch is prepared against the maintainer-confirmed 0.0.43 source archive.
Patch application, whitespace, shell syntax, Cargo metadata, and CI YAML checks
are performed locally. Rust compilation and QEMU execution must pass on the
exact pushed commit before 0.0.44 is accepted.
