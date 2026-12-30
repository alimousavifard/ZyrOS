# Development guide

## 1. Supported environment

The supported and CI-matched development environment is Ubuntu 24.04,
including WSL2 and the repository Dev Container.

Required host tools:

- Rust stable via rustup, including `rustfmt` and `clippy`;
- `x86_64-unknown-none` and `x86_64-unknown-linux-gnu` Rust targets;
- `binutils` (`readelf`, `nm`) and `file`;
- `make`, `curl`, `tar`, `sha256sum`;
- `xorriso`;
- `qemu-system-x86_64`;
- Python 3.11 or newer.

The repository currently selects the moving `stable` Rust channel in
`rust-toolchain.toml`. CI records the exact `rustc` and Cargo versions used by
each run. A date-based toolchain pin is deferred until the compiler version from
the accepted baseline has been captured and deliberately validated; do not
silently change the toolchain as part of an unrelated Kernel change. Limine
binaries are downloaded by `scripts/fetch-limine.sh` from a pinned release and
verified against a SHA-256 digest. They are not committed.

## 2. Initial setup

```bash
rustup toolchain install stable --profile minimal --target x86_64-unknown-none
rustup target add --toolchain stable x86_64-unknown-linux-gnu
rustup component add --toolchain stable rustfmt clippy
```

Install the host packages listed above using the package manager for your
Linux distribution. The Dev Container definition is in `.devcontainer/`.

## 3. Kernel build

Run from the repository root:

```bash
bash scripts/build.sh
bash scripts/make-iso.sh
```

The default target is `x86_64-unknown-none`. The kernel ELF is written to
`target/x86_64-unknown-none/release/zyros-kernel`; the normal ISO is written to
`build/zyros.iso`.

PowerShell users may use `scripts/build.ps1` for the Rust kernel build. ISO
creation and QEMU tests currently use Linux shell scripts; WSL2 is the
recommended Windows path.

## 4. Tests and reproducible dependency resolution

### Platform-neutral memory core

```bash
cargo test --locked -p zyros-memory-core --target x86_64-unknown-linux-gnu
cargo check --locked -p zyros-memory-core --target x86_64-unknown-none
```

### Device model (D-01)

```bash
cargo test --locked -p zyros-device-model --target x86_64-unknown-linux-gnu
cargo check --locked -p zyros-device-model --target x86_64-unknown-none
```

### Hosted platform contracts

The hosted workspace is separate from the freestanding Kernel workspace and
has its own tracked `platform/Cargo.lock`. Confirm that the lockfile remains in
the Git index and validate it without modifying dependency resolution:

```bash
git ls-files --error-unmatch platform/Cargo.lock
cargo metadata --manifest-path platform/Cargo.toml --locked --format-version 1
cargo test --manifest-path platform/Cargo.toml --workspace --locked --target x86_64-unknown-linux-gnu
```

Run `bash scripts/generate-platform-lock.sh` only when a deliberate manifest or
dependency change requires regenerating the hosted lockfile. Review the complete
lockfile diff and rerun the dependency-license audit before accepting it. CI
validates the committed lockfile with `--locked` and uploads the dependency-
license report as `zyros-platform-lock-and-license-report` plus the full-source
snapshot as `zyros-c1-3-18-full-source-with-platform-lock`.

### Dependency license audit

```bash
python3 scripts/check_cargo_licenses.py
```

The audit reads resolved metadata from all locked workspaces (kernel, hosted platform, userspace) and applies
`license-policy.toml`. Missing, malformed, copyleft, or unrecognized license
expressions fail closed and require manual review. The report is written to
`build/dependency-license-report.txt`.

### Kernel and QEMU

```bash
ZYROS_SCENARIO=demo bash scripts/build.sh
bash scripts/make-iso.sh
bash scripts/test-qemu.sh
python3 scripts/test_storage_failures.py build/zyros.iso
```

The above sequence selects the fixed Node v0 replay at compile time. To
test the default serial path and independent power controls, run

