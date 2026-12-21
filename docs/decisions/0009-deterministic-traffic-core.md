# ADR-0009: Deterministic Traffic Core and Topology Adapter

- Status: Accepted for the initial Traffic First Playable implementation; production readiness remains pending.
- Date: 2026-12-20

## Context

The traffic first-playable needs route selection and vehicle motion to consume authoritative road data. Render meshes are presentation only and must never become route authority. The simulation also needs deterministic fixed-tick behavior across native and WASM targets.

## Decisions

### Authoritative graph and routing

- Keep routing, junction phases and vehicle state in a Bevy-free integer core under `crates/simulation/src/traffic`.
- Build route snapshots from `RoadGraph` and `RoadGeometryNetwork`. Prefer the network's existing `RoadTopologyPlan`; when no geometry topology snapshot exists, construct one from legacy and geometry segment records.
- Give route nodes and directed edges stable deterministic IDs based on quantized coordinates and (segment ID, source parameter interval, direction). Do not use topology vector positions as persistent identity.
- Copy road-profile permissions into route edges and filter Dijkstra by vehicle class (private, service, bus, delivery). Convert profile speed classes through an explicit fixed mapping.
- Validate both route endpoints, revision and all edge IDs before a route is used. Replanning after a topology change must retain vehicle-class access rules.
- Use bounded deterministic Dijkstra. Graph edges, route length and search expansions have explicit caps.

### Fixed-tick simulation and right of way

- Install `TrafficRuntime` in `SimulationPlugin` and run it after `SimulationFixedSet::ApplyCommands` and before `SimulationFixedSet::AdvanceClock`.
- Invalid simulation tick-rate configuration freezes traffic together with game-time advancement.
- Use one inbound signal arm per phase as the safe initial policy. Do not run opposing arms concurrently green while turning movement conflicts are not modeled.
- At a ramp terminal or motorway merge, use priority/yield logic rather than traffic lights. A ramp waits while priority traffic is estimated to arrive inside the configured gap.
- Advance at most one topology edge per vehicle per fixed tick. Re-evaluate the next edge's stop line on the next tick; never carry residual movement over an unchecked intersection.
- Preserve at least the configured bumper gap using a hard distance clamp in addition to braking-speed calculation.
- An amber Proceed decision does not override a later red aspect while the vehicle remains before the stop line. A blocked exit likewise cannot authorize entry on red.
- Keep starter gateway spawning deterministic and bounded by the traffic population cap.

### Building activity anchors and demand

- Derive activity anchors only from completed residential buildings with residents and completed commercial/industrial buildings with jobs.
- Require a current road frontage allowed by the building's zone and private-vehicle access policy. Geometry frontage uses its recorded source parameter; legacy road frontage uses the owner source range of the adjacent authoritative road edge.
- Split directed route edges and render paths at the same access source parameters. The building access node is a stable road-centerline topology node, not a nearest-junction approximation.
- Bound anchor discovery to 1,024 building records and 256 anchors. Generate deterministic activity trips on a fixed five-second interval and let the class-filtered routing graph decide reachability. Never spawn a trip for an unreachable pair.
- When a graph revision adds frontage splits, remap an existing vehicle to the matching child edge using segment ID, direction and source-parameter progress, then replan the remaining trip. If the segment is removed or the vehicle class loses access, remove/reject the vehicle rather than routing through an invalid connection.

### Presentation boundary

- Build directed render paths from the same topology source intervals used by routing. Reverse-direction edges receive reversed point order.
- Publish vehicle pose snapshots sampled from authoritative simulation state. The client may convert fixed-point coordinates/tangents into Bevy transforms, but must not write back to simulation state or make route decisions.
- Publish signal snapshots from the runtime controller; signal meshes and lens materials consume those snapshots and are not authority.
- Vehicle render entities are keyed by stable simulation vehicle IDs and removed when the authoritative vehicle disappears.

## Consequences and limitations

- The traffic core has no Bevy dependencies and can be unit-tested independently.
- The topology adapter is two-dimensional because the current road kernel has no elevation/layer metadata. Grade-separated routing is not supported.
- One-arm-per-phase is conservative and reduces junction throughput. A movement-conflict graph is required before protected or permissive multi-arm phases are enabled.
- The initial vehicle renderer uses simple procedural low-poly meshes and interpolates previous/current fixed-tick pose snapshots using Bevy's fixed-time overstep fraction. Lane-level placement, lane changes and detailed collision geometry remain future work.
- The initial frontage-derived building activity-anchor and deterministic commute loop is implemented. Weighted demand elasticity, departure schedules, transit/pedestrian activity and peak-hour behavior remain future work.
- The adapter, runtime and initial renderer are not production-verified until the current PR head passes the pinned toolchain, workspace tests, Clippy, MSRV, WASM and desktop CI, and a native client smoke/visual review is completed.
