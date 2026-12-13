# P03-T02B-1 — Deterministic Road Geometry Kernel

Status: implementation slice delivered on feat/p03-t02b-road-geometry-kernel; not the completion of P03-T02B.

Base: 2411aa6b7040209626ef2748f1d2f9f011ffe7b4 (main at implementation start).

## Goal

Land a small, independently verifiable foundation for the curved-road work without changing the current orthogonal road graph or gameplay behavior.

## Implemented in this slice

- Quantized RoadPoint using 256 quanta per tile, exact tile conversion, signed-boundary checks, and validated deserialization.
- Line, quadratic Bézier, and cubic Bézier curve values.
- Deterministic de Casteljau subdivision using dyadic i128 numerators. The working control points do not accumulate midpoint-rounding error at each subdivision level.
- Conservative finite-segment flatness checks using integer arithmetic and a floor integer square root.
- Ties-to-even conversion for emitted points.
- Configurable flatness, chord-length, subdivision-depth, and point-count limits. Invalid options are rejected. Curves that cannot meet the requested limits are rejected rather than returned at insufficient quality.
- Unit tests for signed tile-coordinate round trips, out-of-range coordinates, tile alignment, line spacing, deterministic quadratic/cubic sampling, exact reverse symmetry, budget rejection, arithmetic-overflow rejection, and degenerate input.
- ADR-0010 records the fixed-point unit, flattening predicate, bounded-work behavior, compatibility boundary, and follow-up requirements.

## Deliberately not implemented

This slice does not add logical road segments, segment ownership, topology-edge splitting, intersection solving, map occupancy, frontage indexes, new road commands, map revisions, road costs, client tools, road meshes, or persistence. The current RoadGraph and all existing legacy Local/Collector behavior remain untouched.

## Verification

Required checks on the pushed branch:

- cargo fmt --all -- --check
- cargo clippy --locked --workspace --all-targets --all-features -- -D warnings
- cargo check --locked --workspace --all-targets --all-features
- cargo test --locked --workspace --all-targets --all-features
- cargo build --locked -p bekartos-client --target wasm32-unknown-unknown --release

The repository CI also runs native checks on Ubuntu, Windows, and macOS, the declared Rust 1.97.1 MSRV check, and the committed-lockfile dependency audit. No local Rust toolchain is available in the implementation environment; CI results must therefore be inspected before this slice is considered verified.

## B2 delivery record

B2 adds monotonic RoadSegmentId, RoadSegmentRecord, quantized legacy centerlines, deterministic source intervals for each ordered topology edge, and reciprocal edge-owner indexes. Partial extensions now create distinct segment records while sharing compatible topology. Removing either logical segment removes only that owner's references; edges remain until their final owner is removed. Explicit road-tile demolition removes incident parts from affected records, preserves source parameter subranges on surviving runs, and prunes empty records. Tests verify both delete orders for a partially overlapping pair and check reciprocal ownership/map invariants.

The legacy RoadGraph remains authoritative for orthogonal Local/Collector placement. The existing apply_segment API remains compatible; apply_segment_with_identity exposes the new stable ID. Profile conflicts, direction conflicts, duplicate rejection, construction costs, frontage, and map flags are retained.

## B3 geometry-kernel progress

The geometry module now retains source parameters for every flattened vertex and provides deterministic exact integer segment intersection for quantized polylines. Endpoint contacts are preserved; non-quantized intersection coordinates and positive-length collinear overlaps are rejected. Pair work is capped at 65,536 segment pairs, and self-intersection detection excludes only adjacent segments. This is the pure geometry kernel only; profile compatibility, multiway-junction clustering, topology split plans, and graph commit are not marked complete.

## B3 delivery record

B3 now includes a golden 29-profile at-grade compatibility matrix, deterministic bounded candidate-pair planning, exact intersection clustering into multiway junctions, per-segment source-parameter split plans, and self-intersection rejection. Incompatible profile crossings are rejected before a topology plan is returned. The planner is pure and does not mutate RoadGraph; B5 owns the simulation commit path.

