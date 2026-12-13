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
- Building, Population: legacy placeholder components. They are not authoritative; building state lives in `BuildingRegistry` (section 6.1).

The client-only TileVisual and RoadPreviewVisual markers are presentation data. Never persist them or treat them as authoritative world state.

### Resources

- AppConfig: configurable map dimensions, tile size, chunk size, world seed, terrain amplitude, and simulation tick frequency.
- MapResource: canonical sparse `BTreeMap<ChunkCoord, ChunkData>`, optional bounded-map bounds for tests, integer coordinate conversion, deterministic generated terrain, and per-tile player-modification tracking. `ChunkRenderCache` and ECS entities are client presentation state, never authoritative world storage.
- RoadGraph: canonical orthogonal topology. Node IDs are tile coordinates and carry connectivity only; each edge stores a validated RoadProfileId and drawn forward endpoint, preserving one-way/asymmetric lane, bus-lane, and left/right cross-section orientation. Direction-aware accessors expose lanes, bus allocation, and cross-section from either endpoint. Profile metadata and explicit per-profile `FrontageZones` are read from the immutable RoadProfileCatalog. Dirt/gravel and Small+ local roads allow Residential/Commercial/Industrial; alleys and pedestrian paths allow Residential; pedestrian streets allow Residential/Commercial; Highway, Bus-Service-Only, and Tram-Only allow no zoning frontage. Industrial requires delivery and service. Frontage is side-based, not granted by a segment end cap. Legacy RoadType::Local/Collector requests adapt to profile IDs 6/8 at the command boundary; new requests carry a profile ID directly.
- CityBudget: available funds in integer minor units; current road construction values are provisional and will be tuned with the economy.
- TimeResource: simulation tick, game time, pause state, speed multiplier.
- CommandQueue: simulation-owned persistent FIFO of typed construction commands (`VecDeque<SimulationCommand>`), bounded to 4,096 pending items. Each FixedUpdate processes at most 64 commands and 4,096 work units; road work is the inclusive Manhattan path length and other commands cost one unit. The first queued command is still consumed even when its computed work exceeds the budget to avoid indefinite head-of-line starvation. This is currently a defensive path: valid road segments are capped at 1,024 Manhattan steps (1,025 work units), and other commands cost one; an overlong road request is consumed but rejected by geometry validation. Queue-full enqueues are rejected and counted.
- BuildingRegistry: simulation-owned authoritative buildings keyed by LotId, plus the BuildingId allocator (section 6.1).
- BuildingSnapshot: shared, read-only presentation snapshot published by simulation after accepted building changes. Client consumes this boundary instead of reading BuildingRegistry directly.

Simulation owns mutation of MapResource, RoadGraph, CityBudget, TimeResource, CommandQueue, and BuildingRegistry. It publishes BuildingSnapshot and BuildingChanged as client-facing read contracts. Client input enqueues commands; server will own the authoritative instance in multiplayer.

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

    Client presentation (Update, after camera/input ordering)
      -> BuildingsPlugin bootstraps/reconciles its ID-keyed read model from BuildingSnapshot and applies BuildingChanged updates; it never reads BuildingRegistry
      -> MapPlugin reads TileChanged / RoadGraphChanged and streams/rebuilds dirty chunks
      -> Remove Mode changes render materials and a separate target overlay only

Input collection stays in Update because pointer/touch state is frame-timed. The durable queue is a simulation-owned resource, not a short-lived Bevy Message buffer, so pending commands are not lost when a frame does not run FixedUpdate and are not re-applied when a frame runs multiple fixed ticks. Commands enqueued during an ApplyCommands drain wait for a later tick.

Request DTOs (`BuildRequested`, `RoadSegmentRequested`, `RoadSegmentRemovalRequested`) are values carried inside `SimulationCommand`; they are not registered as buffered Bevy messages. Only output messages are registered.

No queue capacity cap is enforced at this milestone: the only producers are local input systems enqueueing a small number of construction intents per frame. A bound would need an explicit `try_enqueue` / overflow policy and is deferred until multiplayer or automated producers exist.

Build intent expresses a request, not accepted state. BuildOutcome reports accepted cost, a structured rejection, or a no-op. TileChanged is emitted only after a successful state transition. A future network adapter will carry the same command DTO to the server; a network client must not mutate authoritative resources directly.

Future demand and growth systems should schedule after AdvanceClock (or in a new set ordered after it) so they observe the post-command world and the updated clock. Do not insert growth systems before ApplyCommands without an explicit ADR.

## 5. World, tile, and chunk coordinates

