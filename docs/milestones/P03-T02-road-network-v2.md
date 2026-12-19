# P03-T02 — Road Network v2: Catalog, Curves, Tools, and Intersections

Status: P03-T02A/B are implemented and P03-T02C is merged to `main` via PR #11 (`2e7ed622`). P03-T02D1 implementation is on PR #12; D1.1 hardening is in progress on `feat/p03-t02d1-straight-road-tools`. D2 Curved/Freeform has a standalone specification; implementation remains blocked on the D1.1 hardening exit gate. D3/D4 and P03-T02E remain open. P03-T02 as a whole remains in progress.

## Current stabilization gate

P03-T02D1.1 is specified in `docs/milestones/P03-T02D1.1-hardening.md`. It is a correctness and bounded-capacity pass, not a new placement tool. D2 must wait for the scheduler/plan budget separation, startup smoke, UI picking, geometry removal, preview parity, straight-road capacity, incremental planning, and native input gates in that document.

## Goal

Replace the current two-type, orthogonal tile-path prototype with a data-driven road network suitable for a Cities: Skylines-style city builder. Preserve simulation authority and stable topology; do not model every road as a single enum variant or as a boolean road tile.

## Reference behavior researched

- Cities: Skylines (CS1) documents Straight, Curved, Freeform, and Upgrade road tools, zone-grid snapping, and one-way direction based on the drawn segment direction. Its manual also notes that road classes affect zoning suitability, noise, and nearby land value.
- Cities: Skylines II groups roads into Small, Medium, Large, and Highway categories; supports two-way, one-way, and asymmetric lane layouts; and adds Grid, Parallel, Replace, snapping/guides, elevation, cut/fill, bridges, tunnels, ramps, pedestrian streets/paths, bus-only roads, bus lanes, tram tracks, intersections, and roundabouts.
- CS2's later road updates add more asymmetric lane combinations, parking-road variants, one-way gravel/alley/pedestrian streets, cul-de-sacs, and route/traffic diagnostics.

References:
- CS1 User Manual, Roads: https://shared.akamaihd.net/store_item_assets/steam/apps/255710/manuals/CitiesSkylines-UserManual_EN.pdf
- CS2 Road Tools feature: https://www.paradoxinteractive.com/games/cities-skylines-ii/features/road-tools
- CS2 Detailer's Patch #2: https://www.paradoxinteractive.com/games/cities-skylines-ii/news/detailers-patch-2

## Scope and catalog

### 1. Data-driven road profiles

Use stable profile IDs and profile data, not a growing enum whose variants encode every combination.

- Road class: Small, Medium, Large, Highway.
- Surface: Dirt/gravel/asphalt/concrete.
- Lane layout: lane count per direction, two-way, one-way, and asymmetric layouts (for example 3+1, 4+2, 5+2, 3+2).
- Cross-section features: sidewalks, wide sidewalks, parking, bike lanes, bus lanes, tram tracks, median, grass/tree verges, and sound barriers.
- Access policy: allowed vehicle classes, pedestrian access, service/delivery access, and whether adjacent zoning/frontage is allowed.
- Operational metadata: speed class, width, construction cost, maintenance/noise parameters, and elevation/structure compatibility.

Initial profile families should include:
- Dirt/gravel local road and one-way gravel road.
- Alley and one-way alley.
- Small two-lane two-way and one-way roads.
- Medium four-lane two-way and asymmetric roads.
- Large six-lane and asymmetric six-/seven-lane roads.
- Highway two-/three-/four-/six-lane and asymmetric highway variants.
- Pedestrian path, pedestrian street, bus-only/service road, and tram-only alignment.
- Parking-road profiles and quay/shoreline-compatible profile hooks where relevant.

Optional road features must be composable modifiers where possible, not duplicated profile types.

### 2. Stable road geometry and topology

- Introduce stable RoadSegmentId and explicit intersection/node identity independent from ECS Entity IDs.
- Represent centerlines as quantized world-space points. Keep authoritative geometry deterministic and serializable; do not use render transforms as source of truth.
- Support straight segments, quadratic/cubic curve segments, and freeform polylines.
- Sample curves using bounded error/spacing and deterministic quantization; produce a tile/lot frontage footprint separately from the visual mesh.
- Split segments at intersections and maintain reciprocal graph connectivity.
- Preserve stable IDs when a segment is replaced/upgraded where topology allows.
- Validate self-intersection, duplicate/overlapping geometry, invalid endpoints, minimum radius, width conflicts, and out-of-world coordinates atomically.

