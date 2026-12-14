//! Thin adapter from CPU road mesh buffers to Bevy 0.20.1 Mesh.

use bevy::prelude::*;
use bevy::render::mesh::{
    Indices, Mesh, MeshVertexAttribute, MeshVertexBufferLayout, MeshVertexBufferLayoutRef,
    PrimitiveTopology, VertexAttributeValues, VertexBufferLayout, VertexFormat, VertexStepMode,
};

use super::builder::CpuRoadMesh;

/// Convert deterministic CPU buffers into a Bevy Mesh.
///
/// Keeps all geometry computation outside Bevy types.
pub fn cpu_mesh_to_bevy(cpu: &CpuRoadMesh) -> Mesh {
    let mut mesh = Mesh::new(
        PrimitiveTopology::TriangleList,
        bevy::asset::RenderAssetUsages::default(),
    );

    let positions: Vec<[f32; 3]> = cpu.positions.clone();
    let normals: Vec<[f32; 3]> = cpu.normals.clone();
    let uvs: Vec<[f32; 2]> = cpu.uvs.clone();

    mesh.insert_attribute(Mesh::ATTRIBUTE_POSITION, positions);
    mesh.insert_attribute(Mesh::ATTRIBUTE_NORMAL, normals);
    mesh.insert_attribute(Mesh::ATTRIBUTE_UV_0, uvs);
    mesh.insert_indices(Indices::U32(cpu.indices.clone()));

    mesh
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::plugins::road_rendering::builder::{
        build_road_mesh, BuildOptions, MapCoordContext,
    };
    use game_shared::{profile_ids, RoadPoint, RoadPolyline, RoadProfileCatalog};

    #[test]
    fn adapter_produces_triangle_list_mesh() {
        let p0 = RoadPoint::new(0, 0).unwrap();
        let p1 = RoadPoint::new(256, 0).unwrap();
        let poly = RoadPolyline::new(vec![p0, p1]).unwrap();
        let profile = RoadProfileCatalog::builtin()
            .get(profile_ids::SMALL_TWO_LANE_TWO_WAY)
            .unwrap();
        let cpu = build_road_mesh(
            &poly,
            profile,
            MapCoordContext::infinite(16.0),
            BuildOptions::default(),
        )
        .unwrap();
        let mesh = cpu_mesh_to_bevy(&cpu);
        assert_eq!(mesh.primitive_topology(), PrimitiveTopology::TriangleList);
        assert!(mesh.attribute(Mesh::ATTRIBUTE_POSITION).is_some());
        assert!(mesh.attribute(Mesh::ATTRIBUTE_NORMAL).is_some());
        assert!(mesh.indices().is_some());
    }
}
