# ADR-0004: Seeded Terrain and Grid-Aligned Chunks

- Status: Accepted
- Date: 2026-12-08

## Context

The prototype map was a flat vector of tile data rendered as independent sprites. Phase 2 needs configurable worlds and stable coordinate/chunk rules before larger maps, streaming, save formats, or multiplayer snapshots are introduced.

## Decision

- Keep tile coordinates zero-based, integer, and origin-relative.
- Keep the world origin at the center of the map; derive tile centers from the configured tile pitch.
- Use a default chunk edge of 16 tiles. Chunk coordinates are zero-based and are derived from valid tile coordinates using integer division.
- Define chunk bounds as minimum-inclusive and maximum-exclusive. Edge chunks are clipped to map dimensions.
- Keep world seed, dimensions, tile size, chunk edge, and terrain amplitude in AppConfig.
- Generate initial terrain with deterministic seeded value noise and store the result in TileData. Do not add a random-number dependency for this first terrain pass.
- Keep rendering entities in the client. Chunk identity is presentation metadata and must not leak into gameplay rules.

## Consequences

The same configuration and seed generate the same tile elevations in the same implementation. This does not promise bit-identical floating-point results across architectures or compiler versions.

Chunks provide a stable unit for dirty visual refreshes. The current client still creates one sprite per tile; visible-chunk culling, streaming, slope rendering, map-file loading, and performance benchmarking remain open work.

Changing chunk size or terrain generation after saves exist will require an explicit versioned map/save migration.
