# ADR-133: Kernel Clippy quality gate (QUAL-01)

Status: proposed (local; acceptance after exact-commit CI)

## Context

CI ran Clippy on `zyros-memory-core` and the hosted
platform contracts, but never on the kernel package
itself. An external review of 0.4.1 counted 281 kernel
build warnings and named kernel Clippy in CI plus
splitting the large orchestrator function as the
remaining quality items. Measured on `5b51be8`
(SEC-01, ADR-132 accepted) with rustc/clippy 1.100.1:

- `cargo clippy -p zyros-kernel --target
  x86_64-unknown-none`: 436 diagnostics, including one
  hard error (`clippy::reversed_empty_ranges`, deny by
  default) in the stack-window audit loop, where
  `WORKERS` is 0 operationally so `0..WORKERS` is a
  compile-time empty range. Kernel Clippy could not
  have been wired into CI at all before this fix.
- Plain release build: 285 warnings, of which 252 are
  `dead_code`.

Most dead code is not deletable waste: the net, runtime,
schedpol and unified models are compiled into the kernel
for the production paths and separately compiled with
`rustc --test` for the MODEL host tests, and many items
are reachable only under QEMU test-profile features.
Deleting them to silence the default profile would
destroy host-test coverage. The remaining Clippy classes
(`too_many_arguments`, `needless_range_loop`,
`type_complexity`, `large_enum_variant`,
`result_large_err`, `new_without_default`) are design
shapes in boot/audit code, not local mistakes.

## Decision

- Fix the hard error: the stack-window audit iterates
  the bounded stack table (`take(WORKERS)`) instead of
  the empty range; semantics unchanged.
- Fix every safely mechanical warning class in the
  kernel and memory-core: `manual_is_multiple_of`,
  `unnecessary_map_or`, `needless_bool`, `manual_flatten`,
  `identity_op`, `manual_range_contains`, `collapsible_if`,
  `single_match`/`match_like_matches_macro`, `useless_asref`
  (with an explicit reborrow where the workspace is reused
  by a feature profile), `unnecessary_cast`,
  `manual_div_ceil`, `manual_saturating_arithmetic`,
  `manual_checked_ops`, `chunks_exact_to_as_chunks`
  (net checksums), `explicit_counter_loop`,
  `empty_line_after_doc_comments`, deprecated
  `fetch_update` -> `try_update`, `type_alias_bounds`,
  `non_shorthand_field_patterns`, `drop_non_drop`, and
  the unused import/mut/variable warnings. Where a
  binding or re-export is used only under a test
  profile, it is cfg-gated or carries a scoped
  `#[allow]` with the reason, never deleted.
- Intentional permanent retention of non-Drop ownership
  tokens (`core::mem::forget`) and the stable `Store*`
  `IoClass` variant names carry scoped allows with
  reasons; the code keeps stating its intent.
- Add a warning ratchet instead of a blanket allow:
  `scripts/check_kernel_clippy.py` runs kernel Clippy,
  counts diagnostics by lint code, and fails on any
  error, any new lint code, or any count above
  `docs/kernel-clippy-baseline.json`. Decreases pass;
  the baseline is lowered in the change that earns
  them (`--write-baseline` regenerates it). Gate logic
  is unit-tested in `tests/test_kernel_clippy_gate.py`.
- Result on this toolchain: Clippy diagnostics
  436 -> 286 (dead_code 252, needless_range_loop 14,
  too_many_arguments 14, type_complexity 3, and three
  singletons); plain build warnings 285 -> 252, all
  dead_code. No behavior, ABI, record-format or
  console-surface change.

## CI wiring (manual workflow package)

The GitHub App cannot push `.github/workflows/*`, so
the CI step ships as a manual package for the operator
or a signed-in browser edit, exactly as FIX-CI-01 did.
Insert after the device-model step and before
`Build kernel` in `.github/workflows/ci.yml`:

```yaml
      - name: Run Clippy on kernel with warning ratchet (QUAL-01, ADR-133)
        shell: bash
        run: python3 scripts/check_kernel_clippy.py
```

Suggested commit message:
`ci: run kernel clippy warning ratchet (QUAL-01)`.
Until that step lands, the gate is local/manual and is
not claimed as CI-enforced. Counts are
toolchain-sensitive: the toolchain is still unpinned
`stable` (stage-2 manual package), so a toolchain move
that shifts counts without a code change regenerates
the baseline in its own reviewed change.

## Limits

- The ratchet caps growth; it does not by itself burn
  down the 252 dead_code warnings. Burning those down
  means splitting host-model code out of the kernel
  package or cfg-gating model-only items per module,
  which needs its own measured stage (the MODEL host
  steps include these files by path).
- `run_after_boot_info` remains one large function in
  `orchestrator/phases.rs` (REF-01 moved, not split);
  subdividing it is still deferred with the slim stack
  headroom margin in mind.
- Clippy runs on the default profile only; test-profile
  feature combinations are covered by their QEMU
  profile builds, not by this gate.
