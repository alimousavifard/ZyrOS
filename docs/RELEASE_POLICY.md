# ZyrOS Release Policy

**Status:** Project release policy  
**Policy version:** 1.0  
**Effective:** 2026-12-25

This document is the authoritative policy for versioning, validating, packaging, publishing, and maintaining every public ZyrOS release. A GitHub Release is a delivery record, not a progress announcement. A successful build, isolated test, or completed work package does not alone authorize publication.

## 1. Objectives

Every release must be:
1. Traceable to one immutable Git commit and source tree.
2. Validated by all required checks on that exact commit.
3. Accurately described, distinguishing implemented, tested, experimental, and unsupported behavior.
4. Integrity-protected, with SHA-256 checksums for downloadable artifacts.
5. Consistent across tag, release title, package metadata, changelog, README, status, and assets.
6. Honest about scope: QEMU validation is not broad hardware compatibility; a kernel milestone is not proof that the complete OS is ready.
7. Recoverable, with defects, withdrawal criteria, and corrective releases recorded.

Internal commits do not need public releases. The mandatory gates below cannot be skipped.

## 2. Authority and terminology

### 2.1 Source-of-truth hierarchy

When records disagree, use this hierarchy:
1. The tagged commit and source tree identify what was released.
2. CI runs for that exact commit identify automated validation evidence.
3. The release asset manifest and checksums identify distributed files.
4. GitHub Release notes describe the release and its limitations.
5. CHANGELOG.md records project changes and validation boundaries.
6. README and status documentation summarize current project state and must be updated when materially changed.

Release notes cannot override source code or test evidence.

### 2.2 Terms

- **Commit:** immutable Git revision identified by full SHA.
- **Tag:** version label attached to a specific commit.
- **Release:** published GitHub record associated with a tag.
- **Artifact:** distributable output such as ISO, checksum file, source archive, or diagnostic bundle.
- **Candidate:** work awaiting required acceptance evidence.
- **Accepted:** exact-commit acceptance criteria have passed and evidence is recorded.
- **Pre-release:** public build intended for evaluation before stable release.
- **Stable release:** release suitable for its explicitly documented use cases; it does not imply every subsystem is complete.

### 2.3 Separate version namespaces

Do not confuse product release versions, Git tags, Cargo package versions, WBS identifiers, ADR numbers, CI run numbers, or artifact build identifiers.

The product release tag identifies the delivered ZyrOS snapshot. Each package retains its own SemVer version. Release notes and the manifest record package versions included. README metadata checks must identify the actual Cargo kernel version; changing a product tag does not excuse stale package metadata.

## 3. Versioning

ZyrOS product releases use Semantic Versioning 2.0.0, with a leading v on Git tags.

### 3.1 Tag format

- Stable: vMAJOR.MINOR.PATCH
- Pre-release: vMAJOR.MINOR.PATCH-alpha.N, -beta.N, or -rc.N

Examples: v0.1.0-alpha.1, v0.1.0-beta.1, v0.1.0-rc.1, v0.1.0.

Use lowercase pre-release identifiers. Increment the numeric suffix for another build at the same stage. Never move an existing public tag to another commit or reuse a published version.

### 3.2 Meaning

- **MAJOR:** incompatible changes to a declared stable public contract after reaching a stable major version.
- **MINOR:** backward-compatible product capability or public contract additions.
- **PATCH:** backward-compatible fixes to an already released product version.
- **Pre-release suffix:** maturity/evaluation stage; it does not replace disclosure of breaking changes.

Before 1.0, public interfaces may change. Such changes must be called out, with migration guidance where relevant. A 0.y.z version does not promise stable APIs.

### 3.3 Channels

