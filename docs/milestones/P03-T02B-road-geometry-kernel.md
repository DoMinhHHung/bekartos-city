# P03-T02B — Curved Road Geometry, Topology, Footprints, and Simulation Integration

Status: B1–B6 implementation delivered on `feat/p03-t02b-road-geometry-kernel`; awaiting final CI on the docs/update head and independent review. This does not complete P03-T02C/D/E.

Implementation base: `2411aa6b7040209626ef2748f1d2f9f011ffe7b4` (main at branch creation).

## Goal

Add a deterministic curved-road domain and simulation path without breaking the existing orthogonal Local/Collector graph, profile catalog, legacy placement costs, frontage rules, or command queue behavior.

## Delivered slices

### B1 — Fixed-point curve kernel

- `RoadPoint` uses 256 signed integer geometry quanta per tile and is range-checked against the complete `TileCoord(i32)` domain.
- Exact tile conversion is available only for tile-aligned points. Fractional values are never truncated into tile coordinates.
- `RoadCurve` supports line, quadratic Bézier, and cubic Bézier primitives.
- Bézier flattening uses degree-aware dyadic de Casteljau subdivision, integer `i128` intermediates, round-to-nearest ties-to-even output, checked arithmetic, and hard depth/point/chord/flatness limits.
- Every emitted polyline vertex keeps a monotonic source parameter in the `[0, u32::MAX]` interval. Deserialization revalidates geometry and parameter-array invariants.

### B2 — Logical segment identity and shared ownership

- `RoadSegmentId` is independent from topology edge IDs and ECS entities.
- IDs are monotonically reserved through the existing `RoadGraph` allocator and are not re-used after deletion.
- Logical segment records preserve profile, source centerline, and ordered topology parts.
- A topology edge may have multiple logical owners only when profile/direction constraints permit sharing. Each owner has a reciprocal source interval.
- Partial extensions create a new logical segment and add ownership to shared edges. Removing either segment first removes only that owner's references; a shared edge survives until its last owner is removed.
- Removing a road tile updates every affected legacy segment record, trims source intervals on surviving runs, and prunes empty records.
- The legacy Local/Collector placement/removal APIs remain available and preserve their existing construction-cost and graph behavior.

### B3 — Deterministic polyline topology planner

- The built-in compatibility matrix contains all 29 profiles and is tested as a symmetric 29-by-29 matrix.
- Candidate generation uses deterministic conservative AABBs padded by the configured 4-quantum flattening tolerance. Candidate lists are normalized, bounded, and must be complete; a caller cannot omit a potentially intersecting pair.
- Exact integer segment predicates operate on the emitted quantized polylines. Endpoint contacts and integer-quantized crossings return source parameters for both logical segments.
- Non-quantized crossing coordinates and positive-length collinear overlaps are rejected.
- Multiway intersections at the same quantized point are clustered into one junction with deterministic incident ordering.
- Split plans include both logical segment endpoints, all interior junction split points, stable source parameter ranges, and derived `RoadTopologyEdge` records.
- A segment self-intersection is rejected. Non-adjacent self-near-contacts within the flattening ambiguity envelope are also rejected.
- If two flattened centerlines are within the conservative near-contact envelope but do not produce an exact quantized polyline intersection, the planner returns `AmbiguousNearContact`. This avoids silently treating a possible curved tangency/crossing as disconnected.

**Precision boundary:** B3 solves intersections of deterministic quantized polylines, not continuous Bézier root equations. The integrated network flattening tolerance is 4 quanta (1/64 tile) and maximum chord is 64 quanta (1/4 tile). Near contacts in the conservative 8-quantum envelope (plus integer-predicate margin) are rejected for redraw rather than guessed. Exact mathematical Bézier tangency parameters are not claimed.

The topology planner is a pure derived plan over both legacy segment records and curved segment records. It does not rewrite the legacy `RoadGraph` into curve topology. That commit boundary is deliberately preserved for safe migration and later rendering.

### B4 — Profile-aware occupancy and curved frontage

- Map tile size is converted from finite `f32` meters to integer millimeters through exact IEEE-754 bit decomposition and ties-to-even rounding. Invalid or out-of-range values are rejected.
- Profile cross-sections are converted into checked left/right extents.
- Occupancy rasterizes quantized centerline segments against closed tile AABBs expanded by the conservative road half-width. Boundary touches count as occupied.
- Occupancy is unioned for the complete geometry network before frontage is derived. This prevents a junction arm from granting frontage onto another arm's occupied tiles.
- Frontage candidates retain profile identity, side, and source parameter. End caps do not grant frontage. Only explicit profile `FrontageZones` grant R/C/I frontage.
- The legacy `RoadGraph` cardinal frontage API remains unchanged. Curved frontage is queried through the separate geometry index.

The occupancy envelope is intentionally conservative at diagonal corners. It is a simulation blocker/footprint, not a rendered road polygon.

