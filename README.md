# Bekartos-City

Bekartos-City is a Rust + Bevy city-building game project for desktop platforms and a browser-based WebAssembly client. The design goal is to combine the approachable planning loop of Cities: Skylines with deeper simulation systems introduced gradually as the project matures.

Repository: https://github.com/DoMinhHHung/bekartos-city

## Current project status

The repository contains the initial development foundation, seeded world data, and the first road-network/zoning slice. It is still an early prototype, not a complete playable city-builder.

Implemented:
- Cargo workspace split into shared domain types, simulation, client, and server bootstrap.
- Bevy 0.20.1 2D client shell.
- Configurable map dimensions, tile size, 16 x 16 tile chunk size, world seed, and terrain amplitude through AppConfig.
- Reproducible seeded terrain generation stored as domain tile data.
- Tile and chunk coordinate conversion, clipped edge-chunk bounds, and boundary/seed tests.
- Chunk-grouped tile visual creation and dirty-chunk visual refresh.
- Orthographic camera movement, middle-mouse drag pan, map bounds, and mouse-wheel zoom anchored at the pointer.
- Stable road node IDs based on tile coordinates and stable edge IDs based on canonical endpoint pairs.
- Straight, grid-aligned road placement/removal, automatic intersection merging, duplicate/overlap validation, and road-graph consistency tests.
- A small city construction budget with integer minor units and structured build outcomes.
- R/C/I zoning that requires a cardinally adjacent road tile, with transparent per-zone overlays.
- Road surface and center-marking overlays for straight segments and intersections.
- Desktop drag road placement with a green/red validity preview based on graph rules and available funds; touch placement uses two taps to define a road segment.
- Green/red tile placement previews for zoning and clear tools.
- Exhaustive deterministic graph property tests covering axis-aligned segments, direction-independent edge IDs, connectivity, segment removal, and isolated-node pruning.
- GitHub Actions checks for formatting, Clippy, locked Windows/macOS/Linux compilation, declared-MSRV compilation, workspace tests, locked WebAssembly compilation, and dependency auditing against Cargo.lock.
- Pinned GitHub Actions dependencies, Dependabot configuration, and a weekly audit schedule (which becomes active when the workflow is present on the default branch).
- Architecture, product-scope, contribution, roadmap, security, repository-setup, and architecture decision documents.

Not implemented yet:
- Versioned external map loading, visible-chunk culling/streaming, mesh profiling, slope visualization, and pinch zoom.
- Curved roads, lane geometry, road upgrades, advanced intersection geometry, detailed rejection-reason UI, and complex road editing tools.
- Developable lots, building growth, full economy, public services, or traffic simulation.
- Save/load and save migrations.
- Network transport, lobby/session management, replication, authentication, or online multiplayer.
- A tested browser deployment pipeline or verified smartphone performance.

The server executable is currently a headless bootstrap that initializes the same simulation plugin and exits after one update. It is not an online game server.

## Workspace layout

    apps/
      client/                 Bevy rendering, camera, and player input
      server/                 Headless simulation bootstrap
    crates/
      game-shared/            Shared domain data, coordinates, terrain, road graph, and messages
      simulation/              Reusable simulation plugin and command handling
    docs/
      ARCHITECTURE.md
      CONTRIBUTING.md
      PRODUCT_SCOPE.md
      ROADMAP.md
      REPOSITORY_SETUP.md
      decisions/

Dependency direction:

    client ───────┐
                  ├──> simulation ───> game-shared
    server ──────┘

The shared and simulation crates must not depend on rendering or windowing code.

## Requirements

- Rust 1.100.1 toolchain for normal development and CI, pinned in rust-toolchain.toml.
- The workspace declares Rust 1.97.1 as its minimum supported Rust version (MSRV); CI checks this version separately.
- Cargo and rustup.
- A desktop graphics environment and the native dependencies required by Bevy/winit.
- For WebAssembly builds: the wasm32-unknown-unknown target.

The repository toolchain file selects Rust automatically when entering the checkout. On Linux, install the native build dependencies used by CI:

    sudo apt-get update
    sudo apt-get install --yes pkg-config libudev-dev libxkbcommon-dev libwayland-dev libx11-dev

