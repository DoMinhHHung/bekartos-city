# P03-T02D2 — Curved and Freeform Road Tools

Status: specification only. Implementation must not begin until P03-T02D1.1 acceptance criteria pass and PR #12 is merged.

## Goal

Add interactive curved and freeform road authoring on top of the existing deterministic geometry kernel, road-profile catalog, topology validation, footprint/frontage system, simulation command queue, and profile-aware renderer. The client remains a command producer; simulation remains authoritative.

## User-facing tools

### Curved

A three-stage tool:

1. Capture a start point using the same grid/endpoint/centerline/junction snap service as D1.
2. Move a bend/control handle to preview a deterministic quadratic curve. A future advanced mode may expose two Bézier handles for cubic geometry, but the first D2 implementation should ship quadratic first.
3. Confirm the end point to enqueue one immutable curve-segment request.

The UI must display a control handle, curve centerline, profile cross-section, approximate length, radius/curvature warning, width, estimated cost, and preflight result. Escape/right-click, tool/profile change, UI capture, pointer cancellation, or lost touch cancels the session and releases all chunk pins.

### Freeform

A waypoint tool:

- First click captures the start.
- Subsequent clicks append quantized waypoints.
- Live preview renders the polyline and profile ribbon.
- Enter or an explicit Finish action validates and submits the complete polyline as one logical segment.
- Backspace removes the last uncommitted waypoint.
- Escape/right-click cancels.
- Consecutive duplicate points, too few points, excessive waypoint count, invalid quantization, and self-intersections are rejected before enqueue.

D2 should not submit every intermediate drag frame as a simulation mutation. One user-confirmed curve/polyline creates one queue command and one stable logical segment ID.

## Input and snapping contract

- Reuse the D1 pointer capture/release/cancel state machine; no parallel mouse/touch implementations.
- Use Bevy `HoverMap` as the UI hover source for mouse and touch.
- Snap priority: existing endpoint/junction; nearest valid point on an existing road centerline; explicit waypoint/grid snap; optional angle guide.
- Snapping is bounded by a configurable world-space radius and deterministic tie-breaking.
- Angle guides never override a closer valid road snap and never move a user-selected endpoint outside the configured snap tolerance.
- Touch and synthesized mouse events must not create duplicate commands.
- Releasing over any blocking UI cancels or completes only according to explicit pointer-capture policy; it must never silently enqueue a world road.

## Domain and command contract

- Use `RoadCurve` / `RoadPolyline` and existing `RoadCurveSegmentRequested` (or introduce a dedicated polyline request only if the existing request cannot represent the immutable authored path cleanly).
- Do not make client entities or render meshes authoritative.
- Validate curve flattening, quantization, self-intersection, near-contact, profile compatibility, footprint, zoning conflicts, world bounds, stable ID reservation, and available cost before commit.
- Keep stale-plan checks over geometry revision, graph snapshot, allocator reservation, map tile size and relevant map read set.
- Commit graph/topology/footprint/map/budget atomically. Rejection leaves all authoritative state and funds unchanged.
- Removal must work for curved and freeform segments by stable segment ID.
- Preserve legacy straight-road request contracts.

## Performance and resource policy

Before adding curved interaction, profile current topology/index refresh with 100, 128 and 256 non-intersecting straight segments and with 8, 16 and 32 curved segments. Record topology work, footprint candidates, indexed tiles, plan time and fixed-tick queue latency.

D2 must not raise the 256-segment or command-work ceilings as a workaround. The preferred implementation is incremental topology/index updates scoped to the changed segment's spatial candidate set, with deterministic fallback to a bounded full rebuild when the changed area invalidates global topology. Any fallback must remain budgeted and reject before mutation if its bound is exceeded.

Hard requirements:

- Bounded curve subdivision and waypoint counts.
- Bounded candidate-pair, intersection, footprint and index work.
- One mutation per accepted user confirmation.
- No unbounded per-frame topology preflight; cache previews by geometry/profile/revision key.
- Fixed-tick FIFO semantics and explicit queue-full feedback remain intact.
- The lowest-spec supported hardware must keep interactive preview work bounded; expensive authoritative preflight may be throttled/cached without showing stale validity as current.

## Rendering and chunk residency

- Reuse the shared profile-aware road mesh builder and curve preview pipeline from P03-T02C.
- Render preview from quantized centerline data with the same origin/coordinate transform as committed meshes.
- Keep preview meshes/material handles persistent; do not allocate a new mesh each frame.
- Clip long curved ribbons across chunks without changing logical segment identity.
- Chunk protection must cover every chunk touched by the committed footprint, not merely start/end chunks. The queue must retain enough data to rebuild those chunks after a delayed commit.
- UI guide and feedback overlays remain non-pickable and must not block world input.

## Test plan

- Deterministic quadratic flattening and cubic kernel regression.
- Freeform waypoint validation, duplicate/zero-length rejection, and stable source-parameter ordering.
- Endpoint, centerline, junction, grid and angle snap priority/tie-break tests.
- Mouse/touch state-machine tests including release-over-UI and same-frame press/release.
- Preview non-mutation and cache invalidation tests.
- Accepted commit and rejected atomicity tests (map, graph, geometry, IDs and budget).
- Remove-by-segment-ID tests for shared junctions and overlapping footprint ownership.
- Long curves crossing chunk boundaries; verify all required chunks are protected/rebuilt.
- Fixed-tick budget and queue ordering tests at 100/128/256 segment counts.
- Headless domain tests plus native desktop/touch manual acceptance.

## Delivery slices

1. D2-A: quadratic placement and preview, no freeform.
2. D2-B: freeform waypoint authoring and validation.
3. D2-C: control-guide UX, curvature/radius diagnostics, and snap tuning.
4. D2-D: spatially incremental topology/index work, chunk ownership cleanup and profiling gates if not already delivered by D1.1.

D3 Grid/Parallel and D4 Replace/Upgrade remain separate tools and must not be mixed into D2.
