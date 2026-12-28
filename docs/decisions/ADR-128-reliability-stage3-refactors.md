# ADR-128: Reliability stage 3 refactors (REF-01..06)

Status: proposed (local; acceptance after exact-commit CI)

## Context

External review of 0.4.0 proposed stage 3 after the
0.4.1 stage-1 checkpoint and stage 2 (ADR-127,
accepted on main `52616f2`): split the largest
kernel modules, centralize storage record building,
add behavioral tests, and harmonize ABI docs. All
changes are behavior-preserving; no ABI, record
format, console, or evidence change is intended.

## Decision

- REF-01: `run_after_boot_info` moves verbatim from
  `src/boot/orchestrator/mod.rs` (4920 lines) to
  `src/boot/orchestrator/phases.rs`; `mod.rs` keeps
  entry, workspace acquisition, capture and the
  handoff struct (170 lines). The phase sequence,
  ownership bundle, cfg surface and fail-closed
  order are identical; source-pinning tests now read
  `phases.rs` with the same assertions. The function
  itself is not subdivided: its locals span the whole
  sequence and bootstrap-stack headroom margin is
  slim, so phase extraction needs its own measured
  stage.
- REF-02: scheduler geometry constants move verbatim
  from `schedpol.rs` to `schedpol_config.rs`,
  re-exported via the established `#[path]` pattern.
  The guest engine (the bulk of the file) is not
  split: cfg and stack surface make that unsafe here.
- REF-03: dispatcher geometry constants and snapshot
  types move verbatim from `unified.rs` (3295 lines)
  to `unified_config.rs` / `unified_snapshot.rs`,
  re-exported so every `crate::unified::` path and
  the standalone MODEL host test are unchanged.
- REF-04: one `StoreState::next_record()` builder:
  checked sequence advance, identity, boot counter,
  note and objects preserved from last-good. Boot,
  note, fs put and fs delete all start there and
  mutate only their own fields; refusal order and
  error classes are preserved (fs checks sequence
  before name/data, as before).
- REF-05: behavioral state-transition test
  `ref05_mixed_ops_preserve_fields_and_refusals_are_transactional`
  (boot -> note -> fs put -> refused ops -> fs
  delete -> note, encode/decode round-trip, identity
  and untouched fields preserved, refusals advance
  nothing). Existing host suites remain the gate.
- REF-06: `docs/ABI_SDK.md` gains an explicit version
  table (kernel package, ABI protocol, `zyros-abi`
  package, entry ABI) so the four numbers cannot be
  conflated; values verified against source.

## Limits

File splits reduce module size, not function size:
`run_after_boot_info` and the schedpol guest engine
remain large single functions. Source-string tests
still exist alongside behavioral ones. Exact-commit
CI (34 profiles, incl. guest proofs) is the gate;
stack headroom must be re-verified there.
