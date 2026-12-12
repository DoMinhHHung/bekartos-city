# P04 Full-Scope Implementation Status

- Repository: `DoMinhHHung/bekartos-city`
- Branch: `feat/p04-building-foundation`
- PR: #3, open and unmerged
- Latest validated source HEAD: `243b211f7ce58feb288ecce552de10e3da1ca4b8`.
- GitHub Actions [run #217](https://github.com/DoMinhHHung/bekartos-city/actions/runs/48910071123) completed successfully on that exact source SHA; all 8 jobs passed.
- Earlier GitHub Actions [run #193](https://github.com/DoMinhHHung/bekartos-city/actions/runs/48825203592) validated only source commit `54c84f5863c0b3b8e8cdaa6f5e3dfb14dfc0e717`; it is historical evidence, not validation for the later remediation.
- The current HEAD after this status-document-only refresh changes no source code or lockfile. CI for the resulting documentation HEAD is still a separate check.
- Native interactive validation and final independent Claude review remain separate gates.
- PR #3 remains open and unmerged.

## Implemented

### Building runtime
- `BuildingRegistry` is the authoritative simulation-owned store, keyed by `LotId`; `BuildingId` allocation is monotonic, checked, and never reuses issued IDs.
- Typed create/demolish requests execute in the fixed-tick FIFO command queue. No client-facing update request is exposed; state mutation is reserved for trusted simulation-internal systems.
- Creation validates lot, zone, density, frontage, state, and occupancy before allocating an ID. Foundation defaults intentionally create buildings at zero cost in `Complete` state; construction cost/budget integration and staged construction are future work.
- Rejected creation leaves the registry and allocator unchanged.
- Explicit `RemovalPolicy` is stored per record. Simulation assigns the safe default `RequireConfirmation`; client requests cannot choose policy.
- Demolition rechecks existence and approval in simulation.
- Simulation applies `BuildingChanged` events incrementally to a `BuildingSnapshot` indexed by `BuildingId`; full replacement advances a separate generation. The client bootstraps/reconciles only when that generation changes, then updates only affected IDs from the message stream. Client source cannot access `BuildingRegistry`.

### Remove Mode and demolition UI
- `SelectedTool` is independent from Remove Mode. `R` toggles the mode without overwriting the selected construction tool.
- Key actions are edge-triggered through `just_pressed`; selecting a build tool exits Remove Mode and clears hover.
- Grayscale and red target presentation are client-only.
- Road/zone removal does not implicitly delete standing buildings.
- Building removal follows explicit Immediate or RequireConfirmation policy; Yes sends an approval-bearing command, No clears pending state only.
- Confirmation controls use Bevy 0.20 `ui_widgets::Button` and `Activate` observers.

### Sparse world and streaming
- `MapResource` stores sparse `BTreeMap<ChunkCoord, ChunkData>`.
- Coordinate conversion uses Euclidean division/remainder and supports signed coordinates.
- Terrain generation is deterministic by seed and integer coordinate.
- Player-modified tile indices are preserved across render unload/reload in session memory.
- Visible chunks use the ground-plane footprint of the near/far camera frustum, nearest-first loading, padding, per-frame load budget, resident-budget selection, and operation pins. Unselected, unpinned render chunks unload independently of resident count; modified authoritative data remains in session memory.
- `ChunkStreamingMetrics` exposes residency, stored/modified chunks, queue depth, loads/unloads, dirty rebuilds, mesh entity count, and estimated tile payload bytes.
- Dirty chunk invalidation has one source: `TileChanged` / `RoadGraphChanged` messages.

### Camera and picking
- Orthographic `Camera3d`, camera-relative pan, Q/E yaw, Z/C pitch, and cursor-ground-plane zoom.
- Placement, hover, and command paths use 3D ray-to-ground picking.
- CAPS LOCK double-press resets yaw/pitch only; position, zoom, selected tool, and Remove Mode are retained.

## CI validation on exact source HEAD

<badge color="success">PASS — GitHub Actions run #217</badge>

Validated source HEAD: `243b211f7ce58feb288ecce552de10e3da1ca4b8`

- [x] Locked metadata and lockfile validation
- [x] `cargo fmt --all -- --check`
- [x] `cargo clippy --locked --workspace --all-targets --all-features -- -D warnings`
- [x] Cargo check: Ubuntu
- [x] Cargo check: macOS
- [x] Cargo check: Windows
- [x] MSRV check: Rust 1.97.1
- [x] Workspace tests
- [x] WebAssembly build
- [x] Dependency security audit

The following telemetry-only issue was intentionally not changed: `render_mesh_entities` can lag by one frame because the metric is sampled before deferred visual commands are fully applied. It does not affect world state, chunk selection, or presentation behavior.

## Known limitations / not yet proven

1. No native interactive runtime session or visual capture has been produced. Mouse/touch behavior and actual frame-time/GPU/memory measurements still need manual device validation.
2. Building visuals are prototype geometry. The hover treatment is a translucent red shell, not a per-part material mutation.
3. Modified chunks remain authoritative in session memory; there is no disk persistence or compact edit journal.
4. Render transforms use absolute `f32` coordinates; floating-origin rebasing is not implemented.
5. Chunk meshes are grouped under chunk roots and assets are reused, but geometry is not merged into batched meshes.
6. The road model is still the basic orthogonal tile graph with `Local` and `Collector` types. Curved/freeform geometry, the expanded CS1/CS2 road catalog, lane-level features, elevation structures, and roundabouts are not implemented. They are specified as the separate Road Network v2 milestone.
7. Multiplayer transport/replication, save/load, automatic growth, occupancy progression, and the full construction lifecycle remain out of scope.

PR #3 is not merged. Native runtime validation and Claude review remain separate gates.
