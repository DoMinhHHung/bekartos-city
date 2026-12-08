# Bekartos-City

Bekartos-City is a Rust + Bevy city-building game project for desktop platforms and a browser-based WebAssembly client. The design goal is to combine the approachable planning loop of Cities: Skylines with deeper simulation systems introduced gradually as the project matures.

Repository: https://github.com/DoMinhHHung/bekartos-city

## Current project status

The repository now contains the initial development foundation and the first world-data slice. It is not a complete playable city-builder yet.

Implemented:
- Cargo workspace split into shared domain types, simulation, client, and server bootstrap.
- Bevy 0.20.1 2D client shell.
- Configurable map dimensions, tile size, 16 x 16 tile chunk size, world seed, and terrain amplitude through AppConfig.
- Reproducible seeded terrain generation stored as domain tile data.
- Tile and chunk coordinate conversion, clipped edge-chunk bounds, and boundary/seed tests.
- Chunk-grouped tile visual creation and dirty-chunk visual refresh.
- Orthographic camera movement, middle-mouse drag pan, map bounds, and mouse-wheel zoom anchored at the pointer.
- Mouse and touch-tap placement input for roads and basic R/C/I zones.
- A fixed-step simulation clock and a reusable build-command handler.
- GitHub Actions checks for formatting, Clippy, Windows/macOS/Linux compilation, tests, WebAssembly compilation, and dependency auditing.
- Architecture, product-scope, contribution, roadmap, and architecture decision records.

Not implemented yet:
- Visible-chunk culling/streaming, slope visualization, pinch zoom, and loading maps from an external file.
- A road graph, road geometry, building growth, full economy, public services, or traffic simulation.
- Save/load and save migrations.
- Network transport, lobby/session management, replication, authentication, or online multiplayer.
- A tested browser deployment pipeline or verified smartphone performance.

The server executable is currently a headless bootstrap that initializes the same simulation plugin and exits after one update. It is not an online game server.

## Workspace layout

    apps/
      client/                 Bevy rendering, camera, and player input
      server/                 Headless simulation bootstrap
    crates/
      game-shared/            Shared domain data, coordinates, terrain, and messages
      simulation/              Reusable simulation plugin and command handling
    docs/
      ARCHITECTURE.md
      CONTRIBUTING.md
      PRODUCT_SCOPE.md
      ROADMAP.md
      decisions/

Dependency direction:

    client ───────┐
                  ├──> simulation ───> game-shared
    server ──────┘

The shared and simulation crates must not depend on rendering or windowing code.

## Requirements

- Rust 1.100.1 toolchain (Bevy 0.20.1 minimum version is 1.97.1).
- Cargo and rustup.
- A desktop graphics environment and the native dependencies required by Bevy/winit.
- For WebAssembly builds: the wasm32-unknown-unknown target.

Install the target:

    rustup target add wasm32-unknown-unknown

## Run the desktop client

    cargo run -p bekartos-client

Controls:
- WASD or arrow keys: move the camera.
- Middle-mouse drag: pan the camera.
- Mouse wheel: zoom toward the pointer.
- 1: road tool.
- 2: residential zoning.
- 3: commercial zoning.
- 4: industrial zoning.
- Left mouse click or a touch tap: apply the selected tool to a tile.

The default world is 64 x 64 tiles, with a 16 x 16 tile chunk grid. Terrain elevations are generated from AppConfig.world_seed and AppConfig.terrain_amplitude_meters. The visual prototype still creates one sprite per tile; chunk grouping currently limits dirty visual refreshes but does not yet cull off-screen chunks.

The map is only a visual and input prototype. Road placement currently marks a tile; it does not create a connected road network.

## Run the headless bootstrap

    cargo run -p bekartos-server

The command initializes the headless simulation plugin, reports the sample map dimensions, and exits. Networking and a long-running server loop are intentionally deferred.

## Build and test

    cargo fmt --all -- --check
    cargo check --workspace --all-targets
    cargo test --workspace
    cargo clippy --workspace --all-targets -- -D warnings
    cargo build -p bekartos-client --target wasm32-unknown-unknown --release

Generate a lockfile before the first local reproducible build and commit it to the repository:

    cargo generate-lockfile

The CI audit job also generates a lockfile in its ephemeral runner before running cargo-audit. The initial foundation commit does not claim that a committed Cargo.lock has been generated or validated.

## Project decisions and roadmap

Read these documents before starting a feature:
- docs/PRODUCT_SCOPE.md — product pillars, MVP priorities, and Cities: Skylines comparison.
- docs/ARCHITECTURE.md — crate boundaries, ECS conventions, simulation authority, and data flow.
- docs/ROADMAP.md — phase-by-phase checklist and acceptance criteria.
- docs/CONTRIBUTING.md — branch, test, and pull-request workflow.
- docs/decisions/ — accepted and provisional architecture decision records.

The simulation core is designed to be reusable by both the embedded single-player host and a future authoritative multiplayer server. Do not duplicate gameplay rules in the client.

## License

The repository license has not yet been selected. Do not add third-party assets or content until its licensing requirements are agreed.
