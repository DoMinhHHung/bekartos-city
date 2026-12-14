# ADR-0012: Integer Road Footprints and Side-Based Curved Frontage

- Status: Accepted for P03-T02B-4
- Date: 2026-12-13
- Builds on: ADR-0005 and ADR-0010

## Context

Curved and freeform centerlines need an occupancy and frontage representation independent from renderer meshes. The current legacy frontage contract is cardinal and depends on an orthogonal RoadGraph edge. Replacing that contract with a generic square expansion would change existing zoning behavior.

## Decision

- Compute derived road occupancy from quantized centerline geometry and the profile's validated cross-section.
- Convert the map's f32 tile size to integer millimeters exactly once through an IEEE-754 bit decomposition and round-to-nearest, ties-to-even. NaN, infinity, zero, and values outside the supported conversion range are rejected.
- Split the profile's shared carriageway/track/path/median width evenly around the centerline; preserve all explicit left/right sidewalk, parking, bike, shoulder, and verge components. Use the larger of the left/right extents for a conservative occupancy envelope.
- Rasterize candidate tile squares against each line segment expanded by the road half-width using closed-boundary integer segment/AABB predicates. Touching a boundary counts as occupied. The square expansion is intentionally conservative at diagonal corners to avoid false-negative occupied tiles.
- Bound flattened points and candidate tile tests before enumerating cells. Inputs that exceed the limits are rejected; no partial footprint is returned.
- Rasterize occupancy for every centerline segment first, union the complete road occupancy set, and only then derive frontage. This prevents one arm of a junction from granting frontage onto another arm's occupied road tiles.
- Derive frontage only from non-occupied cardinal neighbors of occupied footprint tiles. Side is determined from the signed centerline cross product and source parameter is projected back onto the polyline's source domain. Projections outside the segment are excluded, so segment end caps do not grant frontage.
- Apply the profile's explicit FrontageZones to derived frontage candidates.
- Keep the legacy RoadGraph cardinal frontage method unchanged. Legacy Local/Collector and orthogonal profiles continue using ADR-0005 behavior until the simulation integration slice explicitly opts into the derived footprint for curved geometry.

## Consequences

- The footprint is deterministic, integer-based, and available to rendering, zoning preview, and future simulation validation without using render transforms.
- The occupancy envelope can include extra corner tiles compared with a true circular buffer; this is a documented conservative blocker policy, not a mesh shape.
- This ADR does not mutate MapResource, set TileData.has_road, alter zone state, charge construction costs, or emit simulation events. B5 owns atomic integration.
- A future exact polygon-offset footprint may reduce conservative corner occupancy only if it retains the no-false-negative property and has its own deterministic error/work contract.
