# ZyrOS 0.0.31 — Address-space activation readiness patch

## Exact base revision

This patch is based on the accepted ZyrOS 0.0.30 source tree.

Expected base tree: `79513e17953cbd65152161bc3278481ac2e6ff9c`

Before applying, run:

```bash
git status --short
git rev-parse HEAD^{tree}
```

The working tree must be clean and the tree hash must match exactly. If it
differs, do not force-apply the patch; reconcile it against the current source.

## Scope

- Audit the active ring-0 64-bit GDT code descriptor.
- Audit all 32 live exception gates and every handler target in the detached
  candidate; require supervisor RX handlers and IST=0.
- Compare current RSP, the complete 64 KiB bootstrap stack, and exception-entry
  headroom against the candidate.
- Recheck CR0/CR3/CR4/EFER and IDTR/GDTR/CS/SS/TR/LDTR after the rehearsal.
- Verify the candidate root and every active page-table frame remain reachable
  through candidate HHDM, preserving a possible return to the old root.
- Evaluate unchanged paging depth, PCID-preserving CR3 encoding, non-global
  TLB invalidation, and global flushing via INVPCID type 2 or CR4.PGE toggle.
- Emit an explicit Go/No-Go report. The expected result is NO-GO with exactly
  one blocker: no tested post-switch rollback mechanism exists.
- Keep the rehearsal read-only. No MOV CR3, INVLPG, INVPCID, CR4.PGE toggle,
  interrupt enable, AP startup, or privilege transition is performed.

## Apply and verify

```bash
git apply --check ZyrOS-0.0.31.patch
git apply ZyrOS-0.0.31.patch
git diff --check
bash -n scripts/build.sh scripts/make-iso.sh scripts/test-qemu.sh
bash scripts/build.sh
bash scripts/make-iso.sh
bash scripts/test-qemu.sh
```

Push the reviewed patch on the existing development line. Do not mark 0.0.31
complete until the exact pushed commit passes Rust build, ELF inspection,
normal QEMU boot, and controlled-exception QEMU tests.

## Suggested commit message

```text
Evaluate detached address-space activation readiness
```

## Verification boundary

The packaging environment has no Rust toolchain or QEMU. Patch applicability,
tree reproduction, Git whitespace, shell syntax, and metadata checks can be
verified here; Rust compilation and hardware-style QEMU execution must be
confirmed by GitHub Actions on the exact pushed commit.
