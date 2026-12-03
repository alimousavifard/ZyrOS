# ZyrOS 0.0.34 — Explicit physical-frame zeroing patch

## Base

This patch is based on the ZyrOS 0.0.33 source package after the maintainer
reported successful Build, ELF inspection, normal QEMU boot, controlled
exception, IST1 stack-switch, and CR3 rollback CI checks.

## Scope

- Add `FrameWindow::zero_fill`, using volatile byte stores over the complete
  exclusively borrowed HHDM frame window.
- Preserve the explicit allocator contract: allocation and reuse do not imply
  zeroed memory. Callers must clear frame contents before exposing them to
  less-trusted consumers.
- Extend the live QEMU test to seed every byte with `0xA5`, clear the frame,
  verify every byte is zero, retain bounds checks, and leave the frame clean.
- Require the zero-fill success markers in every normal and feature-specific
  QEMU run.
- Bump the package version and CI ISO artifact name to 0.0.34.

## Apply and verify

```bash
git status --short
git apply --check ZyrOS_0.0.34_frame_zeroing.patch
git apply ZyrOS_0.0.34_frame_zeroing.patch
git diff --check
bash -n scripts/build.sh scripts/make-iso.sh scripts/test-qemu.sh
```

Then commit and push the patch. Do not mark 0.0.34 complete until the exact
pushed commit passes Rust build, ELF inspection, normal QEMU boot, controlled
exception, IST1 stack-switch, and CR3 rollback tests.

## Verification boundary

The packaging environment has no Rust toolchain or QEMU. Patch applicability,
Git whitespace, shell syntax, and CI YAML parsing were checked here; Rust
compilation and hardware-style QEMU execution must be confirmed by GitHub
Actions on the exact pushed commit.

This milestone does not change CR3, active page tables, TLB state, interrupt
state, privilege level, or allocator zero-on-allocation behavior.
