# ADR-0007: Explicit Demolition and Confirmation Policy

- Status: Accepted
- Date: 2026-12-10 (clarified 2026-12-12)

## Context

Clearing a zone or removing a road tile must not silently delete standing buildings in `BuildingRegistry`. Building demolition is a separate command with an explicit policy and a confirmation step in the current local UI.

## Decision

- Each `BuildingRecord` stores an explicit `RemovalPolicy`; the policy is metadata, not inferred from capacity, density, level, sprite, or tile position.
- The safe default is `RequireConfirmation`. The client creation request cannot choose a policy. Only trusted simulation-side definition/catalog code may pass `Immediate` to the registry; until such a definition is configured, created buildings require confirmation.
- `DemolishBuildingRequested` carries a stable `BuildingId` and a `DemolitionApproval` value.
- The Yes/No UI requires an explicit user action before it sends `Confirmed`. Simulation re-reads the record and policy before mutation: `RequireConfirmation` rejects `NotRequired`, while `Immediate` accepts `NotRequired`.
- `DemolitionApproval::Confirmed` is supplied by the command caller. The current simulation validates the enum value against the record's policy; it cannot prove that a human actually clicked Yes or distinguish a forged `Confirmed` value from a genuine UI request.
- This approval value is therefore a local application contract and is **not** a client/server security boundary. When multiplayer command ingress is implemented, the server must authenticate and authorize the requesting player and enforce the confirmation/permission policy itself rather than trust a client-supplied approval flag.
- Rejections leave the record and indexes unchanged and emit no `BuildingChanged::Removed`.
- Accepted demolition removes the record by ID and emits exactly one `BuildingChanged::Removed`.
- Road removal and clearing unbuilt zones use tile-level `BuildKind::Remove`. A zone/density mutation or zone clear on an occupied building lot is rejected with `LotOccupied`; those tile commands never mutate a building record.
- `R` toggles Remove Mode independently from `SelectedTool`. Confirmation UI stores only `BuildingId` and `LotId`, and sends a typed command; it never mutates world state.

## Consequences

- Building removal policy is persisted domain data and can vary per building definition.
- Client-side policy checks and the Yes/No dialog are UX safeguards in the current local client, not an authorization boundary against an untrusted network client.
- Stale IDs and repeated demolition requests are rejected safely.
- Multiplayer authorization, ownership checks, and trusted confirmation handling remain future server responsibilities.
