# P03-T02C — Road Mesh, Chunk Rendering, and Preview

Status: C1/C2/C3 implementation delivered on `feat/p03-t02c-road-mesh-preview`; see §12 for verified results and remaining validation limits.

Specification base: `a759cd67555984128ac7ec5b87d23af61e0123b5` (P03-T02B merge commit).
Specification branch: `docs/p03-t02c-road-mesh-preview-spec`.
Implementation branch after this specification is merged: `feat/p03-t02c-road-mesh-preview`.

## 1. Goal

Turn the authoritative road data delivered by P03-T02A/B into visible, profile-aware 3D roads. Straight legacy roads and curved roads must use the same rendering pipeline where their geometry contracts allow it. Road visuals must be split and rebuilt locally by chunk, reuse bounded mesh/material resources, and never become authoritative simulation state.

The milestone also replaces the current single cuboid mouse-drag road preview with a preview built by the same road-mesh builder as committed roads. The current preview remains a legacy Local straight-road preview; new placement tools and profile-selection UI are not part of this milestone.

This is a rendering/client milestone. It must not change the fixed-tick command contract, road profile catalog semantics, geometry/topology decisions, footprint rules, costs, or road ownership.

## 2. Verified repository baseline

The specification was written against the current `main` at P03-T02B merge commit `a759cd67555984128ac7ec5b87d23af61e0123b5`.

Relevant current code:

- Workspace pins Bevy `=0.20.1`; the declared Rust MSRV is `1.97.1`.
- `apps/client/src/plugins/map.rs` owns `MapPlugin`, `ChunkRenderCache`, `collect_dirty_chunks`, `stream_chunks`, and `spawn_chunk_visual`.
- `spawn_chunk_visual` currently emits terrain and zone tile cuboids, and renders legacy roads through per-tile road surface/marking cuboids derived from `RoadGraph`.
- The map plugin currently reads `RoadGraph` but does not read `RoadGeometryNetwork`; curved roads therefore have no committed-road visual representation yet.
- `apps/client/src/plugins/input.rs::update_road_preview` currently scales/rotates one cuboid. It validates the current axis-aligned legacy Local road preview with `RoadGraph::plan_segment` and checks the available budget.
- `RoadGraph::edges()` exposes unique physical legacy edges and their `profile_id` and `profile_forward_from`. `RoadGraph::segments()` exposes logical records, each with a fixed-point centerline and profile. Shared legacy edge ownership means render each physical legacy edge once, not once per logical owner.
- `RoadGeometryNetwork::segments()` exposes curved logical records with their already-flattened fixed-point centerlines and profile IDs. Its current record count is bounded by `MAX_ROAD_GEOMETRY_NETWORK_SEGMENTS` (64); integrated polylines are bounded by the curve-flattening configuration.
- `RoadPoint` stores integer quanta (256 quanta per tile); `RoadPolyline` exposes points and source parameters. Use the stored flattened points. Do not re-flatten the source curve differently for rendering.
- The built-in immutable `RoadProfileCatalog` contains 29 profiles. `RoadProfile` exposes surface, class, lane layout, transit, bus-lane allocation, features and integer-mm cross-section data.
- Curve add/remove emits `RoadGraphChanged` positions from the geometry change's changed-tile set. Legacy road changes emit the same message. The map plugin turns these messages into dirty chunks (including adjacent chunks).
- `MapResource` supports finite and infinite maps, negative chunk coordinates, `chunk_bounds`, and a configured tile size. Finite maps center world coordinates around the map origin; infinite maps use the world origin.

Before editing, Grok must re-read the current code at the implementation base and confirm these contracts still match. Treat this section as a baseline, not permission to assume files have stayed unchanged.

## 3. Scope

### In scope

1. A deterministic CPU-side road-mesh builder that consumes fixed-point polylines and validated profile metadata.
2. Profile-aware road surface bands and the initial visible representation of the built-in profile facilities: motor lanes, lane markings, bus-lane markings, tram rails, pedestrian paths, sidewalks, parking, bike lanes, median, shoulders and verges. Use the catalog's surface and cross-section data; no per-profile hardcoded geometry table.
3. Correct orientation for one-way and asymmetric profiles relative to the segment's authoritative forward direction.
4. Legacy physical graph edges and committed curved geometry rendered by the client.
5. Per-chunk clipping, batching, dirty rebuilds, resource reuse, and cleanup on rebuild/unload.
6. Reusable preview geometry using the same builder and the existing road-preview validity rules.
7. Unit/regression tests, CI compatibility, and measured native runtime/performance evidence where the environment permits.

