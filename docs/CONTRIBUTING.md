# Contributing to Bekartos-City

## Before making changes

1. Read README.md, docs/ARCHITECTURE.md, docs/PRODUCT_SCOPE.md, and the relevant roadmap phase.
2. Check existing issues and pull requests before creating overlapping work.
3. Keep changes within one small vertical slice.
4. Do not introduce new runtime dependencies without explaining why they are required.
5. Use the Rust version pinned in rust-toolchain.toml for normal development.

## Branch naming

Use a short type prefix and descriptive suffix:
- feat/<feature>
- fix/<bug>
- docs/<topic>
- chore/<maintenance>
- test/<test-scope>

The initial repository foundation is prepared on feat/init-repo. Pushes to branches and pull requests are checked by GitHub Actions.

## Dependency and architecture rules

- game-shared contains domain types and shared message contracts only.
- simulation contains authoritative gameplay transitions and must not depend on rendering.
- client owns presentation and input mapping; it sends commands rather than changing authoritative multiplayer state.
- server owns authority, sessions, transport, persistence, and replication when those systems are implemented.
- Do not duplicate gameplay formulas in client and server.
- Pin framework versions and commit Cargo.lock for application builds.
- Avoid adding platform-specific code to shared or simulation crates.
- Do not add a new dependency solely to avoid a small, clear standard-library implementation.

## Rust quality checks

Run before opening a pull request. The commands below match the checks used in CI:

    cargo metadata --locked --format-version 1 --no-deps
    cargo fmt --all -- --check
    cargo check --locked --workspace --all-targets --all-features
    cargo test --locked --workspace --all-targets --all-features
    cargo clippy --locked --workspace --all-targets --all-features -- -D warnings
    cargo build --locked -p bekartos-client --target wasm32-unknown-unknown --release
    cargo audit --file Cargo.lock

Install the WASM target before the WebAssembly build:

    rustup target add wasm32-unknown-unknown

The repository declares Rust 1.97.1 as its MSRV. Verify compatibility when changing dependency versions:

    cargo +1.97.1 check --locked --workspace --all-targets --all-features

The CI workflow installs cargo-audit 0.23.0 with --locked. To reproduce that check locally:

    cargo install cargo-audit --version 0.23.0 --locked

If a check is not applicable or cannot run locally, state why in the pull request and rely on the matching CI job.

## Dependency updates

- Update Cargo.toml intentionally; do not hand-edit Cargo.lock.
- Run cargo update only when an update is intended, then inspect the full Cargo.lock diff.
- Run the complete quality checks and dependency audit after changing dependencies.
- Keep exact framework pins unless an ADR records the reason to change them.

## Tests

- Add unit tests for domain rules and coordinate math.
- Add integration tests for command acceptance/rejection and resulting state changes.
- Use deterministic seeds and manually controlled time in simulation tests.
- Add save fixtures whenever a persisted schema changes.
- Add network impairment and reconnect tests when multiplayer code is introduced.
- Do not assert performance targets without recording benchmark environment and workload.

## Pull requests

A pull request should include:
- Problem and intended behavior.
- Scope and explicit non-goals.
- Design trade-offs and any ADR changes.
- Tests run and results.
- Screenshots or recordings for visual changes.
- Platform implications, especially WASM/mobile.
- Known limitations and follow-up issues.

Do not merge while required CI checks are failing. Do not include unrelated refactors or large asset additions in a foundation or bug-fix pull request.

## Documentation and decisions

Update the architecture and roadmap when a dependency boundary or player-facing contract changes. Record long-lived choices under docs/decisions with context, decision, alternatives, consequences, and status.

## Content and licensing

Do not commit third-party models, textures, fonts, sounds, maps, or code without recording provenance and license compatibility. The repository has no selected project license or LICENSE file yet; keep contributions original or separately cleared until the owner chooses and adds a license.
