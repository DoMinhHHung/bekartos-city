# Bekartos-City Roadmap

Date: 2026-12-14

Effort: XS = hours; S = 1-2 focused days; M = 3-5 days; L = 1-2 focused weeks for one experienced contributor. Estimates exclude major art/UX work and are planning ranges, not commitments.

Status: [x] foundation scaffolded; [x] seeded world-data slice; [x] road-graph/zoning prototype complete; [ ] later simulation and city systems in progress.

## Baseline / Phase 0 — Repository audit and decisions (S)

- [x] Inspect initial repository commit and file set.
- [x] Create branch feat/init-repo.
- [x] Record crate boundaries, product scope, and provisional platform choices.
- [x] Build from a clean checkout; generate and commit Cargo.lock.
- [x] Verify Rust/Bevy compatibility, native dependencies, and WASM build on CI for the foundation commit.
- [x] Run dependency audit against the committed lockfile.

Deliverable: verified build baseline, tracked lockfile, and accepted technical decisions.

Acceptance: clean checkout builds all packages with --locked; Cargo.lock is tracked; CI is green or exceptions are documented. Risk: Bevy API/feature changes. Mitigation: pin versions and validate early.

## Phase 1 — Workspace, CI, and app shell (M)

- [x] Create game-shared, simulation, client, and server packages.
- [x] Add domain components, AppConfig, MapResource, TimeResource, and build/change messages.
- [x] Add SimulationPlugin, MapPlugin, CameraPlugin, and InputPlugin.
- [x] Add desktop client and headless server bootstrap.
- [x] Add formatting, Clippy, native checks, tests, WASM compile, and audit workflows.
- [x] Confirm foundation CI jobs pass with the committed Cargo.lock.
- [ ] Add a screenshot/capture of the running map to the PR.

Deliverable: desktop client opens a configurable prototype map and accepts placement input; headless app initializes simulation.

Acceptance: cargo fmt, locked cargo check, locked cargo test, locked Clippy, and locked WASM build pass; client map/camera/input work on a native machine; server runs without a renderer. Risk: framework APIs. Mitigation: isolate rendering code.

## Phase 2 — World data, terrain, camera, and chunks (M)

- [x] Define coordinate, tile, world, and chunk conversion invariants.
- [x] Add configurable dimensions, tile size, seed, and procedural terrain generation.
- [ ] Add a versioned external map-loading format.
- [x] Add 16x16 tile chunk coordinates and Euclidean negative-coordinate conversion.
- [x] Refactor canonical world state to sparse `BTreeMap<ChunkCoord, ChunkData>` with deterministic on-demand terrain and per-tile modification tracking.
- [x] Add visible-chunk streaming with queue/resident budgets, operation pins, unload/reload preservation, and dirty-chunk rebuilds.
- [x] Add `ChunkStreamingMetrics` counters for residency, modified chunks, queue depth, load/unload, rebuilds, and mesh-entity count.
- [x] Add elevation coloring, map camera bounds, drag pan, and zoom-to-cursor.
- [x] Remove map camera bounds to support free navigation beyond initial map.
- [x] Add Q/E camera rotation around Z-axis.
- [x] Add Z/C camera pitch with clamped orthographic Camera3d rig.
- [ ] Add slope visualization and pinch zoom for touch devices.
- [x] Add boundary and terrain-seed regression tests.

Deliverable: configurable world data independent from visual entities; camera controls for free navigation.

Acceptance: coordinate round-trips; invalid coordinates are rejected; chunk boundaries never lose/duplicate tiles; visible residency stays within the configured budget except for explicitly pinned operations; only dirty chunks rebuild; camera rotates and moves freely. Runtime profiling and extreme-distance floating-origin precision remain open. Dependency: Phase 1. Risk: entity/render cost. Mitigation: profile tile sprites vs batched meshes.

**P04 update:** Sparse `MapResource` and bounded render residency are implemented. Modified chunks are retained in session memory to preserve edits; disk persistence, mesh batching profiling, floating-origin rebasing, and measured runtime profiling remain future work.

## Phase 3 — Road graph and zoning (L)

