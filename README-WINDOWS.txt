ZyrOS 0.0.11 — Full Source Package

This archive contains the complete ZyrOS project source tree for version 0.0.11.
It is a full project archive, not a patch. No Git history or .git directory is included.

Windows update:
1. Back up your current working repository.
2. Extract this ZIP into a temporary folder, for example C:\Projects\ZyrOS-0.0.11.
3. Copy the extracted project contents into your existing repository root.
4. Preserve the existing .git directory. Do not replace or delete it.
5. Open the repository root in Visual Studio Code.
6. Review git status and the source diff before committing or pushing.

The CI workflow is in .github/workflows/ci.yml. It runs the Linux build and
QEMU boot tests on GitHub Actions. For local builds, use WSL2 or GitHub
Codespaces; the shell scripts and QEMU workflow target a Linux environment.

Version: 0.0.11
Milestone: Detached native x86-64 page-table walking and translation
Package: Full source tree
