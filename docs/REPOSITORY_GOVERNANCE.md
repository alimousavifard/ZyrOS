# ZyrOS Repository Governance Standard

**Status:** Project governance policy  
**Policy version:** 1.0  
**Effective:** 2026-12-25  
**Applies to:** All contributors, branches, commits, pull requests, tags, issues, labels, metadata, automation, and repository documentation.

This document defines the conventions and controls that govern work entering the ZyrOS repository. It complements (and does not replace) the [Engineering Standards](ENGINEERING_STANDARDS.md) and [Release Policy](RELEASE_POLICY.md).

The goal is a repository that is predictable to contributors, reviewable by maintainers, traceable over time, and safe to release. Existing historical names and references are preserved; this policy applies to new work from its effective date unless a migration is explicitly approved.

## 1. Policy hierarchy

When repository rules overlap, apply this order:

1. Security and legal requirements.
2. This Repository Governance Standard for repository workflow and metadata.
3. [Release Policy](RELEASE_POLICY.md) for product versions and publication.
4. [Engineering Standards](ENGINEERING_STANDARDS.md) for WBS, architecture, package versions, and technical acceptance.
5. [Development Guide](DEVELOPMENT.md) and [Contributing Guide](../CONTRIBUTING.md) for operational instructions.
6. Templates and automation implementing these policies.

If automation conflicts with policy, stop the affected merge/release and correct the discrepancy. A passing check does not waive a policy requirement that the check does not yet enforce.

## 2. Branch model

### 2.1 Permanent branches

- `main`: the only permanent integration branch and source for public releases. It must remain buildable and must not receive unreviewed direct changes.
- No permanent `develop`, `master`, or parallel release branch is created by default.
- A release branch may be created only when multiple supported release lines require independent maintenance. Name it `release/vMAJOR.MINOR` and document its support purpose and backport policy.

### 2.2 Short-lived working branches

Use a short-lived branch for every code, documentation, CI, or configuration change. Branch names use lowercase kebab-case:

```text
feat/<wbs-or-scope>-<short-description>
fix/<wbs-or-scope>-<short-description>
docs/<wbs-or-scope>-<short-description>
refactor/<wbs-or-scope>-<short-description>
test/<wbs-or-scope>-<short-description>
build/<wbs-or-scope>-<short-description>
ci/<wbs-or-scope>-<short-description>
perf/<wbs-or-scope>-<short-description>
security/<wbs-or-scope>-<short-description>
```

Examples:

- `feat/zyr-02-01-lapic-timer`
- `fix/zyr-03-02-buddy-boundary-check`
- `docs/zyr-01-01-product-vision`
- `ci/release-tag-validation`

Rules:
- Use the relevant stable WBS ID when one exists; otherwise use a concise subsystem or purpose token.
- Keep names descriptive, lowercase, and slash-separated by type.
- Do not put usernames, dates, temporary status, version guesses, or commit hashes in branch names.
- Do not reuse a branch for unrelated work.
- Keep branches focused and short-lived; merge or close them when complete.
- Update a branch from `main` before merge when required checks report it is behind or conflicting.
- Do not force-push shared branches. Force-push is acceptable only on a contributor's own unpublished branch when necessary and safe.

### 2.3 Historical branch names

Existing branches may contain legacy milestone names, abbreviated codes, or older naming patterns. Do not mass-rename or delete them solely for cosmetic consistency: CI links, PRs, and historical evidence may depend on them. Apply the new convention to newly created branches. Retire stale branches only after confirming they are merged/obsolete and no open PR or release process depends on them.

## 3. Commit message standard

Use Conventional Commits:

```text
<type>(<scope>): <imperative summary>

[optional explanatory body]

[optional trailers]
```

Allowed types:
- `feat`: user-visible or system capability.
- `fix`: defect correction.
- `docs`: documentation only.
- `refactor`: behavior-preserving restructuring.
- `perf`: measured performance improvement.
- `test`: test-only change.
- `build`: build system, dependencies, packaging.
- `ci`: automation and workflow changes.
- `security`: security hardening or vulnerability correction.
- `chore`: maintenance with no better specific type.

Rules:
- Use a concise imperative summary, normally no more than 72 characters.
- Use a stable subsystem or WBS scope, e.g. `feat(sched): add bounded wake queue`.
- Explain why and relevant trade-offs in the body for non-trivial changes.
- Include breaking changes using a `BREAKING CHANGE:` footer.
- Reference issues/PRs/WBS/ADR identifiers when applicable.
- Never claim tests passed unless they actually ran; record exact commands and outcomes in the PR or changelog.
- Do not combine unrelated architecture, behavior, formatting, and documentation changes in one commit merely to reduce commit count.
- Every commit must include the required DCO sign-off: `git commit -s`.