```bash
ZYROS_SCENARIO=serial bash scripts/build.sh
bash scripts/make-iso.sh
python3 scripts/test_serial_runtime.py
python3 scripts/test_quota_guest.py
bash scripts/test-runtime-actions.sh
```

#### COM1 fault checks (ZYR.02.01)

The runtime action script also runs the host UART tests and boots the same
diagnostic shutdown ISO twice with no serial device, NIC or data disk.
The second guest uses a QEMU debug port at 0x3fd returning zero to model
a stuck line-status register. Inspect `com1-absent.debug` and
`com1-stalled.debug` in the printed evidence directory. Expect exactly
one `COM1_UNAVAILABLE` or `COM1_TX_TIMEOUT` warning respectively on port
0xe9, then runtime live, done and debug exit (33). A normal serial boot
afterwards should again accept operator input.

The single BSP checks for TX readiness before and after setup and before
each transmission. The 65,536-read limit bounds polling work without a
clock. An all-ones status on TX or RX is treated as an unavailable port.
Either fault disables both directions until reboot. The ring still drains
and counts admitted bytes, but undeliverable output is discarded. The UART
reports a fixed marker. If the runtime orchestrator subsequently halts,
debugcon also records its kernel failure class without the numeric detail
or serial payload. The UART latches a single
fault byte with no heap allocation. The native inventory reads that
byte without I/O. A floating bus reports `com1:absent/0`, a timeout
reports `com1:failed/0`, and neither advertises console capabilities.
The compact health summary omits offline COM1. The healthy case keeps
its existing output. Callers constructing `NativeFacts` must supply
`console_health`.

These checks use scripted shutdown input. A production boot without COM1
has no interactive fallback yet. Restore the UART and reboot for console
access. The QEMU markers do not establish physical display support.

#### Quotas and serial interaction

`test_quota_guest.py` (TEST-02, ADR-114) drives the
storage quotas to their exact boundary in the guest
(32 writes / 128 reads per 1024-tick window, classed
`note: busy` refusals, recovery after rollover). The
stability suites (`scripts/stability-suites.sh`,
semantic verdict since TEST-01) are likewise
wall-clock local proofs, not CI.

The serial test waits for service startup, writes and reads a note,
idles past the old 1,024-tick validation bound, answers a late
`health`, absorbs a command burst past 1,024 dispatches, then
requests shutdown (ADR-098: production has no tick/dispatch cap;
only the demo validation scenario is bounded). Set
`ZYROS_SERIAL_IDLE_SECONDS` for a longer idle long-run. Interactive
serial input may be sent at any time; the boot idles until a
`shutdown` or `reboot` command.
The power controls build separate shutdown and reboot images. Rebuild the
desired scenario before making another ISO from the shared Cargo target.
Only the demo requires a gateway exchange when a supported NIC is present.

The default `scripts/build.sh` build is the non-validation kernel: it does
not compile the one-shot Buddy page-table experiment or reserve its 136 KiB of
test workspaces. To build the dedicated validation experiment locally:

```bash
cargo build --locked --release --features qemu-buddy-page-table-test
ZYROS_EXPECT_BUDDY_PAGE_TABLE_TEST=1 \
  bash scripts/check-elf-segments.sh target/x86_64-unknown-none/release/zyros-kernel
```

The specialized CI features (`qemu-exception-test`, `qemu-ist-test`,
`qemu-cr3-rollback-test`, `qemu-hhdm-nx-rollback-test` and the four Buddy
capacity-fallback features) include `qemu-buddy-page-table-test` as a feature
dependency. The normal QEMU profile intentionally runs without that experiment;
the eight specialized profiles must retain it.

R-01D5 allocator telemetry is enabled only in QEMU validation builds. To test
the instrumented memory core on the host and check its freestanding build:

