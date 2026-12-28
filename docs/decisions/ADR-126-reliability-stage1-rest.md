# ADR-126: Reliability stage 1 rest — memory-core test compat, storage counter exhaustion, ABI docs sync, CI wiring package (FIX-MEM-01, FIX-STO-01, FIX-CI-01)

Status: FIX-MEM-01 and FIX-STO-01 implemented
locally; exact-commit CI is the gate. FIX-CI-01 is
prepared as a manual `ci.yml` package (the GitHub
App cannot push workflow files) and is not claimed
CI-wired until Mimo applies it and a run on that
exact workflow passes.

## Context

External review of `7d56429` (0.4.0) proposed a
v0.4.1 reliability stage. FIX-AGT-01..04 landed
first (ADR-125, accepted on main `818bc3c`). This
package is the rest of stage 1:

- FIX-MEM-01: memory-core zone-planner tests built
  `SliceMap(&[region(...)])` over a temporary array;
  Rust 1.85.1 rejects all 23 sites with E0716
  (temporary value dropped while borrowed), so the
  memory-core test suite did not compile there.
- FIX-STO-01: storage appends computed
  `seq: self.record.seq + 1` and
  `boot_count: self.record.boot_count + 1`
  unchecked in five places. At `u64::MAX` the
  append wraps to 0, which decode classes corrupt
  (`seq == 0 || boot_count == 0`), so the newest
  record would be silently discarded at next mount.
- ABI docs drift: `zyros-abi` package version was
  `0.15.0` with a description naming ABI v0.12,
  while the frozen contract is ABI v0.20
  (`ABI_VERSION` 0.20, docs/ABI_SDK.md).
- FIX-CI-01: device-model host tests and the
  agent/fabric/memory/fs/quota/storage-recovery
  guest proofs existed and passed locally but did
  not run in the main CI workflow, so the newest
  capabilities had no exact-commit CI evidence.

## Decision

### FIX-MEM-01: bind the regions array first

Every zone-planner test now binds
`let regions = [region(...)];` and passes
`SliceMap(&regions)`. No planner behavior change;
the suite compiles on compilers that reject the
temporary-borrow form and on current stable alike.
Toolchain pinning / MSRV declaration stays stage 2
(REL-06); `rust-toolchain.toml` still tracks
`stable`.

### FIX-STO-01: checked counters, classed refusal

- `StoreState::next_seq()` is the single checked
  sequence advance (`checked_add(1)`); boot append
  also checks `boot_count`. No unchecked
  `seq + 1` / `boot_count + 1` remains in `src/`.
- `boot_record()` / `boot_record_with_identity()`
  return `Option<Record>`: `None` on exhaustion.
  Production skips the boot append and serves the
  last-good record (degraded, no halt, no wrapped
  record); identity is not minted into a record
  that cannot be appended.
- `note_record()` returns `None` on exhaustion
  (existing `-EPERM` refused path).
- `fs_put_record()` / `fs_delete_record()` return
  the new `FsError::SequenceExhausted`; the syscall
  surface answers `-ENOSPC` with
  `class=exhausted`. No ABI change: `ENOSPC` is
  already frozen (FS-01, ABI v0.16).
- Boot-counter-only exhaustion refuses only the
  boot append; note/fs appends still advance the
  sequence. One below the ceiling appends exactly
  to `u64::MAX`. All three cases are host-tested
  in the storage model suite.
- Reaching `u64::MAX` naturally is not plausible;
  this closes a correctness hole (a crafted or
  corrupted-but-CRC-valid record, or a future
  counter-seeding path) rather than a field risk.
  `format confirm` (ADR-124) remains the recovery
  path for a disk whose counters are exhausted,
  once the mount degrades to read-only.

### ABI docs sync

`zyros-abi` package version `0.15.0` -> `0.20.0`
and description now names ABI v0.20, matching
`ABI_VERSION` and docs/ABI_SDK.md. The package
version tracks the ABI minor (ADR-116 set
`0.15.0` for ABI v0.15; the v0.16..v0.20 appends
did not bump it). docs/ABI_SDK.md now states the
rule explicitly so the next append bumps both.
No constants, syscall numbers, or SDK behavior
change; this is metadata only.

### FIX-CI-01: manual workflow package

Prepared full replacement `.github/workflows/ci.yml`
(outside the repo, handed to Mimo with edit link,
full text, and commit message; workflow files
cannot be pushed by the GitHub App):

- After the memory-core Clippy step:
  `cargo test --locked -p zyros-device-model
  --target x86_64-unknown-linux-gnu` and
  `cargo check --locked -p zyros-device-model
  --target x86_64-unknown-none` (parity with
  `scripts/dev-check.sh host`).
- After "Exercise default serial write, read and
  shutdown" (the serial ISO `build/zyros.iso`
  every guest proof boots): agent, fs, quota,
  storage-recovery, fabric guest, fabric two-node,
  and memory-sizes guest proofs, sequentially
  (fabric scripts bind fixed UDP ports).
- Job `timeout-minutes` 20 -> 30: seven added
  QEMU guest proofs on top of a job that already
  runs 7-15 minutes; the old ceiling would risk
  timeout kills unrelated to correctness.

Not in this package: PERF-12 perf-gate CI step
(ADR-117, needs CI-runner recalibration first),
toolchain pinning, release-workflow CI-evidence
gate, fabric test port/sleep hardening (REL-04).
Those stay stage 2.

## Consequences

- Memory-core tests compile across the compiler
  range the review exercised; storage can never
  write a wrapped sequence/boot record; ABI
  metadata agrees with the frozen contract.
- Until Mimo applies the workflow package, the
  guest proofs remain local/manual evidence and
  must not be claimed as CI-wired. After it lands,
  the first green run on that workflow is the
  FIX-CI-01 acceptance evidence.
- Stack headroom margin was slim after FIX-AGT
  (33,160 B vs 32,768 B gate); this package adds
  no dispatcher-path frames (storage model +
  one syscall match arm + boot-append branch), but
  exact-commit CI remains the check.
