# Bekartos-City Architecture

Date: 2026-12-08  
Status: Foundation architecture with the first world-data slice. Transport, save format, and determinism guarantees remain provisional until their technical spikes are complete.

## 1. Goals and boundaries

Gameplay rules must not depend on rendering, input devices, transport, or save-file implementation. Single-player and multiplayer must reuse one simulation implementation. The first playable city should remain small and measurable.

| Package | Owns | Must not own |
|---|---|---|
| game-shared | Domain types, integer coordinates, chunk coordinates, seeded terrain data, shared ECS components, command/change message contracts | Rendering, sockets, persistence implementation |
| simulation | World state transitions, validation, fixed-step simulation systems | Renderer, UI, camera, client input |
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

Bevy 0.20 provides buffered Messages for pull-based system communication. BuildRequested and TileChanged derive Message and are registered with add_message. Use observer Events for reactive observer patterns; do not use legacy EventReader for buffered messages.

### Shared domain components

- TilePosition: integer tile coordinate for an entity.
- Road: road metadata placeholder.
- Zone: residential/commercial/industrial zone kind.
- Building: building kind and level.
- Population: aggregate resident and job counts.

The client-only TileVisual marker is presentation data. Never persist it or treat it as authoritative world state.

### Resources

- AppConfig: configurable map dimensions, tile size, chunk size, world seed, terrain amplitude, and simulation tick frequency.
- MapResource: canonical tile data plus the coordinate/chunk conversion rules and generated elevation.
- TimeResource: simulation tick, game time, pause state, speed multiplier.

Simulation owns mutation of MapResource and TimeResource. Client input sends commands; server will own the authoritative instance in multiplayer.

### Plugins and systems

- SimulationPlugin: registers resources/messages, initializes seeded world data, applies build commands, advances fixed-step time.
- MapPlugin: creates tile visuals grouped by chunk and refreshes every tile visual in a dirty chunk.
- CameraPlugin: creates and controls the orthographic camera, including keyboard pan, middle-mouse drag, pointer-anchored wheel zoom, and map bounds.
- InputPlugin: converts keyboard, mouse, and touch input to BuildRequested.

Keep plugin registration in the app entry point. Group related systems into explicit sets and keep domain transitions inside simulation.

## 4. Current command flow

    Mouse/touch
      -> InputPlugin
      -> BuildRequested
      -> SimulationPlugin validates and mutates MapResource
      -> TileChanged
      -> MapPlugin refreshes the affected chunk presentation

BuildRequested is intent, not accepted state. TileChanged is emitted only after a successful state transition. A future network adapter will carry the same command DTO to the server; a network client must not mutate authoritative MapResource directly.

## 5. World, tile, and chunk coordinates

TileCoord is a zero-based integer coordinate. Valid positions satisfy 0 <= x < width_tiles and 0 <= y < height_tiles. The world origin is at the map center; tile centers are derived from the integer coordinate and tile size. world_to_tile uses floor-based, half-open tile bounds, so a point on the positive outer map edge is outside the map.

ChunkCoord is also zero-based. The default chunk edge is 16 tiles. A tile belongs to the chunk obtained by integer division of its non-negative tile coordinate by chunk_size_tiles. chunk_bounds returns a minimum-inclusive, maximum-exclusive rectangle. Edge chunks are clipped to map dimensions, so every valid tile belongs to exactly one chunk even when the map dimensions are not multiples of 16.

AppConfig is the configuration seam for width, height, tile pitch, chunk edge, world seed, and terrain amplitude. MapResource::from_config creates the canonical tile grid and generates elevation with deterministic seeded value noise. The generator has no external RNG dependency and produces identical tile data for the same config and seed in the same implementation. This is not a cross-platform floating-point determinism guarantee.

The initial 64 x 64 map therefore contains 4 x 4 chunks. Chunk grouping is used for presentation invalidation: changing a tile refreshes the visuals in its containing chunk. The client still creates one sprite per tile; off-screen chunk culling/streaming is not implemented yet. Elevation currently affects base terrain coloring; slope shading remains future work.

## 6. Simulation time and determinism

The foundation configures FixedUpdate at 10 Hz. Render frames and camera movement run independently of simulation ticks.

A fixed timestep does not guarantee deterministic simulation. Floating-point behavior, unordered iteration, random generation, and command ordering can still diverge. Before relying on replay/lockstep, add a seeded RNG, stable command order, integer minor units for money, state hashes, and replay tests. First define repeatability on the same server build/platform; cross-platform determinism is a separate requirement.

## 7. Persistence plan

Persist explicit domain DTOs, not the full Bevy World or renderer entities. The future save envelope should contain format ID, schema version, game build, world seed/config, map/chunks, roads, zones, buildings, services, economy, and simulation clock.

Use explicit migrations. Add temporary-file + atomic replacement, backup recovery, corruption handling, and golden fixtures before calling save/load production-ready. Choose text vs binary serialization after measuring size and time.

## 8. Networking plan

No transport is implemented or finally selected. WebSocket over TLS is the first low-risk candidate because browsers expose WebSocket APIs and standard HTTP/TCP infrastructure is widely available. Benchmark framing, acknowledgement latency, snapshot bandwidth, reconnect, and head-of-line blocking.

Evaluate WebTransport/QUIC or native UDP only after validating target browser/device support and deployment complexity. The first multiplayer slice should implement protocol versioning, command sequence IDs, server validation, initial snapshots, state versions, deltas, reconnect, and late join. Do not start with rollback.

## 9. Server responsibility

Future server owns session identity, lobby/join access, authoritative simulation, server-controlled pause/speed, snapshot/delta generation, persistence/recovery, rate limits, logging, metrics, and abuse detection. Never trust client-submitted final world state, balance, population, cost, or ownership.

## 10. Testing and platform gates

- Unit tests: coordinates, bounds, validation, economy arithmetic.
- Integration tests: command -> state change -> message.
- Fixed-clock/replay tests before making determinism claims.
- Save schema/migration fixtures before changing persisted formats.
- Multiplayer latency, packet-loss, reconnect, late-join, and soak tests.
- Benchmarks at declared map/road/building/population sizes.

Desktop uses native Bevy/winit backends. The current feature set omits Bevy multi_threaded to make a single-thread WASM build easier to evaluate; this may reduce desktop parallelism and must be profiled. WASM CI proves compilation only, not browser hosting, WebGL runtime, iOS Safari, Android compatibility, memory use, touch UX, or smartphone FPS.

For mobile web, keep input actions device-independent, avoid assumptions about browser threads/shared-memory atomics, validate WebGL2 and assets, and test browser storage, page lifecycle, memory pressure, and touch gestures on real devices. Touch pan/pinch is not yet implemented in the desktop camera controller.

## 11. Security and observability

Treat all client commands as untrusted. Validate coordinates, payload sizes, command rates, permissions, ownership, and funds at the authority boundary. Version network messages before deserialization into domain state. Keep server secrets/dependencies out of WASM.

Use structured tracing for session lifecycle, command accept/reject, tick duration, state version, and save failures.
