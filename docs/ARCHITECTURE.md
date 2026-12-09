# Bekartos-City Architecture

Date: 2026-12-08  
Status: Foundation, seeded world data, and grid road-network prototype. Transport, save format, and cross-platform determinism remain provisional until their technical spikes are complete.

## 1. Goals and boundaries

Gameplay rules must not depend on rendering, input devices, transport, or save-file implementation. Single-player and multiplayer must reuse one simulation implementation. The first playable city should remain small and measurable.

| Package | Owns | Must not own |
|---|---|---|
| game-shared | Domain types, integer coordinates, chunk coordinates, seeded terrain data, road graph model, shared ECS components, command/change contracts | Rendering, sockets, persistence implementation |
| simulation | World state transitions, road/zoning validation, build budget, fixed-step simulation systems | Renderer, UI, camera, client input |
| client | Bevy app, presentation, UI, camera, desktop/touch input mapping | Authoritative multiplayer world mutation |
| server | Future process lifecycle, sessions, command ingress, authority, persistence, replication | Rendering and client input |

Dependency direction:

    client ─┐
            ├──> simulation ───> game-shared
    server ─┘

Do not introduce a dependency from game-shared or simulation to client.

## 2. Authority and game modes

### Single-player

The client currently embeds SimulationPlugin in the same process. This local game session is the authority and uses the same command validation/state-transition functions planned for multiplayer. Rendering reads state and never reimplements gameplay formulas.

### Multiplayer target

The dedicated server will be the sole source of truth:
1. Client input becomes a typed command.
2. Server validates player/session permissions, bounds, funds, occupancy, and game rules.
3. Server applies the command through simulation.
4. Server emits an acknowledgement/rejection and authoritative state changes.
5. Client updates presentation from those changes.

Start replication with a full snapshot on join and versioned deltas afterward. Prediction/rollback are deferred until latency measurements and gameplay needs justify their complexity. The current server executable is only a headless bootstrap, not a network server.

## 3. ECS conventions

Bevy 0.20 provides buffered Messages for pull-based system communication. BuildRequested, RoadSegmentRequested, RoadSegmentRemovalRequested are request DTOs carried inside `SimulationCommand` values on `CommandQueue`; they are not registered as buffered Bevy messages. RoadGraphChanged, BuildOutcome, and TileChanged are output messages registered with add_message. Use observer Events for reactive observer patterns; do not use legacy EventReader for buffered messages.

### Shared domain components

- TilePosition: integer tile coordinate for an entity.
- Road: road metadata placeholder.
- Zone: residential/commercial/industrial zone kind.
- Building: building kind and level.
- Population: aggregate resident and job counts.

The client-only TileVisual and RoadPreviewVisual markers are presentation data. Never persist them or treat them as authoritative world state.

### Resources

- AppConfig: configurable map dimensions, tile size, chunk size, world seed, terrain amplitude, and simulation tick frequency.
- MapResource: canonical tile data plus coordinate/chunk conversion rules and generated elevation.
- RoadGraph: canonical centerline road nodes and edges. Node IDs are tile coordinates; edge IDs are canonical ordered endpoint pairs. BTreeMap/BTreeSet provide stable iteration.
- CityBudget: available funds in integer minor units; current road construction values are provisional and will be tuned with the economy.
- TimeResource: simulation tick, game time, pause state, speed multiplier.
- CommandQueue: simulation-owned persistent FIFO of typed construction commands (`VecDeque<SimulationCommand>`).

Simulation owns mutation of MapResource, RoadGraph, CityBudget, TimeResource, and CommandQueue. Client input enqueues commands; server will own the authoritative instance in multiplayer.

## 4. Current command flow

Authoritative construction is fixed-tick, not render-frame.

### Bevy main-schedule ordering

Each frame Bevy runs `RunFixedMainLoop` (which may execute zero or more `FixedUpdate` ticks) **before** `Update`. Therefore:

- Input systems in `Update` enqueue into `CommandQueue` after any fixed ticks for the current frame have already finished.
- Those commands become eligible on the **next** frame's fixed ticks, not on a FixedUpdate that already ran earlier in the same frame.
- Presentation systems also in `Update` observe output messages produced by the fixed ticks that ran earlier in the same frame.

