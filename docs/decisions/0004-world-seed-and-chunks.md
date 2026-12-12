# ADR-0004: Seeded Terrain, Sparse Chunks, and Render Residency

- Status: Accepted
- Date: 2026-12-08 (updated 2026-12-10)

## Context

The early prototype used a flat tile vector. P04 requires a world that can be explored beyond a fixed 64x64 allocation while keeping deterministic terrain, negative coordinates, cross-chunk road connectivity, and player edits independent from render entities.

## Decision

- Integer TileCoord is authoritative. Chunk lookup uses Euclidean division and remainder so negative coordinates map consistently to the chunk on their mathematical floor.
- Default chunk edge is 16 tiles; configured chunk edges are normalized to a bounded maximum before allocation.
- Canonical tile state is stored sparsely in BTreeMap<ChunkCoord, ChunkData>. MapResource may retain optional finite bounds for bounded test/scenario maps; infinite mode has no finite bounds.
- Each chunk stores deterministic generated terrain plus tile data and a set of indices modified by simulation/player actions.
- Terrain generation is a pure function of world seed and integer tile coordinates. It does not depend on load order or a global RNG.
- Regenerating terrain never overwrites modified tile indices.
- Unmodified chunks may be dropped from authoritative memory and regenerated. Chunks with modifications remain in memory for the current session. This is not disk persistence.
- RoadGraph remains authoritative and coordinate-based. Road/frontage resolution does not depend on whether the related chunk is rendered.
- Client rendering uses a separate ChunkRenderCache with visible-region selection, nearest-first queueing, load budget, resident budget, and independent operation pins. Render entities contain no authoritative tile state.
- `TileChanged` marks only the chunk containing the changed tile. `RoadGraphChanged` also marks the chunks containing the changed road tile and its four cardinal neighbors, because a road topology change can alter adjacent intersection/frontage visuals.
- ChunkStreamingMetrics reports resident/stored/modified chunk counts, queue depth, per-frame load/unload/rebuild counts, mesh entity count, and an estimate of allocated tile payload bytes only.

## Consequences

- Negative and positive tile coordinates share one deterministic coordinate contract.
- Editing a tile survives render unload/reload during the current session. Modified chunks can grow session memory as explored areas are edited; no save format or edit journal exists yet.
- Visible render entities are bounded by the configured resident budget, except chunks explicitly pinned for an active operation or pending confirmation.
- The resident budget bounds chunk render roots, not every other game entity or every byte of process memory.
- Absolute f32 render transforms are still derived from integer coordinates. Floating-origin rebasing and extreme-distance visual precision work remain future hardening.
- Runtime performance counters exist, but no native frame-time or memory benchmark is claimed without captured profiling results.