### 3. Road placement tools

- Straight: two-point placement.
- Curved: start, bend/control point, end.
- Freeform: append waypoints with cancel/finish behavior.
- Grid: three-stage rectangular road-grid placement.
- Parallel: generate paired centerlines at configurable spacing; maintain consistent offsets through curves.
- Upgrade/Replace: replace profile or modifiers on existing segments while preserving compatible topology.
- Snapping: endpoints, intersections, segment midpoints, angle increments, zone grid, and parallel alignment.
- Road guides: length, angle, grade/slope, radius, width, cost, and invalid-placement feedback.

### 4. Structures and intersections

- Ground-level, elevated, bridge, tunnel, and cut/fill road sections with explicit clearance and grade constraints.
- Entry/exit ramps and lane merges for highways.
- Automatic T and cross intersections when compatible segments cross.
- Roundabouts with configurable size and lane configuration.
- Cul-de-sacs and supported transition pieces.
- Intersection controls: traffic lights, stop/yield signs, crosswalks, turn-lane metadata, and pedestrian crossings.

### 5. Rendering and chunk streaming

- Generate road ribbon meshes from centerline plus profile cross-section; include lane markings, sidewalks, medians, and optional feature meshes.
- Clip or partition long road meshes by chunk without changing authoritative segment identity.
- Rebuild only chunks touched by topology/profile/feature changes.
- Keep preview meshes separate from authoritative road state.
- Batch geometry by chunk/profile where it improves measured performance; avoid per-tile entity explosion.
- Keep visual material/mesh caches bounded and reusable.

### 6. Simulation semantics

- One-way direction follows segment orientation.
- Lane direction and allowed traffic classes are explicit data.
- Zoning frontage is derived from road geometry and profile policy, not simply any adjacent road tile.
- Road upgrades/replacements are atomic and have deterministic costs.
- Bus/tram/bike/pedestrian facilities are represented now as network metadata; actual transit/traffic simulation is a later milestone.
- Road maintenance, parking choice, traffic flow, route finding, and noise/land-value effects are later simulation systems unless explicitly added by a separate scope.

## Implementation slices

1. **[x] P03-T02A — Road profile catalog and migration**
   - Define stable profile IDs, categories, cross-section and access metadata.
   - Add built-in parking, bike-lane, tree-verge, and grass-verge presets.
   - Store profile identity and the drawn forward endpoint on authoritative road edges; keep graph nodes topology-only so different profiles share intersections. Directional lane, bus-lane, and left/right cross-section allocations remain correct when traversing either endpoint.
   - Map legacy Local/Collector requests to stable profile IDs 6/8 with unchanged 15,000 minor-unit per-tile costs.
   - Apply construction cost from profile metadata and explicit per-profile `FrontageZones`: dirt/gravel and Small+ local profiles allow R/C/I; alleys and pedestrian paths allow R; pedestrian streets allow R/C; Highway, Bus-Service-Only, and Tram-Only profiles allow no zoning frontage. Industrial frontage requires both delivery and service access.
   - Count frontage only on a road side aligned with the lot-facing side; segment end caps do not grant frontage.
   - Add a profile-ID fixed-tick command path while preserving legacy request compatibility; cap processing at 64 commands and 4,096 work units per tick, cap pending commands at 4,096, reject/count queue-full enqueues, and expose queue depth plus last-tick processed count.
   - Add graph, frontage, cost, migration, fixed-tick, and workspace regression tests.

2. **[x] P03-T02B — Curved geometry and road graph foundation**
   - [x] B1: fixed-point RoadPoint and deterministic bounded line/quadratic/cubic Bézier flattening. See ADR-0010.
   - [x] B2: stable logical segment IDs, source-parameter intervals, reciprocal edge ownership, shared-edge deletion semantics, and the legacy orthogonal graph adapter. See ADR-0011.
   - [x] B3: 29-profile compatibility matrix, complete conservative candidate generation, exact quantized-polyline intersections, source-parameter splitting, multiway-junction clustering, and rejection of non-quantized/overlap/near-ambiguous contacts. The planner emits derived split topology; it deliberately does not mutate the legacy RoadGraph.
   - [x] B4: integer profile-width occupancy and side-based frontage, with a compatibility boundary for the existing cardinal frontage API. See ADR-0012.
   - [x] B5: typed curve placement/removal in the bounded fixed-tick queue; staged graph/map/geometry changes; allocator, map-read-set, tile-size, graph-snapshot, and geometry-revision guards; budget debit after successful commit. See ADR-0013.
   - [x] B6: regression tests for shared ownership/delete order, topology matrix/intersections, footprint/frontage, command lifecycle, rollback, stale plans, coordinate limits, and work bounds.
   - Prototype hard limits and known precision/storage boundaries are in `docs/milestones/P03-T02B-road-geometry-kernel.md`.
   
