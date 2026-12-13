# P03-T02A Commit 2 — Road Profile Integration and Legacy Migration

Status: implementation on feat/p03-t02a-profile-migration; merge target is feat/p03-t02a-road-profile-catalog.

## Contract

- RoadProfileId is the authoritative profile identity stored on each RoadEdge.
- Each edge stores its drawn forward endpoint. `lane_layout_from`, `bus_lane_allocation_from`, and `cross_section_from` expose direction-adjusted lane, transit, and left/right cross-section data from either endpoint. Symmetric profiles store a canonical endpoint so equivalent graph geometry compares equal regardless of draw direction.
- RoadNode stores topology/connectivity only; intersections can join edges with different profiles.
- Legacy RoadType maps Local to profile ID 6 and Collector to profile ID 8.
- Legacy RoadSegmentRequested remains supported. New callers use RoadProfileSegmentRequested and the fixed-tick enqueue_road_profile_segment path.
- Validation and construction cost are read from RoadProfileCatalog. Each profile has an explicit `FrontageZones` set independent of transport flags: dirt/gravel and Small+ local roads allow Residential/Commercial/Industrial; alleys and pedestrian paths allow Residential; pedestrian streets allow Residential/Commercial; Highway, Bus-Service-Only, and Tram-Only allow no zoning frontage. Industrial frontage is valid only when both delivery and service access are enabled. The legacy `grants_zoning_frontage` flag must equal whether the explicit set is non-empty. Frontage is counted only on the side-aligned road edge; end caps do not grant frontage.
- Profile conflicts, implicit direction reversals on one-way/asymmetric lanes or left/right cross-sections, and unknown IDs are rejected before graph, map, or budget mutation. Profile IDs reject reserved zero when deserialized; RoadProfile itself is static catalog data and is not a save payload.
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
- Fixed-tick profile requests debit the selected profile cost; insufficient funds leave graph, map, and budget unchanged.
- The fixed-tick queue applies at most 64 FIFO commands and 4,096 work units per tick; road work is the inclusive Manhattan path length. The first queued command is still consumed even when its computed work exceeds the budget to avoid indefinite head-of-line starvation. This is currently a defensive path: valid road segments are capped at 1,024 Manhattan steps (1,025 work units), and other commands cost one; an overlong road request is consumed but rejected by geometry validation. At most 4,096 commands may be pending; queue-full attempts are rejected and counted. Metrics expose `command_queue_depth`, `commands_processed_last_tick` (the most recent FixedUpdate tick, not frame count), and cumulative `commands_rejected_queue_full`.
- Catalog IDs/names and the 29-profile by 3-zone frontage policy are pinned by golden tests; IDs are sorted for binary lookup and static catalog validation is cached once.
- Symmetric placement has direction-independent graph equality; edge accessors reject malformed endpoints; stale directional plans are revalidated and rejected without changing graph or map.
- An ignored manual microbenchmark is available for frontage checks over 10,000 lots against a 2,000-edge graph without a flaky wall-clock threshold. It is compiled but not run by standard CI; no baseline timing is recorded yet. Run with `cargo test -p game-shared benchmark_frontage_for_10000_lots_against_2000_edges -- --ignored --nocapture`.
- RoadNode no longer exposes the legacy public `road_type` field; callers should use edge profile IDs. The Local/Collector request adapter remains available.

## Deferred behavior and reserved metadata

- The current graph permits all built-in profiles to share an at-grade node. P03-T02B must introduce a RoadClass/profile compatibility matrix and explicit ramp/transition requirements for highway connections.
- Profile upgrades/replacements are not implemented. A different profile on an occupied edge is rejected; atomic upgrades belong to P03-T02D.
- The client still submits legacy Local requests; profile selection and preview are P03-T02D work.
- `speed`, `noise`, `maintenance`, and `quay_compatible` are reserved metadata with no current simulation/rendering consumer.
- RoadGraph is not serialized; a future versioned save DTO must store RoadProfileId and migrate legacy road types.

## Next slice

P03-T02B — quantized centerline geometry, stable segment identity, deterministic curve sampling, intersection splitting, and atomic topology validation.