| Channel | Intended use | Publication rule |
|---|---|---|
| Development commits | Daily engineering | No GitHub Release required |
| CI artifacts | Debugging and review | Temporary; identify run and commit; not a supported release |
| Alpha | Integrated experimental capability | Alpha gate required |
| Beta | Feature-complete declared use case; stabilization | Beta gate required |
| Release Candidate | No known release-blocking defects in declared scope | RC gate required |
| Stable | Documented scope meets operational and support criteria | Stable gate required |

Do not label an artifact stable merely because it boots or CI passes.

### 3.4 Initial product release line

The first integrated public product milestone should use a pre-release tag such as v0.1.0-alpha.1 only when the Alpha gate is met. The Cargo kernel package version is independent and must be reported accurately. Historical tags and releases remain immutable; do not rename or delete them to retrofit this policy.

## 4. Release gates

Every release declares its intended audience, supported environment, and validation scope. Gates are minimum requirements, not guarantees of general fitness.

### 4.1 Mandatory gate for every public release

- [ ] Release scope and intended audience are stated.
- [ ] Intended changes are merged to the default branch.
- [ ] Tag points to the exact reviewed source snapshot; working tree is clean.
- [ ] Full commit SHA is recorded.
- [ ] Required CI for that exact commit succeeds; no required job is skipped, cancelled, or allowed to fail.
- [ ] Repository metadata, formatting, dependency/license checks, and required tests pass.
- [ ] Normal kernel build and ELF checks pass.
- [ ] Bootable ISO is created from the same commit and intended build configuration.
- [ ] Required QEMU profiles pass, including normal boot and mandatory regression profiles.
- [ ] Test evidence and known gaps are reviewed, not just the green summary.
- [ ] Changelog and release notes are complete and consistent.
- [ ] Artifact filenames, sizes, and SHA-256 checksums are recorded.
- [ ] Uploaded assets are downloaded or independently checked after publication.
- [ ] No known release-blocking security, data-loss, boot-integrity, or correctness defect remains.

If an item fails or cannot be verified, publication is blocked. Fix it, or narrow scope only when the omitted capability is genuinely outside the declared release.

### 4.2 Alpha

An Alpha may expose an integrated experimental foundation. It must identify experimental/incomplete subsystems; state tested environments and QEMU machine configuration; distinguish normal production-path behavior from isolated test/candidate profiles; document limitations and unsupported hardware/use cases; and avoid claims of general desktop, mobile, server, or production readiness without evidence.

Alpha need not be feature-complete. It must be coherent, testable, and accurately described.

### 4.3 Beta

In addition to the common gate:
- the declared use-case scope is feature-complete;
- public interfaces and configuration formats in scope have compatibility expectations;
- installation, upgrade, recovery, and failure behavior are tested where applicable;
- security review and threat-model coverage are recorded;
- regression and sustained-operation tests cover primary workflows;
- known issues include severity, impact, and workarounds.

### 4.4 Release Candidate

In addition to the Beta gate:
- no known blocker or critical defect remains in the declared scope;
- only release-blocking fixes enter after candidate creation;
- the final candidate passes the complete required matrix on its exact commit;
- release notes and migration instructions are frozen and reviewed;
- the installable/distributable artifact is tested, not only the source build.

### 4.5 Stable

Stable status applies only to an explicitly declared product scope. In addition to the RC gate:
- supported hardware/platforms and compatibility evidence are documented;
- security, reliability, performance, recovery, and operational support criteria are measurable and met;
- upgrade and rollback paths are validated;
- maintenance ownership and vulnerability-reporting path are published;
- no critical/high-severity unresolved defect affects the supported scope;
- a support and deprecation policy exists for released interfaces.

If these criteria are unmet, remain on a pre-release channel.

## 5. Exact-commit validation

### 5.1 Source freeze

Never release from uncommitted local changes, an unreviewed branch head, or an artifact copied from a different CI run. The release commit must be reachable from the default branch. The tag must point to that exact commit. Record both short and full SHA.

### 5.2 CI acceptance