TileCoord is a zero-based integer coordinate. Valid positions satisfy 0 <= x < width_tiles and 0 <= y < height_tiles. The world origin is at the map center; tile centers are derived from the integer coordinate and tile size. world_to_tile uses floor-based, half-open tile bounds, so a point on the positive outer map edge is outside the map.

ChunkCoord is also zero-based. The default chunk edge is 16 tiles. A tile belongs to the chunk obtained by integer division of its non-negative tile coordinate by chunk_size_tiles. chunk_bounds returns a minimum-inclusive, maximum-exclusive rectangle. Edge chunks are clipped to map dimensions, so every valid tile belongs to exactly one chunk even when the map dimensions are not multiples of 16.

AppConfig is the configuration seam for width, height, tile pitch, chunk edge, world seed, and terrain amplitude. MapResource::from_config creates the canonical tile grid and generates elevation with deterministic seeded value noise. The generator has no external RNG dependency and produces identical tile data for the same config and seed in the same implementation. This is not a cross-platform floating-point determinism guarantee.

A bounded 64 x 64 scenario contains 4 x 4 logical chunks. The default infinite-world configuration starts with no allocated chunks; terrain and tile state are materialized on demand within the current signed 32-bit TileCoord range. The client renders resident chunks through chunk-scoped ECS roots containing per-tile terrain, road, marking, and zone mesh entities. Mesh assets/materials are reused within each chunk; geometry is not yet merged into a single batched mesh. Camera viewport rays determine visible chunks; a padded, nearest-first queue enforces per-frame loading and resident budgets. Dirty resident chunks rebuild locally, and distant chunk render roots are despawned. Building visuals are separate BuildingId-keyed roots and are despawned/recreated with chunk residency. Elevation affects base terrain coloring; slope shading and mesh batching optimization remain future work.

## 6. Road graph and zoning

Road nodes occupy tile centers and have IDs derived directly from TileCoord. Road edges join orthogonally adjacent nodes and use a canonical ordered endpoint pair as their stable ID. The current catalog contains only `Local` and `Collector`; the current graph accepts axis-aligned segments only. Curved/freeform geometry, lane profiles, one-way/asymmetric layouts, elevation structures, and advanced road tools are explicitly deferred to P03-T02 Road Network v2. A straight segment expands to an inclusive sequence of tile nodes and one edge between each adjacent pair. Segment endpoints must share the same row or column. Crossing paths reuse the shared node, which merges intersections without duplicate edges.

RoadGraph plans a complete segment before mutation. Out-of-bounds, zero-length, diagonal, zone-overlap, road-type-conflict, and duplicate requests are rejected. The simulation checks available funds before applying the plan, so rejected commands do not mutate graph, tile data, or balance. Removing a segment deletes only its edges and prunes nodes that no longer have a connection; a crossing road retains the shared intersection. Removing one road tile removes that node and its incident edges, then also prunes adjacent nodes that become isolated. The graph invariant rejects zero-degree nodes and verifies reciprocal edge references and matching road types.

The client renders road surfaces and center markings from the graph, so intersections are shown from their horizontal/vertical connections rather than inferred from a boolean tile flag. RoadGraphChanged marks topology changes separately from TileChanged, allowing the map renderer to refresh road visuals even when a tile remains a road tile but its intersection shape changes. R/C/I zones use translucent overlays. The input layer previews road segments and zoning/clear tiles; valid previews are green and invalid previews are red. These are placement hints; authoritative validation and BuildOutcome remain in SimulationPlugin.

Zones may be placed only on non-road tiles with a road node in one of the four cardinally adjacent tiles. Diagonal adjacency does not count. After placement, if that frontage is removed, the zone remains on the tile in an unserved state; it is not automatically cleared. Explicit Clear on the zone tile removes it. The first construction budget is intentionally small and provisional; money is represented as integer minor units rather than floating point.

Road geometry is currently an abstract centerline graph. Curves, lanes, geometric intersections, grade separation, road upgrades, multi-tile parcels, and sophisticated invalid-placement visuals are not implemented.

### 6.1 Lots, buildings, and identity

**Lot identity.** In MVP v1 one valid zoned tile is one lot, and `LotId` wraps its `TileCoord` (see `game-shared/src/lots.rs`, the only place that encodes this rule). It is not a row-major index, so map width changes do not redefine it, and it is not a Bevy `Entity`. `ZoneKind::None` is not a lot, a road-occupied tile is not a lot, and a lot is eligible for *new* development only when `RoadGraph` reports cardinal frontage. There is no lot registry: zone and road occupancy are read from `MapResource` and frontage from `RoadGraph` on demand, so there is no second copy to drift. Lot merging, splitting, and multi-tile parcels are not implemented.

