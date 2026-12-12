# P04-T03: Manual Density Zoning and World Navigation Foundation

- Status: Superseded by the P04 follow-on implementation milestones
- Branch: feat/p04-building-foundation
- Last reviewed: 2026-12-12

## Original scope

T03 established manual Low/High density zoning, free camera navigation, and the initial Remove tool semantics. Density remains player-selected; zoning does not automatically create or upgrade buildings.

## Current contracts retained from T03

- ZoneDensity has Low and High values and is stored independently from ZoneKind.
- BuildKind::Zone includes both zone kind and density.
- Keyboard construction tools remain independent of Remove Mode.
- Removing a zone resets both zone and density to their defaults. A `ZoneKind::None` request is normalized to Low density.
- Removing a road updates RoadGraph and affected neighbor/dirty-chunk state.
- Clearing zones or roads does not implicitly remove a standing BuildingRecord.
- WASD/arrow movement and middle-mouse pan follow the camera orientation; Q/E control yaw; mouse wheel zooms to the cursor's ground-plane hit.

## Follow-on implementation status

The original T03 note deferred true sparse-world storage, chunk streaming, and pitch because the original Camera2d/Vec design could not support them. Those items are now implemented as follow-on P04 work and are documented in:

- ADR-0004 — sparse world and render-residency contracts.
- ADR-0006 — building identity and registry.
- ADR-0007 — explicit demolition and confirmation.
- ADR-0008 — chunk lifecycle and telemetry.
- ADR-0009 — orthographic Camera3d and ray picking.
- P04 follow-on runtime milestone — phase status and known limitations.

This file is a record of T03's scope, not a statement that T03 itself implemented every later P04 feature.