### Out of scope

- New road tools or input state machines: Curved, Freeform, Grid, Parallel, Replace/Upgrade.
- Profile picker, road palette UI, snapping, guides, radius/grade/angle controls.
- Any new authoritative road storage, changes to fixed-tick simulation, topology, profiles, footprints, zoning, budget or costs.
- Bridges, tunnels, elevated sections, cut/fill, ramps, roundabouts, cul-de-sacs, traffic lights or other P03-T02E structures.
- Traffic simulation, routing, transit operation, parking simulation, sound/noise simulation, road maintenance or city economy.
- Terrain mesh redesign, full terrain/zone/building batching, global floating-origin implementation, asset packs, photorealistic textures, tree/vehicle props, or a custom shader pipeline.

## 4. Architecture and hard contracts

### 4.1 Authority boundary

- `RoadGraph`, `RoadGeometryNetwork`, `RoadProfileCatalog`, and fixed-point geometry remain the only authoritative inputs.
- Meshes, materials, chunk render indexes, preview geometry, ECS entities and transforms are client presentation data only.
- Do not write road data from a renderer or preview system. Do not use ECS Entity IDs as segment/edge identities.
- Prefer keeping rendering code under `apps/client/src/plugins` (for example a dedicated `road_rendering` module). Do not put Bevy render types into `game-shared` or `simulation`.
- Avoid widening public domain APIs unless a concrete client need cannot be satisfied through the current read-only APIs. Any required API addition must remain read-only and have a focused test.

### 4.2 One geometry path

Implement one reusable builder interface for a road centerline plus profile. The builder should produce deterministic CPU mesh buffers (positions, normals, UVs and indices or an equivalent internal mesh DTO) before adapting those buffers to Bevy `Mesh`.

The same builder must be callable by:
- committed legacy road visuals;
- committed curved-road visuals; and
- the road placement preview.

Legacy roads are orthogonal. Build their render inputs from unique physical `RoadGraph` edges, orienting each edge from `profile_forward_from` to the opposite endpoint. This preserves direction-aware cross-sections and prevents duplicate geometry for multiple logical owners sharing one edge.

Curved visuals must use each `RoadGeometrySegmentRecord`'s existing `centerline()` and `profile_id()`. Keep the stable `RoadSegmentId` as the render source identity. Do not derive or synthesize legacy `RoadEdgeId` values for curves.

### 4.3 Fixed-point to world conversion

- Keep source points and source parameters in integer form until the final presentation conversion.
- 256 quanta represent one tile. A `RoadPoint` is expressed on the tile-coordinate centerline convention used by `RoadPoint::from_tile`.
- Match `MapResource::tile_center` exactly: for a finite map, subtract half the map width/height before converting to world units; for an infinite map, use the world origin. Map domain Y to world negative Z, matching `tile_to_ground_xz`.
- Build chunk mesh vertices in chunk-local coordinates. Apply a chunk-root transform for the chunk's world origin instead of placing every vertex at large absolute world coordinates. Do not introduce a new global floating-origin system here.
- Test finite and infinite maps, tile-center alignment, negative coordinates, and chunks on both sides of zero. Avoid converting huge absolute fixed-point values to `f32` before subtracting the chunk origin.

### 4.4 Profile cross-section composition

Use `RoadProfile.cross_section`, `lanes`, `transit`, `bus_lanes`, `features`, and `surface` as the source of truth. The built-in catalog has no separate per-profile render geometry table; do not add one.

