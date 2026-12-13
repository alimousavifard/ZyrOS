# ZyrOS development efficiency baseline

- **Baseline:** CI #234, exact source `00279fc9d85cd194a615dd07106138a75169aa60`
- **Purpose:** optimize developer feedback time without removing correctness,
  security, dependency-governance or QEMU acceptance gates.
- **Status:** measurement baseline; no CI parallelization or test reduction is
  approved by this document.

## CI Run 49119570605 — K-04F2 acceptance and current build-cost observation

Exact source commit `d8ca3377e953639b5480c11596c438aa84432b6a` passed the complete
workflow. The captured job spans approximately **136.4 seconds** from runner
setup through post-job cleanup; the post-checkout timer spans approximately
**126 seconds**.

| Measurement | Observed |
|---|---:|
| Host tools install (`apt-get update` + install) | 24.33 sec |
| Nine feature-specific validation Kernel builds | 43.13 sec |
| Production Kernel build | 5.79 sec |
| ELF/resource inventory | 9.21 sec |
| Nine QEMU boot/test steps | about 7.2 sec |
| Python repository regressions | 341 tests in 0.74 sec |
| Memory Core host tests | 89 tests plus one compile-fail Doc Test |
| Telemetry Memory Core tests | 90 tests plus one compile-fail Doc Test |
| Hosted Platform tests | 33 tests |
| Dependency license audit | 86 packages; zero policy failures |

The two largest avoidable costs are host-tool installation and sequential
feature-specific Kernel builds. The next low-risk experiments are:

1. Use a version-pinned runner/container image with QEMU and xorriso preinstalled,
   or a verified package cache, to reduce repeated package-index and install
   work without changing tool versions.
2. Prototype a parallel matrix for the nine feature-specific validation builds
   and QEMU profiles, preserving each exact feature set, per-profile artifacts,
   serial/Debugcon contracts and the production build. Do not merge all features
   into one validation binary until mutually exclusive fault-injection paths
   have a proven runtime dispatch contract.
3. Profile the ELF/resource inventory script; it currently takes about 9.21 sec,
   materially more than the Python regression suite.

The production ELF remained **446,720 bytes**, with **1,421,312 allocated
NOBITS bytes** and a **1,805,775-byte PT_LOAD memory union**. The validation ELF
remained **563,720 bytes**, with **1,609,728 allocated NOBITS bytes** and a
**2,062,991-byte PT_LOAD memory union**. These match the K-04F1 resource
artifact, so K-04F2 produced no measured ELF-size or static-NOBITS regression.

The run retained 598 Stack observations, a 16,248-byte maximum observed
high-water and 49,032-byte minimum headroom. The CR3 rollback profile retained
512 candidate frames and passed its zero-failure post-resume audit. The 256 MiB
QEMU guest remains a test configuration, not a minimum-RAM support claim.

Quality debt remains open: the Kernel build emitted 58 warnings; Memory Core
Clippy emitted 31 library warnings and 58 test-target warnings (30 duplicates);
the Hosted Platform libraries emitted two warnings each. The compiler also
reported deprecated `AtomicUsize::fetch_update` uses and the ignored test-profile
`panic` setting. Both Clippy jobs passed, but no warning debt is considered
closed by this run.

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

## CI #235 follow-up

CI #235 accepted the static-workspace inventory on
`47a99f74d80e5cbf7d418b902d67923e8789158e`.

| Measurement | Observed |
|---|---:|
| Total workflow duration | 1 min 39 sec |
| Elapsed after checkout | 86 sec |
| Python repository regression suite | 208 tests in 1.107 sec |
| Kernel `target` at job end | 34 MiB |
| Hosted `platform/target` at job end | 357 MiB |

This is a second observation, not a stable timing guarantee. The Cargo cache
remained a non-exact restore. CI #236 then accepted the R-01C host-side
physical-memory report without adding work to the Kernel boot path.

## CI #236 acceptance observation

GitHub Actions run `48767814294` accepted source commit
`297a3e3f889b83a161424bd1faffdfccacef230e` in 1 min 40 sec; the single
Kernel/QEMU job completed in 1 min 36 sec. Five artifacts were produced,
including the ISO, boot diagnostics, full-source snapshot, dependency/license
report and resource-footprint report. The public run summary does not expose
step-level cache restore or per-profile timings, so no new cache-performance
claim is inferred from this run.

