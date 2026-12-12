# ADR-0006: Lot and Building Identity for the Aggregate MVP

- Status: Accepted for the prototype
- Date: 2026-12-10

## Context

Phase 4 needs stable references for lots and buildings before growth, services, and save/load exist. ADR-0005 deferred parcels and lots. Product scope keeps residents and jobs aggregate. Row-major tile indices change when the map width changes, and Bevy `Entity` values are runtime-only, so neither is a safe persistent identity.

## Decision

- One valid zoned tile is one lot. `LotId` wraps the tile's `TileCoord`; the rule lives in one module so a future parcel design can replace it deliberately.
- There is no lot registry. Zone state stays canonical in `MapResource` and road frontage in `RoadGraph`; lot facts are resolved from them on demand.
- `BuildingId` is a monotonic `u64` from a simulation-owned `BuildingIdAllocator`: issued only by authoritative code, never reused, checked arithmetic, typed exhaustion error that leaves state unchanged.
- Buildings are stored in a simulation-owned `BuildingRegistry` keyed by `LotId` in a `BTreeMap`, giving deterministic iteration and at most one building per lot. The client may create one logical visual root and multiple child render-part ECS entities for a building. The root's `BuildingVisual` carries the `BuildingId`; child parts use the `BuildingVisualPart` marker and do not duplicate the ID. ECS `Entity` is a transient rendering handle only and is never a gameplay target or persisted identity.
- Domain types and invariants live in game-shared; the registry and its mutation APIs live in simulation.
- CreateBuildingRequested contains only LotId. Simulation derives the initial BuildingState from the authoritative zone and density; client requests cannot supply capacity, residents, jobs, or removal policy.
- No client-facing update command is exposed. State mutation is reserved for trusted simulation-internal systems; any future request contract must define allowed transitions rather than accepting a complete client-supplied BuildingState.
- Residents and jobs are aggregate counters on a building. No household or workplace identity is introduced.

## Alternatives considered

- Row-major index as lot ID: rejected, it silently changes with map width.
- Entity IDs as persistent identity: rejected, they are runtime handles.
- Random UUIDs or timestamps: rejected, they break reproducibility and ordering.
- A lot registry: rejected for now, it would duplicate zone and frontage data.

## Consequences

Lot identity changes if the coordinate convention or the one-tile-per-lot rule changes; persistence must version both before saving buildings. The allocator and records are serializable but no save format exists. `LotOccupied` is returned when a zone/density mutation or zone clear would change an occupied lot. Painting the exact same zone and density is a no-op; however, missing frontage is rejected as `NoRoadAccess` before the no-op check for zoned paint. Removing a road or losing frontage does not delete an established building. Restore validates that the lot remains zoned for its building kind and is not road-occupied, but does not require current frontage. Only explicit `DemolishBuilding` commands (governed by `RemovalPolicy`, ADR-0007) remove a building record. This ADR makes no claim of replay determinism or cross-platform determinism.