Define and document one deterministic cross-section convention:
- Left/right side widths are relative to the road's authoritative forward direction (start to end, or `profile_forward_from` for a legacy edge).
- Use one tangent and its consistent perpendicular normal along the centerline. All offsets, lane direction, asymmetric widths and side features must use the same convention at every sample.
- Use this exact side-band order from the motor/transit carriageway outward on each side: shoulder, parking, bike lane, sidewalk, verge. A zero width omits that band. This is a presentation convention only; it does not change profile data or authoritative road width.
- The two-way motor carriageway must respect `LaneLayout.forward` and `LaneLayout.reverse`: `forward` lanes occupy the left-normal side of the oriented centerline, `reverse` lanes occupy the opposite side, and `median_mm` is centered between them. A one-way carriageway is centered on the source centerline and follows its forward direction. `median_mm` is a central separator, not an extra outer shoulder.
- `bus_lanes` allocates bus lanes within the outermost motor lane(s) of the matching direction; it does not add new cross-section width.
- The current tram-only profile has two tram tracks and no motor lanes. Center its tram band on the source line and place two rails symmetrically inside the catalogued tram width. Pedestrian paths use a centered `pedestrian_path_width_mm` band; pedestrian streets use their side facilities.
- Keep the cross-section's total left-to-right width equal to `total_width_mm`. Do not silently discard median/side widths or double-count lane/transit widths. Tests must pin the resulting offsets for representative one-way, two-way, asymmetric, pedestrian and tram profiles.
- Use `RoadSurface` for a deterministic material/palette choice. Provide legible initial distinction for dirt, gravel, asphalt and concrete.
- Use simple, bounded render geometry for median/verge/sound-barrier metadata. A tree verge is a verge band, not an instruction to spawn one tree entity per tile. Sound barriers may use a simple low ribbon/wall representation; no decorative prop system is required.
- Render lane separators, the two-way center separator where appropriate, bus-lane distinction, bike-lane distinction, and tram rails. Do not add turning arrows, crosswalk controls, traffic lights or per-intersection control logic.

### 4.5 Curves, joins and intersections

- Use the authoritative flattened polyline samples. Do not smooth or alter its source points by applying a second Bézier approximation.
- Use a deterministic join strategy (bounded miter with bevel fallback, or another documented bounded solution). Prevent spikes at acute bends and avoid holes at ordinary joins.
- Provide deterministic end caps and a junction fill/patch strategy so connected legacy edges do not leave visible holes. Avoid z-fighting from overlapping per-edge rectangles.
- Keep render tessellation bounded by input point limits and explicit vertex/index limits. Exceeding a render budget must fail closed for that visual (emit a diagnostic/metric and avoid unbounded allocation); it must not mutate authoritative state or crash the simulation.
- Two different render sources may meet at one topology junction. Their visuals should meet without claiming that the derived render mesh is authoritative topology.

### 4.6 Chunk clipping and local rebuild

- Road meshes must be split by `ChunkCoord`, not assigned to a chunk by their midpoint or first point.
- Clip generated triangles/ribbons to the chunk's world-plane bounds (or use an equivalent conservative clipping method with identical coverage). Geometry crossing a chunk boundary must appear in both relevant chunks with no seam gap, missing sliver or duplicate z-fighting.
- Determine candidate chunks from road bounds expanded by the profile half-width. Include adjacent chunks for wide profiles. Use checked arithmetic and respect finite-map clipping.
- Legacy graph edges join adjacent tile-center nodes. For each chunk, query `RoadGraph::node` in the chunk tile range plus a halo derived from the maximum built-in profile half-width (in tiles), collect connected edge IDs into a deterministic set, then resolve edges through `RoadGraph::edge`. This avoids scanning the whole legacy graph for every chunk and includes wide roads whose centerline sits just outside the chunk.
- The curved network is currently bounded to 64 records and bounded flattened polylines. Scan this bounded set or maintain a small derived index; cull by expanded centerline bounds before building a chunk mesh.
- Rebuild only resident dirty chunks. Unchanged resident chunks must retain their root/mesh state. Non-resident dirty chunks can remain marked dirty until next load, following the existing streaming lifecycle.
- Keep existing dirty invalidation from `RoadGraphChanged`; extend the affected-chunk calculation if required so wide legacy profiles dirty every chunk touched by their rendered width. Curve add/remove events must cover both old and new footprints and all chunks touched by rendered width. Add explicit regression coverage where a curve crosses a chunk boundary and is removed.
- A full-world scan per dirty chunk is not acceptable. Build any broader render index at most once per authoritative graph change, not once for every tile in every chunk.
- Reuse the existing resident-chunk budget, load budget, operation pins and unload rules. Road rendering must not bypass those limits.

### 4.7 Batching, caches and lifetime

