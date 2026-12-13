# ADR-0010: Deterministic Fixed-Point Road Geometry Kernel

- Status: Accepted for the P03-T02B geometry foundation
- Date: 2026-12-13
- Supersedes: none

## Context

P03-T02A provides an authoritative orthogonal graph whose node identity is TileCoord and whose edge identity is the canonical pair of adjacent tile nodes. P03-T02B needs a world-space centerline representation for straight, quadratic, cubic, and later freeform roads. Replacing the graph in one step would couple curve mathematics, topology splitting, zoning occupancy, command budgeting, and rendering into one difficult-to-review change.

Floating-point render transforms are unsuitable as authoritative geometry. A geometry kernel must be deterministic across platforms, bounded in memory/work, serializable, safe at signed coordinate boundaries, and independently testable before it can mutate the road graph.

## Decision

### Coordinate representation

- One map tile is exactly 256 integer geometry quanta.
- RoadPoint stores signed i64 X/Y quanta. Values are constrained to the exact representable TileCoord domain: i32::MIN * 256 through i32::MAX * 256, inclusive, on both axes.
- RoadPoint::from_tile is exact. to_tile_coord succeeds only when both axes are tile-aligned; fractional geometry is never silently truncated.
- Constructors and deserialization validate the coordinate domain. Arithmetic used for curve subdivision and geometric predicates uses i128 intermediates.

### Authoritative curve primitives

- RoadCurve represents a line, quadratic Bézier, or cubic Bézier using quantized control points.
- RoadCurve contains no renderer transform, ECS entity, or profile metadata. It is a geometry value, not yet a graph segment.
- RoadPolyline is a derived deterministic flattening result with a strictly increasing source-parameter value at each emitted vertex. It rejects fewer than two points, adjacent duplicate points, mismatched source-parameter arrays, and non-monotonic source parameters.

### Deterministic flattening

- Subdivision uses exact dyadic de Casteljau arithmetic. At subdivision depth d, a degree-k curve uses integer coordinate numerators over 2^(k*d). Each midpoint split is converted to a common denominator for the full curve degree; the subdivision introduces no floating-point or per-level coordinate rounding.
- A leaf is accepted only when its quantized endpoint chord is no longer than the configured maximum and every interior Bézier control point is within the configured Euclidean distance of that finite chord segment.
- The distance predicate uses checked integer dot/cross products and a floor integer square root. Using the floor root makes the cross-product threshold conservative; endpoint regions are checked by exact squared distance. Any intermediate overflow returns ArithmeticOverflow instead of wrapping or panicking.
- The Bézier curve lies in the convex hull of its control points. Since the finite chord segment plus its tolerance-radius disk is convex, the control-point test bounds the entire leaf curve against that chord. Final integer endpoint conversion uses round-to-nearest, ties-to-even and the flatness predicate is evaluated against those quantized endpoints.
- Emitted coordinates use round-to-nearest, ties-to-even. Processing order is left-to-right and deterministic.
- Default options are 4 quanta flatness tolerance, 64 quanta maximum chord length, depth 16, and at most 4,096 emitted points. User-supplied options are range-checked, including after deserialization.
- If the configured depth or point budget cannot satisfy the geometric predicates, flattening returns SamplingLimitExceeded. It never silently emits an under-sampled result.

### Compatibility boundary

- This slice adds a geometry kernel only. It does not change RoadGraph, RoadNodeId, RoadEdgeId, RoadType, RoadSegmentPlan, command processing, map tile flags, zoning, frontage, costs, or client input.
- Existing orthogonal Local/Collector placement and removal remain authoritative and unchanged.
- Curves are not yet accepted by simulation commands and are not yet used for rendering, occupancy, frontage, intersection splitting, traffic, or persistence.

## Consequences

- Geometry can be tested and reviewed independently from graph mutation and fixed-tick command execution.
- No additional crate dependency or floating-point geometry is introduced.
- The first slice does not itself make curved roads playable. Stable segment identity, topology, robust intersections, occupancy/frontage, command integration, rendering, and tools remain explicit follow-up work.
- The 1/256-tile quantum is a domain contract. Any future save format must version this unit before serializing authoritative road geometry.

## Required follow-up gates

1. [x] Define logical segment identity separately from topology edge identity, reciprocal edge ownership, and source intervals. See ADR-0011. Identity across actual intersection splitting remains a B3 requirement.
2. Define how legacy tile-edge roads map into the new segment model without changing existing straight placement/removal behavior or costs.
3. Specify and test deterministic curve/curve, curve/line, endpoint, tangency, overlap, and multiway-junction handling before graph mutation.
4. Define conservative geometry bounds and bounded candidate enumeration for spatial indexing.
5. Define integer-width occupancy and zone-frontage footprints, with a compatibility adapter for the current side-aligned tile frontage contract.
6. Integrate plan/validate/commit with graph, map, and budget state atomically and include planning work in the fixed-tick command budget.
7. Add client previews and road mesh generation only after authoritative geometry/topology contracts are stable.

### Exact quantized polyline intersections (B3 kernel)

- Each flattened curve vertex now retains its exact dyadic source parameter on the `[0, u32::MAX]` domain.
- Polyline intersections use exact i128 orientation/cross products. Endpoint contacts and point crossings are returned with both source parameters.
- Intersections that do not land on an integer geometry quantum are rejected as `NonQuantizedIntersection`; positive-length collinear overlap is rejected as `CollinearOverlap`.
- Pair testing is bounded at 65,536 segment pairs. Inputs exceeding the bound are rejected rather than partially searched.
- Self-intersection checks ignore only adjacent segments sharing their normal endpoint; non-adjacent contacts are reported.
- These are geometry-kernel results. They are not yet committed to RoadGraph; compatibility-matrix validation and multiway junction planning remain the next B3 integration gate.
