# Bekartos-City Roadmap

Date: 2026-12-08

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
- [x] Add 16x16 tile chunk coordinates, clipped chunk bounds, and dirty-chunk visual refresh.
- [ ] Add visible-chunk culling/streaming and profile tile sprites versus batched meshes.
- [x] Add elevation coloring, map camera bounds, drag pan, and zoom-to-cursor.
- [ ] Add slope visualization and pinch zoom for touch devices.
- [x] Add boundary and terrain-seed regression tests.

Deliverable: configurable world data independent from visual entities.

Acceptance: coordinate round-trips; invalid coordinates are rejected; chunk boundaries never lose/duplicate tiles; only dirty/visible chunks are rebuilt. Dependency: Phase 1. Risk: entity/render cost. Mitigation: profile tile sprites vs batched meshes.

## Phase 3 — Road graph and zoning (L)

- [x] Define stable road node/edge IDs, road types, and graph invariants.
- [x] Implement straight road placement validation, insert, remove, and intersection merge.
- [x] Reject duplicate, invalid, overlapping, conflicting-type, and out-of-bounds segments atomically.
- [x] Add construction costs and structured accepted/rejected/no-op outcomes.
- [x] Add R/C/I zones with cardinal road-frontage checks.
- [x] Add road surface/center-marking and R/C/I zoning overlays with valid/invalid placement previews.
- [x] Add exhaustive deterministic graph property tests across horizontal and vertical grid segments, edge direction, apply/remove invariants, and isolated-node pruning.

Deliverable: connected basic roads and valid zoned tiles. The graph uses tile-center nodes and orthogonal edges; curved geometry and developable lots remain out of scope.

Acceptance: graph connectivity and invariants hold; repeated commands do not duplicate edges; rejected commands do not mutate state or money; no zone can be placed without valid road access. Dependency: Phase 2. Risk: geometry complexity. Mitigation: grid-aligned straight roads first; curves/elevation later.

## Phase 4 — Simulation tick, growth, and demand (L)

- [x] Formalize ordered simulation system sets and tick input ordering.
- [ ] Add stable lot/building/household/workplace IDs.
- [ ] Add building capacity, occupancy, construction progress, residents, and jobs.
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

- [ ] Mixed-use, density tiers, complex district policies.
- [ ] Full daily schedules and individual citizen needs.
- [ ] Multi-stage supply chains and external markets.
- [ ] Public transit, freight, and detailed lane-level traffic.
- [ ] Seasons and gameplay-affecting disasters.
- [ ] Public mod API, marketplace, DLC, persistent shared worlds.
- [ ] Peer-to-peer networking and rollback netcode.
