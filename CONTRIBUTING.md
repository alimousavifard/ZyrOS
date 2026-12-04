# Contributing to ZyrOS

ZyrOS is an experimental operating-system research project. Contributions should be small, reviewable, and explicit about what is implemented versus what remains a proposal.

## Before starting

1. Read the [README](README.md), [architecture notes](docs/ARCHITECTURE.md), and [roadmap](docs/ROADMAP.md).
2. Search existing [issues](https://github.com/alimousavifard/ZyrOS/issues) before opening a new one.
3. For a substantial change, open an issue first to agree on scope and safety constraints.
4. Do not claim a roadmap milestone is complete until its required CI and QEMU checks pass on the pushed commit.

## Development workflow

1. Fork the repository and create a focused branch.
2. Keep changes scoped to one bug, test, or design improvement.
3. Run the relevant checks locally where the required Linux/WSL and QEMU tools are available:
   ```bash
   bash scripts/build.sh
   bash scripts/make-iso.sh
   bash scripts/test-qemu.sh
   ```
4. Explain which commands were run and include their results in the pull request.
5. Open a pull request against `main`, describing the motivation, design, tests, and any known limitations.

If a local environment cannot run QEMU, state that clearly. Do not report an unrun test as passing; let GitHub Actions provide the pushed-commit result.

## Kernel safety and architecture boundaries

- Preserve the freestanding Rust `no_std` kernel boundary.
- Keep boot-protocol-specific parsing inside the boot adapter rather than leaking it into platform-neutral core modules.
- Treat physical frames and page-table workspaces as explicitly owned resources.
- Do not activate detached page-table roots, write CR3, change paging controls, or invalidate TLBs without a separately reviewed design and tests.
- Do not describe address-space bookkeeping or detached mappings as process isolation.
- Keep any future AI coordination service outside the kernel and optional for boot.
- Prefer bounded, testable interfaces and failure-safe preflight checks.

## Security and disclosure

- Never commit credentials, private keys, access tokens, personal data, or production secrets.
- Do not include exploit payloads or sensitive operational details in public issues. For a suspected security vulnerability, avoid publishing weaponizable details in an issue; contact the maintainers privately through the repository's available contact channel.

## Pull request checklist

- [ ] The change has a focused scope and clear rationale.
- [ ] Documentation describes actual behavior, not intended future behavior.
- [ ] Relevant build and QEMU checks were run, or unavailable checks are explicitly identified.
- [ ] No secrets or unrelated generated artifacts are included.
- [ ] Roadmap checkboxes are changed only when their stated evidence requirements are met.


## Platform-neutral memory core

The `crates/zyros-memory-core` package is a standalone `no_std` crate. Keep it
free of bootloader, architecture, direct-map, page-table, and operating-system
ABI dependencies. When adding a generic memory primitive, prefer caller-owned
storage and explicit ownership contracts; do not introduce heap allocation or
platform I/O into this crate.

Run its host-side tests with:

```bash
cargo test -p zyros-memory-core --target x86_64-unknown-linux-gnu
```

Architecture-specific page-table, TLB, boot-protocol, and verified-reclaim
logic remains in the kernel crate until it has a deliberate portable contract.