The required CI run must have the tagged commit as its head SHA, run after all final source changes, conclude successfully, include every mandatory job/profile, and retain logs and artifacts long enough for investigation.

A successful PR run on a different merge commit, an earlier successful commit, or a green local test does not satisfy this rule.

If default-branch CI fails, publication is blocked until the cause is fixed and a new exact-commit run passes. Metadata-only failures are release blockers: repository consistency is part of release quality.

### 5.3 Production path versus candidate profiles

Test-only features, isolated scheduler profiles, diagnostic kernels, and experimental boot profiles must be labeled. They must not be described as production behavior unless they are part of the normal boot path and that path has passed acceptance.

Release notes identify material differences between the normal production build, QEMU validation builds, and isolated candidate/experimental profiles.

## 6. Build and artifact requirements

### 6.1 Artifact selection

Publish only useful, validated, clearly named artifacts. Depending on scope: bootable ISO, checksum manifest, source archive (GitHub also provides source archives for tags), and diagnostic/test reports when useful.

Do not attach every intermediate CI image or debug file. Do not present short-retention CI artifacts as permanent release assets.

### 6.2 Provenance

For every binary artifact, record product release tag, full source commit SHA, workflow name and CI run URL/ID, build configuration/profile, artifact filename and byte size, SHA-256 digest, and toolchain version when available.

The ISO must come from the exact tagged source commit. Prefer promoting the verified ISO artifact from that commit's CI run rather than rebuilding locally. If rebuilding is necessary, document the environment and verify the digest and tests.

### 6.3 Checksums

Generate SHA-256 for every downloadable binary/archive. Publish a plain-text manifest such as SHA256SUMS.txt, one line per artifact in the conventional digest-two-spaces-filename format.

After upload, download each asset from the GitHub Release, recompute SHA-256, compare it with the manifest, and confirm filenames and sizes. A checksum proves integrity relative to the published digest; it does not prove who built the artifact or that the build is reproducible.

### 6.4 Reproducibility and signing

The long-term target is an automated, reproducible release pipeline with verifiable provenance and signed tags/artifacts. Until implemented, disclose the actual build method and evidence. Never claim reproducible builds, signed artifacts, or provenance attestations unless verified for that release.

## 7. Changelog and release notes

### 7.1 Changelog

CHANGELOG.md is the project change history. During development, changes may be recorded under Unreleased. When cutting a release:
- move relevant changes into a heading with exact product version and date;
- group changes under Added, Changed, Fixed, Security, Deprecated, Removed, and Validation as applicable;
- record exact commit or CI evidence for important acceptance claims;
- state what was not tested or remains a candidate;
- never rewrite history to make an earlier candidate appear accepted.

### 7.2 GitHub Release template

Every public release follows this structure:

~~~markdown
## ZyrOS vX.Y.Z-stage.N

**Release channel:** Alpha / Beta / Release Candidate / Stable  
**Source commit:** FULL_SHA  
**CI validation:** WORKFLOW_RUN_URL  
**Kernel package:** zyros-kernel X.Y.Z

### Summary
One paragraph describing this release and who should evaluate it.

### Included
- Observable capabilities included in this exact commit.

### Validation
- Automated checks and runtime profiles passed.
- Tested emulator/machine and relevant configuration.
- Artifact build provenance.

### Downloads
| File | Purpose | SHA-256 |
|---|---|---|
| zyros.iso | Bootable image | DIGEST |
| SHA256SUMS.txt | Integrity manifest | DIGEST |

### Known limitations
- Incomplete subsystems and unsupported use cases.
- Hardware/platform compatibility boundaries.
- Known defects and workarounds.

### Upgrade / compatibility
- Upgrade, migration, compatibility notes; or state that no upgrade path is provided.

### Feedback and security
- Where to report bugs and security issues.
~~~

Do not publish with placeholders. Do not claim a capability merely because a test-only profile demonstrates a related mechanism.

## 8. Publication procedure