Examples:
- `feat(memory): add bounded frame claim API`
- `fix(boot): reject invalid memory-map ranges`
- `docs(release): define product release gates`
- `ci(release): verify tag and source commit identity`

## 4. Pull request standard

### 4.1 Required PR title

PR titles follow the same Conventional Commit subject format as commits. Examples:
- `feat(sched): integrate unified dispatcher in normal boot`
- `fix(ci): validate Cargo kernel version metadata`
- `docs(governance): standardize repository workflow`

### 4.2 PR description

Every PR must explain:
1. **Purpose:** problem or user/system need.
2. **Scope:** what changes and what explicitly does not.
3. **WBS/ADR:** relevant identifiers, or why none applies.
4. **Design:** important boundaries, ownership, and compatibility effects.
5. **Risk:** security, boot, memory, data, performance, and operational risks.
6. **Validation:** exact commands, CI runs, test profiles, and results.
7. **Limitations:** what is not tested or remains candidate/experimental.
8. **Recovery:** rollback or mitigation for risky behavior changes.

### 4.3 Merge requirements

- PRs target `main`, unless an approved release branch is being maintained.
- No direct pushes to `main` for ordinary changes.
- All required checks must pass on the final PR head / merge candidate.
- Resolve review comments and merge conflicts before merge.
- Use squash merge by default to keep the integration history coherent; use merge commits only when preserving a deliberate multi-commit history is necessary and explained.
- Delete the short-lived branch after merge when safe.
- A PR being mergeable or CI-green does not itself establish release acceptance; see the Release Policy.

Until branch protection is configured, these are required human procedures, not GitHub-enforced guarantees.

## 5. Labels and issue taxonomy

Use a small, consistent label vocabulary. Labels describe one dimension each; avoid near-duplicates and labels that encode temporary personal opinions.

### 5.1 Type labels

`type: feature`, `type: bug`, `type: docs`, `type: refactor`, `type: test`, `type: security`, `type: performance`, `type: infrastructure`.

### 5.2 Area labels

`area: kernel`, `area: boot`, `area: memory`, `area: scheduler`, `area: platform`, `area: intelligence`, `area: device-fabric`, `area: experience`, `area: security`, `area: ci`, `area: docs`, `area: release`.

### 5.3 Status labels

`status: triage`, `status: ready`, `status: in-progress`, `status: blocked`, `status: needs-review`, `status: accepted`, `status: deferred`.

### 5.4 Priority labels

`priority: critical`, `priority: high`, `priority: medium`, `priority: low`.

Priority is assigned by impact and urgency, not by who opened the issue. Security-sensitive reports must not be labeled in a way that exposes vulnerability details publicly.

### 5.5 Label rules

- Apply one type, one primary area, one status, and a priority when triaged.
- Use WBS IDs in issue/PR text or milestone fields, not as an uncontrolled proliferation of labels.
- Do not create labels for individual contributors, branches, commits, or every work package.
- Before adding a label, check for an existing equivalent.
- Label names are lowercase and use the exact spelling above.

## 6. Milestones and project tracking

- Use GitHub Milestones for bounded delivery objectives or release trains, not as a substitute for WBS.
- Milestone titles use `ZYR.<WBS> — <short outcome>` for engineering milestones, or `vX.Y.Z — <channel>` for a release milestone.
- Every milestone includes a concise description, measurable completion criteria, and target date only when the date is credible.
- Do not use a milestone to claim a capability is accepted; acceptance evidence belongs in the issue/PR and status documentation.
- Keep WBS identifiers stable as defined in Engineering Standards. Do not encode current status or dates into WBS IDs.

## 7. Git tags and product versions

Product release tags are governed exclusively by [Release Policy](RELEASE_POLICY.md):
- use `vMAJOR.MINOR.PATCH` or `vMAJOR.MINOR.PATCH-alpha.N`, `-beta.N`, `-rc.N`;
- create tags only for approved releases;
- tag the exact validated commit on `main`;
- never move, overwrite, or reuse a published tag;
- do not create milestone, experiment, or temporary tags in the product version namespace.

For non-release experiments, use branches or CI artifacts, not public product version tags. Package versions in Cargo manifests remain independent from product tags.

## 8. Repository metadata and discoverability

Keep repository metadata accurate and consistent:
- **Repository name:** `ZyrOS` (brand name; do not append version/status).
- **Description:** one concise, durable sentence describing ZyrOS as an independent agent-native operating-system project; do not imply production readiness.
- **Website:** `https://zyros.ir/`.
- **Topics:** use relevant lowercase GitHub topics; remove stale, duplicated, misleading, or overly broad topics.
- **README:** primary project entry point; must state current maturity and link vision, architecture, status, contribution, governance, and release policy.
- **License:** root license files and Cargo package declarations must remain consistent; third-party notices and provenance must be maintained.
- **Security contact:** publish a clear private vulnerability-reporting route before claiming a supported security disclosure process.
- **Social links and badges:** only include links/badges that are maintained and whose status can be verified.

