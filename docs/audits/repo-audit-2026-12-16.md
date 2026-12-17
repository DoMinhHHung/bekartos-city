# Repository Audit — 2026-12-16

Audit baseline: `main` at `2e7ed622dceaa33093f985b1aa982acc2e1d4716`, the PR #11 merge commit. This audit reviews the workspace layout, CI workflow, client input/road rendering, shared road profiles/geometry/topology/network/graph, simulation command path, and roadmap. D1 implementation changes are on the feature branch; main itself is not altered by this audit.

## Overall assessment

Bekartos-City has a strong deterministic simulation and road-network foundation. Main is a technically mature city-builder prototype foundation, but not yet an MVP or a complete playable city simulation. The biggest gaps are the user-facing road-building workflow and the broader gameplay loop, not the underlying road profile/topology model.

## Verified strengths on main

- Workspace separation exists for `game-shared`, `simulation`, `client`, and `server`.
- The authoritative simulation processes a bounded FIFO command queue: up to 64 commands and 4,096 work units per fixed tick, with a 4,096-command pending cap.
- The built-in road profile catalog has 29 validated entries, including one-way/asymmetric lane metadata, surfaces, access rules, frontage policy, facilities, cross-section width, and construction cost.
- Road geometry is quantized fixed-point data. The geometry network uses stable segment IDs, staged topology/footprint plans, read-set/revision guards, a 64-segment cap, and a 4,096-work-unit curved-road command cap.
- Legacy straight/profile request contracts remain available alongside the newer curve command path.
- PR #11 merged profile-aware CPU road meshes, chunk clipping/batching/cache lifecycle, and a persistent shared Local preview. Its recorded Actions run #49696762345 completed all eight jobs successfully on the PR head.
- CI checks formatting/Clippy, workspace tests, Ubuntu/Windows/macOS builds, Rust 1.97.1 MSRV, WASM release build, and dependency audit. Feature branches are validated by PR workflow; push CI is restricted to main.

## Main-branch gaps and risks

1. **Road usability:** before D1, the client still provided only the legacy Local-road drag path, despite the richer geometry and catalog. D1 adds the first profile-driven Straight slice on this feature branch. Curved/Freeform, Grid/Parallel, and Replace/Upgrade are later D slices.
2. **City simulation:** building registry and aggregate building-state foundations exist, but demand, automatic growth/construction, resident/job progression, and deterministic city evolution remain roadmap work.
3. **Economy and services:** recurring income/tax, ledger, service capacity/coverage/upkeep, and city-condition effects remain unimplemented.
4. **Traffic:** routing graph, pathfinding, congestion, representative vehicle simulation, parking, and transport operation remain separate future systems.
5. **Persistence and multiplayer:** versioned save/load DTOs, migration/recovery, and a server-authoritative multiplayer protocol remain open.
6. **Platform evidence:** CI proves compilation, not native visual quality, physical touch usability, frame-time/memory budgets, or a supported device matrix. PR #11 explicitly retained native visual validation and measured profiling as follow-up evidence.
7. **Documentation drift:** main's ROADMAP marked P03-T02C incomplete after PR #11 had merged. This branch corrects the status and records the merge SHA; main is not modified.

## D1-specific engineering assessment

The correct single command path is `RoadCurveSegmentRequested`. Simulation reserves an ID on staged graph state, runs the shared geometry/topology/footprint/work-budget preflight, checks available funds, and commits only on acceptance. The client preview reproduces that preflight on graph/network copies without committing or changing live resources.

Snapping candidates are sourced from legacy graph segment endpoints/edge nodes and geometry-network endpoints/exposed junctions. Snap targets are fixed-point coordinates; finite-map filtering and deterministic distance/coordinate ordering are used. A single pointer source owns a placement session to prevent mouse/touch duplicate confirmation. The profile picker uses Bevy `Activate` only after a completed button click/keyboard activation, not on pointer-down, so touch drag-scroll cannot select a road accidentally. `UiWidgetsPlugins` is registered by the client app; mouse wheel/trackpad scrolling uses `ScrollArea`, and touch drag scrolling uses Bevy pointer drag events.

## Recommended implementation order

Finish D1 independent review and native visual validation; current head `6d9fa5408e1c6e4c63bc8dd44acdf77d1185189e` passed all eight CI jobs in run #50020291250. Continue with D2 Curved/Freeform, D3 Grid/Parallel, and D4 Replace/Upgrade. After roads are usable, prioritize the end-to-end single-player loop (zoning demand → construction/growth → population/jobs → economy/services). Traffic should follow stable roads and city growth. Define versioned persistence DTOs before multiplayer so the authoritative city has a durable state contract.

## Scope discipline

Do not fold economy, traffic, save/load, multiplayer, elevation, or unrelated renderer rewrites into D1. Keep those behind their own milestones and acceptance tests. This audit is descriptive; implementation changes in this branch are restricted to the D1 client flow, fixed-point preview adapter, Bevy UI widget registration, milestone/roadmap updates, and this audit record. The review state below is for the feature branch as of 2026-12-17; the baseline description remains `main` at the PR #11 merge SHA.