- [x] Define stable road node/edge IDs, basic Local/Collector road types, and graph invariants.
- [x] Implement straight road placement validation, insert, remove, and intersection merge.
- [x] Reject duplicate, invalid, overlapping, conflicting-type, and out-of-bounds segments atomically.
- [x] Add construction costs and structured accepted/rejected/no-op outcomes.
- [x] Add R/C/I zones with zone-specific road-profile access rules and side-based cardinal frontage (road end caps do not grant frontage).
- [x] Add manual density tiers (Low/High) for each zone type.
- [x] Add Remove tool (R key) for explicit zone/road deletion.
- [x] Add road surface/center-marking and R/C/I zoning overlays with valid/invalid placement previews.
- [x] Add distinct colors for low/high density zones (lighter = low, darker = high).
- [x] Add exhaustive deterministic graph property tests across horizontal and vertical grid segments, edge direction, apply/remove invariants, and isolated-node pruning.
- [x] Add test for independent density changes.

Deliverable: connected basic roads, valid zoned tiles with player-selected density, and explicit remove tool. The graph uses tile-center nodes and orthogonal edges; curved geometry and developable lots remain out of scope. Density does not auto-upgrade.

Acceptance: graph connectivity and invariants hold; repeated commands do not duplicate edges; rejected commands do not mutate state or money; no zone can be placed without valid road access; density is stored and can be changed independently; remove tool deletes zones/roads correctly. Dependency: Phase 2. Risk: geometry complexity. Mitigation: grid-aligned straight roads first; curves/elevation later.

## Phase 3 follow-up — Road Network v2 (XL)

The current road graph is intentionally a basic orthogonal Local/Collector prototype. Do not treat it as the complete CS1/CS2-style road system.

