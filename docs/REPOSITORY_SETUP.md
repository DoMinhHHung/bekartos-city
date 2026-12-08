# GitHub Repository Setup Checklist

This document separates settings stored in Git from repository-level controls that must be enabled in GitHub. Workflow files cannot enable branch protection, secret scanning, Dependabot alerts, or private vulnerability reporting by themselves.

Last reviewed: 2026-12-08

## Current repository baseline

- Default branch: main.
- Active setup branch: feat/init-repo.
- GitHub reports main and feat/init-repo as unprotected (protected=false) as of 2026-12-08; apply the branch rules in section 1 manually.
- Cargo.lock is tracked.
- GitHub Actions CI runs on pushes, pull requests, merge-queue checks, manual dispatch, and a weekly schedule.
- Weekly scheduled runs execute only from the default branch; they begin after this workflow is present on main.
- CI grants only contents: read.
- Third-party Actions are pinned to full commit SHAs.
- Dependabot checks Cargo dependencies and GitHub Actions weekly.
- A security reporting policy is provided in SECURITY.md.
- The project license has not been selected; no LICENSE file is present.

## 1. Protect the main branch

In GitHub, open Settings -> Rules -> Rulesets and create an active branch ruleset targeting main. A classic branch protection rule can be used instead.

Recommended rules:

- Require a pull request before merging.
- Require all of the following status checks:
  - Format and Clippy
  - Cargo check (ubuntu-latest)
  - Cargo check (windows-latest)
  - Cargo check (macos-latest)
  - MSRV check (1.97.1)
  - Workspace tests
  - WebAssembly build
  - Dependency security audit
- Require conversation resolution.
- Block force pushes and branch deletion.
- Require branches to be up to date before merging only if the extra CI runs are acceptable.
- Do not add a one-approval requirement unless another reviewer is available; otherwise a solo maintainer can block their own merges.
- Keep direct pushes to main disabled once the ruleset is active.

The branch feat/init-repo is a working branch and is not protected by this main-branch recommendation. Do not require PRs on the working branch if direct commits are part of the agreed workflow.

## 2. Enable repository security features

In Settings -> Advanced Security (or the Security tab, depending on the GitHub UI):

- Enable Dependabot alerts.
- Enable Dependabot security updates.
- Enable secret scanning and push protection when available for the repository.
- Enable private vulnerability reporting.
- Review the dependency graph and dismiss alerts only with a documented reason and an expiry/review date.

Dependabot version updates are configured in .github/dependabot.yml. Alerts and security updates are separate GitHub repository settings; the YAML file does not enable them.

## 3. Configure Actions

In Settings -> Actions -> General:

- Allow the GitHub Actions workflows required by this repository.
- Keep the default workflow token read-only.
- Do not add secrets to build/test workflows unless a future deployment workflow requires them.
- Keep fork pull-request workflows unprivileged; never use pull_request_target to execute untrusted pull-request code.
- Review Dependabot updates to pinned action commit SHAs rather than replacing SHA pins with floating tags.

## 4. License and project ownership decisions

Before accepting external contributions, distributing binaries, or adding third-party assets:

- Choose the repository's project license.
- Add the full corresponding LICENSE file and any required notices.
- Add license/provenance information for third-party assets and fonts.
- Decide whether a Code of Conduct and CODEOWNERS file are appropriate for the project's maintainer model.

Until a license is selected and committed, the code is not granted an open-source reuse license by this repository. Do not infer a license from Bevy or dependency licenses.

## 5. Release readiness

Do not create public release artifacts yet. Before the first release, define:

- Supported desktop operating systems and minimum versions.
- Whether browser/WASM is experimental or supported.
- Asset provenance and redistribution rights.
- Versioning and release-note policy.
- Reproducible build and artifact retention policy.
- Known limitations and rollback process.

## 6. Periodic maintenance

- Review Dependabot pull requests weekly.
- Review CI audit results and RustSec advisories.
- Re-run the full CI workflow after toolchain, Bevy, or platform dependency changes.
- Review main-branch rules and repository security settings after changes to the maintainer model.
- Keep README.md, docs/ROADMAP.md, and ADRs consistent with implemented behavior.
