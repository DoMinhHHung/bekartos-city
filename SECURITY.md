# Security Policy

## Supported versions

Bekartos-City is an early prototype and does not publish stable releases. Security fixes are applied to the active development branch; no long-term support guarantees are made for old commits or forks.

## Reporting a vulnerability

Please do not report exploitable security issues in public GitHub issues or discussions.

Use GitHub's private vulnerability reporting flow from the repository's Security tab ("Report a vulnerability"). The repository owner must enable private vulnerability reporting in repository settings for this route to be available. If the private reporting option is unavailable, contact the repository owner through their GitHub profile and ask for a private reporting channel; do not publish exploit details.

Include, where possible:
- Affected commit, build, or platform.
- Impact and realistic attack scenario.
- Minimal reproduction steps or proof of concept.
- Any suggested mitigation.

Please allow time for investigation. No response-time or remediation-time SLA is currently offered.

## Security expectations

- Treat all future client/network input as untrusted.
- Never commit credentials, tokens, private keys, or production secrets.
- Keep dependency versions and Cargo.lock under review.
- Run the dependency audit before merging dependency changes.
- Do not add third-party code or assets without checking provenance and licensing.
