# ZyrOS 0.0.29 — TSS audit and QEMU diagnosis correction

## Base revision

This follow-up patch is based on the complete 0.0.29 candidate source tree.

Expected base tree: `af65df7b6ae4298010ddc6b829bb4eefaf62d9ec`

Before applying, run:

```bash
git status --short
git rev-parse HEAD^{tree}
```

The tree hash must match exactly and the working tree must be clean. If it
differs, do not force-apply the patch; provide the current commit and diff so
the changes can be reconciled safely.

## Diagnosis addressed

The latest uploaded QEMU diagnostics show:

```text
TR=0x38
GDTR.base=0xffff8000000193f8
GDTR.limit=0x47
TSS descriptor low=0x00008b0000000000
TSS descriptor high=0x0000000000000000
```

The raw GDT slot is a busy descriptor with base=0 and limit=0. More
importantly, the official Limine machine-state contract for base revision 5+
guarantees that TR is loaded with cached base=0 and limit=0 and that no TSS is
present. The previous code incorrectly treated the GDT slot as a real TSS and
and rejected the zero effective limit before any TSS backing memory or I/O-map
field was read. The correction relies on the protocol guarantee, not on a
particular GDT slot encoding.

The correction verifies the bootloader-updated base-revision tag and follows
the protocol guarantee directly: for revision 5+, TR is loaded with cached
base=0 and limit=0 and no TSS is present. It does not interpret or dereference
the GDT slot as a TSS. The active GDT is still reserved until replaced. The
strict descriptor decoder remains available for older protocol revisions.

The kernel remains ring 0, uses exception gates with IST=0, and keeps IF clear.
It must install a ZyrOS-owned GDT/TSS before any future CPL3 transition or
non-zero IST use.

## Files changed

- `src/arch/x86_64/activation.rs`
  - Follow the Limine base-revision-5+ no-TSS machine-state guarantee.
  - Add pure tests for the protocol revision boundary.
  - Retain strict effective-limit and I/O-map validation for real TSS descriptors.
  - Avoid dereferencing a GDT TSS slot under the Limine no-TSS contract; retain strict decoding for real-TSS paths.
- `src/main.rs`
  - Verify Limine base-revision acknowledgement using volatile reads of the
    bootloader-updated tag.
  - Verify the bootloader's base-revision acknowledgement and print the loaded revision.
- `scripts/test-qemu.sh`
  - Report explicit kernel failure markers before later missing-success checks.
  - Check the bootstrap-stack marker at its actual point in the boot sequence.
- `docs/*`, `PACKAGE-INFO.txt`
  - Record the correction and keep 0.0.29 acceptance pending.

## Apply and verify

```bash
git apply --check ZyrOS-0.0.29-LIMINE-NO-TSS-FIX.patch
git apply ZyrOS-0.0.29-LIMINE-NO-TSS-FIX.patch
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
Recognize Limine base-revision-5 no-TSS state
```

## Verification status

Static checks only in the current analysis environment. Rust compilation,
ELF inspection, and QEMU execution are not claimed because the Rust toolchain
and QEMU are unavailable here. GitHub Actions remains the acceptance gate.
