# ZyrOS development efficiency baseline

- **Baseline:** CI #234, exact source `00279fc9d85cd194a615dd07106138a75169aa60`
- **Purpose:** optimize developer feedback time without removing correctness,
  security, dependency-governance or QEMU acceptance gates.
- **Status:** measurement baseline; no CI parallelization or test reduction is
  approved by this document.

## CI #234 observed timings

| Measurement | Observed |
|---|---:|
| Total workflow duration | 1 min 37 sec |
| Elapsed after checkout | 85 sec |
| Host package installation | 12.51 sec |
| Nine release Kernel builds | 39.37 sec |
| Nine QEMU boots/tests | 7.97 sec |
| Nine ISO build steps | 2.06 sec |
| Five artifact uploads | 5.95 sec |
| Python repository regression suite | 199 tests in 0.974 sec |

These are observed wall-clock timings from one run, not stable performance
guarantees. Step durations can overlap with runner overhead and are not expected
to sum exactly to the overall workflow time.

## Cache observations

- Cache state: non-exact hit; restore-key reuse was available.
- Cargo registry: 57 MiB.
- Kernel `target`: 34 MiB at job end.
- Hosted `platform/target`: 357 MiB at job end.
- Cargo Git cache: not created.

A non-exact cache result is not equivalent to a cold build: Cargo restores the
best matching prefix and validates fingerprints before reusing artifacts.
Cache correctness must remain subordinate to lockfiles and compiler identity.

## Quality baseline

CI #234 passed 199 Python repository tests, 88 host memory-core tests plus one
compile-fail documentation test, 33 hosted-platform tests, dependency
governance for 86 packages with zero policy failures, strict Rustfmt, freestanding
memory-core checks, both Clippy jobs, Kernel build, ELF/W^X checks, ISO creation
and all nine QEMU profiles.

Warnings remain a quality debt and are not yet promoted to errors:

- Normal Kernel build: 53 warnings.
- Memory-core Clippy: 31 library warnings and 58 test-target warnings (30
  duplicates reported by Cargo).
- Hosted platform Clippy: 2 warnings each in `zyros-capabilities` and
  `zyros-device-protocol`.
- Manifest-level warnings also remain.

Do not hide warnings with broad `allow` attributes. Reduce warnings by crate and
category, then introduce a warning ratchet: no new warning IDs in a changed
crate, followed by `-D warnings` once that crate's baseline is clean.

## Candidate R-01B local validation

The candidate workspace-inventory change adds nine Python regression tests.
The complete local Python suite now reports **208 passed**; the project metadata
checker, shell syntax check, Python byte-compilation and the inventory against
the CI #234 raw symbol artifact also pass. Rustfmt, Cargo/Clippy, Kernel build,
ISO and QEMU were not run in this environment; exact-commit CI remains required.

## Development feedback loops

Use the narrowest relevant local check:

```bash
bash scripts/dev-check.sh fast
bash scripts/dev-check.sh host
bash scripts/dev-check.sh kernel
```

- `fast` validates Python regressions, metadata, Rust formatting and whitespace.
- `host` adds the memory-core and hosted-platform test/check/Clippy loops.
- `kernel` adds the release Kernel build, ELF/W^X audit, ELF footprint and
  static-workspace inventory.

The fast loop currently completes the 199 Python regressions in about one
second on the CI runner. Keep it cheap and deterministic; do not make it build
the Kernel or start QEMU.

## Improvement backlog

### D-01 — Warning reduction and ratchet

1. Capture Clippy JSON diagnostics by crate and warning code.
2. Fix warnings in small, independently reviewable batches.
3. Add a baseline gate that rejects newly introduced warning IDs in touched
   crates.
4. Promote clean crates to `-D warnings`; do not flip the whole workspace at
   once while known warning debt remains.

### D-02 — Build-profile cost analysis

The nine feature-specific Kernel builds consume about 39 seconds in CI #234.
Before changing the profile architecture, measure incremental rebuild cost,
artifact identity and the effect of feature unification. A runtime-selectable
validation profile could reduce repeated linking, but must not compile test-only
code or reserve test-only memory in a production image by default.

### D-03 — Runner setup cost

Host package installation consumed about 12.5 seconds. Evaluate a pinned
pre-provisioned CI container only if it preserves reproducible tool versions,
QEMU, xorriso, binutils, security updates and supply-chain review. Do not
replace transparent package installation with an unpinned convenience image.

### D-04 — Preserve full acceptance

Do not remove any of the nine QEMU profiles, memory-capacity fallback tests,
W^X checks, stack telemetry, dependency-license audit or exact-commit artifacts
for a timing improvement. Parallelize only after measuring runner contention,
cache duplication, artifact provenance and total cost.
