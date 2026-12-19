# Repository Audit — 2026-12-16

Audit baseline: `main` at `2e7ed622dceaa33093f985b1aa982acc2e1d4716`, the PR #11 merge commit. Follow-up comparison date: 2026-12-17, against PR #12 / `feat/p03-t02d1-straight-road-tools`. This audit distinguishes verified main-branch facts from D1.1 changes on the feature branch; `main` itself is not altered.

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

## D1.1 branch assessment (PR #12)

The authoritative placement command remains `RoadCurveSegmentRequested`. Simulation reserves a stable ID on staged graph state, runs geometry/topology/footprint/work-budget validation, checks available funds, and commits only on acceptance. Client preflight uses cloned graph/network state and must not mutate live map, graph, geometry, budget or IDs.

The PR branch now enables `bevy_ui_render` and `ui_picking`; `DefaultPlugins` owns `UiWidgetsPlugins` registration, so the client must not add it a second time. UI blocking uses Bevy `HoverMap`, which is the source of truth for pointer hover, rather than relying on opt-in `Hovered` components. The same hover gate is applied to world build/remove, road placement and camera zoom. Profile controls continue to use completed `Activate` events, `ScrollArea` and touch drag observers.

Straight `RoadCurve::Line` flattening now uses an 8-tile maximum chord in the geometry network; the generic flatten API still enforces its requested chord limit. Snapping considers the nearest projection on existing legacy/geometry centerlines, endpoints and junctions before the optional 15-degree guide; guide snapping is limited to the configured radius and does not move a click already on a road. Same-frame press/release is ignored instead of leaving a pinned session. Remove mode uses the occupancy index to resolve a stable geometry `RoadSegmentId` and enqueues deletion through the fixed-tick queue. Zone/building previews account for legacy and geometry occupancy/frontage.

The branch raises the geometry network ceiling from 64 to 256 segments, separates the 262,144-unit whole-network plan/topology limit from the 4,096-unit fixed-tick scheduler charge, and bounds per-road footprint candidates at 4,096 and index tiles at 65,536. Straight-road tests cover 64 tiles across all 29 built-in profiles, 100 separated segments, and long crossing/T-junction roads. Topology/index rebuilding remains full-network work, not incremental; one geometry/topology command may consume the tick. `Cargo.lock` includes the enabled `bevy_ui_render` dependency edge (commit `52736c368cc4b905da21bb425f5ee6e851c7845a`).

These are source-level and regression-test changes; they do not establish native startup, touch usability or a passing current-head CI matrix. The canonical D1.1 hardening specification is `docs/milestones/P03-T02D1.1-hardening.md`; it records the remaining performance, touch, smoke-test, and native-runtime gates.

## Recommended implementation order

1. Finish D1.1: run the complete CI matrix on the exact current PR head, then validate desktop startup, mouse placement/removal, UI scroll without camera zoom, zoning/building frontage, and touch drag/release-over-UI. Do not merge based on the previous head's green jobs.
2. Merge PR #12 only after D1.1 acceptance. D2 Curved/Freeform is specified in `docs/milestones/P03-T02D2-curved-freeform-tools.md`; implementation remains blocked on D1.1 and measured topology/index performance.
3. Implement D2 quadratic placement first, then Freeform; require local-delta or spatially incremental topology/index work before raising the 256-segment/work ceilings. Keep D3 Grid/Parallel and D4 Replace/Upgrade separate.
4. After roads are usable, prioritize the end-to-end single-player loop (zoning demand → construction/growth → population/jobs → economy/services). Traffic should follow stable roads and city growth. Define versioned persistence DTOs before multiplayer so the authoritative city has a durable state contract.

## Scope discipline

Do not fold economy, traffic, save/load, multiplayer, elevation, or unrelated renderer rewrites into D1. Keep those behind their own milestones and acceptance tests. This audit is descriptive; implementation changes in this branch are restricted to the D1 client flow, fixed-point preview adapter, Bevy UI widget registration, milestone/roadmap updates, and this audit record. The review state below is for the feature branch as of 2026-12-17; the baseline description remains `main` at the PR #11 merge SHA.