**Building ownership.** `BuildingRegistry` (simulation) is the only authoritative store of buildings: a `BTreeMap<LotId, BuildingRecord>` plus the `BuildingIdAllocator`. At most one building exists per lot. Each record carries an explicit `RemovalPolicy`; the safe default is `RequireConfirmation`. The registry is created by `SimulationPlugin`, and only typed `CreateBuilding` and `DemolishBuilding` commands are currently exposed through the FIFO queue. There is no client-facing `BuildingState` update request; a future state-transition path must be simulation-internal and define allowed transitions before it is introduced. Validation precedes allocation; rejected commands do not consume an ID. `BuildingChanged` currently reports accepted creates and removals. Simulation applies those events incrementally to a versioned `BuildingSnapshot`. Client presentation maintains an ID-keyed read model from that shared snapshot and subsequent change messages; client code never reads `BuildingRegistry`.

**Building identity.** `BuildingId` is a monotonic `u64` issued only by `BuildingIdAllocator`, starting at 1, never reused, using checked arithmetic. When the counter cannot advance without wrapping, allocation returns `BuildingIdError::Exhausted` and changes nothing, so `u64::MAX` is never issued. Identities are independent of ECS entities, randomness, time, and pointers. Allocation order follows the order in which simulation code calls the registry; callers that process several lots must iterate in `LotId` order. Both the allocator and the records derive `Serialize`/`Deserialize` and `BuildingRegistry::restore` validates them together, but persistence is not implemented.

**Invariants** (`BuildingState::validate`, enforced on insert and restore, rejected rather than normalized): residents and jobs do not exceed capacity; residential buildings carry residents and no jobs; commercial and industrial buildings carry jobs and no residents; the building kind matches the lot's zone; construction progress is an integer strictly below its required bound (a finished building is `Complete`); a building under construction has no occupants; level is at least 1. `BuildingKind::Civic` is reserved for a future service system and is rejected.

**Aggregate population.** Residents and jobs are aggregate counters on a building. There are no household, citizen, or workplace identities or entities in the MVP; they are deferred until first-class cohorts or agents are required.

**Current lifecycle boundary.** Removing a road or losing road frontage does not delete an established building; frontage is required for new development, not for continued existence. A zone/density mutation or zone clear on an occupied lot is rejected with `LotOccupied`; the building must be explicitly demolished before its lot can be rezoned or cleared. Painting the exact same zone and density is a no-op, subject to validation order. Explicit demolition is the only building-removal path and is revalidated by simulation against `BuildingId` and the record's `RemovalPolicy` (ADR-0007). Automatic growth, occupancy progression, demolition animation, and save/load are not implemented.

## 7. Simulation time and determinism

The foundation configures FixedUpdate from `AppConfig.simulation_tick_hz` once at Startup (default 10 Hz; valid range 1–240 Hz inclusive). Invalid rates (NaN, infinite, zero, negative, below 1 Hz, above 240 Hz) fall back to the default fixed clock and freeze game time; a one-shot warning is emitted. Game-time steps are taken from `Time<Fixed>::delta`, not by re-reading `AppConfig` each tick, so post-startup config changes do not desynchronize the clock. Render frames and camera movement run independently of simulation ticks.

Within each FixedUpdate tick, system order is locked by `SimulationFixedSet`: ApplyCommands (up to 64 commands and 4,096 work units drained from the FIFO `CommandQueue`, with a pending queue cap of 4,096) then AdvanceClock. Road commands cost their inclusive Manhattan path length in work units; other commands cost one. The first queued command is still consumed even when its computed work exceeds the budget to avoid indefinite head-of-line starvation. This is currently a defensive path: valid road segments are capped at 1,024 Manhattan steps (1,025 work units), and other commands cost one; an overlong road request is consumed but rejected by geometry validation. `CommandQueueMetrics` exposes pending queue depth, `commands_processed_last_tick` (the last FixedUpdate tick snapshot, not a frame counter), and cumulative `commands_rejected_queue_full`. Construction commands therefore land on a defined tick boundary before the clock advances. Because FixedUpdate runs before Update in the main schedule, presentation systems in Update observe output messages from the fixed ticks of the same frame, while input enqueued in that Update is applied on a later frame's fixed ticks.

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

## 13. P04 Building Runtime, Demolition, Sparse Chunks, and Camera3D (Updated 2026-12-10)