### Pipeline

    Client input (Update)
      -> InputPlugin maps mouse/touch to intent
      -> enqueue into simulation `CommandQueue` (persistent FIFO `VecDeque`)
      -> commands survive frames with zero FixedUpdate runs

    FixedUpdate per simulation tick (ordered sets)
      1. SimulationFixedSet::ApplyCommands
           snapshot queue length, then `pop_front` exactly that many commands
           (preserves VecDeque allocation/capacity; no intermediate Vec)
           apply each command exactly once in FIFO enqueue order
           validate geometry, bounds, occupancy, frontage, budget
           mutate RoadGraph / MapResource / CityBudget
           emit TileChanged + RoadGraphChanged + BuildOutcome
      2. SimulationFixedSet::AdvanceClock
           advance TimeResource when not paused and tick rate is valid

    Client presentation (Update, same frame as the FixedUpdate that emitted)
      -> MapPlugin reads TileChanged / RoadGraphChanged
      -> refreshes terrain, road surfaces/markings, zone overlays

Input collection stays in Update because pointer/touch state is frame-timed. The durable queue is a simulation-owned resource, not a short-lived Bevy Message buffer, so pending commands are not lost when a frame does not run FixedUpdate and are not re-applied when a frame runs multiple fixed ticks. Commands enqueued during an ApplyCommands drain wait for a later tick.

Request DTOs (`BuildRequested`, `RoadSegmentRequested`, `RoadSegmentRemovalRequested`) are values carried inside `SimulationCommand`; they are not registered as buffered Bevy messages. Only output messages are registered.

No queue capacity cap is enforced at this milestone: the only producers are local input systems enqueueing a small number of construction intents per frame. A bound would need an explicit `try_enqueue` / overflow policy and is deferred until multiplayer or automated producers exist.

Build intent expresses a request, not accepted state. BuildOutcome reports accepted cost, a structured rejection, or a no-op. TileChanged is emitted only after a successful state transition. A future network adapter will carry the same command DTO to the server; a network client must not mutate authoritative resources directly.

Future demand and growth systems should schedule after AdvanceClock (or in a new set ordered after it) so they observe the post-command world and the updated clock. Do not insert growth systems before ApplyCommands without an explicit ADR.

## 5. World, tile, and chunk coordinates

TileCoord is a zero-based integer coordinate. Valid positions satisfy 0 <= x < width_tiles and 0 <= y < height_tiles. The world origin is at the map center; tile centers are derived from the integer coordinate and tile size. world_to_tile uses floor-based, half-open tile bounds, so a point on the positive outer map edge is outside the map.

ChunkCoord is also zero-based. The default chunk edge is 16 tiles. A tile belongs to the chunk obtained by integer division of its non-negative tile coordinate by chunk_size_tiles. chunk_bounds returns a minimum-inclusive, maximum-exclusive rectangle. Edge chunks are clipped to map dimensions, so every valid tile belongs to exactly one chunk even when the map dimensions are not multiples of 16.

AppConfig is the configuration seam for width, height, tile pitch, chunk edge, world seed, and terrain amplitude. MapResource::from_config creates the canonical tile grid and generates elevation with deterministic seeded value noise. The generator has no external RNG dependency and produces identical tile data for the same config and seed in the same implementation. This is not a cross-platform floating-point determinism guarantee.

The initial 64 x 64 map therefore contains 4 x 4 chunks. Chunk grouping is used for presentation invalidation: changing a tile refreshes the visuals in its containing chunk. The client still creates one sprite per tile; off-screen chunk culling/streaming is not implemented yet. Elevation currently affects base terrain coloring; slope shading remains future work.

## 6. Road graph and zoning

Road nodes occupy tile centers and have IDs derived directly from TileCoord. Road edges join orthogonally adjacent nodes and use a canonical ordered endpoint pair as their stable ID. A straight segment expands to an inclusive sequence of tile nodes and one edge between each adjacent pair. Segment endpoints must share the same row or column. Crossing paths reuse the shared node, which merges intersections without duplicate edges.

RoadGraph plans a complete segment before mutation. Out-of-bounds, zero-length, diagonal, zone-overlap, road-type-conflict, and duplicate requests are rejected. The simulation checks available funds before applying the plan, so rejected commands do not mutate graph, tile data, or balance. Removing a segment deletes only its edges and prunes nodes that no longer have a connection; a crossing road retains the shared intersection. Removing one road tile removes that node and its incident edges, then also prunes adjacent nodes that become isolated. The graph invariant rejects zero-degree nodes and verifies reciprocal edge references and matching road types.

The client renders road surfaces and center markings from the graph, so intersections are shown from their horizontal/vertical connections rather than inferred from a boolean tile flag. RoadGraphChanged marks topology changes separately from TileChanged, allowing the map renderer to refresh road visuals even when a tile remains a road tile but its intersection shape changes. R/C/I zones use translucent overlays. The input layer previews road segments and zoning/clear tiles; valid previews are green and invalid previews are red. These are placement hints; authoritative validation and BuildOutcome remain in SimulationPlugin.

