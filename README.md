# Bekartos-City

Bekartos-City is a Rust + Bevy city-building prototype for desktop platforms and a browser-based WebAssembly client. Its planning loop takes inspiration from Cities: Skylines, while simulation, rendering, persistence, and multiplayer systems are developed incrementally.

Repository: https://github.com/DoMinhHHung/bekartos-city

## Current project status

The repository contains a working development foundation for a sparse 3D world, roads, zoning, building placement, and explicit demolition. It is still an early prototype, not a complete playable city-builder.

Implemented:
- Cargo workspace split into shared domain types, simulation, client, and server bootstrap.
- Bevy 0.20.1 client with orthographic 3D camera and chunk-grouped 3D presentation.
- Sparse signed-coordinate world storage with deterministic seeded terrain. `AppConfig::default().infinite_world` is `true`; the default world is not limited to 64 x 64 tiles.
- Optional finite map bounds for scenarios and tests. A 64 x 64 map is a finite configuration, not the default world size.
- 16 x 16 tile chunks by default, clipped finite-map chunk bounds, Euclidean negative-coordinate conversion, and per-tile modification tracking.
- Visible-chunk selection from the camera frustum's intersection with the ground plane, nearest-first loading, a per-frame load budget, operation pins, render unload/reload, and dirty-chunk rebuilds.
- Canonical orthogonal road graph with stable coordinate-based node IDs, profile IDs stored per edge, profile-aware construction costs/frontage, legacy Local/Collector compatibility, straight placement/removal, intersection merging, and graph validation.
- Immutable validated road-profile catalog with 29 built-ins, including asymmetric roads, pedestrian/transit profiles, parking, bicycle lanes, and verge variants.
- Integer-minor-unit road construction budget and structured accepted/rejected/no-op build outcomes.
- Residential, commercial, and industrial zoning with manual Low/High density and zone-specific road-profile frontage rules; road segment end caps do not grant frontage.
- Stable `LotId`/`BuildingId`, a simulation-owned building registry, client read model, and building visuals.
- Explicit building creation and demolition. Repainting or clearing a lot that contains a building is rejected; demolish the building explicitly before changing its zoning.
- Remove Mode, building demolition confirmation UI, and client-only hover/placement previews.
- Orthographic camera pan, Q/E yaw, Z/C pitch, cursor-anchored wheel zoom, ground-plane picking, and CAPS LOCK double-press orientation reset.
- Regression tests for coordinates, roads, the pinned 29-by-3 profile frontage matrix and end-cap behavior, catalog ID/name stability, directional graph semantics, stale-plan atomicity, bounded FIFO command/work processing and queue capacity, building invariants, occupied-lot protection, camera/frustum visibility, chunk selection, input suppression, and snapshot synchronization.
- GitHub Actions checks for formatting, Clippy, native platform compilation, declared MSRV, workspace tests, WASM compilation, and dependency auditing.

Not implemented yet:
- Automatic building growth, RCI demand, occupancy progression, staged construction, or building/economy costs.
- Save/load, save migrations, and durable persistence of modified chunks/building records.
- Curved/freeform geometry, lane meshes/markings, profile selection UI (client still submits legacy Local requests), road upgrades, class-compatible advanced intersections, and the complete CS1/CS2 road-building toolset.
- Native runtime screenshots, measured CPU/GPU/memory/frame-time benchmarks, and a verified desktop/mobile support matrix.
- Touch pan/pinch and a verified mobile interaction flow. Two-tap road placement is available, but it does not replace physical-device validation.
- Network transport, lobby/session management, replication, authentication, or online multiplayer.

The server executable is currently a headless bootstrap that initializes the same simulation plugin and exits after one update. It is not an online game server.

## Workspace layout

    apps/
      client/                 Bevy rendering, camera, and player input
      server/                 Headless simulation bootstrap
    crates/
      game-shared/            Shared domain data, coordinates, terrain, road graph, and messages
      simulation/             Reusable simulation plugin and command handling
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

### Controls

| Input | Action |
|---|---|
| WASD or arrow keys | Move the camera relative to its orientation |
| Middle-mouse drag | Pan the camera |
| Mouse wheel | Zoom toward the cursor's ground-plane position |
| Q / E | Rotate camera yaw |
| Z / C | Adjust camera pitch within its limits |
| CAPS LOCK twice within 450 ms | Reset yaw and pitch without changing focus or zoom |
| 1 | Select straight road tool |
| 2 / 3 | Residential zoning: Low / High |
| 4 / 5 | Commercial zoning: Low / High |
| 6 / 7 | Industrial zoning: Low / High |
| 8 | Select Place Building |
| 0 | Select Clear |
| R | Toggle Remove Mode without changing the selected construction tool |
| Left mouse click / touch tap | Apply the selected non-road tool, or interact with the active Remove Mode target |

Road placement uses a mouse drag between tile centers or two touch taps to define the endpoints. Road segments must be horizontal or vertical. Intersections merge when paths share a tile.

Clear removes a road or clears an unoccupied zone; it does **not** demolish a building. A lot containing a building cannot be rezoned or cleared until the building is explicitly demolished through Remove Mode. Building demolition follows its configured policy; the current creation default requires confirmation through the Yes/No UI. Remove Mode target selection prioritizes a building over a road or zone at the same tile.

Each new road tile currently costs 150.00 currency units; the initial prototype budget is 50,000.00. Currency is stored as integer minor units. These balance values are provisional and will be tuned during the economy phase.

Zoning requires a side-adjacent road edge aligned with the lot-facing side; a segment endpoint alone does not grant frontage. Zone eligibility is explicit per road profile: dirt/gravel and Small+ local roads allow Residential/Commercial/Industrial, alleys and pedestrian paths allow Residential, pedestrian streets allow Residential/Commercial, and Highway, Bus-Service-Only, and Tram-Only profiles grant no zoning frontage. Industrial frontage requires delivery and service access. Low/High density is selected manually. Placement previews are client-only feedback; the simulation remains authoritative and may reject requests.

## World and chunk presentation

The default world is sparse and uses signed tile/chunk coordinates with `infinite_world = true`. The configured 64 x 64 tile dimensions apply only when `infinite_world = false`. The default chunk edge is 16 tiles.

The client renders 3D tile, road, zone, and building visuals under chunk roots. Visible chunks are selected from the camera frustum's ground-plane footprint, prioritized near the camera, and loaded within a per-frame budget. A chunk that is no longer selected and is not pinned may lose its render entities even if the resident count is below the budget. This visual unload is separate from authoritative data: modified chunk data remains in session memory so edits survive a later visual reload. Unmodified terrain can be regenerated deterministically. This is not disk persistence, and the current meshes are not merged into batched chunk geometry.

## Run the headless bootstrap

    cargo run -p bekartos-server

The command initializes the headless simulation plugin and exits. Networking and a long-running server loop are intentionally deferred.

## Build and test

    cargo metadata --locked --format-version 1 --no-deps
    cargo fmt --all -- --check
    cargo check --locked --workspace --all-targets --all-features
    cargo test --locked --workspace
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