The release owner follows these steps in order:

1. **Propose:** identify a release issue/checklist with version, scope, audience, and gate.
2. **Freeze scope:** stop unrelated feature additions; accept only necessary release fixes.
3. **Review status:** reconcile README, docs/STATUS.md, roadmap, package metadata, and changelog.
4. **Validate source:** merge intended changes to the default branch and confirm final commit SHA.
5. **Run CI:** verify the complete required workflow on that exact SHA.
6. **Review evidence:** inspect failures, skipped jobs, QEMU logs, coverage, and production/candidate boundaries.
7. **Build/promote artifacts:** produce or promote ISO and approved assets from that commit.
8. **Verify artifacts:** inspect ISO type/size, compute SHA-256, and test boot per release gate.
9. **Prepare notes:** finalize changelog, release notes, limitations, and asset manifest.
10. **Tag:** create a new immutable version tag pointing to the validated commit. Never force-move a published tag.
11. **Publish:** create GitHub Release with correct pre-release flag and verified assets only.
12. **Verify publication:** download assets, verify checksums, confirm tag target and release metadata, and test the published download.
13. **Announce:** publish the release link and concise scope/limitations summary.
14. **Record:** update status/history with final tag, commit, CI run, and artifact digests.

If a step fails, stop. Do not publish first and repair evidence afterward.

## 9. Hotfixes, withdrawal, and security

### 9.1 Hotfix

Branch from the affected release line, fix the smallest necessary defect, run targeted tests plus the required regression suite, and merge the fix back into active development. Publish a new patch or pre-release identifier; never replace an existing tag.

### 9.2 Withdrawal

If an artifact is unsafe, corrupted, materially misrepresented, or unverifiable: mark the GitHub Release withdrawn/yanked where possible, or clearly mark it withdrawn in its notes; do not delete or silently replace the tag; explain the reason and affected artifacts; publish a corrected new version after required gates pass; preserve the original record.

### 9.3 Security issue

Do not disclose exploitable details prematurely. Follow the project's security reporting process, coordinate a fix, and publish security notes when appropriate. A security fix does not bypass exact-commit validation.

## 10. Roles and approval

Until a formal maintainer group exists, the repository owner is release owner and accountable for scope/channel choice, gate confirmation, CI/artifact review, publication approval, and truthful communication.

Automation may verify objective conditions, but it does not replace human review of release scope, security implications, and claims.

## 11. CI enforcement roadmap

This policy is effective immediately as the release procedure. Automation should be added in controlled steps.

**First controls:** metadata checks for package/version/documentation consistency; changelog and release-checklist validation; a tag-triggered release workflow; tag-to-commit and exact-run verification; ISO artifact selection from the matching successful run; checksum generation/upload; release-note template and pre-release flag validation.

**Later hardening:** protected tag rules and required approvals; signed annotated tags; build provenance attestations and artifact signing; reproducible-build comparison; automated post-upload checksum verification; release branch and support-window automation.

Until each control exists and is tested, describe it as planned—not implemented. Manual compliance remains mandatory.

## 12. Policy changes

Changes to this policy require a reviewed documentation change. Any automation enforcing it must be updated in the same change or a clearly linked follow-up. If policy and CI disagree, resolve the discrepancy before the next release; do not assume the automation is correct.

## 13. References

- [Semantic Versioning 2.0.0](https://semver.org/spec/v2.0.0.html)
- [Keep a Changelog](https://keepachangelog.com/en/1.1.0/)
- [GitHub: Managing releases](https://docs.github.com/en/repositories/releasing-projects-on-github/managing-releases-in-a-repository)
- [GitHub: Protected tags](https://docs.github.com/en/repositories/configuring-branches-and-merges-in-your-repository/managing-protected-branches/about-protected-tags)
- [GitHub: Artifact attestations](https://docs.github.com/en/actions/concepts/security/artifact-attestations)
