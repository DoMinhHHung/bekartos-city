# ADR-0005: Grid Road Graph and Frontage-Based Zoning

- Status: Accepted for the prototype
- Date: 2026-12-08

## Context

The prototype recorded roads as independent boolean flags on tiles. That cannot represent connectivity, intersections, segment removal, road access, or stable references for future routing and multiplayer commands.

## Decision

- Model roads as a graph over tile-center nodes. Each road node is identified by its TileCoord.
- Connect only orthogonally adjacent nodes. A requested straight segment expands into an inclusive sequence of tile nodes and unit edges.
- Give an edge a stable identity from its canonical ordered endpoint pair; no sequence counter or runtime entity ID is required.
- Store graph nodes and edges in BTreeMap/BTreeSet so simulation iteration is stable.
- Build the whole plan and validate bounds, alignment, occupied zones, road type compatibility, duplicates, and available funds before mutation.
- Merge intersections by reusing an existing node at a shared tile. Removing a segment deletes its edges and removes only nodes that become disconnected. Removing one road tile removes that node and its incident edges, then prunes neighboring nodes that become isolated.
- Require a zone tile to have a side-adjacent road edge whose axis runs along the lot-facing side; a road endpoint alone does not grant frontage. Road and zone cannot occupy the same tile. Residential accepts any frontage-granting profile; Commercial additionally requires delivery or private-vehicle access; Industrial additionally requires both delivery and service access.
- When road frontage is later removed (segment removal or road-tile clear), player-placed zones remain on the map. They become unserved: placement validation still uses live frontage, but existing zones are not auto-cleared. Clearing a zone remains an explicit player action.
- Use integer minor units for construction costs. The initial starting budget and local road price are placeholders for the later economy balancing pass.
- Emit a structured BuildOutcome for accepted, rejected, and no-change commands. TileChanged is emitted only for committed state changes.

## Consequences

The graph supports straight roads, intersections, side-based cardinal frontage, zone-specific road access, and future graph-based routing without coupling simulation to presentation.

The current client adds graph-derived road surfaces/center markings, R/C/I tint overlays, and green/red placement previews. Detailed rejection-reason UI, curved roads, lane rendering, geometric intersections, grade separation, road upgrades, and parcels/lots are deferred. Current graph topology permits all built-in profiles to share an at-grade node; P03-T02B must add a RoadClass/profile compatibility matrix and require ramps/transitions for highway connections. Profile upgrades/replacements are not implemented; a different profile on an occupied edge is rejected atomically. Node identity changes if a saved city's map coordinate system is migrated; persistence must version the coordinate convention before saving road graphs.
