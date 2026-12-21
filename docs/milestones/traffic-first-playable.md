# Traffic First Playable

Status: implementation in progress. This document defines the traffic-first playable slice. It is intentionally separate from the public README and does not change the repository overview.

## Product intent

Move the next playable milestone from expanding road-authoring tools to a visible city simulation loop. The first deliverable is a starter scenario with a prebuilt, directional motorway that is part of the authoritative road network. Later slices add moving vehicles, route selection, trip demand, and player-road response.

The visual target is a polished, familiar city-builder motorway: separated directional carriageways, readable lane markings, shoulders, a planted median / separation zone, smooth ramps, and visible interchange connections. The target is a style and quality direction, not a claim of exact asset or feature parity with another game.

## Slice boundaries

### TFP-A1 — Starter highway scenario and junction presentation

This is the first implementation slice.

- Seed two physically separated one-way motorway carriageways. Each carriageway has three motor lanes and shoulders; the carriageways are offset to create a central separation zone.
- Seed four directional ramp paths: eastbound on/off and westbound on/off. Each path is a one-way chain made from a broad cubic curve and a short terminal link; the terminal meets its matching carriageway at a shallow-angle, validated at-grade junction.
- Expose eight stable-in-session gateway anchors: both ends of each mainline carriageway and the external end of each ramp. Each gateway records travel direction, entry/exit flow, and whether it belongs to the mainline or a ramp.
- Store all seeded roads in the authoritative RoadGeometryNetwork, using reserved RoadSegmentIds, profile IDs and the existing topology/footprint validation. They are simulation state, not renderer-only decoration.
- Seed transactionally: build against staged graph/network copies and publish only when every segment succeeds. Do not charge the player's construction budget for map-authored starter infrastructure.
- Preserve generic SimulationPlugin behavior. The starter scenario is enabled only by StarterScenarioPlugin in the playable client.
- Add traffic-signal fixtures at at-grade, three-or-more-approach urban junctions. The signal fixtures are presentation entities derived from authoritative topology and are removed when the junction disappears.
- Do not place traffic lights on free-flow motorway merges. Those are merge/diverge junctions, not signal-controlled urban intersections.

### TFP-A2 — Vehicle agents (not part of A1)

Add deterministic fixed-tick vehicle agents with stable IDs, class, source/destination gateways, current route, segment progress and speed. The simulation owns state; the client interpolates and renders only.

Start with procedural low-poly cars and a small set of vehicle silhouettes. External models can replace them after movement and routing work.

### TFP-A3 — Routing on the authoritative network (not part of A1)

Build a direction- and access-aware route graph from legacy RoadGraph and curved / straight RoadGeometryNetwork records. Do not extract paths from render meshes. Start with deterministic Dijkstra for the small first-playable network; weight by length and profile speed. Validate that the D1 straight-road tool's geometry-line records are included.

### TFP-A4 — Demand and player-road response (not part of A1)

Spawn trips between gateways and seeded activity locations. A disconnected player road remains empty. A valid connection to a demand node becomes part of new routes; existing vehicles may finish their current route or replan at a safe junction. Road removal must not leave orphaned agents.

## Geometry and topology constraints

The current road geometry kernel and topology are two-dimensional and have no elevation/layer metadata. Therefore A1 deliberately uses non-crossing, tangential ramp merges. It must not draw an apparent overpass that the authoritative topology treats as an at-grade crossing. A true diamond, stack, cloverleaf or trumpet interchange with bridge decks, retaining walls and vertical clearances requires a separate elevation/layer design and rendering slice before implementation.

The new one-way motorway profiles use new stable IDs. Existing profile IDs 1–29 and their behavior are preserved. Mainline carriageway profile 30 remains isolated from ordinary streets. Ramp profile 31 may connect only to eligible Small, Medium or Large motor-road profiles that permit private vehicles, service vehicles and buses; pedestrian, transit-only, bus/service-only and alley profiles remain excluded. This is a constrained at-grade ramp-terminal exception, not general highway-to-street compatibility.

## Traffic signals

The runtime builds junction controls from the authoritative combined road topology. Each detected inbound approach arm receives an exclusive green phase, with green/amber/all-red timing. This is intentionally conservative: it prevents conflicting approaches from receiving green simultaneously, but does not yet optimize opposing straight-through movements or protected/permissive turns.