The R-01C collector adds 13 parser regressions and reconciles the exact CI #235
normal-boot log with 64,770 PMM frames, 55 Buddy zones and 15 runtime workspace
observations. The full 221-test Python repository suite passed against the
`297a3e3` source snapshot in the local replay. R-01C is accepted by exact-commit
CI #236.

## Candidate R-01D1 local validation

The cross-profile Stack report adds seven regression tests and reuses the
existing Stack telemetry parser/validator instead of duplicating validation
logic. The complete repository suite now passes **228/228** tests in 30.2 sec
in this local environment. Project metadata, Python compilation, Bash syntax,
workflow YAML parsing and `git diff --check` also pass. The current editing
environment has no Rust, Cargo, Rustfmt, Clippy or QEMU, so the candidate still
requires the exact-commit GitHub Actions gate before acceptance.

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
  static-workspace inventory. Physical-memory and cross-profile Stack reports
  are generated in CI after QEMU because the local `kernel` loop does not boot
  the nine QEMU profiles.

The CI #234 reference completed 199 Python regressions in 0.974 sec; the
current local suite has 228 tests and took 30.2 sec in this editing container.
These environments are not directly comparable. Keep the fast loop deterministic
and avoid adding Kernel builds or QEMU boots to it.

## Improvement backlog

### D-01 — Warning reduction and ratchet

1. Capture Clippy JSON diagnostics by crate and warning code.
2. Fix warnings in small, independently reviewable batches.
3. Add a baseline gate that rejects newly introduced warning IDs in touched
   crates.
4. Promote clean crates to `-D warnings`; do not flip the whole workspace at
   once while known warning debt remains.

### D-02 — Build-profile cost analysis

The nine feature-specific Kernel builds consumed about 39 seconds in CI #234.
CI Run `49028232128` later measured 58.37 seconds across ten release Kernel
build steps (one production build plus nine feature-specific validation builds);
the nine validation builds alone accounted for about 52.28 seconds. Before
changing the profile architecture, measure incremental rebuild cost, artifact
identity and the effect of feature unification. A runtime-selectable validation
profile could reduce repeated linking, but must not compile test-only code or
reserve test-only memory in a production image by default.

### D-03 — Runner setup cost

Host package installation consumed about 12.5 seconds in CI #234 and 14.63
seconds in CI Run `49028232128`. Evaluate a pinned pre-provisioned CI container
only if it preserves reproducible tool versions, QEMU, xorriso, binutils,
security updates and supply-chain review. Do not replace transparent package
installation with an unpinned convenience image.

### D-04 — Preserve full acceptance

Do not remove any of the nine QEMU profiles, memory-capacity fallback tests,
W^X checks, stack telemetry, dependency-license audit or exact-commit artifacts
for a timing improvement. Parallelize only after measuring runner contention,
cache duplication, artifact provenance and total cost.

### D-05 — Keep Python CLI regressions fast and source snapshots self-consistent

The Stack telemetry regression suite exercises the parser's real `main()` entry
point in-process for its input/validation cases. Keep a small number of explicit
subprocess smoke tests for the executable boundary (`sys.argv`, process exit
status and stdout/stderr), rather than launching a new Python interpreter for
every parser case. This is a test-harness optimization only: do not remove
validation cases or weaken parser assertions.

In the current audit container, the previous 33 subprocess-based Stack cases
took 33.835 seconds. The updated 35-case suite (the same validation cases plus
two explicit process-boundary smoke tests) took 2.956 seconds; the complete
286-test Python repository suite passed in 15.818 seconds. These are single-run
local observations, not CI performance guarantees.

The source ZIP packager must emit exactly one generated `SOURCE_MANIFEST.json`.
A stale tracked copy is excluded from the source-entry list because a generated
manifest cannot meaningfully hash itself. Validate every listed path, byte size
and SHA-256 against the bytes actually stored in the ZIP. The manifest must
continue to disclose the exact source commit and working-tree modifications.


## CI #242 acceptance observation

GitHub Actions #242 accepted exact source commit
`eb7ec8ed4101945cfc195fbbf256cf6baf51a504` in **2m 33s**; elapsed time after
checkout was **135 seconds**. The workflow restored approximately **99 MiB**
from the previous commit's Cargo cache using a restore-key match; the exact
commit cache key was not present. The restored archive transferred at about
159 MiB/s. End-of-job directories were 57 MiB for the Cargo registry, 34 MiB
for the Kernel `target` and 357 MiB for `platform/target`.

The run passed 256 Python repository regressions, 88 host memory-core tests plus
one compile-fail Doc Test, 33 hosted-platform tests, dependency governance for
86 packages with zero policy failures, strict Rustfmt, freestanding checks,
both Clippy jobs, Kernel/ELF/W^X/ISO checks and all nine QEMU profiles.