3. **P03-T02C — Road mesh, chunk rendering, and shared preview**
   - C1: deterministic client-side mesh builder using fixed-point centerlines and the 29-profile catalog; surfaces, cross-section bands, lane facilities, bounded joins and junction fills.
   - C2: render legacy physical edges and committed curved segments; clip/batch per chunk; rebuild dirty resident chunks only; bound mesh/material caches and cleanup.
   - C3: replace the legacy road preview cuboid with the shared mesh builder while preserving current input/validation behavior; add regression, performance and CI evidence.
   - Keep the scope to these three implementation phases. Do not add road tool modes or profile-picker UI here.
   - Specification: `docs/milestones/P03-T02C-road-mesh-and-preview.md`.
   - Copy/paste executor prompt: `docs/milestones/P03-T02C-grok-implementation-prompt.md`.

4. **P03-T02D — Road tools and UI**
   - [x] D1: 29-profile picker, Straight placement, fixed-point endpoint/junction snapping, 15-degree angle guides, length/angle/width/cost preview, and unified mouse/touch session. Implementation branch: `feat/p03-t02d1-straight-road-tools`; CI/review are required before merge.
   - [ ] D2: Curved and Freeform placement tools.
   - [ ] D3: Grid and Parallel tools with atomic batch validation.
   - [ ] D4: Upgrade/Replace with stable segment identity and deterministic cost deltas.
   - Keep simulation as the only owner of segment-ID allocation, topology validation, construction cost debit, and command processing.

5. **P03-T02E — Structures and intersections**
   - Add elevation, bridges/tunnels/cut-fill, ramps, roundabouts, cul-de-sacs, and intersection controls.
   - Add topology and clearance regression tests.

## P03-T02A completion record

P03-T02A provides the current non-persistent orthogonal graph foundation: road edges store RoadProfileId and canonical/directional orientation; legacy RoadType requests map to profiles 6/8; profile requests apply through the fixed-tick simulation queue with a 64-command limit, a 4,096-work-unit limit, and a 4,096-command pending cap; the queue preserves FIFO order and exposes depth, per-tick processed count, and rejected-full enqueue count. Costs and explicit per-profile frontage-zone sets come from the catalog; frontage is side-based and road end caps do not count; the 29-by-3 profile frontage policy is pinned by a golden test; stale plans cannot overwrite committed graph orientation; malformed edge endpoint accessors return None; lane, bus-lane, and cross-section orientation is exposed relative to either valid endpoint; symmetric graph state is independent of draw direction; invalid profiles and stale plans fail before mutation. At the P03-T02A completion baseline, the client still submitted legacy Local requests. P03-T02D1 now adds the profile-driven Straight tool on `feat/p03-t02d1-straight-road-tools` and enqueues `RoadCurveSegmentRequested`; PR #12 is open and not merged. Legacy `RoadSegmentRequested` and `RoadProfileSegmentRequested` contracts remain supported. RoadGraph is not serialized, so there is no persisted graph-save migration yet. A future versioned save DTO must persist profile IDs and migrate legacy RoadType values before save/load ships.

## Acceptance criteria

- The immutable domain catalog contains all initial built-in profiles with valid width, lane direction, cross-section, explicit zone frontage, and cost metadata. P03-T02D1 provides profile selection and Straight preview/placement on its feature branch; until PR #12 is merged, `main` continues to use its legacy `RoadType::Local` client path.
- Straight/curved/freeform/grid/parallel placement works with deterministic previews and atomic simulation acceptance/rejection.
- Curves render smoothly at multiple zoom levels and do not collapse into blocky tile paths.
- Crossings produce one stable intersection and valid connected topology; removing/replacing a segment preserves unrelated connections.
- One-way and asymmetric direction semantics are correct.
- Chunk streaming does not lose, duplicate, or visually detach road geometry.
- Existing Local/Collector test fixtures and data can be migrated without changing intended topology.
- Desktop and WASM builds pass; native mouse/touch runtime evidence and performance measurements are recorded before completion.

## Explicit non-goals for this milestone

No per-vehicle traffic AI, citywide pathfinding, transit timetables, parking search, road maintenance simulation, or detailed traffic economics. Those depend on the stable road network and belong to the traffic/economy phases.
