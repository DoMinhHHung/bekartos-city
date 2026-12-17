# P03-T02D1 — Profile Picker and Straight Road Tool

Status: implementation is present on `feat/p03-t02d1-straight-road-tools`. Current head `6d9fa5408e1c6e4c63bc8dd44acdf77d1185189e` passed all 8 CI jobs in run #50020291250. Independent review and native desktop/touch validation remain before merge.

## Scope

D1 adds profile-driven straight road placement only. The client owns profile UI, pointer interaction, snapping presentation, placement guides, and preview meshes. `RoadGraph`, `RoadGeometryNetwork`, profile validation, segment-ID allocation, topology, footprint, fixed-tick work budgets, and construction-cost debit remain simulation/domain responsibilities.

Included: catalog-backed 29-profile picker; straight two-point placement; tile-grid, endpoint and exposed-junction snapping; 15-degree angle guides; length, angle, cross-section width, cost and preflight feedback; unified mouse/touch session; cancel semantics; preview preflight on staged copies.

Excluded: curved/freeform placement, grid/parallel construction, replace/upgrade, profile modifier editing, elevation/bridges/tunnels, traffic, save-schema changes, economy and multiplayer.

## Profile selection

`SelectedRoadProfile` is independent of `SelectedTool` and defaults to `profile_ids::SMALL_TWO_LANE_TWO_WAY`. The UI enumerates `RoadProfileCatalog::builtin()`; it does not maintain a duplicate ID list. Profiles are grouped by `RoadClass`. Labels derive surface, lane direction/layout, total width, facilities, allowed access modes, and frontage zones from profile metadata. PageUp/PageDown cycle through the catalog. Selecting a profile cancels any active placement and switches the visible class group. Picker buttons use Bevy's `Activate` event, emitted on completed pointer click or keyboard activation rather than on pointer-down; touching a button and then dragging to scroll therefore does not switch profiles.

## Placement state and input precedence

The session models Idle, StartCaptured, Preview, Confirmed, and Cancelled. Mouse-left captures, updates the preview while held, and confirms on release. A touch session is owned by one touch ID until release/cancel. A session cannot be confirmed by a different pointer source, preventing a mouse/touch double submit. Escape and right-click cancel. Tool/profile changes, Remove mode, demolition modal state, and active UI interaction suppress world placement. The existing `WorldInputGate` continues to suppress world input for transition frames. Zero-length geometry is rejected before enqueueing.

The session tracks protected chunks for the captured start and current endpoint. Every tracked pin is released on confirmation, cancellation, tool/profile change, Remove/modal transition, UI hover, or pointer cancellation. A pointer entering any UI node suppresses world input and cancels an active road placement before it can accidentally confirm behind the interface.

## Command authority

The client enqueues one `RoadCurveSegmentRequested { curve: RoadCurve::line(start, end), profile_id }` per successful confirmation. The simulation reserves a candidate segment ID on a staged graph and performs shared geometry/topology/footprint/work-budget preflight; budget is debited only after a successful commit. The client does not mutate live graph/network/map/budget resources and does not allocate authoritative segment IDs.

Legacy `RoadSegmentRequested` and `RoadProfileSegmentRequested` contracts are retained.

## Snapping and guides

Camera picking currently returns a `TileCoord`, which is converted through `RoadPoint::from_tile`. Endpoint candidates come from graph segment endpoints and edge nodes; geometry candidates come from stored curve endpoints and the exposed topology junction list. Candidates outside finite-map bounds are discarded. The maximum snap radius is 96 quanta (0.375 tile). Equal-distance candidates use ordered fixed-point coordinates as deterministic tie-breaker. When no endpoint/junction candidate wins, the endpoint is constrained to the nearest of 24 directions at 15-degree increments.

The guide shows metric length, angle, profile width, estimated construction cost, and the shared-domain preflight result. Geometry remains planar; D1 does not claim grade/elevation support.

## Preview

The preview uses the same profile-aware CPU road-mesh builder and cross-section data as committed visuals. Persistent child mesh/material handles are reused. Validation clones `RoadGraph`, reserves a candidate ID only on that clone, clones `RoadGeometryNetwork`, calls `prepare_add` with the read-only map and selected profile, and checks the resulting cost against the current budget. The plan is inspected but never committed. Validation results are keyed by endpoints/profile and invalidated when relevant authoritative resources change.

The preview root is calculated directly from its first fixed-point RoadPoint while applying the finite-map half-width/half-height origin convention. This allows a topology junction that is not tile-aligned to render without converting it back to a guessed tile center.

## Tests and validation

Added unit tests cover catalog enumeration/default selection, one-way/asymmetric/frontage labels, one-confirm session transitions for mouse/touch sources, snap distance/tie behavior, angle increments, zero-length/insufficient-fund/out-of-bounds rejection, staged preview non-mutation, and chunk protection cleanup.

Required checks are the actual repository CI matrix: format/Clippy, full workspace tests, Ubuntu/Windows/macOS cargo check, Rust 1.97.1 MSRV, WASM release build, and dependency security audit. A check is considered passed only when its matching current-head Actions job has completed successfully.

## Controls and limitations

- Existing build key 1 selects Road; existing 2–8 and 0 build controls remain unchanged.
- Mouse: left-drag to place; right-click or Escape cancels.
- Touch: one finger captures, moves, and releases to confirm.
- PageUp/PageDown: cycle road profiles.
- Profile panel scrolls with wheel/trackpad through Bevy `ScrollArea`; touch users can drag the panel vertically. The panel is hidden outside Road mode and while Remove/modal UI takes precedence.
- `UiWidgetsPlugins` is registered by the client app to provide the built-in Button/Activate and ScrollArea observers.
- The current camera picking precision remains tile-based; off-grid junctions can be snapped only when present as existing topology candidates.
- Chunk pins cover the captured start and current endpoint chunks; this does not promise pins for every intermediate chunk of an unusually long segment.
- D2 owns Curved/Freeform; D3 owns Grid/Parallel; D4 owns Replace/Upgrade. D1 does not complete P03-T02D as a whole.
