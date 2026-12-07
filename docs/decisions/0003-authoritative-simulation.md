# ADR-0003: Reuse one authoritative simulation core

- Status: Accepted
- Date: 2026-12-07

## Context

Bekartos-City targets both single-player and client-server multiplayer. Maintaining different gameplay implementations would create rule drift and make later networking expensive.

## Decision

- Keep domain state transitions in the simulation crate.
- Single-player embeds the simulation plugin in the client process as a local authority.
- Multiplayer will run the same simulation crate on a dedicated authoritative server.
- Client input is expressed as commands; clients do not submit final world state.
- Rendering and UI are projections of world state, not sources of gameplay truth.

## Consequences

- The simulation crate must remain render-free and usable in a headless app.
- Multiplayer transport and state replication can be added without rewriting simulation rules.
- The initial client prototype is locally authoritative only; it is not multiplayer-ready.
