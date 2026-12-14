# Grok Implementation Assignment — P03-T02C

You are the implementation engineer for Bekartos-City P03-T02C. Read the complete specification before editing:

- \`docs/milestones/P03-T02C-road-mesh-and-preview.md\`

The spec is the source of truth. Do not reinterpret it as permission to implement P03-T02D or P03-T02E.

## Repository and branch rules

Repository: \`DoMinhHHung/bekartos-city\`

Specification branch: \`docs/p03-t02c-road-mesh-preview-spec\`

Specification branch base: \`a759cd67555984128ac7ec5b87d23af61e0123b5\`

Implementation branch: \`feat/p03-t02c-road-mesh-preview\`

Implementation PR target: \`main\`, after the specification branch has been merged.

Before coding:
1. Fetch the repository and inspect the current \`main\` SHA, the spec branch, working tree and recent commits.
2. Confirm \`docs/milestones/P03-T02C-road-mesh-and-preview.md\` is present on the implementation base. If the specification branch has not yet been merged to \`main\`, stop before modifying files and report that the spec PR must be merged first. Do not create an implementation PR against a base missing the approved specification.
3. Create \`feat/p03-t02c-road-mesh-preview\` from the latest \`main\`. Do not reuse an old feature branch.
4. Preserve all existing work. Do not force-push, amend unknown commits, merge, or modify \`main\`.

## Required implementation approach

Implement the milestone in exactly three phases. Keep the commit history focused, ideally one meaningful commit per phase. Do not turn this into many micro-slices.

### C1 — Deterministic profile road-mesh core

Build a client-side, deterministic CPU mesh builder that accepts a fixed-point \`RoadPolyline\` and validated \`RoadProfile\` data and produces mesh buffers. Add a thin adapter to Bevy 0.20.1.

Requirements:
- Use existing \`RoadPoint\`/flattened \`RoadPolyline\` data (256 quanta per tile). Do not re-flatten Bézier curves or move rendering logic into \`game-shared\`/simulation.
- Match finite/infinite map coordinate conventions and convert to chunk-local vertices before converting large absolute values to float.
- Establish one documented forward/left/right convention and preserve \`profile_forward_from\` for legacy physical edges.
- Consume profile cross-section widths and lane/transit/feature metadata rather than creating per-profile hardcoded shape tables.
- Render the relevant built-in facilities: road surface by RoadSurface, motor lanes and separators, bus lane markings, tram rails, pedestrian paths, sidewalks, parking, bike lanes, median, shoulders and verges. Keep tree verge/sound-barrier visuals deliberately simple and bounded.
- Support deterministic joins, bounded miter/bevel behavior, end caps and junction fills. Avoid spikes, holes and z-fighting.
- Keep the builder reusable for legacy edges, curved segments and preview geometry.
- Add pure CPU tests for profile families, orientation reversal, width accounting, curve inputs, valid indices, deterministic output, negative coordinates and finite/infinite map transforms.

For legacy graph rendering inputs, use the unique physical \`RoadGraph::edges()\` rather than drawing every logical owner. Orient each edge from \`profile_forward_from\` to its opposite endpoint. Curved inputs come from \`RoadGeometryNetwork::segments()\` using the record's stored \`centerline()\` and \`profile_id()\`.

### C2 — Chunk road rendering, batching and lifecycle

Integrate the builder into the existing \`MapPlugin\` chunk render path.

Requirements:
- Read both \`RoadGraph\` and \`RoadGeometryNetwork\`.
- Replace legacy per-tile road surface/marking cuboids with batched profile-aware road meshes.
- Add visible road meshes for committed curves; they are currently not rendered by the map plugin.
- Clip/partition actual mesh geometry to each touched chunk. Do not assign a road to a chunk by midpoint/first point.
- Include the profile half-width when determining affected chunks, including adjacent chunks and negative chunk coordinates.
- Preserve current resident/load budgets, operation pins, dirty messages and terrain/zone/building/removal rendering.
- Rebuild only dirty resident chunks. Do not scan the whole road world for every dirty chunk; construct/use a bounded graph-derived index or suitable local lookups.
- Render shared legacy physical edges once. Use stable source keys (legacy edge identity or curve RoadSegmentId); do not use Entity IDs as domain identity.
- Batch by chunk and render material/category bucket, not by tile/chord/lane/marking entity.
- Reuse bounded materials and ensure mesh assets are reused/updated or explicitly released on rebuild and unload. Verify the actual asset-lifetime behavior in pinned Bevy 0.20.1; do not assume despawn alone bounds Assets<Mesh>.
- Add metrics and integration tests for affected chunks, mesh/vertex/index/entity counts and repeated rebuild/unload cache bounds.

Make chunk boundaries watertight: no missing slivers, duplicate overlapping surfaces, obvious seam gaps or z-fighting. Add explicit tests for a curve crossing a chunk boundary and for removal of that curve.

### C3 — Shared preview and full validation

Replace the current mouse-drag road preview cuboid with mesh output from the same C1 builder.

Preserve the existing interaction/validation contract:
- the current Road tool and mouse-drag interaction;
- legacy Local profile;
- axis-alignment check;
- \`RoadGraph::plan_segment\` validation and current budget check;
- valid/invalid visual state;
- current remove/modal/cursor/start/end visibility rules;
- no ID reservation, command enqueue or authoritative state mutation during preview.

Use one persistent preview mesh handle or an equally bounded strategy. Do not allocate a new mesh/material every frame. Add tests for valid/invalid preview, reversed direction, missing/zero-length input and curved polyline builder input. Do not add a curved-road placement tool in this milestone.

Run the full CI-equivalent checks from the spec. Verify the current workflow and matrix instead of assuming it has not changed:
- formatting and Clippy;
- complete workspace tests;
- workspace checks;
- declared MSRV 1.97.1;
- Linux, Windows and macOS checks;
- WASM client release build;
- dependency audit.

Provide measured evidence for a representative multi-chunk scenario: report exact profile/segment count, chunk count, road mesh entity count, vertex/index count and observations during pan, rebuild and unload. Do not claim performance improvements without a baseline comparison. If native runtime or screenshot evidence is unavailable, say so explicitly.

## Scope guardrails

Do not implement:
- profile-picker UI or client road catalog selector;
- Curved/Freeform/Grid/Parallel tools;
- snapping, guides, radius/grade/angle tools;
- Replace/Upgrade;
- bridges, tunnels, elevation, cut/fill, ramps, roundabouts or cul-de-sacs;
- traffic, routing, transit simulation, parking simulation, economy or sound simulation;
- terrain/building rendering rewrites or unrelated refactors.

Do not change the fixed-tick simulation, costs, topology, geometry flattening, footprints, zoning semantics, profile catalog IDs, RoadGraph ownership, or RoadGeometryNetwork authority. Renderer code stays in \`apps/client\`. Prefer no source comments unless they capture a non-obvious public contract/invariant. No placeholders, dead scaffolding or fake test evidence.

If the current code differs from the spec, inspect the implementation and resolve the discrepancy with the smallest compatible change. Do not blindly overwrite newer code with assumptions copied from the document.

## Completion and handoff

Before pushing:
1. Review the complete diff against the latest \`main\` and the spec.
2. Run all available checks and record exact outcomes. Fix failures rather than weakening tests or CI.
3. Inspect the final branch SHA and ensure no unrelated files or generated artifacts are included.
4. Push the feature branch and open a PR targeting \`main\`; do not merge it.
5. The PR description must include:
   - a C1/C2/C3 checklist;
   - implementation architecture and authority boundary;
   - changed files;
   - tests and actual CI job states;
   - performance/evidence scenario and measurements;
   - limitations and deferred P03-T02D/E work;
   - exact base and head SHAs.

Do not report completion until the branch is pushed and PR metadata/CI are verified. Return a concise handoff with PR URL, branch, base/head SHAs, commit list, CI status and any remaining blocker.
