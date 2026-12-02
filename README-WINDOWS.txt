ZyrOS 0.0.20 — Full Source Package

Windows instructions:
1. Back up your current ZyrOS repository folder.
2. Extract this ZIP into a temporary folder.
3. Copy the extracted project contents into your working repository folder.
4. Preserve your existing .git directory; do not replace it.
5. Open the repository in VS Code.
6. Review: git status --short
7. Commit and push after reviewing the complete source changes.

GitHub Actions runs the freestanding Rust build, ISO creation, normal QEMU
boot-test, and controlled CPU-exception QEMU test. Local build scripts target
Linux/WSL2 or GitHub Codespaces.

Version: 0.0.20
