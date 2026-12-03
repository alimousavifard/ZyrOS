ZyrOS 0.0.30 — Full Source Package (detached address-space candidate)

Windows instructions:
1. Back up your current ZyrOS repository folder.
2. Extract this ZIP into a temporary folder.
3. Compare the extracted source with your current repository before copying.
4. Preserve your existing .git directory; do not replace it.
5. Open the repository in VS Code or GitHub Codespaces.
6. Review: git status --short
7. Run the Linux/WSL2 build and QEMU test scripts, or push a reviewed commit
   and wait for the matching GitHub Actions run.
8. Commit and push only after the complete diff and tests are accepted.

Suggested commit message:
Build complete detached kernel address space with allocatable HHDM coverage

GitHub Actions must build the freestanding Rust kernel, inspect the ELF, create
the ISO, verify complete HHDM population and 2 MiB mapping lifecycle, run the
normal QEMU boot test, and run the controlled CPU-exception QEMU test on the exact commit.
Local build scripts target Linux/WSL2 or GitHub Codespaces.
