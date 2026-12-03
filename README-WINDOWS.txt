ZyrOS 0.0.37 — Full Source Package (development candidate)

Windows instructions:
1. Back up your current ZyrOS repository folder.
2. Extract this ZIP into a temporary folder.
3. Prefer applying the accompanying patch to your existing Git repository.
4. Preserve your existing .git directory; do not replace it.
5. Open the repository in VS Code or GitHub Codespaces.
6. Review: git status --short
7. Use Linux/WSL2 or GitHub Actions to run the build and QEMU tests.
8. Commit and push only after reviewing the complete diff.

Suggested commit message:
Add guarded shared kernel-region transactions

The GitHub Actions workflow builds the freestanding Rust kernel, inspects the
ELF, creates the ISO, runs normal QEMU boot, exception, IST1, CR3 rollback,
detached guard-page, and guarded shared-region tests.

Local build scripts target Linux/WSL2 or GitHub Codespaces.
