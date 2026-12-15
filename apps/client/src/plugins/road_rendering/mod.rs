//! Deterministic CPU-side road mesh builder and Bevy adapter (P03-T02C).
//!
//! C1: CPU builder, joins, junction patch, fixed-point conversion.
//! C2: chunk clip, material buckets, MapPlugin integration helpers.

mod adapter;
mod builder;
mod clip;
mod integrate;

pub use adapter::cpu_mesh_to_bevy;
pub use integrate::{
    build_chunk_road_buckets, road_halo_tiles, road_root_world_translation, RoadMaterialPalette,
    RoadMeshAssetCache,
};
