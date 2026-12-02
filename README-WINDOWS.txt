ZyrOS 0.0.14 — Full Source Package

This archive contains the complete ZyrOS project source tree for version 0.0.14.

Windows instructions:
1. Keep a backup of your existing ZyrOS repository folder.
2. Extract this ZIP into a temporary folder, for example C:\Projects\ZyrOS-0.0.14.
3. Copy the extracted project contents into your working repository folder.
4. Preserve your existing .git directory; do not replace it with archive contents.
5. Open the repository in VS Code.
6. Review changes with: git status --short
7. Commit and push after reviewing the complete source changes.

The GitHub Actions workflow builds the freestanding Rust kernel, creates a
bootable ISO, and runs normal and controlled-exception QEMU smoke tests.
For local builds, use WSL2 or GitHub Codespaces; the shell scripts and QEMU
workflow target a Linux environment.

Version: 0.0.14
Milestone: Portable address-space identity and lifecycle bookkeeping.
