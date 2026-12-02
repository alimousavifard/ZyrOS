# ZyrOS 0.0.3 — CPU exception diagnostics patch

This patch is based on the ZyrOS 0.0.2 source snapshot and the memory-map patch previously shared in this conversation. It adds a small x86-64 IDT for CPU exception vectors 0-31 and a separate QEMU test build that deliberately triggers `INT3` (vector 3).

Because the live GitHub branch could not be fetched in this preparation environment, review the resulting Git diff against your current `main` branch before committing. The patch is intended as an overlay on the successful 0.0.2 source.

## Included changes

- `Cargo.toml`: bump kernel package version to 0.0.3 and add the `qemu-exception-test` feature.
- `src/arch/x86_64/exceptions.rs`: 16-byte-aligned IDT, exception gates, assembly stubs, normalized exception frame, serial diagnostics, and early CR2 capture for page faults.
- `src/arch/x86_64/mod.rs`: export the exception module.
- `src/main.rs`: install the IDT after serial initialization and add the feature-gated INT3 test.
- `scripts/make-iso.sh`: allow `KERNEL_PATH`, `ISO_ROOT`, and `ISO_OUTPUT` overrides so CI can build a second test ISO without replacing the normal ISO. The script refuses to delete an ISO root outside `build/`.
- `scripts/test-qemu.sh`: support separate normal and exception QEMU tests and separate logs.
- `.github/workflows/ci.yml`: run both QEMU tests, preserve ISO and diagnostics artifacts after test failures, and update `upload-artifact` to v6 (Node.js 24 runtime).
- `README.md`, `docs/ARCHITECTURE.md`, `docs/ROADMAP.md`: document the milestone and its limitations.

## Apply in the repository root

Extract this ZIP into the root of the current ZyrOS checkout, preserving paths. Review the diff before committing:

```bash
unzip -o ZyrOS-v0.0.3-cpu-exceptions-patch.zip -d .
git diff --stat
git diff -- .github/workflows/ci.yml src/main.rs src/arch/x86_64/exceptions.rs
```

Then commit and push:

```bash
chmod +x scripts/test-qemu.sh scripts/make-iso.sh
git add Cargo.toml README.md docs .github/workflows/ci.yml src/main.rs src/arch/x86_64/mod.rs src/arch/x86_64/exceptions.rs scripts/make-iso.sh scripts/test-qemu.sh
git update-index --chmod=+x scripts/test-qemu.sh scripts/make-iso.sh
git commit -m "Add minimal CPU exception handling"
git push origin main
```

## CI acceptance criteria

1. The ordinary kernel still boots and reaches the normal boot-complete marker.
2. A separate build with `--features qemu-exception-test` triggers `INT3`.
3. The exception test reports vector 3 with a zero error code and the expected handler-complete marker.
4. The normal bootable ISO is uploaded as `zyros-0.0.3-iso`, even if the exception test fails.
5. Both QEMU test logs are uploaded even if a test fails.

## Deliberate limits of 0.0.3

- This is not a general interrupt subsystem. External interrupts remain disabled.
- Only IDT vectors 0-31 are populated.
- The active CS selector and bootloader-provided GDT are reused; ZyrOS does not install a new GDT or TSS.
- There is no dedicated IST stack for double-fault handling yet.
- Exceptions are diagnostic and fatal: the handler reports state and halts; it does not recover or resume execution.
- The automated exception test currently exercises the no-error-code `INT3` path. Error-code paths are implemented according to x86 exception vector definitions but are not yet separately exercised by CI.

## Validation performed in the preparation environment

- Shell syntax checks: passed.
- Cargo.toml TOML parse and feature check: passed.
- Workflow YAML parse: passed.
- Exception assembly extracted from the Rust `global_asm!` block and assembled with Clang for x86-64: passed; 32 vector stubs plus the common entry symbol were present.
- Normal and exception QEMU test-script branches were exercised with a fake QEMU executable: passed.
- Rust compilation and real QEMU boot were not run in this preparation environment; GitHub Actions is the acceptance test.

`actions/upload-artifact@v6` uses Node.js 24 and requires a runner version of at least 2.327.1. GitHub-hosted `ubuntu-24.04` runners satisfy the intended hosted-runner setup; self-hosted runners would need to be checked separately.
