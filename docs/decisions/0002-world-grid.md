# ADR-0002: Start with a bounded tile grid

- Status: Accepted for prototype; final world model remains open
- Date: 2026-12-07

## Context

Road placement, zoning, and camera input need a simple coordinate system before a road graph or terrain pipeline exists. A fixed sample grid makes early interaction testable.

## Decision

- Start the prototype with 64 x 64 tiles.
- Use 16 world metres per tile for the prototype.
- Store tile coordinates as integers and render at derived world-space centres.
- Treat map dimensions as configuration, not as a chunk count.
- Do not claim performance or final-world scale from this value.

## Consequences

- Coordinate and bounds tests are easy to write.
- A future chunk model can group tiles (initial spike: 16 x 16 tiles per chunk) without changing the meaning of tile coordinates.
- Map streaming, terrain LOD, and world-size targets remain deferred until profiling.
