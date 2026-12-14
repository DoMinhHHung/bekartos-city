//! Deterministic CPU-side road mesh builder and Bevy adapter (P03-T02C C1).
//!
//! Orientation convention (authoritative forward = polyline start → end, or
//! `profile_forward_from` → opposite node for legacy edges):
//! - Single consistent tangent and left-normal along the oriented centerline.
//! - Forward motor lanes occupy the left-normal side of the centerline.
//! - Reverse motor lanes occupy the opposite side.
//! - `median_mm` is centered between the two motor directions.
//! - One-way carriageway is centered on the source centerline and follows forward.
//! - Side bands outward from the carriageway on each side, in order:
//!   shoulder → parking → bike lane → sidewalk → verge.
//! - Zero-width bands produce no geometry.
//! - Bus lanes are allocated inside the outermost motor lane(s) of the matching
//!   direction; they do not add cross-section width.
//! - Tram-only: centered tram band with two rails symmetric inside tram width.
//! - Pedestrian path: centered `pedestrian_path_width_mm` band.
//! - Total left-to-right width must equal `total_width_mm`.
//!
//! Joins use bounded miter with bevel fallback (`RoadMeshLimits::miter_limit`).
//! Coordinate conversion subtracts chunk origin in integer quanta before f32.

mod adapter;
mod builder;

#[allow(unused_imports)]
pub use adapter::cpu_mesh_to_bevy;
#[allow(unused_imports)]
pub use builder::{
    build_junction_patch, build_road_mesh, BuildOptions, CpuRoadMesh, JunctionArm, MapCoordContext,
    RoadMeshError, RoadMeshLimits,
};
