# ADR-0008: Sparse World Storage and Chunk Streaming

- Status: Accepted
- Date: 2026-12-10

## Context

`MapResource` previously allocated a fixed `64 x 64` `Vec<TileData>` upfront and rejected negative coordinates. Free camera navigation and chunk streaming require unbounded coordinates, deterministic on-demand terrain, and decoupled render caches.

## Decision

- `MapResource` stores chunks in `BTreeMap<ChunkCoord, ChunkData>`. `AppConfig::default()` intentionally selects `infinite_world: true` for the free-navigation city-builder experience; setting it to `false` selects bounded `MapBounds` for finite scenarios and tests. This is a deliberate gameplay default, not an implicit map-size fallback.
- `TileCoord -> ChunkCoord` uses Euclidean floor division (`div_euclid` / `rem_euclid`) so negative and positive coordinates partition cleanly without gaps or duplicates. `TileCoord` is currently signed 32-bit; this is a very large sparse coordinate space, not a mathematically unbounded integer plane.
- Deterministic terrain elevation is evaluated per `(x, y, world_seed)` without global RNG state; `ChunkData::modified_tiles` prevents terrain regeneration from overwriting player modifications.
- `ChunkRenderCache` forms the 8 near/far viewport-frustum vertices, intersects the frustum's 12 edges with the `y = 0` ground plane, takes the resulting world-space AABB, converts it to unclamped chunk coordinates, adds a padding ring, and clips candidates with `MapResource::chunk_bounds`. This includes the visible footprint when viewport corners lie outside a finite map or corner rays do not reach the ground.
- `MapResource::get` reads only resident chunks; `MapResource::tile` provides a non-allocating deterministic read for non-resident terrain. Mutable tile access marks a chunk modified only when the tile value actually changes.
- Authoritative modifications stay in `MapResource`, `RoadGraph`, and `BuildingRegistry` when render entities are unloaded. Modified `ChunkData` remains in memory for the session; this milestone does not add disk persistence.
- `ChunkRenderCache` records a resident budget, load budget, visible-region padding, and independent pin sets for external operations, pending demolition confirmation, and active road drag. The effective selection is the union of all pin sets. Each frame the load queue is rebuilt in the current nearest-first selected-visible order, excluding already resident chunks.
- `ChunkStreamingMetrics` exposes current resident/stored/modified counts, load queue depth, per-frame load/unload/rebuild counters, mesh entity count, and an estimate of allocated tile payload bytes (not total process memory).

## Consequences

- A resident render chunk is unloaded when it leaves the current selected-visible set and is not pinned, regardless of whether the resident count is above or below the resident budget. The resident budget limits selection/loading, not the condition for unloading an already resident visual. Pinned operation chunks may exceed the budget. Unmodified authoritative chunk data can then be dropped and regenerated; modified chunk data remains in session memory while its render entities are unloaded. There is no disk save format yet. Absolute `f32` render transforms still lose precision at extreme coordinates; floating-origin rebasing is deferred. Telemetry counters are available, but native benchmark results must be captured before performance is claimed.
