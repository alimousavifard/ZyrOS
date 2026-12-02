# ZyrOS 0.0.3 — Limine bootstrap fix

## Root cause

The CI runner checks out a clean Git repository. The repository intentionally
ignores `tools/limine/*` except for its README, so the Limine host utility and
boot binaries are not present in a fresh runner. `scripts/make-iso.sh` expected
those files to exist and stopped with:

`Missing tools/limine/limine. See tools/limine/README.md`

This patch does not change the kernel, exception handlers, linker layout, or
the already successful memory-map code.

## Fix

- Adds `scripts/fetch-limine.sh`.
- Pins the official Limine binary release to `v12.11.3`.
- Downloads `limine-binary.tar.gz` from the official Limine GitHub release.
- Verifies SHA-256 before extraction:
  `1bd3116e73f58024abd4b288e6045aa5b2b74a3be5326820c7b06a0a9a6d30e6`
- Builds the host-side `limine` utility with `make`, matching the official
  Limine C/C++ template workflow.
- Installs the five files expected by the existing ISO builder into
  `tools/limine/`.
- Makes `scripts/make-iso.sh` bootstrap Limine automatically when the files
  are missing. Existing manually provisioned files are reused.

## Apply in GitHub Codespaces

Extract this ZIP into the repository root, preserving paths:

```bash
unzip -o ZyrOS-v0.0.3-limine-bootstrap-fix.zip -d .

chmod +x scripts/fetch-limine.sh scripts/make-iso.sh

git add scripts/fetch-limine.sh scripts/make-iso.sh tools/limine/README.md
git update-index --chmod=+x scripts/fetch-limine.sh scripts/make-iso.sh
git diff --cached --stat
git diff --cached
```

If the diff contains only the intended changes:

```bash
git commit -m "Bootstrap pinned Limine binaries during ISO build"
git push origin main
```

## Local verification

On a Linux/Codespaces environment with `curl`, `tar`, `make`, `sha256sum`,
`cargo`, and `xorriso` available:

```bash
./scripts/fetch-limine.sh
ls -l tools/limine/
./scripts/make-iso.sh
```

The fetch script is idempotent: if all required files already exist and the
host utility is executable, it does not download again.

## Scope and verification status

This is a build-pipeline repair only. It does not add OS functionality.
The official release URL and SHA-256 were checked against the Limine v12.11.3
release page. The patch itself has not been run against the live GitHub
repository or in a real GitHub Actions run; the next CI run is the acceptance
test.