### B5 — Fixed-tick simulation integration

- Added typed fixed-tick requests for curve placement and logical-segment removal.
- The command queue remains persistent FIFO and bounded. Curve/topology mutations use a conservative 4,096-work-unit reservation when curved geometry exists; zone-paint and building commands retain their one-unit reservation.
- A curve ID is reserved on a staged `RoadGraph` before planning. The plan verifies that this reservation is still the latest shared allocation at commit.
- Curve placement prepares a cloned graph/network state, validates profile, map bounds, zones, footprint, topology compatibility, candidate/work limits, and construction funds, then commits the staged graph/network and debits the budget only after every validation succeeds.
- Add plans validate the geometry revision, map tile-size conversion, legacy logical-segment snapshot, allocator reservation, and the zone/road read-set of every occupied footprint tile before commit.
- Remove plans validate the geometry revision and the legacy logical-segment snapshot before commit.
- Legacy road placement/removal and road-clearing operations rebuild curved topology/index state on staged graph/map copies and are rejected if their combined work exceeds the fixed-tick limit.
- Zone placement checks both legacy and curved occupancy/frontage. Building creation checks both systems through the geometry-aware lot/registry API.
- Tile-level clear/remove does not partially delete a curve. Curves are removed by logical `RoadSegmentId`.
- Curve occupancy is kept in a separate index; curved roads do not write synthetic `TileData.has_road` values or fabricate old orthogonal `RoadEdgeId` values.

### B6 — Regression and adversarial tests

Coverage includes coordinate and serde boundaries; deterministic/reversible flattening; arithmetic-overflow and sampling rejection; integer-polyline intersection and source-parameter mapping; endpoint/collinear/near-contact/self-contact handling; complete candidate sets; compatibility matrix and multiway junctions; shared ownership and both delete orders; width/footprint/frontage; fixed-tick placement/removal; incompatible junction rollback; clear-by-tile rejection; building frontage; map/allocator/graph stale-plan rejection; and bounded-work cases.

## Prototype limits and rejection policy

These are conservative first-integration limits, not a claim about supported full-city scale:

| Limit | Value |
|---|---:|
| Combined logical legacy + curved road segments | 64 |
| Per-curve flattening depth | 7 |
| Per-curve maximum emitted polyline points | 129 |
| Flatness tolerance | 4 quanta |
| Maximum chord length | 64 quanta |
| Per-curve footprint candidates tested | 1,024 |
| Curved occupancy + frontage index tile count | 1,024 |
| Topology work estimate | 2,048 |
| Curved/topology-changing command reservation | 4,096 work units |
| Pending fixed-tick queue | 4,096 commands |
| Commands processed per fixed tick | 64 |

An input exceeding any applicable limit is rejected with a structured outcome before commit. Topology work counts candidate scans, self/pair predicates, index construction, graph reads/copies, curve sampling, footprint rasterization, and changed-index output.

## Explicitly not delivered by P03-T02B

- Road ribbon/lane rendering, per-chunk visual cache, and curved previews.
- Client road tools and touch/mouse interaction modes (Straight, Curved, Freeform, Grid, Parallel, Replace/Upgrade).
- Profile selection UI and atomic profile replacement/upgrades.
- Elevation, bridges, tunnels, cut/fill, ramps, roundabouts, cul-de-sacs, and intersection controls.
- Traffic routing, vehicles, transit simulation, parking behavior, noise, and land-value simulation.
- Versioned save/load DTOs or road geometry persistence/migration.
- Continuous exact Bézier/Bezier algebraic root solving. The current deterministic polyline kernel rejects ambiguous near contacts rather than guessing.

## Follow-up dependencies

1. **P03-T02C — Road mesh and preview:** consume `RoadGeometryNetwork` centerlines, topology edges, and footprints. Do not regenerate authoritative geometry from renderer transforms.
2. **P03-T02D — Road tools/UI:** add client-side profile selection, previews, snapping, guides, and input state machines. The simulation continues to make the final placement decision.
3. **P03-T02E — Structures and advanced intersections:** extend the topology/height model for ramps, bridges/tunnels, roundabouts, cul-de-sacs, and controls.
4. **Phase 7 — Save/load:** define a versioned DTO with geometry quantum, allocator high-water, logical segments, topology ownership/source intervals, profile IDs, and footprint-rebuild rules before persisting cities.

## Verification record

- Base main at branch creation: `2411aa6b7040209626ef2748f1d2f9f011ffe7b4`.
- PR: [#7 — deterministic fixed-point curve geometry kernel](https://github.com/DoMinhHHung/bekartos-city/pull/7).
- Local Cargo commands were not run in the editing environment because a Rust toolchain was unavailable there. The authoritative verification record is the GitHub Actions run for the final PR head: formatting, Clippy, native Linux/Windows/macOS checks, declared Rust 1.97.1 MSRV, workspace tests, WASM build, and dependency audit.