- **Building runtime**: `CreateBuildingRequested` and `DemolishBuildingRequested` flow through `CommandQueue` and execute in `SimulationFixedSet::ApplyCommands`, updating `BuildingRegistry` and emitting `BuildingChanged` (`Created`/`Removed`; `Updated` is reserved for future trusted internal transitions). Client `BuildingsPlugin` bootstraps/reconciles `ClientBuildingIndex` from `BuildingSnapshot`, applies `BuildingChanged` messages, and spawns multi-part 3D `BuildingVisual` / `BuildingVisualPart` meshes keyed by `BuildingId` without accessing the simulation registry (ADR-0006, ADR-0007).
- **Remove Mode & Demolition**: `SelectedTool` is decoupled from `RemovePresentationState`. Toggling `R` preserves `SelectedTool`, switches world materials to presentation-only grayscale, highlights hovered targets in red (`BuildingId > Road > Zone`), and deletes only on explicit left-click (`Immediate` vs `RequireConfirmation` Yes/No modal). Clearing a zone or removing a road never deletes a standing `BuildingRecord` (ADR-0007).
- **Sparse World & Streaming**: `MapResource` uses `BTreeMap<ChunkCoord, ChunkData>` with `div_euclid`/`rem_euclid` supporting negative and positive coordinates and preserving `modified_tiles`. `ChunkRenderCache` calculates visible chunks from `Camera3d` ground-plane ray intersections, streams within per-frame/resident budgets, and rebuilds only dirty chunks (ADR-0008).
- **Camera3D**: `CityCamera` uses `Camera3d` with orthographic projection (`WASD`/Arrows & middle-drag pan, `Q/E` yaw, `Z/C` clamped pitch, cursor-anchored wheel zoom, ground-plane ray picking, and `CapsLock` double-press orientation reset within 450 ms) (ADR-0009).


## 14. P04 runtime contracts

- `CreateBuildingRequested` and `DemolishBuildingRequested` are the building commands in the simulation-owned FIFO `CommandQueue`. They are not Bevy renderer events and never use an ECS `Entity` as domain identity.
- Create resolves the one-tile `LotId`, validates current zone/density/frontage and state, then allocates a monotonic `BuildingId`. Default capacity is 8 for Low density and 24 for High density. The simulation assigns `RequireConfirmation` by default; only trusted simulation-side definition/catalog code can explicitly set `Immediate` through the registry API. Client creation requests cannot set policy.
- Demolition includes `BuildingId` plus `DemolitionApproval`. Simulation rechecks record existence and policy at fixed-tick apply time. A confirmation-required record rejects `NotRequired`, and rejection emits no Removed message.
- `TileChanged` and `RoadGraphChanged` feed the single client `ChunkRenderCache.dirty` set. `BuildingChanged` updates the shared snapshot and independently drives ID-keyed building visual synchronization, so a building-only lifecycle change does not rebuild terrain/road/zone chunk meshes.
- The client read model is keyed by `BuildingId` and `LotId`; it bootstraps from the shared snapshot on initial load or full snapshot replacement, then applies incremental change messages. One logical root is kept per building ID; child parts carry the same ID.
- Remove Mode keeps `SelectedTool` independent from the mode flag. `R` toggles only the mode and clears pending confirmation/hover when exiting. World grayscale is presentation-only; red targeting is a separate overlay, not a domain mutation.
- `RemovalPolicy` is explicit metadata stored on each `BuildingRecord`. Clearing zone/road state does not remove buildings; only the explicit demolition command does.

## 15. Sparse world and streaming limits

- Authoritative world state is sparse and chunk-keyed. Chunk coordinates use Euclidean division for negative coordinates. Terrain is deterministic per world seed and integer tile coordinate; player-modified tile indices are not overwritten by terrain generation.
- Unmodified chunks may be removed from authoritative memory after unload and regenerate deterministically. Chunks containing player modifications are retained in memory so edits survive unload/reload within the session. This is not disk persistence; a future persistence layer must serialize chunk modifications.
- Render residency is a separate bounded cache. Visible chunks are calculated from orthographic camera viewport rays against the ground plane, padded, prioritized nearest-first, and loaded incrementally. Modal and active road-drag operations pin their target chunks.
- `ChunkStreamingMetrics` exposes resident/stored/modified chunks, load queue depth, per-frame loads/unloads, dirty rebuild count, and rendered mesh entity count. These are telemetry counters; no cross-platform performance benchmark or memory-growth result is claimed until native runtime profiling is performed.
- The world currently uses absolute `f32` render transforms derived from integer `i32` tile coordinates. Floating-origin rebasing is not implemented, so visual precision at extreme distances remains a known large-world limitation.
