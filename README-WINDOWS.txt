ZyrOS 0.0.26 — Full Source Package

Windows instructions:
1. Back up your current ZyrOS repository folder.
2. Extract this ZIP into a temporary folder.
3. Copy the extracted project contents into your working repository folder.
4. Preserve your existing .git directory; do not replace it.
5. Open the repository in VS Code.
6. Review changes with: git status --short
7. Commit and push after reviewing the full source.

Suggested commit message:
Copy validated Limine responses into owned boot snapshot

GitHub Actions builds the freestanding Rust kernel, inspects ELF metadata,
creates the ISO, and runs normal and controlled-exception QEMU tests. The
project build/test scripts target Linux/WSL2 or GitHub Codespaces.
