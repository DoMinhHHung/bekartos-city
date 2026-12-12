# P03-T02A Commit 2 — Road Profile Integration and Legacy Migration

Status: implementation on feat/p03-t02a-profile-migration; merge target is feat/p03-t02a-road-profile-catalog.

## Contract

- RoadProfileId is the authoritative profile identity stored on each RoadEdge.
- Each edge stores its drawn forward endpoint. `lane_layout_from`, `bus_lane_allocation_from`, and `cross_section_from` expose direction-adjusted lane, transit, and left/right cross-section data from either endpoint.
- RoadNode stores topology/connectivity only; intersections can join edges with different profiles.
- Legacy RoadType maps Local to profile ID 6 and Collector to profile ID 8.
- Legacy RoadSegmentRequested remains supported. New callers use RoadProfileSegmentRequested and the fixed-tick enqueue_road_profile_segment path.
- Validation, construction cost, and zoning-frontage eligibility are read from RoadProfileCatalog.
- Profile conflicts, implicit direction reversals on one-way/asymmetric edges, and unknown IDs are rejected before graph, map, or budget mutation.
- The catalog contains 29 built-ins, including parking-road, bike-lane, tree-verge, and grass-verge presets.

## Compatibility

| Legacy request | Profile ID | Profile | Cost per tile |
|---|---:|---|---:|
| Local | 6 | Small Two-Lane Two-Way | 15,000 |
| Collector | 8 | Medium Four-Lane Two-Way | 15,000 |

ROAD_COST_PER_TILE_MINOR_UNITS remains as a compatibility alias; new placement uses the selected profile cost.

## Migration boundary

RoadGraph is an in-memory Bevy resource and is not serialized. No on-disk graph payload exists to migrate in this milestone. Legacy request producers are translated at the simulation/graph boundary. A future versioned save DTO must persist profile IDs and migrate legacy RoadType values before save/load is implemented.

## Regression coverage

- 29 built-in IDs are unique, non-zero, deterministic, and valid.
- Optional-feature presets exist for parking, bike lanes, tree verges, and grass verges.
- Legacy mappings preserve profile IDs and costs.
- Profile-specific costs come from catalog metadata.
- Mixed-profile intersections remain topologically valid.
- Highway edges do not grant zoning frontage.
- Different-profile reuse of an occupied edge and unknown profile IDs are rejected atomically.
- Fixed-tick profile requests debit the selected profile cost.

## Next slice

P03-T02B — quantized centerline geometry, stable segment identity, deterministic curve sampling, intersection splitting, and atomic topology validation.