```bash
cargo test --locked -p zyros-memory-core --features qemu-runtime-memory-telemetry --target x86_64-unknown-linux-gnu
cargo check --locked -p zyros-memory-core --features qemu-runtime-memory-telemetry --target x86_64-unknown-none
```

To build the normal boot path with telemetry but without the Buddy page-table
experiment:

```bash
ZYROS_SCENARIO=demo cargo build --locked --release --features qemu-runtime-memory-telemetry
```

This is a QEMU validation image, not the default production image. The default
`bash scripts/build.sh` build leaves the feature disabled. Specialized Buddy
validation features enable telemetry transitively through
`qemu-buddy-page-table-test`. Set `QEMU_EXPECT_RUNTIME_ALLOCATOR_TELEMETRY=1`
when running `scripts/test-qemu.sh` to require PMM and Buddy telemetry markers.
After all nine profile logs are available, collect the report with
`scripts/runtime_allocator_telemetry.py`; CI publishes JSON and Markdown
artifacts. See [RESOURCE_RUNTIME_ALLOCATOR_TELEMETRY.md](RESOURCE_RUNTIME_ALLOCATOR_TELEMETRY.md)
for counter semantics and limitations.

### Focused local feedback loops

Use the narrowest local validation mode relevant to the change:

```bash
bash scripts/dev-check.sh fast    # Python regressions, metadata, Rustfmt, whitespace
bash scripts/dev-check.sh host    # fast + host/freestanding/platform tests and Clippy
bash scripts/dev-check.sh kernel  # fast + release build, ELF/W^X, ELF footprint and static-workspace reports
```

These modes shorten iteration by avoiding unrelated build/test groups. They
are not substitutes for the full CI workflow, ISO generation, all nine QEMU
profiles, dependency governance or exact-commit acceptance. Keep all mandatory
security and correctness gates in CI.

After a QEMU boot, the PERF-12 regression gate (ADR-117)
compares the log's `[RT-PERF]`/`[RT-PHASE]` count metrics
against `docs/perf-baseline.json`:

```bash
python3 scripts/perf_gate.py build/qemu-normal-serial.log  # validation demo
python3 scripts/perf_gate.py build/runtime-serial.log      # serial production
```

It is local/manual until wired into CI; thresholds were
calibrated on one host's QEMU (see the baseline file).

The `kernel` mode also runs `scripts/resource_workspace_inventory.py` against
the complete `nm` symbol output and `docs/resource-workspaces.json`. The
inventory checks registered capacities and rejects unregistered BSS/data
symbols at or above the configured 4 KiB review threshold. It measures static
symbol capacity only; it does not measure live occupancy.

#### Deterministic QEMU test shutdown

The QEMU test runner observes a profile-specific terminal serial/debug-console
marker and then requests a graceful QEMU shutdown over the QMP Unix socket.
The marker only triggers emulator shutdown; it does not determine test success.
After QEMU exits with status zero, `scripts/test-qemu.sh` still validates the
complete profile-specific serial and debug-console acceptance contract.
`QEMU_TEST_TIMEOUT_SECONDS` remains a fail-closed watchdog: a missing terminal
marker or a QEMU process that does not accept the QMP shutdown request fails
the test.

The `scripts/qemu_qmp.py` client performs the QMP capability handshake before
issuing `quit`. Its protocol behavior is covered by
`tests/test_qemu_qmp.py`.

#### CI Cargo cache

CI caches Cargo registry sources, Git checkouts, and both workspace target
directories. Cache keys include the runner OS, installed `rustc` version,
both lockfiles, and the commit SHA. Restore prefixes permit reuse when only
source files change; Cargo still validates fingerprints and recompiles stale
artifacts. A cache hit never replaces `--locked`, Rustfmt, Clippy, build,
ELF, or QEMU validation.

## 5. Formatting and linting

Both workspaces are checked independently:

```bash
cargo fmt --all -- --check
cargo fmt --manifest-path platform/Cargo.toml --all -- --check
cargo clippy --locked -p zyros-memory-core --all-targets --target x86_64-unknown-linux-gnu
cargo clippy --manifest-path platform/Cargo.toml --workspace --all-targets --locked --target x86_64-unknown-linux-gnu
```

