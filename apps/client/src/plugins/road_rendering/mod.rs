//! Deterministic CPU-side road mesh builder and Bevy adapter (P03-T02C).
//!
//! C1: CPU builder, joins, junction patch, fixed-point conversion.
//! C2: chunk clip, material buckets, MapPlugin integration helpers.

mod adapter;
mod builder;
mod clip;
mod integrate;

pub use adapter::cpu_mesh_to_bevy;
pub use builder::{
    build_junction_patch, build_road_mesh, build_road_mesh_layers, BuildOptions, CpuRoadMesh,
    CpuRoadMeshLayers, JunctionArm, MapCoordContext,
    RoadMeshError, RoadMeshLimits,
};
pub use clip::{clip_mesh_to_rect, ChunkClipRect};
pub use integrate::{
    build_chunk_road_buckets, collect_legacy_edges_for_chunk, max_profile_half_width_m,
    road_halo_tiles, road_root_world_translation, RoadMaterialBucket, RoadMaterialPalette,
    RoadMeshAssetCache,
};