- Batch by chunk and render-material/category bucket. Entity count must scale with the number of populated chunk/bucket combinations, not with road tile count, number of centerline points, or number of lane segments.
- Avoid one Bevy entity per road tile, lane, marking dash or polyline chord.
- Reuse a bounded set of materials. Avoid generating a new material for each segment or frame.
- Mesh handles must be reused/updated or explicitly released on chunk rebuild and unload. Confirm the actual Bevy 0.20.1 asset-lifetime behavior; do not assume despawning an entity automatically bounds the mesh asset store.
- Keep cache keys deterministic and stable (chunk + bucket + relevant render style); avoid hash iteration order affecting generated buffers.
- Add metrics for road mesh entities, generated vertices/indices, rebuilt road chunks, and cache/resource counts. Keep metrics bounded and cheap; do not recalculate whole-world payload statistics every frame.
- The resident mesh/cache footprint must return to its steady-state bound after repeated camera pans, chunk unloads and rebuilds.

### 4.8 Preview behavior

- Replace the existing road preview cuboid with a mesh generated by the same road builder used for committed roads.
- Preserve the current input contract: mouse drag, legacy Local profile, axis-alignment validity, `RoadGraph::plan_segment` validation, and budget check remain unchanged. Do not enqueue commands or reserve IDs while previewing.
- Use valid/invalid material states while retaining the actual profile cross-section and lane markings.
- Update one persistent preview mesh handle (or a bounded equivalent). Do not allocate a new mesh/material every frame.
- Hide preview under the same existing conditions (wrong tool, remove mode, modal, missing start/end/cursor). Preserve current touch and keyboard behavior.
- The builder must also accept curved `RoadPolyline` data and be covered by a CPU unit test. The UI does not gain a curved placement tool in P03-T02C; that belongs to P03-T02D.

## 5. Implementation phases (three only)

### C1 — Deterministic profile road-mesh core

Deliver:
- A client-side CPU geometry builder and Bevy mesh adapter.
- Fixed-point/map/chunk coordinate conversion with a documented side/orientation convention.
- Surface ribbon and profile bands for all applicable built-in cross-section components.
- Basic lane, bus-lane, bike-lane and tram markings; dirt/gravel/asphalt/concrete material palette.
- Bounded joins, end caps and junction patches.
- Testable builder APIs accepting both 2-point legacy line inputs and curved flattened polylines.

Acceptance:
- Unit tests assert finite/non-NaN vertices, valid triangle indices, nonzero intended widths, stable output for repeated inputs, no profile-width loss, and correct lane/left-right orientation.
- Golden/property tests cover representative profiles from every class and feature family, including one-way/asymmetric, Highway with median, pedestrian path/street, bus-only and tram-only.
- Tests cover reversed segment direction and ensure asymmetric features/lane layout reverse correctly.
- Curve tests cover straight, quadratic and cubic flattened polylines, tight bends, end caps and multi-way junction geometry.
- No renderer types or Bevy entities are introduced into `game-shared` or `simulation`.

### C2 — Chunk road rendering, batching and resource lifecycle

Deliver:
- Integrate `RoadGraph` and `RoadGeometryNetwork` into the existing `MapPlugin` chunk-render path.
- Replace legacy per-tile road surface/marking cuboids with batched profile-aware road mesh geometry.
- Render committed curves using their stored flattened centerlines and profile IDs.
- Clip all road geometry to chunk bounds; support negative chunks and wide-profile spill across chunk boundaries.
- Use local dirty-chunk rebuilding, bounded material/mesh caches, asset cleanup/reuse, and metrics.
- Preserve terrain, zone overlays, building rendering, removal presentation, existing streaming budgets and resident chunk roots.

Acceptance:
- Existing legacy road rendering and graph behavior remain correct; shared physical legacy edges render once.
- A committed curve becomes visible; removal removes its visuals on every affected resident chunk.
- Adding/removing a road only rebuilds affected resident chunks (including adjacent width spill), not every resident chunk.
- Chunk boundary and negative-coordinate tests prove no missing/duplicate road coverage.
- Repeated rebuild/unload tests prove mesh asset/cache counts remain bounded.
- Entity/mesh counts scale by populated chunks and material buckets, not road tiles or chord count.
- The map remains functional when no curved roads exist and when the geometry network is empty.

### C3 — Shared road preview and milestone validation