Formatting is a required CI gate. Clippy runs in CI to establish and expose the
warning baseline; warnings are not yet promoted to `-D warnings`. Do not hide
or suppress a warning without understanding its cause. A later ADR will set
the deny-level policy after the current baseline has been reviewed.

## 6. Resource-efficiency workflow

Resource optimization is cross-cutting and measurement-led. Before changing a
memory allocator, static workspace, cache, page size, service lifecycle, model
placement or I/O path:

1. Read [RESOURCE_EFFICIENCY.md](RESOURCE_EFFICIENCY.md) and the relevant ADR.
2. Record the exact base commit, toolchain, build profile, QEMU/hardware
   configuration and workload.
3. Capture a baseline and a candidate measurement under the same conditions.
4. Separate file size, loaded memory, BSS, fixed reservations, allocator
   metadata, boot peak, steady-state use and reclaimable memory.
5. Record CPU/latency, I/O, network or energy effects when the change can move
   cost into those dimensions.
6. Run correctness, pressure, fallback, rollback and security tests. A lower
   resource number does not waive any existing acceptance gate.
7. For a system-significant subsystem or workload, review its Resource Budget
   Contract: owner, scope, resource dimensions, minimum safe working set,
   target, hard/soft maximum, emergency reserve, enforcement, pressure response
   and recovery.
8. Check aggregate and hierarchical limits, child-workload/Agent quota bypass,
   starvation, priority inversion and admission behavior where applicable.
9. For adaptive or AI-assisted changes, verify deterministic policy approval,
   stale-telemetry fallback, hysteresis, cooldown and rate limits. AI must not
   receive direct Kernel resource or security authority.
10. Bound and review telemetry overhead and data exposure.

Useful current inspection commands include:

```bash
readelf -lW target/x86_64-unknown-none/release/zyros-kernel
size -A target/x86_64-unknown-none/release/zyros-kernel
nm -S --size-sort target/x86_64-unknown-none/release/zyros-kernel
```

After a release build, generate the same read-only ELF inventory used by CI:

```bash
python3 scripts/resource_footprint.py \
  --elf target/x86_64-unknown-none/release/zyros-kernel \
  --linker-map target/x86_64-unknown-none/release/zyros-kernel.map \
  --output-dir build/resource-footprint \
  --source-commit "$(git rev-parse HEAD)" \
  --ci-run-id local \
  --toolchain "$(rustc --version)" \
  --target-triple x86_64-unknown-none \
  --build-profile release \
  --qemu-guest-ram-mib 256
```

CI uploads the JSON/Markdown reports, raw `readelf`/`nm` output and linker map
as `zyros-resource-footprint-baseline`. R-01C adds physical-memory accounting
from the normal QEMU serial log. R-01D1 adds a cross-profile Bootstrap Stack
high-water report using all nine serial logs; see
[RESOURCE_STACK_HIGH_WATER.md](RESOURCE_STACK_HIGH_WATER.md). ELF file size,
`PT_LOAD` ranges, allocated sections, physical frames and symbol rankings are
separate views; never add them together. Allocator peak-concurrent occupancy
remains unavailable until a separately reviewed instrumentation phase.

These inspect ELF segments, sections and symbols; they do not by themselves
measure total runtime RAM. The current QEMU runner uses a 256 MiB guest. It does
not yet establish a minimum-RAM target or a constrained-memory support matrix.
R-01 on the roadmap will establish the baseline before allocator capacities,
Stack sizes or paging policy are changed.

Do not use a single CI duration, cache-directory size, ISO size, HHDM mapped
range or Stack headroom value as a substitute for a complete resource
measurement. Preserve security and recovery invariants even when they cost
memory or execution time.

## 7. Change workflow

