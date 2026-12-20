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

A signalized intersection is an at-grade urban junction with at least three incident road approaches and at least one Small, Medium or Large road profile. Four signal assemblies are placed around the junction. The first implementation provides visible heads and red/amber/green lenses; it does not yet implement phase timing, detectors, vehicle stop lines or signal-aware routing. Those behaviors belong with vehicle movement and right-of-way logic.

Free-flow motorway merges, diverges and mainline endpoints remain uncontrolled. A later traffic slice may introduce merge priority and lane-change rules rather than traffic signals.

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

Still pending: wire the adapter and TrafficSim into SimulationPlugin's fixed-tick schedule; construct signal/right-of-way controls from actual topology junction arms; deterministic starter-gateway trip spawning; client entity synchronization/rendering; demand/activity anchors; an end-to-end playable smoke test.

This slice is not complete until workspace CI, MSRV, WASM, native smoke and behavior tests pass on the actual PR head.