Deliver:
- Convert the current legacy Local drag preview from a scaled cuboid to the shared profile mesh.
- Reuse the mesh/material asset rather than allocating every frame.
- Keep validity checks and interaction behavior unchanged.
- Add preview tests for valid/invalid straight placement, reversed drag direction, zero-length/missing endpoint handling, and curved polyline builder input.
- Add a short performance/evidence report in the PR description or milestone completion notes: reference map/chunk size, road profiles/segments tested, road render entity count, mesh vertex/index counts, and observations during pan/rebuild/unload.
- Run the complete workspace CI matrix.

Acceptance:
- Preview appearance and committed road geometry use the same builder and profile-width convention.
- Invalid preview is clearly distinguishable without changing its geometry or committing anything.
- No per-frame asset growth occurs during a sustained drag.
- Existing mouse, keyboard, touch, remove-mode and budget behavior regressions pass.
- Linux, Windows, macOS, WASM, MSRV, tests, Clippy/format and dependency audit pass.

## 6. Test matrix

At minimum, cover:

| Area | Required cases |
|---|---|
| Coordinates | finite-map center offset, infinite-map origin, negative X/Y, negative chunk, chunk-origin local vertices |
| Profiles | all 29 validate; representative surface/class/features; one-way, asymmetric and reversed direction |
| Cross-section | total-width equality; left/right widths; lane counts; median; bus lanes inside motor width; tram-only; pedestrian path/street |
| Geometry | line, quadratic and cubic flattened polylines; repeated points rejected; acute bends; end caps; stable deterministic buffers |
| Topology visuals | T/cross/multiway legacy junctions; shared physical legacy edge drawn once; curve-to-legacy junction coverage without changing topology |
| Chunk clipping | long road across multiple chunks, boundary-aligned road, wide road touching neighbor chunks, negative chunk, finite map edge |
| Invalidation | add/remove legacy road; add/remove curve; dirty old and new chunk set; unaffected chunk not rebuilt |
| Caches | repeated rebuild, unload/reload, camera pan; bounded mesh/material asset count; stale handles not retained |
| Preview | valid/invalid legacy Local preview, reversed direction, no ID reservation/command enqueue, stable asset count over repeated updates |
| Compatibility | geometry network empty, legacy-only city, curves-only test scene, mixed city; desktop and WASM build |

Prefer pure geometry tests that do not require a rendered window. Keep a small number of plugin integration tests proving resource wiring and dirty-chunk lifecycle.

## 7. Performance and quality gates

Do not invent a new arbitrary global entity limit. Establish and report the actual bound based on chunk count and the finite set of material buckets.

Required:
- Road render entity count is bounded by populated resident chunks × used road material buckets.
- No per-tile road mesh entities and no per-chord mesh entities.
- Mesh generation is limited to dirty resident chunks. No full-world road scan per dirty chunk.
- No unbounded per-frame mesh/material creation.
- Clip and build operations use checked arithmetic and enforce explicit per-chunk vertex/index/work limits.
- The preview updates a persistent asset.
- A repeated pan/unload/reload/rebuild exercise returns to a stable cache/asset count.
- Record a baseline and post-change observation for a representative multi-chunk city. Report the exact scenario and counts; do not claim a performance improvement without a measured comparison.

Performance measurements are informational evidence, not a substitute for correctness. If the environment cannot run the native client, state that explicitly and provide the automated tests/metrics that were run.

## 8. Engineering constraints

- Keep the milestone to the three phases C1/C2/C3. Do not split it into many micro-PRs or introduce extra features.
- Preserve public API compatibility and all P03-T02A/B tests.
- Do not change Cargo/Bevy versions or add a rendering framework/dependency without a concrete, justified need.
- Keep renderer-specific code in `apps/client`; keep simulation headless and renderer-free.
- Do not add speculative placeholders, dead code, TODO-only modules, fake performance metrics or screenshots from a non-running build.
- Prefer no comments in source unless they document a non-obvious invariant/API contract. Keep rationale and implementation details in this milestone document.
- Avoid broad refactors of terrain, buildings or camera code. Refactor only the seams needed to integrate road rendering.
- Keep commit history focused (at most three implementation commits aligned with C1/C2/C3, plus a narrowly justified fix commit if required).
- Never force-push, amend unknown commits, merge the PR, or modify `main`. Do not overwrite unrelated work.

## 9. CI and verification

Run the same pinned repository commands used by CI, with the committed lockfile:

```bash
cargo fmt --all -- --check
cargo clippy --locked --workspace --all-targets --all-features -- -D warnings
cargo test --locked --workspace --all-targets --all-features
cargo check --locked --workspace --all-targets --all-features
cargo +1.97.1 check --locked --workspace --all-targets --all-features
cargo build --locked -p bekartos-client --target wasm32-unknown-unknown --release
cargo audit --file Cargo.lock
```

Install/check native dependencies as required by the existing CI workflow. Confirm the exact CI job matrix on the target branch; do not claim a command passed unless it was run or its GitHub Actions job is green.

## 10. Completion and PR contract

The implementation PR must:
- target `main` after this spec branch has been merged;
- use branch `feat/p03-t02c-road-mesh-preview`;
- reference this document and mark C1/C2/C3 complete individually;
- list changed files and explain the renderer/data authority boundary;
- report tests and CI jobs by their actual status;
- include performance/evidence observations and limitations;
- list any deferred rendering details without silently expanding into P03-T02D/E.

Do not merge. The owner will run the independent ChatGPT review, Claude final review and CodeRabbit/Codex review before deciding to merge.

## 11. Explicit handoff boundary

P03-T02C finishes when committed legacy and curved roads are visibly represented by profile-aware meshes, chunk-local rebuilds and asset lifecycle are bounded, and the existing straight-road preview shares that geometry pipeline.

P03-T02D owns the actual player-facing Straight/Curved/Freeform/Grid/Parallel/Replace tools, profile picker, snapping and road guides. P03-T02E owns elevated/bridge/tunnel/cut-fill structures, ramps, roundabouts, cul-de-sacs and intersection controls. Do not pre-implement either milestone.


## 12. Implementation completion notes

Verified implementation source commit: `d3476c8a22dbecef2626a4d3b9648cb3e2c3bc6c`.

### C1 — deterministic profile road-mesh core

Implemented in `apps/client/src/plugins/road_rendering/builder.rs` with a Bevy adapter. The CPU builder consumes stored fixed-point polylines and built-in profile metadata, produces separate surface/lane/bus/bike/tram layers, validates finite buffers and triangle indices, and enforces vertex/index limits. The cross-section and orientation tests cover the catalog features and representative asymmetric, one-way, transit and non-motorized profiles.

### C2 — chunk rendering and asset lifecycle

`MapPlugin` now batches road geometry into at most eight material buckets per populated resident chunk: four surfaces and four marking categories. Legacy physical edges are collected from the chunk-local node range plus a profile-width halo; curved records use their stored flattened centerlines. Triangle clipping produces chunk-local mesh buffers, and rebuilding/unloading releases the previous chunk handles.

For junctions, legacy-only chunks use graph-node arms. When curves are present, the renderer consumes the simulation-owned `RoadTopologyPlan` and its split topology edges, so curve/legacy intersections can produce a shared presentation patch without recomputing or mutating authoritative topology. The chunk builder creates one deterministic adjacency map from topology edges per chunk build rather than rescanning all topology edges for every junction. Source, budget and junction build failures are exposed through `ChunkStreamingMetrics`.

Terrain and zone meshes are shared through `ChunkBaseAssetCache`; road meshes are tracked by `RoadMeshAssetCache`; road surface/marking materials use the bounded `RoadMaterialPalette`. Regression tests exercise 16 rebuild/unload cycles, shared base mesh reuse and replacement, atomic source-bucket failure, a curve/legacy crossing and multi-chunk road coverage.

### C3 — shared road placement preview

The legacy Local drag preview now uses the same profile-aware mesh builder as committed roads. Five persistent layer mesh/material handles are created when the preview entity is spawned; the update system replaces existing mesh buffers and changes material colors without adding assets per drag update. The existing axis, road-plan and budget validation remains the validity authority; invalid previews are rendered red and do not enqueue commands or reserve IDs. The preview root uses the same map-Y-to-world-negative-Z convention as camera picking and committed road rendering.

### Verified CI results

