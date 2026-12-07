# Licensing and provenance

## 1. Project license

Project-authored ZyrOS source and documentation are dual-licensed, at the recipient's option, under:

- [MIT License](../LICENSE-MIT)
- [Apache License, Version 2.0](../LICENSE-APACHE)

The canonical license texts are maintained by the [Open Source Initiative for MIT](https://opensource.org/license/mit) and the [Apache Software Foundation for Apache-2.0](https://www.apache.org/licenses/LICENSE-2.0.txt).

The SPDX license expression is:

```text
MIT OR Apache-2.0
```

The same expression is recorded in the Cargo package metadata for the Kernel, memory core and hosted platform workspace.

## 2. Scope

The project license applies to ZyrOS-authored materials in this repository, including the owner-authorized RHELMA-derived adaptations identified in the root [NOTICE](../NOTICE).

It does not relicense third-party dependencies, bootloader binaries, toolchains, firmware, fonts, trademarks, logos, or separately identified external materials. Those remain subject to their respective licenses and terms.

## 3. RHELMA provenance

The initial hosted ZyrOS contracts were adapted with the project owner's authorization from the supplied RHELMA source snapshot:

- Branch: `p2-implementation`
- Recorded source HEAD: `14ccc4501752f67cc37908177de32c9e413c1fe2`
- Supplied review bundle: `rhelma-review-bundle-20260914T065623Z.tar.gz`

The adapted areas are listed in `NOTICE` and [ARCHITECTURE.md](ARCHITECTURE.md). The adaptations are renamed, narrowed and modified for ZyrOS.

## 4. Dependency compliance

Before adding a dependency:

1. Review its license and transitive dependencies.
2. Confirm compatibility with the project distribution model.
3. Preserve required notices and attribution.
4. Record any non-standard notice in `NOTICE` or a dedicated third-party notice.
5. Do not copy source code merely because it is available in a public repository.

The Cargo manifests are the authoritative dependency declarations. Dependency license metadata must be reviewed before a release.
