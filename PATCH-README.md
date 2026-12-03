# ZyrOS 0.0.29 — TSS audit and QEMU diagnosis correction

## Base revision

This follow-up patch is based on the complete 0.0.29 candidate source tree.

Expected base tree: `24fa4f9aadfeaea6468b810e16ddd0d54adf381c`

Before applying, run:

```bash
git status --short
git rev-parse HEAD^{tree}
```

The tree hash must match exactly and the working tree must be clean. If it
differs, do not force-apply the patch; provide the current commit and diff so
the changes can be reconciled safely.

## Diagnosis addressed

The uploaded QEMU diagnostics show that boot reached the active TSS audit.
The pure descriptor contract test passed, then runtime inspection failed with
`active TSS descriptor has an invalid limit`.

The old decoder used the same `InvalidLimit` error both when G (4-KiB
granularity) was set and when the effective limit was genuinely smaller than
the required 104-byte long-mode TSS. The uploaded diagnostics do not include
the raw descriptor words, so they cannot tell which branch fired. The patch
now applies the G-bit effective-limit semantics, logs the raw descriptor words,
and continues to reject a genuinely undersized descriptor. It also validates
reserved descriptor bits, validates the I/O-map base only after checking its
mapping, and bounds the reserved backing range to the fixed TSS plus the
8,192-byte I/O-permission bitmap and a conservative 8-byte guard word, subject
to the effective descriptor limit.

The QEMU harness also checked the bootstrap-stack success marker before the
kernel reached that later stage. It now reports explicit kernel failure
markers first and checks the stack marker in the correct stage order.

## Files changed

- `src/arch/x86_64/activation.rs`
  - Correct effective-limit handling for G=0/G=1.
  - Validate reserved TSS descriptor bits.
  - Validate and bound the TSS I/O-permission bitmap plus an 8-byte guard word.
  - Add pure tests for granular limits and I/O-map range calculations.
  - Emit raw TSS descriptor words for future diagnostics.
- `src/main.rs`
  - Print TR, GDTR, IDTR, and decoded TSS backing details.
- `scripts/test-qemu.sh`
  - Report explicit kernel failure markers before later missing-success checks.
  - Check the bootstrap-stack marker at its actual point in the boot sequence.
- `docs/*`, `PACKAGE-INFO.txt`
  - Record the correction and keep 0.0.29 acceptance pending.

## Apply and verify

```bash
git apply --check ZyrOS-0.0.29-TSS-CI-FIX.patch
git apply ZyrOS-0.0.29-TSS-CI-FIX.patch
git diff --check
bash -n scripts/build.sh scripts/make-iso.sh scripts/test-qemu.sh
bash scripts/build.sh
bash scripts/make-iso.sh
bash scripts/test-qemu.sh
```

Push the correction on the existing 0.0.29 development line. Do not mark the
milestone complete until the exact pushed commit passes the complete GitHub
Actions workflow, including normal and controlled-exception QEMU tests.

## Suggested commit message

```text
Fix TSS descriptor audit and QEMU failure reporting
```

## Verification status

Static checks only in the current analysis environment. Rust compilation,
ELF inspection, and QEMU execution are not claimed because the Rust toolchain
and QEMU are unavailable here. GitHub Actions remains the acceptance gate.
