## Summary

Describe the problem and the behavior introduced by this change.

## Scope

- Included:
- Explicitly not included:

## Design and compatibility

- Architecture / ADR changes:
- Data or save-format impact:
- Desktop / Windows / macOS / Linux impact:
- WASM / browser / touch impact:

## Validation

- [ ] cargo metadata --locked --format-version 1 --no-deps
- [ ] cargo fmt --all -- --check
- [ ] cargo check --locked --workspace --all-targets --all-features
- [ ] cargo test --locked --workspace --all-targets --all-features
- [ ] cargo clippy --locked --workspace --all-targets --all-features -- -D warnings
- [ ] WASM build (when relevant)
- [ ] Dependency audit (when dependencies or lockfile change)
- [ ] Relevant CI jobs pass

If a check was not run, explain why:

## Visual evidence

Add screenshots or recordings for visual/input changes. State the platform and resolution.

## Risks and follow-up

List known limitations, migration risks, and follow-up work.
