# ADR-0009: Deterministic Traffic Core and Topology Adapter

- Status: Proposed; implementation is in progress and requires workspace CI review.
- Date: 2026-12-20

## Context

The traffic first-playable needs route selection and vehicle motion to consume authoritative road data. Render meshes are presentation only and must never become route authority.

## Decision

- Keep routing, junction phases and vehicle state in a Bevy-free integer core under `crates/simulation/src/traffic`.
- Build route snapshots from `RoadGraph` and `RoadGeometryNetwork`. Prefer the network's existing `RoadTopologyPlan`; when no geometry topology snapshot exists, construct one from legacy and geometry segment records.
- Give route nodes and directed edges stable deterministic IDs based on quantized coordinates and (segment ID, source parameter interval, direction). Do not use topology vector positions as persistent identity.
- Copy road-profile permissions into route edges and filter Dijkstra by vehicle class (private, service, bus, delivery). Convert profile speed classes through an explicit fixed mapping.
- Validate both route endpoints, revision and all edge IDs before a route is used. Replanning after a topology change must retain vehicle-class access rules.
- Use bounded deterministic Dijkstra. Graph edges, route length and search expansions have explicit caps.
- Use one inbound signal arm per phase as the safe initial policy. Do not run opposing arms concurrently green while turning movement conflicts are not modeled.
- Advance at most one topology edge per vehicle per fixed tick. Re-evaluate the next edge's stop line on the next tick; never carry residual movement over an unchecked intersection.
- Preserve at least the configured bumper gap using a hard distance clamp in addition to braking-speed calculation.
- An amber Proceed decision does not override a later red aspect while the vehicle remains before the stop line. A blocked exit likewise cannot authorize entry on red.

## Consequences and limitations

- The core has no Bevy dependencies and can be unit-tested independently.
- The topology adapter is two-dimensional because the current road kernel has no elevation/layer metadata. Grade-separated routing is not supported.
- One-arm-per-phase is conservative and reduces junction throughput. A movement conflict graph is required before protected or permissive multi-arm phases are enabled.
- Lane changing, collision geometry, lane-level routing, demand anchors, gateway scheduling and client vehicle rendering remain separate implementation slices.
- The adapter and core are not considered production-verified until the repository's pinned toolchain, workspace tests, Clippy, MSRV, WASM and desktop CI pass.
