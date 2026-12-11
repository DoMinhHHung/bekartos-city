# ADR-0007: Explicit Demolition and Confirmation Policy

- Status: Accepted
- Date: 2026-12-10

## Context

Clearing a zone or removing a road tile must not silently delete standing buildings in `BuildingRegistry`. Demolition must remain authoritative and resistant to stale or forged client requests.

## Decision

- Each `BuildingRecord` stores an explicit `RemovalPolicy`; the policy is metadata, not inferred from capacity, density, level, sprite, or tile position.
- The safe default is `RequireConfirmation`. The client creation request cannot choose a policy. Only trusted simulation-side definition/catalog code may pass `Immediate` to the registry; until such a definition is configured, created buildings require confirmation.
- `DemolishBuildingRequested` carries a stable `BuildingId` and `DemolitionApproval`.
- Simulation re-reads the record and policy before mutation. `RequireConfirmation` rejects `NotRequired`; only `Confirmed` can demolish it. `Immediate` accepts `NotRequired`.
- Rejections leave the record, indexes and allocator unchanged and emit no `BuildingChanged::Removed`.
- Accepted demolition removes the record by ID and emits exactly one `BuildingChanged::Removed`.
- Road removal and clearing unbuilt zones use immediate `BuildKind::Remove`. Repainting or clearing an occupied building lot is rejected with `LotOccupied`; none of these tile commands mutates a building record.
- `R` toggles Remove Mode independently from `SelectedTool`. Confirmation UI stores only `BuildingId` and `LotId`, and sends a typed command; it never mutates world state.

## Consequences

- Building removal policy is persisted domain data and can vary per building definition.
- Client-side policy checks are only a UX optimization; simulation is authoritative.
- Stale IDs and repeated demolition requests are rejected safely.