## B4 delivery record

B4 adds TileSizeMillimeters conversion from finite f32 map scale using exact bit decomposition and ties-to-even rounding; checked profile cross-section decomposition into left/right widths; conservative closed-boundary integer segment/AABB footprint rasterization; a 65,536-candidate cap; and side-based frontage candidates with source parameters and end-cap exclusion. Occupancy is fully unioned across every segment before any frontage is emitted, so junction arms cannot claim frontage on another arm's occupied cells. The current RoadGraph cardinal frontage API is unchanged. The new footprint is a pure derived view and does not mutate map occupancy or zoning; B5 integrates it atomically.

## Remaining P03-T02B work

### B2 — Segment identity and legacy graph adapter

- Define stable RoadSegmentId independent from RoadEdgeId and ECS entities.
- Define an authoritative centerline segment record with profile identity and drawn direction.
- Define how intersections split topology while retaining the logical segment identity and source parameter interval.
- Add a legacy adapter for existing orthogonal Local/Collector edges and prove current insertion, overlap, cost, removal, frontage, and connectivity fixtures remain unchanged.
- Keep graph mutation out of this task until the read/write set and ID allocation contract are specified.

### B3 — Deterministic intersection kernel

- Implement exact line/line predicates first, then bounded line/curve and curve/curve candidate isolation.
- Explicitly handle endpoint contacts, tangencies, multiple roots, collinear overlap, coincident curves, and multiway-junction clustering.
- Reject unresolved or numerically ambiguous geometry before any authoritative mutation.
- Define stable tie-breaking and parameter remapping when a segment is split more than once.

### B4 — Occupancy and frontage

- Define the physical road footprint from profile cross-section and centerline geometry in integer units.
- Specify closed-boundary tile contact, side-of-road classification, junction caps, and deterministic ownership of shared footprint cells.
- Preserve the existing cardinal side-aligned frontage rules for legacy straight roads through an explicit adapter; do not replace them with a square expansion heuristic without regression evidence.
- Add positive/negative chunk-boundary and narrow-road/wide-road fixtures.

### B5 — Atomic simulation integration

- Extend queue commands without making them prematurely lossy: inspect the head, reserve a conservative work upper bound, plan, then commit or emit a terminal rejection according to an explicit retry policy.
- Count candidate enumeration, curve subdivision, index reads/writes, footprint rasterization, graph edits, and event generation in the work budget.
- Prepare a complete immutable delta and prove all revision/read-set checks before swapping graph/map/budget state.
- Preserve FIFO order, current command-count/work caps, queue-full behavior, and deterministic event ordering.

### B6 — Regression and migration gate

- Keep legacy straight Local/Collector fixtures byte-for-byte equivalent where applicable, including the existing duplicate/partial-overlap test.
- Add shared-edge ownership and delete-order tests, intersection/split identity tests, stale-plan tests, coordinate-limit tests, and adversarial complexity tests.
- Add a documented versioned save DTO only when road geometry persistence is in scope; do not serialize renderer state.

## Exit criteria for P03-T02B as a whole

- Curves are accepted by the authoritative fixed-tick simulation and produce stable logical segments and connected topology.
- Intersections and overlaps are deterministic, profile-compatible, bounded, and atomic.
- Removal of one logical segment preserves every shared edge/node still owned by another segment.
- Occupancy/frontage is profile-aware and preserves legacy straight-road behavior.
- Existing road regression suites pass unchanged, and new adversarial geometry tests cover precision and work limits.
- Native, MSRV, workspace tests, WASM, and audit checks pass.

## Next milestone dependencies

P03-T02C (road mesh/preview) must consume the authoritative centerline/topology output, not recalculate geometry from render transforms. P03-T02D (road tools/UI) may prepare client-side requests and previews, but the simulation remains authoritative. P03-T02E (structures/advanced intersections) depends on a stable compatibility matrix and the B3 intersection contract.