Do not put volatile facts such as current CI run numbers, current progress percentages, or speculative release dates in the repository description or topics.

## 9. File and directory conventions

- Use lowercase kebab-case for new documentation filenames, except established canonical names such as README.md, CONTRIBUTING.md, CHANGELOG.md, LICENSE, and policy files already in use.
- Keep project-level policies in `docs/`; link them from `docs/README.md` and root README.
- Use `.github/` for Actions workflows, issue/PR templates, CODEOWNERS, and repository automation.
- Keep scripts deterministic, documented, and safe to run from the repository root.
- Do not commit generated ISO images, local logs, temporary patches, secret material, local build output, or handoff bundles.
- Do not add a new top-level directory without a clear ownership and lifecycle reason.
- Keep one authoritative home for each policy; other documents should link to it rather than copy divergent versions.

## 10. GitHub Actions and required checks

- Workflow filenames use lowercase kebab-case, e.g. `ci.yml`, `release.yml`, `dependency-audit.yml`.
- Workflow and job names must be stable because branch protection and status checks depend on them.
- Separate fast feedback checks from mandatory acceptance checks, but never silently downgrade required validation.
- Pin third-party Actions to reviewed immutable commit SHAs where practical; keep versions updated through reviewed changes.
- Grant the minimum `permissions:` required to each workflow/job.
- Use concurrency cancellation only where it cannot cancel a release or required validation run.
- Do not expose secrets to untrusted fork code.
- Release workflows must follow exact-commit and artifact provenance rules in Release Policy.
- Required status checks must be configured in branch protection after their final stable names are selected.

## 11. Main-branch protection baseline

The intended GitHub protection configuration for `main` is:
- require pull requests before merging;
- require the complete mandatory CI status-check set;
- require branches to be up to date before merge, where practical;
- require conversation resolution;
- require linear history if compatible with the selected merge strategy;
- block force pushes and branch deletion;
- restrict bypass permissions to explicitly authorized maintainers;
- require signed commits only after contributor signing support and onboarding are ready.

Do not enable a required status check until its exact workflow/job name is verified and stable. Do not claim protection is active until GitHub settings have been read back and verified. If repository settings cannot be managed through the available integration, the owner must configure them in GitHub.

## 12. Issue, PR, and security templates

The repository should maintain:
- Bug report template with environment, exact revision, reproduction, expected/actual behavior, logs, and impact.
- Feature proposal template with problem, use case, scope, alternatives, security and acceptance criteria.
- Documentation issue template for inaccurate/missing guidance.
- Pull request template containing the required PR fields from section 4.2.
- CODEOWNERS once subsystem ownership is assigned; do not invent owners.
- Private vulnerability reporting instructions before inviting public security reports.

Templates guide contributions; they do not replace technical review or required CI.

## 13. Changelog and status discipline

- Keep `CHANGELOG.md` as the project change history and follow its Unreleased/released sections consistently.
- Record candidates as candidates; record accepted work only with exact commit and CI evidence.
- Keep `docs/STATUS.md` as the source of truth for current implementation/validation.
- Keep README concise and link to detailed status rather than duplicating volatile details.
- Do not retroactively rewrite historical records to imply stronger acceptance than was demonstrated.
- Release-specific notes and artifact details belong in GitHub Releases under Release Policy.

## 14. Enforcement and migration

This policy applies immediately to newly created branches, commits, PRs, tags, labels, and metadata updates. Historical branch names, labels, tags, and commit subjects are not rewritten merely for cosmetic consistency.

Implementation order:
1. Add issue and PR templates.
2. Establish the label taxonomy and remove duplicates only after inventory.
3. Verify repository About description/topics and README links.
4. Select stable workflow/job names and configure `main` branch protection.
5. Add automated checks for branch/PR/commit conventions where reliable.
6. Add release-tag and metadata validation from Release Policy.
7. Add CODEOWNERS when real maintainers and subsystem ownership are known.

A control is considered enforced only after it is configured, exercised, and verified. Until then it is a documented rule and a human review responsibility.

## 15. References

- [Conventional Commits 1.0.0](https://www.conventionalcommits.org/en/v1.0.0/)
- [Semantic Versioning 2.0.0](https://semver.org/spec/v2.0.0.html)
- [GitHub: About protected branches](https://docs.github.com/en/repositories/configuring-branches-and-merges-in-your-repository/managing-protected-branches/about-protected-branches)
- [GitHub: About protected tags](https://docs.github.com/en/repositories/configuring-branches-and-merges-in-your-repository/managing-protected-branches/about-protected-tags)
- [GitHub: Repository topics](https://docs.github.com/en/repositories/managing-your-repositorys-settings-and-features/customizing-your-repository/classifying-your-repository-with-topics)
