# ADR-0008: Sparse World Storage and Chunk Streaming

- Status: Accepted
- Date: 2026-12-10

## Context

`MapResource` previously allocated a fixed `64 x 64` `Vec<TileData>` upfront and rejected negative coordinates. Free camera navigation and chunk streaming require unbounded coordinates, deterministic on-demand terrain, and decoupled render caches.

## Decision

- `MapResource` stores chunks in `BTreeMap<ChunkCoord, ChunkData>`. `AppConfig::default()` intentionally selects `infinite_world: true` for the free-navigation city-builder experience; setting it to `false` selects bounded `MapBounds` for finite scenarios and tests. This is a deliberate gameplay default, not an implicit map-size fallback.
- `TileCoord -> ChunkCoord` uses Euclidean floor division (`div_euclid` / `rem_euclid`) so negative and positive coordinates partition cleanly without gaps or duplicates. `TileCoord` is currently signed 32-bit; this is a very large sparse coordinate space, not a mathematically unbounded integer plane.
- Deterministic terrain elevation is evaluated per `(x, y, world_seed)` without global RNG state; `ChunkData::modified_tiles` prevents terrain regeneration from overwriting player modifications.
- `ChunkRenderCache` calculates visible chunks by intersecting the 4 `Camera3d` viewport corner rays with the `y = 0` ground plane, expands by a 1-chunk padding ring, loads up to a per-frame budget, rebuilds only dirty chunks, and unloads distant non-protected chunks exceeding the resident budget.
- `MapResource::get` reads only resident chunks; `MapResource::tile` provides a non-allocating deterministic read for non-resident terrain. Mutable tile access marks a chunk modified only when the tile value actually changes.
- Authoritative modifications stay in `MapResource`, `RoadGraph`, and `BuildingRegistry` when render entities are unloaded. Modified `ChunkData` remains in memory for the session; this milestone does not add disk persistence.
- `ChunkRenderCache` records a resident budget, load budget, visible-region padding, and independent pin sets for external operations, pending demolition confirmation, and active road drag. The effective selection is the union of all pin sets.
- `ChunkStreamingMetrics` exposes current resident/stored/modified counts, load queue depth, per-frame load/unload/rebuild counters, mesh entity count, and an estimate of allocated tile payload bytes (not total process memory).

## Consequences

- Exploring distant regions no longer keeps unbounded render entities alive. Unmodified chunks can be regenerated; modified chunks remain resident in authoritative memory, so edited regions can grow session memory. There is no disk save format yet. Absolute `f32` render transforms still lose precision at extreme coordinates; floating-origin rebasing is deferred. Telemetry counters are available, but native benchmark results must be captured before performance is claimed.