The client renders one signal head per inbound arm and consumes the same tick-stamped signal snapshot used by the simulation. Signal visuals are presentation only. Highway mainline/ramp joins use priority/yield controls and do not receive traffic lights. A ramp waits while a priority vehicle is estimated to arrive within the configured merge gap.


## A1 acceptance criteria

1. The client starts with exactly two mainline carriageways and four one-way ramp paths in authoritative RoadGeometryNetwork state; each ramp path is represented by a curved body and a terminal-link segment.
2. Mainline profiles are three lanes in one direction only; ramps are one lane in one direction only. Direction is consistent from gateway through the merge/diverge.
3. The layout has two separated carriageways, a visible central separation zone, shoulders and smooth ramp curvature.
4. Eight gateway anchors are exposed as stable in-session data for the next traffic slice.
5. Seeding is all-or-nothing and does not mutate a pre-existing road network or spend player budget.
6. The original 29 road profiles keep their IDs and validation behavior; new highway profiles validate and participate in the explicit compatibility matrix.
7. Three-way and four-way urban road junctions receive signal fixtures. Highway-only free-flow merges do not.
8. Signal visuals follow topology changes and do not become simulation authority.
9. cargo fmt --check, workspace locked check/tests, clippy with warnings denied, MSRV, WASM and all three desktop OS checks pass on the PR head.
10. A native client smoke run confirms the starter highway is visible at the initial camera position.

## Explicitly out of scope for A1

Moving vehicles, pathfinding, traffic demand, congestion, traffic-signal phase control, pedestrian simulation, traffic collisions, grade-separated bridges/tunnels, save/load, multiplayer, and external vehicle/road assets.

## Asset direction

Do not block the first playable on external assets. Procedural geometry is sufficient to validate layout and topology. After the behavior and scale are stable, accept GLB/GLTF assets for vehicles, signs, barriers, gantries and street furniture. Reference screenshots are useful for matching proportions, markings and interchange style; they are not a substitute for a 3D model with correct scale, pivot, forward axis and materials.


## A2/A3 deterministic core and authoritative topology adapter (implementation started)

The traffic core now lives under `crates/simulation/src/traffic` and is kept independent of Bevy:

- Directed route snapshots have deterministic stable edge/node identities, bounded Dijkstra, endpoint validation, topology revision stamps, and per-vehicle-class access filtering derived from the road profile policy.
- The topology adapter reads legacy `RoadGraph` records and `RoadGeometryNetwork` topology/segments. When no geometry topology snapshot exists (legacy-only worlds), it builds an equivalent topology plan from the authoritative records. Route edge IDs derive from segment identity and source-parameter ranges, not vector positions.
- Junction approach detection merges same-ray topology incidents. The current safe signal phase policy gives each inbound arm its own phase; protected/permissive turning movement optimization is intentionally deferred until a movement-conflict graph exists.
- Vehicle simulation is integer-only and fixed-tick. It enforces the population cap, entry access/room checks, a hard minimum bumper gap, stop-line controls and topology-change revalidation. A vehicle may transition at most one topology edge per tick; it cannot carry leftover movement across an unchecked stop line.
- Amber Proceed is only permission to cross while amber remains active. A blocked exit does not authorize crossing on red.

## A2/A3 deterministic traffic, runtime and initial vehicle presentation

The following slices are now implemented on the feature branch:

- The Bevy-free traffic core provides bounded deterministic Dijkstra routing, stable edge/node identities, topology revision checks, vehicle-class access masks and route revalidation after road edits.
- The topology adapter derives directed route edges and render paths from the authoritative combination of legacy `RoadGraph` and `RoadGeometryNetwork`. It preserves source-parameter intervals and reverses polyline samples for reverse-direction lanes.
- `TrafficRuntime` is installed into `SimulationPlugin` and runs in `FixedUpdate` after `ApplyCommands` and before `AdvanceClock`. Invalid tick-rate configuration freezes traffic consistently with the simulation clock.
- Junction controls come from real topology incidents and approach directions. Urban signals have exclusive per-inbound-arm phases; highway mainline/ramp joins use priority/yield instead of signals. The initial merge check uses a bounded, conservative 3-second gap.
- Starter gateway traffic is spawned deterministically at a fixed interval. The initial vehicle classes are private car, service, bus and delivery, subject to road-profile access.
- The vehicle simulation is integer/fixed-tick, has a hard population cap, enforces a minimum bumper gap, checks signal/yield controls and advances at most one topology edge per tick.
- The runtime publishes previous/current presentation-only vehicle poses sampled from directed render paths. The client creates low-poly vehicle entities and interpolates their transforms using the fixed-time overstep fraction; client transforms never become routing or movement authority.

