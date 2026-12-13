# P03-T02 — Road Network v2: Catalog, Curves, Tools, and Intersections

Status: P03-T02A (profile catalog and migration) is complete on `main`. The P03-T02B geometry-kernel candidate is pushed on `feat/p03-t02b-quantized-curve-geometry`; GitHub Actions CI run 350 passed on `fc03c7d423f862581672c5c25b5512ca8feb262e`. Independent review is pending. P03-T02 as a whole remains in progress.

## Goal

Evolve the orthogonal prototype into a profile-driven road network while preserving authoritative simulation state, stable topology, deterministic behavior, and all existing Local/Collector behavior.

## Current baseline

P03-T02A provides 29 stable road profiles, profile metadata on graph edges, one-way/asymmetric direction data, explicit zone frontage policies, and bounded fixed-tick profile-placement commands. The current authoritative `RoadGraph` is still an orthogonal tile-center graph. Legacy Local/Collector costs, overlap behavior, node identity, side-aligned frontage, and zone-retention behavior are compatibility contracts.

The current graph has no persisted-road DTO. Persistence must remain out of scope until a versioned save format and migrations are designed.

## P03-T02A — Profile catalog and migration

Status: complete.

- Stable IDs and 29 validated built-in profiles.
- Small/Medium/Large/Highway classes, surface, lane layout, transit, cross-section, features, access and frontage policy.
- Legacy `RoadType::Local` and `RoadType::Collector` map to profile IDs 6 and 8.
- Directional lane and cross-section accessors are correct from either endpoint.
- Existing straight-road costs and graph behavior remain unchanged.
- Profile placement runs through the fixed-tick FIFO queue with its existing command/work/pending limits.
- Profile frontage is explicitly defined and pinned by golden tests.

## P03-T02B — Deterministic quantized curve geometry

Goal: establish a small, independently testable geometry kernel. This slice does not mutate `RoadGraph`, `MapResource`, budget, frontage, or simulation queues.

Implementation contract:

- Authoritative points use signed integer quanta: 256 quanta per tile. The unit is independent of the configured meter size and is not a render-space transform.
- A tile center maps exactly to `tile * 256 + 128`, including negative and extreme `TileCoord` values.
- Supported coordinates are bounded to the signed tile-coordinate domain. All geometric products use checked `i128` intermediates.
- The first curve primitive is a cubic Bézier with four explicit control points. Open and closed curves are valid geometry inputs; topology will decide later whether a closed road loop is supported.
- Curve parameters use a Q24 interval from 0 through 2^24. Samples are emitted in increasing parameter order; the original start and end points are preserved exactly.
- Subdivision uses integer de Casteljau midpoint operations with round-to-nearest, ties-to-even. No floating-point arithmetic or platform-dependent trigonometry is used in authoritative sampling.
- A leaf is accepted only when both control points lie within the configured conservative distance tolerance of the finite chord segment and the chord is within the configured maximum length.
- Sampling is iterative and bounded by a maximum subdivision depth and maximum sample count. Invalid options, arithmetic overflow, or an unmet bound produce an error; partial sample output is never returned.
- The returned deviation field is a conservative upper bound equal to the configured flatness tolerance plus the maximum subdivision depth, accounting for the bounded integer midpoint rounding error.
- The defaults are 4 quanta flatness, 64 quanta maximum chord length, depth 16, and 4,097 samples. Limits are validated before work starts.

Explicitly out of scope for T02B:

- Road segment IDs, topology nodes/edges, overlap ownership, edge splitting, graph connectivity, and removal.
- Curve/curve or curve/line intersection detection.
- Road-width occupancy, tile footprint, zoning frontage, lot generation, and class compatibility at junctions.
- Road construction cost and budget mutation.
- Serialization migration, simulation queue integration, road meshes, previews, and placement tools.
- Minimum-radius enforcement, bridges, tunnels, ramps, and roundabouts.

These are intentionally excluded rather than approximated with an algorithm whose correctness has not been established.

## Follow-on implementation slices

1. **P03-T02C — Segment identity and graph integration**
   - Introduce stable logical segment identity separately from topology edge identity.
   - Define an explicit polyline/curve segment DTO and canonical parameter intervals.
   - Define ownership for shared topology edges and deterministic split/reverse/delete semantics.
   - Preserve the existing orthogonal graph API and all legacy Local/Collector fixtures through an adapter.
   - Establish transactional plan/apply semantics and version/revision checks before mutating map, graph, or budget.

2. **P03-T02D — Intersections, occupancy, and frontage**
   - Choose and prove a bounded deterministic intersection algorithm; reject unresolved/ambiguous inputs rather than silently miss crossings.
   - Define endpoint, tangent, overlap, multi-way, and near-coincident policies.
   - Add spatial indexing with validated limits and complete candidate enumeration.
   - Define exact integer footprint and side-based frontage algorithms, including negative chunk boundaries.
   - Add the complete profile-pair compatibility fixture. Highway-to-local access requires explicit transition/ramp topology.
   - Preserve zone state when road access is removed.

3. **P03-T02E — Road mesh and preview**
   - Generate profile-aware ribbon meshes from authoritative centerline samples and cross sections.
   - Partition geometry by chunk without changing logical segment identity.
   - Rebuild only dirty chunk/profile outputs and bound retained render caches.
   - Keep preview output separate from authoritative simulation state.

4. **P03-T02F — Road tools and UI**
   - Implement Straight, Curved, Freeform, Grid, Parallel, and Replace/Upgrade modes.
   - Add profile selection, endpoint/intersection/midpoint/angle/zone-grid snapping, and deterministic road guides.
   - Make client placement preview a pure query; only fixed-tick simulation acceptance changes authoritative state.
   - Preserve cancel/undo semantics and mouse/touch input behavior.

5. **P03-T02G — Structures and intersection controls**
   - Add elevation sections, bridge/tunnel/cut-fill constraints, ramps, roundabouts, cul-de-sacs, and supported intersection controls.
   - Add topology, clearance, and chunk-boundary regression tests.

## Acceptance gates for the complete P03-T02 milestone

- Straight/curved/freeform placement is deterministic and commits atomically.
- Curves remain topologically connected through crossings and shared nodes; removal preserves unrelated segments.
- Existing Local/Collector costs, duplicate rejection, partial-overlap behavior, frontage, and graph effects remain unchanged.
- One-way and asymmetric direction semantics are correct along all split edges and junction approaches.
- Highway/local transitions require explicit supported topology.
- Zone frontage is derived from the geometric road side and profile policy; loss of frontage never silently deletes placed zones/buildings.
- Chunk streaming does not lose, duplicate, or visually detach road geometry.
- Native and WASM checks pass; runtime evidence and performance measurements are recorded before the full milestone is marked complete.

## References

- Cities: Skylines (CS1) User Manual, Roads: https://shared.akamaihd.net/store_item_assets/steam/apps/255710/manuals/CitiesSkylines-UserManual_EN.pdf
- Cities: Skylines II Road Tools: https://www.paradoxinteractive.com/games/cities-skylines-ii/features/road-tools
- Cities: Skylines II Detailer's Patch #2: https://www.paradoxinteractive.com/games/cities-skylines-ii/news/detailers-patch-2