On macOS, install the Xcode command-line tools:

    xcode-select --install

On Windows, install Visual Studio 2022 Build Tools with the Desktop development with C++ workload and a Windows SDK. Use the MSVC Rust target.

Install the WebAssembly target when needed:

    rustup target add wasm32-unknown-unknown

## Run the desktop client

    cargo run -p bekartos-client

Controls:
- WASD or arrow keys: move the camera.
- Middle-mouse drag: pan the camera.
- Mouse wheel: zoom toward the pointer.
- 1: road tool; drag between tile centers to place a straight road.
- 2: residential zoning.
- 3: commercial zoning.
- 4: industrial zoning.
- 5: clear/demolish a road tile or remove a zone.
- Left mouse click or a touch tap: apply the selected zoning/clear tool.
- On touch, use two taps to set the start and end of a road segment.

Roads are centerline graph paths over the tile grid. Segment endpoints must share the same row or column. Intersections merge when paths share a tile. Each new road tile costs 150.00 currency units; the initial prototype budget is 50,000.00. Currency is stored as integer minor units. These balance values are provisional and will be tuned during the economy phase.

Zoning requires an adjacent road tile (four-way/cardinal adjacency). A zone cannot occupy a road tile. R/C/I overlays use distinct translucent tints. Hover previews show green for a valid placement and red when road alignment, road access, tile occupancy, or available funds would reject the command. Build commands return structured accepted/rejected outcomes; a future UI will display detailed rejection reasons. Road removal removes the selected segment and preserves a shared intersection when other edges still use it.

The default world is 64 x 64 tiles, with a 16 x 16 tile chunk grid. Terrain elevations are generated from AppConfig.world_seed and AppConfig.terrain_amplitude_meters. The visual prototype still creates one sprite per tile; chunk grouping limits dirty visual refreshes but does not yet cull off-screen chunks.

## Run the headless bootstrap

    cargo run -p bekartos-server

The command initializes the headless simulation plugin, reports the sample map dimensions, and exits. Networking and a long-running server loop are intentionally deferred.

## Build and test

    cargo metadata --locked --format-version 1 --no-deps
    cargo fmt --all -- --check
    cargo check --locked --workspace --all-targets --all-features
    cargo test --locked --workspace --all-targets --all-features
    cargo clippy --locked --workspace --all-targets --all-features -- -D warnings
    cargo build --locked -p bekartos-client --target wasm32-unknown-unknown --release

Install the exact audit tool version used by CI, then audit the tracked lockfile:

    cargo install cargo-audit --version 0.23.0 --locked
    cargo audit --file Cargo.lock

To verify the declared MSRV independently from the normal pinned toolchain:

    rustup toolchain install 1.97.1 --profile minimal
    cargo +1.97.1 check --locked --workspace --all-targets --all-features

Cargo.lock is committed and is the dependency-resolution source for CI and reproducible workspace builds. Do not regenerate it implicitly in CI. Update it intentionally when dependency manifests or pinned package versions change, then inspect the lockfile diff and run the complete checks.

## Project decisions and roadmap

Read these documents before starting a feature:
- docs/PRODUCT_SCOPE.md — product pillars, MVP priorities, and Cities: Skylines comparison.
- docs/ARCHITECTURE.md — crate boundaries, ECS conventions, simulation authority, and data flow.
- docs/ROADMAP.md — phase-by-phase checklist and acceptance criteria.
- docs/CONTRIBUTING.md — branch, test, and pull-request workflow.
- docs/REPOSITORY_SETUP.md — GitHub repository security and branch protection checklist.
- docs/decisions/ — accepted and provisional architecture decision records.

The simulation core is designed to be reusable by both the embedded single-player host and a future authoritative multiplayer server. Do not duplicate gameplay rules in the client.

## License

The repository license has not yet been selected and no LICENSE file is present. Until the owner chooses and adds a license, do not assume this repository grants permission to reuse or redistribute its code. Do not add third-party assets or content until their provenance and license compatibility are recorded.
