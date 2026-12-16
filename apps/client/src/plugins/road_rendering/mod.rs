mod adapter;
mod builder;
mod clip;
mod integrate;
mod preview;

pub use adapter::{cpu_mesh_to_bevy, cpu_mesh_to_bevy_persistent, replace_bevy_mesh};
pub use builder::{CpuRoadMesh, CpuRoadMeshLayers};
pub use integrate::{
    RoadChunkBuildDiagnostics, RoadMaterialPalette, RoadMeshAssetCache, RoadRenderIndex,
    build_chunk_road_buckets_with_index, road_halo_tiles, road_root_world_translation,
};
pub use preview::{build_local_road_preview, build_road_preview_polyline, build_road_preview_polyline_at_start};