The headless native client smoke test is part of CI and exercises native startup, UI rendering/picking, tab interaction and road placement with Xvfb/Mesa software Vulkan. CI run #729 passed this smoke job after validating the X11 xkbcommon runtime and Lavapipe ICD. A manual visual review on supported desktop hardware is still required. Remaining gameplay work: lane-level route/placement selection and offsets, lane changes, explicit movement-conflict modeling and higher-throughput signal plans, more complete vehicle collision/queue behavior, weighted demand elasticity, scheduled departures, transit/pedestrian activity and peak-hour behavior.

## A4 initial activity anchors and connected-road demand

The initial deterministic building-to-road demand loop is implemented on this branch:

- Only completed residential buildings with residents and completed commercial/industrial buildings with jobs are considered active.
- Each active building must have a permitted private-vehicle road frontage. Legacy grid roads use the authoritative road-edge owner/source range; geometry roads use the recorded frontage source parameter.
- The route graph and presentation paths are split at those exact segment/source-parameter access points. Building anchors attach to real route nodes on the road centerline rather than teleporting to a segment endpoint or nearest intersection.
- Anchor discovery is bounded to 1,024 building records and at most 256 active anchors. Deterministic departure cadence follows the current 24-hour demand period; the starter policy sends home/work pairs between each other, or to/from an external gateway when only one activity role exists. Active building anchors are weighted by residents or jobs (clamped to 1–100), so larger populations receive proportionally more selection tickets.
- A trip is spawned only when the class-filtered route graph can connect its origin and destination. Disconnected road islands and access-restricted links do not create phantom vehicles.
- When a frontage addition splits a road edge, an existing vehicle is remapped to the matching child interval using segment identity, direction and source-parameter progress, then its remaining route is replanned. Removed roads or truly unreachable destinations still despawn safely.

This is a bounded first demand model, not a full economic simulation. It does not yet model per-building departure windows, an origin-destination matrix, congestion-sensitive demand elasticity, lane selection, transit timetables or pedestrian activity.

The implementation is not considered complete until the current PR head passes workspace CI, MSRV, WASM and all desktop checks. CI now includes a headless native smoke test; manual visual review on a supported desktop GPU is still pending.


## A4 time-of-day demand cadence, commuter direction and population weighting

The activity/gateway spawners use a deterministic 24-hour demand cadence derived from `TimeResource.game_seconds`: overnight is quiet, morning/evening peaks increase departures, and midday/late evening use intermediate rates. Morning commutes favour home-to-work trips; evening commutes reverse to workplace-to-home; remaining periods alternate both directions. Cadence is quantized to fixed ticks, with no wall-clock timers or random-number dependencies. Activity anchors carry a bounded integer weight derived from resident or job counts (1–100), and trip endpoints are selected with deterministic weighted tickets. The existing 1,024-building scan, 256-anchor cap, route reachability checks and vehicle population limit remain in force. This improves temporal and population sensitivity but is not yet a full origin-destination matrix, per-building departure window model, congestion-sensitive elasticity, or lane-level traffic model.


## A5 directional lane occupancy and lane-offset vehicle presentation

Each directed route edge now carries validated lane metadata sourced from its authoritative road profile: lane count in the current direction, opposing-direction lane count and motor-lane width. Stable route-edge IDs are preserved. Vehicles receive a deterministic lane index from their stable simulation ID; same-edge occupancy, leader following, spawn clearance and downstream exit checks are scoped to the selected lane. At edge transitions, the same deterministic policy maps the vehicle into a valid lane on the next edge. Presentation samples the authoritative centerline and offsets the pose along the direction-relative right-hand normal by the selected lane's physical width. This is a first lane-level simulation slice, not dynamic lane changing, lane-turn restrictions, passing maneuvers or congestion-aware route cost; those remain follow-up work.
