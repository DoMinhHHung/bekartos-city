# ADR-0013: Atomic Fixed-Tick Curved Road Integration

- Status: Accepted for the P03-T02B prototype
- Date: 2026-12-13
- Builds on: ADR-0005, ADR-0010, ADR-0011, and ADR-0012

## Context

The new geometry, topology, and footprint kernels must become simulation-authoritative without replacing the legacy orthogonal Local/Collector graph in one risky migration. A curve placement can affect logical segment identity, topology, occupancy, frontage, map validity, and city budget. A curve removal can change shared junction topology and frontage owned by other segments.

A command must either commit all related authoritative state or leave it unchanged. Plans must also fail closed when map or legacy graph inputs change between prepare and commit.

## Decision

### Separate but coordinated road state

- Keep the legacy orthogonal `RoadGraph` and `RoadGeometryNetwork` as separate authoritative domain resources during this migration.
- The curved geometry network stores logical curve records, flattened centerlines, profile-aware footprints, a combined topology plan, and occupancy/frontage indexes.
- The combined topology plan is rebuilt from both legacy logical segment records and curved logical segment records. It is a derived topology/read model; it does not synthesize fake legacy `RoadEdgeId` values or change `TileData.has_road` for curved geometry.
- All logical segment IDs share the monotonic allocator owned by `RoadGraph`. A geometry placement must use the latest reservation; caller-chosen or previously deleted IDs are rejected.

### Fixed-tick command contract

- Add typed `RoadCurveSegmentRequested` and `RoadCurveSegmentRemovalRequested` command variants.
- The queue remains bounded to 4,096 pending commands, processes no more than 64 commands per fixed tick, and retains FIFO order.
- A curve placement/removal reserves at most 4,096 work units. While curved geometry exists, legacy road placement/removal and tile-clear commands conservatively reserve the same full work budget because they can require combined topology/index rebuilds. Zone-paint and building commands retain their one-unit reservation.
- The work estimator includes candidate AABB scans, per-polyline self/pair predicates, curve sampling, footprint candidate rasterization, occupancy/frontage index construction, graph reads/copies, and changed-index output. Hard limits reject inputs before commit.
- Every dequeued command has a terminal accepted/rejected/no-change outcome. Invalid, ambiguous, over-budget, and insufficient-funds commands are not retried automatically; the client may submit a new request after correcting the input.

### Prepare and commit

- Placement stages a cloned graph and reserves the new segment ID on that staged graph. Map mutation uses a chunk-scoped transaction that copies only chunks intersecting the requested orthogonal path.
- Geometry planning validates profile/catalog state, curve flattening, map bounds, tile-size conversion, zoned-tile conflicts, footprint limits, topology compatibility, source-parameter split plan, index limits, work limits, and construction cost.
- The immutable add plan captures the geometry revision, the latest reserved ID, a snapshot of legacy logical road segments, the integer tile-size conversion, and the map `(zone, has_road)` read-set for every occupied footprint tile.
- Before commit, the add path revalidates all captured inputs. A changed map tile, tile size, allocator reservation, legacy segment snapshot, or geometry revision returns `StalePlan`.
- Only after all checks succeed are the staged graph and geometry network swapped into the ECS resources and the budget debited. Tile/graph change messages and the accepted outcome are emitted after the state swap.
- Removal stages a new geometry network and captures the legacy segment snapshot. A changed graph or geometry revision makes the removal plan stale.
- Legacy road placement/removal and road-tile clear operations stage graph changes and clone only map chunks touched by the requested segment/tile plus its cardinal neighbors. Curved topology/index state is rebuilt before the touched chunks and staged graph are committed; unrelated resident chunks are never copied or replaced.

### Zoning, buildings, and removal

- A lot is unavailable if either legacy or curved occupancy covers its tile.
- Zoning frontage is accepted from either the legacy cardinal frontage rules or curved profile-aware frontage candidates.
- Building creation uses the same combined occupancy/frontage validation.
- Tile-level clear/remove cannot remove a curved-road fragment. Curved roads are removed by logical segment ID so shared topology can be recalculated for all remaining owners.

### Prototype limits

The initial integrated resource limits are recorded in `docs/milestones/P03-T02B-road-geometry-kernel.md`. They are intentionally conservative and may be tuned only with corresponding complexity tests and updated documentation.

## Consequences

- Curve commands can be accepted or rejected by the authoritative fixed-tick simulation; client rendering remains a later slice.
- Legacy Local/Collector APIs and frontage remain supported.
- The new topology plan remains a derived combined view while legacy graph mutation and curved logical records use separate storage.
- The command path has deterministic terminal outcomes and stale-plan guards, but no automatic retry/replay mechanism.
- Road geometry is not yet persisted. A versioned save DTO is a prerequisite before save/load ships.