Zones may be placed only on non-road tiles with a road node in one of the four cardinally adjacent tiles. Diagonal adjacency does not count. After placement, if that frontage is removed, the zone remains on the tile in an unserved state; it is not automatically cleared. Explicit Clear on the zone tile removes it. The first construction budget is intentionally small and provisional; money is represented as integer minor units rather than floating point.

Road geometry is currently an abstract centerline graph. Curves, lanes, geometric intersections, grade separation, road upgrades, parcels/lots, and sophisticated invalid-placement visuals are not implemented.

## 7. Simulation time and determinism

The foundation configures FixedUpdate from `AppConfig.simulation_tick_hz` once at Startup (default 10 Hz; valid range 1–240 Hz inclusive). Invalid rates (NaN, infinite, zero, negative, below 1 Hz, above 240 Hz) fall back to the default fixed clock and freeze game time; a one-shot warning is emitted. Game-time steps are taken from `Time<Fixed>::delta`, not by re-reading `AppConfig` each tick, so post-startup config changes do not desynchronize the clock. Render frames and camera movement run independently of simulation ticks.

Within each FixedUpdate tick, system order is locked by `SimulationFixedSet`: ApplyCommands (FIFO length-snapshot drain of `CommandQueue`) then AdvanceClock. Construction commands therefore land on a defined tick boundary before the clock advances. Because FixedUpdate runs before Update in the main schedule, presentation systems in Update observe output messages from the fixed ticks of the same frame, while input enqueued in that Update is applied on a later frame's fixed ticks.

A fixed timestep does not guarantee deterministic simulation. Floating-point behavior, unordered iteration, and random generation can still diverge. Command application order is now FIFO and fixed-tick, which removes one major source of non-determinism. Before relying on replay/lockstep, still add a seeded RNG, integer minor units for money, state hashes, and replay tests. First define repeatability on the same server build/platform; cross-platform determinism is a separate requirement.

## 8. Persistence plan

Persist explicit domain DTOs, not the full Bevy World or renderer entities. The future save envelope should contain format ID, schema version, game build, world seed/config, map/chunks, roads, zones, buildings, services, economy, and simulation clock.

Use explicit migrations. Add temporary-file + atomic replacement, backup recovery, corruption handling, and golden fixtures before calling save/load production-ready. Choose text vs binary serialization after measuring size and time.

## 9. Networking plan

No transport is implemented or finally selected. WebSocket over TLS is the first low-risk candidate because browsers expose WebSocket APIs and standard HTTP/TCP infrastructure is widely available. Benchmark framing, acknowledgement latency, snapshot bandwidth, reconnect, and head-of-line blocking.

Evaluate WebTransport/QUIC or native UDP only after validating target browser/device support and deployment complexity. The first multiplayer slice should implement protocol versioning, command sequence IDs, server validation, initial snapshots, state versions, deltas, reconnect, and late join. Do not start with rollback.

## 10. Server responsibility

Future server owns session identity, lobby/join access, authoritative simulation, server-controlled pause/speed, snapshot/delta generation, persistence/recovery, rate limits, logging, metrics, and abuse detection. Never trust client-submitted final world state, balance, population, cost, or ownership.

## 11. Testing and platform gates

- Unit tests: coordinates, bounds, validation, graph invariants, economy arithmetic.
- Exhaustive deterministic property-style tests over every horizontal and vertical segment on a small grid, including reversed endpoints, stable edge identity, connectivity, and add/remove consistency.
- Integration tests: Update enqueue -> next FixedUpdate apply -> state change -> Update consumers observe output messages.
- Fixed-clock/replay tests before making determinism claims.
- Save schema/migration fixtures before changing persisted formats.
- Multiplayer latency, packet-loss, reconnect, late-join, and soak tests.
- Benchmarks at declared map/road/building/population sizes.

Desktop uses native Bevy/winit backends. The current feature set omits Bevy multi_threaded to make a single-thread WASM build easier to evaluate; this may reduce desktop parallelism and must be profiled. WASM CI proves compilation only, not browser hosting, WebGL runtime, iOS Safari, Android compatibility, memory use, touch UX, or smartphone FPS.

For mobile web, keep input actions device-independent, avoid assumptions about browser threads/shared-memory atomics, validate WebGL2 and assets, and test browser storage, page lifecycle, memory pressure, and touch gestures on real devices. Touch pan/pinch is not yet implemented in the desktop camera controller.

## 12. Security and observability

Treat all client commands as untrusted. Validate coordinates, payload sizes, command rates, permissions, ownership, and funds at the authority boundary. Version network messages before deserialization into domain state. Keep server secrets/dependencies out of WASM.

Use structured tracing for session lifecycle, command accept/reject, tick duration, state version, and save failures.
