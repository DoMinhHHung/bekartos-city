# P04-T04 to P04-T08: Building Runtime, Demolition, Sparse World, Streaming, and Camera3D

- Status: Implemented on the active PR branch; current-HEAD CI evidence is tracked in `docs/STATUS_P04_FULL_SCOPE.md`.
- Branch: feat/p04-building-foundation
- PR: #3 (open, unmerged)
- Baseline: use the live PR branch HEAD. Historical candidate SHA values in earlier copies of this milestone are obsolete; this document describes the implementation currently present on the branch.

## T04 — Building runtime and rendering

- [x] Add explicit CreateBuildingRequested { lot }; client cannot submit state or removal policy.
- [x] Resolve current zone/density and derive the initial complete building state in simulation (Low capacity 8, High capacity 24).
- [x] Validate lot, road frontage, zone-kind match, building state, and occupancy before allocating BuildingId.
- [x] Keep monotonic IDs and one record per lot; maintain the ID-to-lot index.
- [ ] Define a trusted internal state-transition API after allowed transitions are specified. There is no `UpdateBuildingRequested` or public update command; `BuildingChangeKind::Updated` is a reserved event variant.
- [x] Reject changing a building's kind in place so the record cannot diverge from the lot's original zone kind.
- [x] Add ID-keyed client read model, registry bootstrap, root deduplication, and multi-part visual components.
- [x] Despawn nonresident building roots and recreate them from the read model when their chunk becomes resident.
- [ ] Capture native runtime screenshots and interactive verification.

## T05 — Remove Mode and demolition

- [x] Separate SelectedTool from Remove Mode; R toggles only the mode and does not overwrite the last selected build tool.
- [x] Use edge-triggered key transitions; selecting a build tool exits Remove Mode.
- [x] Apply grayscale to terrain, roads, zones, and building materials without changing domain state.
- [x] Use a separate translucent red target overlay for road/zone tiles and full-height building hover shells.
- [x] Preserve the rule that Clear/Remove zone/road never deletes a standing building.
- [x] Store explicit RemovalPolicy on each BuildingRecord; safe default is RequireConfirmation.
- [x] Remove policy from client create requests; only trusted simulation-side definition/catalog code can assign Immediate.
- [x] Simulation revalidates stable BuildingId and approval before demolition; unconfirmed confirmation-required buildings are rejected.
- [x] Migrate Yes/No controls to Bevy 0.20 ui_widgets::Button and Activate observers.
- [ ] Capture native click/hover/Yes/No/R-toggle verification.

## T06 — Sparse world

- [x] Replace canonical flat tile vector with sparse BTreeMap<ChunkCoord, ChunkData>.
- [x] Use integer authoritative coordinates with Euclidean division/remainder for negative chunks.
- [x] Generate terrain deterministically from world seed and tile coordinate.
- [x] Track player-modified tile indices separately from generated terrain.
- [x] Preserve modified chunk data across render unload/reload in the current session; regression test covers a modified tile in a negative-coordinate chunk.
- [x] Keep RoadGraph and frontage independent from visual residency; regression test adds/removes a road across a chunk boundary without duplicate nodes or lost edges.
- [ ] Disk persistence and compact edit journal are out of scope.

## T07 — Chunk streaming

- [x] Calculate the ground footprint by intersecting the 12 edges of the 8-vertex near/far camera frustum with the ground plane; convert the footprint to chunks and clip against finite map bounds.
- [x] Prioritize nearest chunks, add a padding ring, and throttle loads per frame.
- [x] Enforce resident budget, allowing explicit operation pins to exceed it when necessary.
- [x] Keep separate external, modal, and road-drag pins; one operation cannot remove another operation's pin.
- [x] Unload render chunks whenever they leave the selected-visible set and are not operation-pinned, independent of the current resident count. Drop/regenerate unmodified authoritative chunk data; retain modified tile data in session memory while its render entities are unloaded.
- [x] Use one render dirty source: `TileChanged`/`RoadGraphChanged` messages populate `ChunkRenderCache.dirty`; rebuild only dirty resident chunks.
- [x] Despawn building visuals in nonresident chunks and recreate them by BuildingId when reloaded.
- [x] Expose ChunkStreamingMetrics: resident/budget/stored/modified counts, queue, loads/unloads, dirty rebuilds, render mesh count, and estimated tile payload bytes.
- [ ] Native frame-time, GPU, and long-session memory benchmarks remain pending.
- [ ] Floating-origin rebasing remains future work.

## T08 — Camera3D and picking

- [x] Migrate to orthographic Camera3d.
- [x] Implement framerate-independent pan, Q/E yaw, Z/C pitch, and bounded cursor-anchored zoom.
- [x] Use one 3D ray-to-ground picking contract for placement, hover, and command targets.
- [x] Resolve building targets by BuildingId, not ECS Entity or screen position.
- [x] Reset yaw/pitch only on CAPS LOCK double press within 450 ms; preserve focus and zoom.
- [ ] Interactive desktop/mobile picking and orientation-reset verification remain pending.

## Cross-phase verification

- [x] Add unit/integration tests for domain allocator/index invariants, create/reject atomicity, occupied-lot guards, Immediate/RequireConfirmation policy, explicit demolition, negative chunk coordinates, deterministic terrain, road graph boundaries, budget selection, input suppression, camera/frustum visibility, and snapshot synchronization.
- [ ] Run locked metadata, rustfmt, workspace check/test, Clippy, client/server builds, WASM build, and dependency audit on the latest source commit. CI evidence and its exact validated SHA are recorded in `docs/STATUS_P04_FULL_SCOPE.md`.
- [ ] Perform native runtime verification on desktop and a mobile/touch target.

## Known limitations

- There is no disk persistence for world modifications or building records.
- Modified chunks are retained in memory for the session; edited-world memory can grow with exploration.
- ChunkStreamingMetrics.estimated_tile_payload_bytes counts tile-vector payload capacity, not total process memory, ECS metadata, allocator overhead, or GPU allocations.
- TileCoord is signed 32-bit and render transforms use absolute f32 coordinates without floating-origin rebasing; the sparse world is large but not mathematically unbounded, and visual precision at extreme coordinates is not guaranteed.
- Visual meshes are simple cached placeholder geometry. Resident chunks still contain per-tile mesh entities with shared assets/materials; merged mesh batching and demolition animation are not implemented.
- Automatic building growth, occupancy progression, RCI demand, multiplayer replication, and save/load remain out of scope.
- Code-level and CI verification are not substitutes for native interactive screenshots or performance measurements.
