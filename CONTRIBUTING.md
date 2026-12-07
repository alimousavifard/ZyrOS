# Contributing to ZyrOS

Contributions should preserve the project's architectural and security boundaries.

Before making changes, read:

- [Development workflow](docs/DEVELOPMENT.md)
- [Current engineering status](docs/STATUS.md)
- [Architecture](docs/ARCHITECTURE.md)
- [Security model](docs/SECURITY_MODEL.md)
- Relevant [Architecture Decision Records](docs/decisions/README.md)

Every contribution should include focused tests and documentation updates where behavior, status or architecture changes. Do not report tests as passing unless they were actually run. Do not mark a milestone accepted until the exact pushed commit passes its required CI checks.

Keep the Kernel independent from hosted platform crates, AI runtimes, networking and RHELMA. Do not weaken fail-closed checks to make a test pass.