- [x] Add a data-driven Small/Medium/Large/Highway profile catalog with surface, lane count, one-way/asymmetric direction, access rules, zoning policy, composable road features, and stable IDs. P03-T02A integrates profiles into authoritative road edges, direction-aware cross-sections, cached catalog validation, bounded fixed-tick placement, and an ignored 10,000-lot/2,000-edge frontage microbenchmark; geometry/rendering remain later slices.
- [x] Represent pedestrian paths/streets, bus-only/service roads, bus lanes, tram tracks, bike lanes, parking, sidewalks, medians, verges, and sound barriers in validated profile metadata and built-in presets; client selection and presentation remain later work.
- [x] Add the fixed-point RoadPoint and bounded line/quadratic/cubic Bézier kernel (P03-T02B-1, ADR-0010).
- [x] Add stable logical RoadSegmentId, source intervals, reciprocal edge ownership, partial-overlap and delete-order semantics (P03-T02B-2, ADR-0011).
- [x] Add the 29-profile at-grade compatibility matrix, conservative candidate generation, exact quantized-polyline intersections, source-parameter split plans, and multiway junction clustering. Near-ambiguous contacts and non-quantized intersections are rejected instead of guessed (P03-T02B-3).
- [x] Add integer profile-width occupancy and side-based frontage with a legacy cardinal-frontage compatibility boundary (P03-T02B-4, ADR-0012).
- [x] Integrate curve placement/removal with the fixed-tick queue, staged graph/map/geometry state, map/graph/allocator read-set guards, and post-commit budget debit (P03-T02B-5, ADR-0013).
- [x] Add shared ownership, topology, footprint, stale-plan, rollback, command lifecycle, and complexity-bound regressions (P03-T02B-6).
- [x] Complete P03-T02C — profile-aware road meshes, curved-road rendering, chunk clipping/batching/cache lifecycle, and shared road preview (C1–C3 merged to `main` via PR #11 at `2e7ed622dceaa33093f985b1aa982acc2e1d4716`). Specification: `docs/milestones/P03-T02C-road-mesh-and-preview.md`; Grok handoff: `docs/milestones/P03-T02C-grok-implementation-prompt.md`.
- [ ] Complete P03-T02D — client road tools/UI. D1 is on PR #12; D1.1 hardening is tracked in `docs/milestones/P03-T02D1.1-hardening.md` and remains a merge gate for native startup/touch evidence, incremental planning, and CI smoke. Next: `docs/milestones/P03-T02D1.2-incremental-planning-and-startup-gate.md` is the D2 entry gate. D2 Curved/Freeform is specified in `docs/milestones/P03-T02D2-curved-freeform-tools.md`; D3 Grid/Parallel and D4 Replace/Upgrade remain open.
- [ ] Add elevated/bridge/tunnel/cut-fill sections, highway ramps, roundabouts, cul-de-sacs, and intersection controls (P03-T02E).

Deliverable: a profile-driven road catalog and deterministic authoritative geometry/topology/footprint foundation. Usable visual curved-road building tools are delivered by P03-T02C/D/E, not by P03-T02B. Traffic AI, route finding, parking choice, and transit simulation remain separate systems.

Acceptance: profile metadata drives geometry/topology/access; fixed-tick curve placement/removal and zoning checks are bounded and atomic; legacy straight roads retain their regression behavior. Curved mesh/rendering, input tools, structures, and native runtime evidence remain P03-T02C/D/E gates. Detailed implementation slices and acceptance tests are in `docs/milestones/P03-T02-road-network-v2.md`; the delivered geometry-kernel slice is tracked in `docs/milestones/P03-T02B-road-geometry-kernel.md`.

## Phase 4 — Simulation tick, growth, and demand (L)

- [x] Formalize ordered simulation system sets and tick input ordering.
- [x] Add stable LotId and BuildingId and authoritative BuildingRegistry with monotonic allocation and lot/ID indexes.
- [x] Add typed create/demolish commands, explicit removal policy/approval, BuildingChanged Created/Removed, and client ID-keyed building visuals.
- [ ] Define and implement a trusted internal building-state transition API. `UpdateBuildingRequested` is not implemented; `BuildingChangeKind::Updated` remains a reserved event variant.
- [x] Add the building domain model: capacity (Low = 8, High = 24), aggregate residents/jobs, integer construction progress, and invariants (automatic growth/construction progression remain out of scope).
- [ ] Add aggregate R/C/I demand and growth rules.
- [ ] Add seeded RNG with explicit seed ownership.
- [ ] Add local pause/speed controls and replay tests.

Deliverable: roads and zoning produce visible growth over simulation time.

Acceptance: growth requires a valid lot and access; occupancy never exceeds capacity; identical seed and ordered commands reproduce state in the documented environment; render FPS does not change simulation ticks. Dependency: Phase 3. Risk: balancing/desync. Mitigation: aggregate simulation, fixed tick, reproducible scenarios.

## Phase 5 — Budget, economy, and essential services (M-L)

- [ ] Use integer minor units for money and define overflow behavior.
- [ ] Add build costs, taxes, recurring income, service upkeep, and a ledger.
- [ ] Add one essential service with capacity/coverage and operating cost.
- [ ] Make service shortage affect growth or city condition.
- [ ] Add budget, population, jobs, and service overlays.
- [ ] Add property tests for accounting invariants.

Deliverable: players make understandable infrastructure/budget trade-offs.

Acceptance: accepted commands reconcile with ledger; rejected commands leave ledger unchanged; displayed balance reconciles; service shortage has measurable feedback. Dependency: Phase 4. Risk: runaway economy. Mitigation: transparent bounded formulas and scenario tests.

## Phase 6 — Traffic and diagnostic overlays (L)

- [ ] Derive routing graph from road topology.
- [ ] Add cached shortest paths; invalidate caches only on graph edits.
- [ ] Add edge/segment aggregate traffic flow and congestion.
- [ ] Add a small number of representative vehicles only when useful.
- [ ] Add route, road usage, and congestion overlays.
- [ ] Benchmark route queries and traffic updates; document LOD.

Deliverable: player can understand basic congestion without per-citizen pathfinding each frame.

Acceptance: routes use valid edges; graph edits invalidate relevant cache; no full-city reroute every render frame; benchmark workload is documented. Dependencies: Phases 3-4. Risk: routing cost. Mitigation: cache, aggregate, profile.

## Phase 7 — Save/load, versioning, and recovery (M-L)

- [ ] Define versioned save DTOs separate from Bevy World/render entities.
- [ ] Serialize map, roads, zones, buildings, economy, seed, and simulation clock.
- [ ] Add schema version and explicit migration entry point.
- [ ] Write to temporary file then atomically replace; preserve backup.
- [ ] Add corruption/unsupported-version errors and golden fixtures.
- [ ] Add autosave only after manual save/load is robust.

Deliverable: reliable city persistence and safe error handling.

Acceptance: save/load preserves authoritative state; failed save does not destroy previous save; unsupported future schema fails safely; every migration has a fixture. Dependencies: Phases 2-5. Risk: schema churn. Mitigation: explicit DTO/versioning.

## Phase 8 — Multiplayer vertical slice (L-XL)

- [ ] Spike browser/native transports; select based on device/browser tests.
- [ ] Define versioned protocol, command ID, sequence number, and state version.
- [ ] Add server lifecycle, session, lobby/join, and player identity boundary.
- [ ] Make server own validation and authoritative simulation.
- [ ] Add initial snapshot, authoritative deltas, and command ack/reject.
- [ ] Add late join, reconnect, disconnect handling, and server pause/speed policy.
- [ ] Add payload/rate limits, logging, two-client tests, and network impairment tests.

Deliverable: two clients share one server-authoritative city.

Acceptance: client command changes state only after server acceptance; clients converge on server state version; late join and reconnect restore consistent state; malformed/oversized/impossible commands are rejected. Dependencies: stable simulation API and Phase 7 save model. Risk: sync complexity. Mitigation: snapshot + sequence first; delta optimization later.

## Phase 9 — WASM/mobile validation and optimization (L)

- [ ] Add reproducible browser host and asset pipeline.
- [ ] Validate WebGL2, asset loading, browser storage, and page lifecycle.
- [ ] Test Chrome/Firefox desktop and Android, Safari iOS on physical devices.
- [ ] Add touch pan/pinch, tap placement, and mobile UI scaling.
- [ ] Measure CPU, GPU, memory, loading, and frame time on named devices.
- [ ] Publish an explicit browser/device support matrix.
- [ ] Evaluate WASM threads only if required and compatible with target browser isolation.

Deliverable: measured WASM release candidate and supported device matrix.

Acceptance: full core loop works on each declared target; memory/frame budgets are measured and met; unsupported browsers fail clearly. Dependency: early feasibility spike in Phase 1; full validation after core loop. Risk: browser/GPU/memory variance. Mitigation: test physical devices early.

## Phase 10 — Vertical slice, polish, playtest, MVP gate (L)

- [ ] Add onboarding for the first city.
- [ ] Complete feedback for invalid builds, budget, growth, and service shortages.
- [ ] Run structured playtests and record usability issues.
- [ ] Tune growth, tax, construction, and service numbers.
- [ ] Fix blocker/critical defects; run full regressions and save migration tests.
- [ ] Run measured performance gates on reference desktop/mobile hardware.
- [ ] Prepare release notes, known limitations, and rollback plan.
- [ ] Decide whether multiplayer ships separately as a preview.

Deliverable: stable MVP release candidate.

Acceptance: new player completes planning -> growth -> budget/service loop without help; no blockers/critical defects; save/load and migration tests pass; all target platform/security/performance gates pass. Risk: scope creep. Mitigation: freeze features during stabilization.

## Deferred beyond MVP

- [ ] Individual household and workplace identities, deferred until first-class cohorts or agents are genuinely required. The MVP keeps residents and jobs as aggregate values on buildings.
- [ ] Multi-tile parcels (lot merging/splitting) and the lifecycle of standing buildings when frontage or zoning is removed.
- [ ] Mixed-use, density tiers, complex district policies.
- [ ] Full daily schedules and individual citizen needs.
- [ ] Multi-stage supply chains and external markets.
- [ ] Public transit, freight, and detailed lane-level traffic.
- [ ] Seasons and gameplay-affecting disasters.
- [ ] Public mod API, marketplace, DLC, persistent shared worlds.
- [ ] Peer-to-peer networking and rollback netcode.
