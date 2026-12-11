# P04 Full-Scope Implementation Status

- Repository: `DoMinhHHung/bekartos-city`
- Branch: `feat/p04-building-foundation`
- PR: #3, open and unmerged
- Validated code HEAD: `d643aa3ae2c4989c27fb5b5c50ac9d1d8be8632a`
- Documentation follow-up HEAD: `55c5b6d0d013077f9cfa495885c06bd8ec896a66`
- Original P04 remediation candidate `66c04ea544f82d3a8f928c8d837a74de744c2c12` is an ancestor of the current branch.
- GitHub Actions [run #118](https://github.com/DoMinhHHung/bekartos-city/actions/runs/48753048881) validated the code HEAD; [run #120](https://github.com/DoMinhHHung/bekartos-city/actions/runs/48753959163) validated the documentation follow-up. Both completed successfully before this review remediation.

## Implemented

### Building runtime
- `BuildingRegistry` is the authoritative simulation-owned store, keyed by `LotId`; `BuildingId` allocation is monotonic, checked, and never reuses issued IDs.
- Typed create/demolish requests execute in the fixed-tick FIFO command queue. No client-facing update request is exposed; state mutation is reserved for trusted simulation-internal systems.
- Creation validates lot, zone, density, frontage, state, and occupancy before allocating an ID. Foundation defaults intentionally create buildings at zero cost in `Complete` state; construction cost/budget integration and staged construction are future work.
- Rejected creation leaves the registry and allocator unchanged.
- Explicit `RemovalPolicy` is stored per record. Simulation assigns the safe default `RequireConfirmation`; client requests cannot choose policy.
- Demolition rechecks existence and approval in simulation.
- Simulation publishes a shared `BuildingSnapshot`; the client bootstraps/reconciles its ID-keyed read model from that snapshot and consumes change messages. Client source no longer references `BuildingRegistry`.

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
- Visible chunks use viewport rays, nearest-first selection, padding, per-frame load budget, resident budget, and operation pins.
- `ChunkStreamingMetrics` exposes residency, stored/modified chunks, queue depth, loads/unloads, dirty rebuilds, mesh entity count, and estimated tile payload bytes.
- Dirty chunk invalidation has one source: `TileChanged` / `RoadGraphChanged` messages.

### Camera and picking
- Orthographic `Camera3d`, camera-relative pan, Q/E yaw, Z/C pitch, and cursor-ground-plane zoom.
- Placement, hover, and command paths use 3D ray-to-ground picking.
- CAPS LOCK double-press resets yaw/pitch only; position, zoom, selected tool, and Remove Mode are retained.

## CI validation on exact HEAD

<badge>PASS — GitHub Actions run #118</badge>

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

## Known limitations / not yet proven

1. No native interactive runtime session or visual capture has been produced. Mouse/touch behavior and actual frame-time/GPU/memory measurements still need manual device validation.
2. Building visuals are prototype geometry. The hover treatment is a translucent red shell, not a per-part material mutation.
3. Modified chunks remain authoritative in session memory; there is no disk persistence or compact edit journal.
4. Render transforms use absolute `f32` coordinates; floating-origin rebasing is not implemented.
5. Chunk meshes are grouped under chunk roots and assets are reused, but geometry is not merged into batched meshes.
6. The road model is still the basic orthogonal tile graph with `Local` and `Collector` types. Curved/freeform geometry, the expanded CS1/CS2 road catalog, lane-level features, elevation structures, and roundabouts are not implemented. They are specified as the separate Road Network v2 milestone.
7. Multiplayer transport/replication, save/load, automatic growth, occupancy progression, and the full construction lifecycle remain out of scope.

PR #3 is not merged. Native runtime validation and Claude review remain separate gates.