CI run [#569](https://github.com/DoMinhHHung/bekartos-city/actions/runs/49541349767), on the source commit above:

| Check | Result |
|---|---|
| Client tests | 67 passed |
| game-shared tests | 182 passed, 1 ignored |
| simulation tests | 56 passed |
| Ubuntu cargo check | Pass |
| Windows cargo check | Pass |
| macOS cargo check | Pass |
| WebAssembly build | Pass |
| MSRV check (Rust 1.97.1) | Pass |
| Dependency security audit | Pass |
| Clippy (`-D warnings`) | Pass |
| `cargo fmt --all -- --check` | Fails: formatting diffs remain |

The workflow runs Clippy independently even when the formatting check fails. The formatting step was not applied or auto-fixed; the source remains unformatted where the check reports differences.

### Runtime/performance evidence and limitations

A native interactive session was not run in this environment, so there are no claimed frame-time, pan/rebuild/unload or screenshot measurements. Runtime counters are available for road mesh entities/assets, vertices, indices, chunks with geometry, materials, and per-frame source/budget/junction failures. Structurally, road render entity and mesh-asset counts are bounded by populated resident chunks multiplied by the eight available material buckets; the default unprotected resident-chunk budget is 64, while existing operation pins may temporarily raise the effective resident limit. Automated lifecycle tests verify stable asset counts across rebuild/unload cycles, but this is not a substitute for the requested native runtime observation.

The milestone remains limited to a legacy Local preview and profile-driven rendering. New placement tools/profile UI and elevated/bridge/tunnel/intersection-control features remain in P03-T02D/E as specified.


## 13. PR #11 review remediation

The follow-up changes address the Codex, CodeRabbit and Claude findings reviewed against the PR head.

- Committed road surfaces are now at Y=0.12 m, markings at Y=0.13 m, and junction patches at Y=0.125 m, above the terrain tile top at Y=0.10 m. The preview adds an independent 5 mm offset.
- Junction boundary vertices are ordered by their actual polar angle before triangulation, and each triangle's winding is corrected. This covers acute multi-arm junctions and two-arm non-collinear legacy bends.
- Chunk culling converts chunk bounds into the same tile-centre RoadPoint coordinate frame before expanding by profile half-width.
- A revision-keyed RoadRenderIndex caches curve-to-chunk membership, topology adjacency and junction-to-chunk membership. It is invalidated on road graph notifications and rebuilt once in the map update, not once per rendered chunk.
- Legacy collinear degree-two segments are merged when their profile and directed orientation match.
- Mesh clipping has whole-layer and per-triangle inside fast paths and reuses two polygon buffers. Built-in cross-section layouts and maximum profile half-width are cached.
- Road-only invalidations rebuild only the road root. Terrain-dirty and road-dirty chunks are processed under separate nearest-first per-frame budgets, both defaulting to two.
- Preview mesh rebuild/material updates are skipped while endpoints and validity are unchanged. Child layers inherit root visibility. Remove-mode updates each shared material asset once, and mesh metrics use query counts rather than explicit entity iteration.
- Immutable chunk road meshes use RenderAssetUsages::RENDER_WORLD. The mutable preview retains main-world asset data so its persistent mesh handles can be updated.

The optional per-segment curve mesh cache was not added. The indexed curved source set is already bounded by the geometry network's 64-segment limit, and a second cache/lifetime layer without native measurements would add correctness risk. Terrain batching and vertex-color material consolidation remain out of scope for this PR. No frame-time improvement is claimed without a native benchmark.

### Validation status after review fixes

The earlier CI table in §12 is baseline evidence for implementation commit d3476c8a22dbecef2626a4d3b9648cb3e2c3bc6c, not for the later review-fix commits. The current review-fix head must pass its own formatting, Clippy, workspace check/test, WASM and MSRV workflow before merge.

The current editing environment does not have cargo/rustc, so local native builds, tests and interactive visual checks were not run. No current-head CI result or frame-time measurement is claimed until verified from the matching GitHub Actions run.


### Final review-fix CI snapshot

GitHub Actions run [#49603135645](https://github.com/DoMinhHHung/bekartos-city/actions/runs/49603135645) targets review-fix source HEAD `21f11c2f51e89ceae0050817d123293aff2dd040`.

Passed on that source head:
- Format and Clippy.
- Workspace tests (73 client tests plus the rest of the workspace test targets).
- Ubuntu and Windows cargo check.
- WebAssembly release build.
- MSRV check on Rust 1.97.1.
- Dependency security audit.

The macOS cargo-check job remains queued and has not executed, so the workflow is not fully green. Keep the PR open until that job completes successfully. The follow-up commit that updates this validation record changes documentation only; no source or test files changed.

No native interactive visual check or frame-time benchmark was available. The geometry/height regressions are covered by CPU tests, but a manual in-game appearance check remains necessary.
