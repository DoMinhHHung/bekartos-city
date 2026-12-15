//! Deterministic CPU-side road mesh builder and Bevy adapter (P03-T02C).
//!
//! C1: CPU builder, joins, junction patch, fixed-point conversion.
//! C2: chunk clip, material buckets, MapPlugin integration helpers.

mod adapter;
mod builder;
mod clip;
mod integrate;
mod preview;

pub use adapter::{cpu_mesh_to_bevy, replace_bevy_mesh};
pub use builder::{CpuRoadMesh, CpuRoadMeshLayers};
pub use preview::{build_local_road_preview, build_road_preview_polyline, RoadPreviewGeometry};
pub use integrate::{
    build_chunk_road_buckets, build_chunk_road_buckets_with_diagnostics, road_halo_tiles,
    road_root_world_translation, RoadChunkBuildDiagnostics, RoadMaterialPalette,
    RoadMeshAssetCache,
};
