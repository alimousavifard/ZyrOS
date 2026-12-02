ZyrOS 0.0.18 — Full Source Package

Windows instructions:
1. Back up your current ZyrOS working folder.
2. Extract this ZIP into a temporary folder.
3. Copy the extracted project contents into your working repository folder.
4. Preserve the existing .git directory; do not replace it.
5. Open the repository in VS Code.
6. Review the changes using: git status --short
7. Check whitespace using: git diff --check
8. Commit and push after reviewing the source.

Commands:
git add -A
git commit -m "Add shared kernel mappings across detached address spaces"
git push origin main

For local builds, use WSL2 or GitHub Codespaces. The build and QEMU scripts
target Linux. GitHub Actions runs the full build and normal/exception QEMU tests.

Version: 0.0.18
Milestone: Shared supervisor kernel mappings across detached address spaces.
