# ADR-0011: Logical Road Segment Identity and Shared Topology Ownership

- Status: Accepted for P03-T02B-2
- Date: 2026-12-13
- Builds on: ADR-0005

## Context

The legacy orthogonal graph identifies an edge by its canonical adjacent tile endpoints. That edge identity is suitable for topology, but it is not a logical road-segment identity. A single logical road can contain many topology edges, and two logical roads can intentionally share a portion of the same physical path.

The previous graph could merge partial overlap into shared nodes and edges but did not retain enough ownership information to remove one logical road without deleting topology still required by another road.

## Decision

- Introduce `RoadSegmentId`, allocated monotonically by `RoadGraph` and independent from `RoadNodeId`, `RoadEdgeId`, ECS entities, and rendering identifiers.
- Keep `RoadEdgeId` as a topology identity.
- Store a `RoadSegmentRecord` for each accepted logical request. The record retains profile ID, quantized centerline, and topology parts.
- Store ownership as `RoadEdgeId -> (RoadSegmentId -> RoadSegmentSourceRange)`; one topology edge may be shared by multiple logical segments when profile and direction contracts are compatible.
- Partition `[0, u32::MAX]` deterministically across ordered topology edges. Each part stores a monotonic integer interval; adjacent parts share a boundary value and the final part ends at `u32::MAX`.
- A complete duplicate request remains `AlreadyExists` and does not allocate another segment identity.
- A partial extension creates a new segment identity and adds ownership to every edge in its path, including existing shared edges.
- Removing a logical segment removes only that owner's references. A topology edge is deleted only after its final owner is removed. Nodes are pruned only when no incident edges remain.
- Explicit road-tile demolition removes incident topology edges from every affected segment record; records with no surviving parts are deleted.
- Existing Local/Collector APIs, orthogonal topology, profile/direction validation, construction costs, frontage, and tile flags remain unchanged.

## Consequences

- Segment identity is independent from topology edge identity and can be retained across future topology splitting.
- Partial-overlap delete order is deterministic: deleting either owner first preserves the other owner's shared road.
- Source intervals provide the mapping required for future intersection splitting.
- The graph remains non-persistent. A future versioned save DTO must include allocator high-water, segment records, centerline, profile, edge ownership, and source intervals.
- Curved-road intersections, footprints, fixed-tick integration, and rendering remain separate P03-T02B slices.

## Required invariants

1. Every topology edge has at least one logical segment owner.
2. Every ownership entry has exactly one reciprocal segment part with the same source interval.
3. Every segment has a non-empty centerline and at least one topology part.
4. Removing one owner never removes an edge that still has another owner.
5. Segment IDs are never reused during a graph lifetime.
6. The legacy graph remains valid after segment build, segment removal, and explicit tile demolition.
