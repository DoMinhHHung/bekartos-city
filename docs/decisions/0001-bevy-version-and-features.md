# ADR-0001: Pin Bevy and Rust toolchain

- Status: Accepted for the initial foundation
- Date: 2026-12-07

## Context

The client must compile for desktop and wasm32-unknown-unknown. Bevy APIs and feature sets evolve between releases, and enabling all default features would unnecessarily pull in audio and multi-threaded support for the first prototype.

## Decision

- Pin Bevy crates to 0.20.1.
- Use Rust 1.100.1 in rust-toolchain.toml.
- Keep workspace MSRV at 1.97.1, the minimum declared by Bevy 0.20.1.
- Use Bevy's 2D/3D render feature sets (`2d_bevy_render`, `3d_bevy_render`, `bevy_ui`) and WebGL2 browser feature for Camera3d and confirmation UI (see ADR-0009).
- Do not enable multi_threaded in this shared desktop/WASM client configuration.

## Consequences

- Dependency changes are deliberate and reviewed.
- WASM is compiled in CI, but browser runtime compatibility remains a separate validation task.
- Desktop parallelism may be lower than a default-feature Bevy build; profile first and revisit only if measured requirements justify separate target feature sets.