Quality debt remains visible rather than suppressed: Kernel builds emitted
53 warnings in the baseline profiles and 55 in the Buddy free-block capacity
fallback profile; memory-core Clippy and hosted-platform Clippy also retain
existing warning sets. Do not add broad `allow` attributes or remove validation profiles
to shorten the workflow. The immediate feedback-loop improvement is to keep
feature-specific compile errors covered by the nine explicit profile builds and
to add a warning ratchet for changed crates before promoting their clean
baseline to `-D warnings`.

The 135-second post-checkout duration is a single-run observation, not a
performance guarantee. The cache restore was a previous-commit cache hit, not
a cold build.


## CI #251 — D-05 exact-commit acceptance observation

GitHub Actions run [#251](https://github.com/alimousavifard/ZyrOS/actions/runs/49014469545)
completed successfully for exact commit
`8c52191df209f20a9a37bf22181612cf0e029ff2` in **1m 41s**. The run summary
shows one `Build kernel and boot-test in QEMU` job and six uploaded artifacts.
The workflow retains the complete validation chain, including the Python
regressions, metadata and dependency-policy checks, Rust formatting and build
checks, ELF/W^X and ISO validation, and all nine QEMU profiles. This accepts
D-05's test-runner and source-packaging changes at that commit.

The 101-second duration is a single-run observation. Do not attribute the full
difference from CI #242's 2m 33s to D-05 without comparing cache-hit state,
runner setup and per-step timings from both runs. The public run summary does
not expose the detailed artifact contents used for stack and resource
measurements; do not copy prior-run telemetry values into this run's record.


### D-06 — Pin the Rust toolchain and close Kernel lint coverage

The CI workflow currently installs the moving `stable` channel and records the
resolved `rustc` version in the Cargo cache identity. That is useful telemetry,
but it does not make builds reproducible across future workflow runs. Pin the
exact Rust release in `rust-toolchain.toml` and CI, then update it only through
a dedicated, reviewable toolchain change that records the compiler and Cargo
versions.

CI currently runs Clippy for `zyros-memory-core` and the hosted platform, while
the freestanding Kernel is built, ELF-audited and boot-tested but is not itself
a Clippy target. Add Kernel Clippy coverage first as a visible warning baseline,
including the feature-gated Buddy experiment, then introduce a touched-code
warning ratchet. Do not use blanket `allow` attributes or `-D warnings` until
the existing Kernel warning debt has been measured and reduced. Keep the nine
QEMU profiles as the runtime acceptance layer; Clippy is complementary, not a
replacement.

## CI #49028232128 — K-04E1 acceptance and build-cost observation

GitHub Actions Run `49028232128` accepted exact source commit
`49d77ee7ea1101d40dbfba8665e2a8e073717e26` in approximately **2m 00s**; the
workflow's own post-checkout timer recorded approximately **113 seconds**.
The run passed 303 Python repository regressions in 0.799 seconds, both
Memory Core test configurations and Doc Tests, 33 Hosted Platform tests,
the 86-package dependency-license audit, strict Rustfmt, freestanding checks,
both Clippy jobs, Kernel/ELF/W^X/ISO and all nine QEMU profiles.

Step-level timings show the current dominant cost is still repeated Kernel
compilation, not Python or QEMU execution:

| Measurement | Observed |
|---|---:|
| Host tool installation | 14.63 sec |
| Production + nine validation Kernel builds | 58.37 sec |
| Nine validation Kernel builds only | 52.28 sec |
| Nine QEMU boot/test steps | 11.48 sec |
| Python repository regressions | 303 tests in 0.799 sec |
| Overall workflow wall-clock | about 120 sec |
| Elapsed after checkout | about 113 sec |

The nine profiles remain compile-time-distinct, especially the four separate
capacity-fault-injection builds. Do not collapse them into one binary without
proving that each fault-injection path still exercises the real final ownership
boundary and that the production ELF excludes validation-only code and
workspaces. The next safe experiment is a measured prototype with byte-for-byte
artifact identity and all nine serial/Debugcon acceptance contracts preserved;
do not change the production build or remove profiles to chase a timing target.

The run also revalidated R-01D5 telemetry: PMM peak 517 frames, Buddy peak 15
frames, peak occupied Buddy free-block slots 58, and 512 PMM frames retained
in the test-only CR3 rollback final snapshot. Stack reporting covered 598
phase observations, with 16,696 bytes maximum observed high-water and 48,584
bytes minimum headroom. The QEMU guest uses 256 MiB as a test configuration;
this is not a minimum-RAM support claim.

Quality debt remains explicit: Kernel build emitted 58 warnings; Memory Core
Clippy emitted 31 library warnings and 58 test-target warnings (30 duplicates);
the two Hosted Platform libraries emitted two warnings each. The jobs passed,
but no warning debt is considered closed by this run.


## CI #49066270803 — K-04E2 acceptance and build-cost observation

GitHub Actions Run `49066270803` validated exact source commit
`e0dcf99cfa87fe8e7980e364528ba03291d10fe7`. The captured workflow logs show
the complete single-job pipeline finishing its test, build, nine QEMU-profile,
resource-report and six artifact-upload stages. The wall-clock span from runner
setup to the end of post-job cleanup was approximately **137 seconds**; the
workflow's post-checkout timer span was approximately **131 seconds**.

The run passed 312 Python repository regressions in 0.775 seconds; host Memory
Core (89 tests plus one compile-fail Doc Test); telemetry Memory Core (90 tests
plus one compile-fail Doc Test); 33 Hosted Platform tests; the 86-package
dependency-license audit with zero policy failures; strict Rustfmt for both
workspaces; freestanding Memory Core checks; both Clippy jobs; Kernel release
build; ELF inventory and W^X checks; ISO generation; and all nine QEMU profiles.

| Measurement | Observed |
|---|---:|
| Host package installation | 22.51 sec |
| Production + nine validation Kernel builds | 68.00 sec |
| Nine QEMU boot/test profiles | 10.08 sec |
| Ten ISO build steps | 2.31 sec |
| Python repository regressions | 312 tests in 0.775 sec |
| Dependency-license audit | 86 packages; zero policy failures |
| Overall workflow wall-clock | about 137 sec |
| Elapsed after checkout | about 131 sec |
| Uploaded artifacts | 6 |

The repeated feature-specific Kernel builds remain the dominant controllable
cost: the ten measured build steps account for about half of the workflow's
post-checkout interval. Do not remove or merge the nine QEMU profiles to reduce
this cost. Any unified validation-kernel experiment must preserve each
compile-time fault-injection path, exact artifact provenance, production ELF
exclusion of validation-only code/workspaces, and all nine independent serial
and Debugcon acceptance contracts.

The cross-profile Stack report recorded 16,552 bytes maximum observed
high-water and 48,728 bytes minimum headroom, an improvement of 144 bytes over
the previous K-04E1 report's 16,696-byte maximum high-water and 48,584-byte
minimum headroom. The report covers the current Bootstrap Stack checkpoints
only; it does not prove future IST, per-CPU, thread or user-stack requirements.

The production ELF file size was 445,792 bytes, PT_LOAD memory union was
1,805,527 bytes, and allocated NOBITS remained 1,421,312 bytes. Relative to
K-04E1, `run_after_boot_info` decreased from 73,459 to 68,736 bytes while the
extracted `buddy_commit` function measured 6,481 bytes. The total `.text`
section increased by 1,392 bytes; this is a source-organization improvement,
not a claim that total code size decreased. The 1 MiB Buddy free-block
workspace and 64,952-of-65,536 source-derived slot requirement remain
unchanged; no capacity reduction is authorized by this run.

Quality debt remains visible: the Kernel build emitted 58 warnings; Memory
Core Clippy emitted 31 library warnings and 58 test-target warnings (30
duplicates); the two Hosted Platform libraries emitted two warnings each.
All jobs passed, but no warning debt is considered closed by this run.
The moving `stable` Rust channel is still configured even though this run
resolved to Rust 1.100.1; pinning the toolchain remains a separate D-06 task.


## CI Run 49135534940 — K-04F3 formatting-only stop

The exact source commit `299df91de1ba1d4f3cf974dba920768a28893c23`
passed all **349 Python repository regressions**, project metadata and Git
whitespace validation. The Kernel workspace strict Rustfmt gate then failed
on formatting differences in `cr3_retention_audit.rs` and import ordering in
`cr3_rollback.rs`; Hosted Platform Rustfmt passed. The workflow stopped before
license resolution, host tests, Clippy, Kernel/ELF/W^X builds, ISO generation
and QEMU. This run is therefore not a runtime or build acceptance and is not
included in full-workflow timing comparisons. The correction candidate applies
only the exact formatting changes reported by the CI Rustfmt diff.
