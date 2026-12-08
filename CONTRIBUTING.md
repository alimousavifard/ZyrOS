# Contributing to ZyrOS

Contributions should preserve the project's architectural, licensing and
security boundaries.

Before making changes, read:

- [Development workflow](docs/DEVELOPMENT.md)
- [Current engineering status](docs/STATUS.md)
- [Architecture](docs/ARCHITECTURE.md)
- [Security model](docs/SECURITY_MODEL.md)
- [Licensing and commercial use](docs/LICENSING.md)
- Relevant [Architecture Decision Records](docs/decisions/README.md)

## Contribution certification

Every commit must include a Developer Certificate of Origin sign-off:

```bash
git commit -s -m "Describe the change"
```

The sign-off certifies that the contributor has the right to submit the work
under the project's public license. See the root [DCO](DCO).

The project currently accepts project contributions under `MIT OR
Apache-2.0`. The [CLA template](CONTRIBUTOR_LICENSE_AGREEMENT_TEMPLATE.md) is
provided only to preserve a future option for additional commercial or
proprietary relicensing. It is not active until the rights-holder identity is
completed, legal review is performed, and a signing process is announced. Do
not claim that DCO sign-off alone grants proprietary relicensing rights.

Every contribution should include focused tests and documentation updates
where behavior, status or architecture changes. Do not report tests as passing
unless they were actually run. Do not mark a milestone accepted until the
exact pushed commit passes its required CI checks.

Keep the Kernel independent from hosted platform crates, AI runtimes,
networking and RHELMA. Do not weaken fail-closed checks to make a test pass.