1. Start from the exact latest accepted or explicitly selected baseline commit.
2. Create a dedicated branch for one coherent change.
3. Read the relevant ADR, current status and subsystem implementation.
4. Keep Kernel and hosted platform workspaces separate.
5. Add focused tests and update documentation when behavior or status changes.
6. Run metadata, whitespace, host, build, ELF, ISO and relevant QEMU checks.
7. Inspect diagnostics; do not rely on a green compile alone.
8. Update `STATUS.md`, `ROADMAP.md` and relevant ADRs.
9. Sign off commits with `git commit -s` according to the root `DCO`.
10. Push and wait for CI on the exact commit.

## 7. Repository hygiene

Do not commit generated patch files, per-run repair bundles, per-version ZIP
guides, build outputs, ISO images, QEMU logs, downloaded Limine binaries,
credentials, private keys, tokens, `.env` files, or duplicate canonical docs.

Run before committing:

```bash
git status --short
git diff --check
python3 -m unittest discover -s tests -p 'test_*.py' -v
python3 scripts/check-project-metadata.py
```

The metadata checker uses `git ls-files --cached -z` in a Git checkout and a
pruned filesystem fallback for source-only ZIPs. It excludes `.git` metadata
without hiding tracked generated artifacts.

## 8. Full-source ZIP handling

A full-source ZIP is a distribution snapshot, not a replacement for a Git
working tree. Extract it into a clean directory, preserve `.git` in an existing
clone, review the file list, and never overwrite a dirty working tree.

## 9. Acceptance and reporting

The AD-07 userspace workspace builds standalone with
`bash scripts/build-userspace.sh` (explicit `RUSTFLAGS`, because the root
`.cargo/config.toml` carries kernel-only flags); the kernel `build.rs`
also builds and embeds `zyros-hello` as image 11 in every non-isolated
runtime build, so no CI step change is needed.

Report only tests that actually ran. Distinguish source/static checks, host
unit tests, freestanding compilation, ELF validation, ISO generation, each
QEMU profile, dependency license audit, and exact-commit GitHub Actions result.
A feature is not accepted merely because it compiles or an ISO was uploaded.


## Rust formatting policy

All independent Cargo workspaces (kernel, hosted platform, userspace) are
required to pass strict formatting checks in CI:

```bash
bash scripts/format-rust-workspaces.sh --check
```

The one-time formatting bootstrap has been completed in the C1.3.12 source
snapshot. The formatted files must be committed before this strict check is
enabled. CI must not silently rewrite source files; local contributors may run
`bash scripts/format-rust-workspaces.sh --bootstrap` deliberately when
formatting changes are intended, then review and commit the resulting diff.


## 5. CI performance diagnostics

The CI workflow records the Cargo cache result, exact `rustc` and Cargo
versions, cache/build directory sizes, each QEMU profile's elapsed runtime,
QMP shutdown result, QEMU exit status, acceptance result, and total
post-checkout wall-clock time in the GitHub Actions job summary. Because
`GITHUB_STEP_SUMMARY` is isolated per step, each QEMU runner writes a compact
result to a shared `RUNNER_TEMP` TSV and the always-run finalizer renders one
consolidated table through `scripts/render-qemu-summary.sh`. Results are
recorded on both success and failure, and skipped profiles are shown explicitly
when an earlier step fails. The renderer and early-failure recording behavior
are covered by `tests/test_qemu_summary.py`.

The `actions/cache` `cache-hit` output identifies an exact cache-key match.
A `false` result does not distinguish a restore-key match from a complete
miss; the summary therefore labels it `non-exact-or-miss` rather than claiming
a restore-key hit. An empty output is labelled `miss-or-unset`. Do not infer a
cache hit from a short workflow duration. Review
the cache status and per-step timing data from the exact run. The workflow
currently keeps a single job because accepted CI #176 completed in 1m 35s
(1m 31s for the build-and-boot job); split independent jobs only when measured
stage timings show that parallel execution will reduce wall-clock time after
accounting for duplicated setup and artifact transfer.
