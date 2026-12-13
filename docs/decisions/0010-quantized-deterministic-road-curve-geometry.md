# ADR-0010: Quantized Deterministic Road Curve Geometry

- Status: Accepted for the geometry-kernel slice
- Date: 2026-12-13
- Scope: P03-T02B only

## Context

The current authoritative road graph is an orthogonal tile-center graph. Replacing it directly with floating-point splines would couple simulation determinism, graph mutation, frontage, and rendering before the geometric contracts are proven. Curve intersection and footprint generation also require separate bounded algorithms; curve sampling alone does not solve those problems.

## Decision

- Store authoritative geometry in signed integer quanta, with 256 quanta per tile. The unit is intentionally independent of `MapResource::tile_size_meters` and render transforms.
- Convert a tile center to `(tile_coordinate * 256) + 128` using widened integer arithmetic. The supported domain is bounded to centers derived from the full `TileCoord { x: i32, y: i32 }` range.
- Use cubic Bézier control points as the first curve primitive. A later topology DTO may compose multiple primitives into a polyline.
- Use a Q24 parameter interval `[0, 2^24]`. Each accepted leaf emits its exact endpoint parameter; the first and last sample preserve the submitted curve endpoints.
- Subdivide with integer de Casteljau operations. Every midpoint uses round-to-nearest, ties-to-even. Sampling uses no floating-point arithmetic.
- Accept a leaf only if both inner control points project onto the finite endpoint chord, their perpendicular distance is conservatively bounded by the configured tolerance, and the chord length is within the configured maximum.
- Bound the algorithm with a validated maximum depth (16) and maximum sample count (4,097). Return an error rather than truncating when either limit prevents the configured bound from being met.
- Use checked `i128` intermediates for dot, cross, and squared-distance operations. Reject coordinates outside the declared range.
- Return a conservative deviation bound equal to flatness tolerance plus maximum subdivision depth, which covers worst-case per-level midpoint rounding.
- Keep this geometry kernel pure. It does not mutate `RoadGraph`, `MapResource`, city budget, simulation queues, frontage, or rendered entities.

## Consequences

The repository gains a deterministic, bounded curve sampler that can be tested independently and shared by future preview/render/topology consumers. It is not yet a curved-road placement feature.

P03-T02C must define stable segment identity, parameter intervals, shared topology ownership, legacy adapters, and transactional graph mutation. P03-T02D must separately prove curve-intersection candidate completeness, width occupancy, frontage, and profile compatibility. A rendering or UI layer must not bypass authoritative simulation validation.

## Rejected alternatives

- Floating-point world coordinates as authoritative state: platform/render coupling and unstable rounding.
- Unbounded recursive subdivision: attacker-controlled or malformed geometry could consume unbounded work or stack.
- Silently returning a partial sample list after a limit: consumers could commit geometry that violates the requested error bound.
- Integrating curve intersections/frontage in this slice: those algorithms need independent contracts and regression proofs.
