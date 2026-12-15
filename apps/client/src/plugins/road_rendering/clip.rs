//! Clip road CPU meshes to a chunk-local XZ AABB (presentation only).

use super::builder::{CpuRoadMesh, RoadMeshError};

/// Inclusive-exclusive local XZ bounds in meters relative to chunk origin.
#[derive(Clone, Copy, Debug)]
pub struct ChunkClipRect {
    pub min_x: f32,
    pub max_x: f32,
    pub min_z: f32,
    pub max_z: f32,
}

impl ChunkClipRect {
    pub fn contains_xz(&self, x: f32, z: f32) -> bool {
        x >= self.min_x && x <= self.max_x && z >= self.min_z && z <= self.max_z
    }
}

/// Clip a triangle mesh against the chunk rectangle in XZ.
///
/// Uses sequential Sutherland–Hodgman style half-plane clips on each triangle
/// (XZ plane). Height (Y), normals and UVs are linearly interpolated at cut
/// edges. Degenerate results are dropped. Output winding preserves the input
/// triangle orientation when the cross product sign is maintained.
pub fn clip_mesh_to_rect(
    mesh: &CpuRoadMesh,
    rect: ChunkClipRect,
) -> Result<CpuRoadMesh, RoadMeshError> {
    if mesh.indices.len() % 3 != 0 {
        return Err(RoadMeshError::DegenerateTriangle);
    }
    let mut out = CpuRoadMesh::new(mesh.surface);
    out.positions.reserve(mesh.positions.len());
    out.normals.reserve(mesh.normals.len());
    out.uvs.reserve(mesh.uvs.len());
    out.indices.reserve(mesh.indices.len());

    for tri in mesh.indices.chunks_exact(3) {
        let mut poly: Vec<Vertex> = Vec::with_capacity(8);
        for &idx in tri {
            let i = idx as usize;
            if i >= mesh.positions.len()
                || i >= mesh.normals.len()
                || i >= mesh.uvs.len()
            {
                return Err(RoadMeshError::DegenerateTriangle);
            }
            poly.push(Vertex {
                pos: mesh.positions[i],
                normal: mesh.normals[i],
                uv: mesh.uvs[i],
            });
        }
        poly = clip_poly_xz(poly, |x, z| x >= rect.min_x, |a, b| intersect_x(a, b, rect.min_x));
        poly = clip_poly_xz(poly, |x, z| x <= rect.max_x, |a, b| intersect_x(a, b, rect.max_x));
        poly = clip_poly_xz(poly, |x, z| z >= rect.min_z, |a, b| intersect_z(a, b, rect.min_z));
        poly = clip_poly_xz(poly, |x, z| z <= rect.max_z, |a, b| intersect_z(a, b, rect.max_z));
        if poly.len() < 3 {
            continue;
        }
        // Fan triangulate from vertex 0.
        let base = out.positions.len() as u32;
        for v in &poly {
            if !v.pos[0].is_finite() || !v.pos[1].is_finite() || !v.pos[2].is_finite() {
                return Err(RoadMeshError::NonFiniteOutput);
            }
            out.positions.push(v.pos);
            out.normals.push(v.normal);
            out.uvs.push(v.uv);
        }
        for i in 1..(poly.len() - 1) {
            let i0 = base;
            let i1 = base + i as u32;
            let i2 = base + i as u32 + 1;
            let pa = out.positions[i0 as usize];
            let pb = out.positions[i1 as usize];
            let pc = out.positions[i2 as usize];
            let cross = (pb[0] - pa[0]) * (pc[2] - pa[2]) - (pb[2] - pa[2]) * (pc[0] - pa[0]);
            if cross.abs() < 1e-12 {
                continue;
            }
            out.indices.extend_from_slice(&[i0, i1, i2]);
        }
    }
    Ok(out)
}

#[derive(Clone, Copy)]
struct Vertex {
    pos: [f32; 3],
    normal: [f32; 3],
    uv: [f32; 2],
}

fn clip_poly_xz(
    input: Vec<Vertex>,
    inside: impl Fn(f32, f32) -> bool,
    intersect: impl Fn(Vertex, Vertex) -> Vertex,
) -> Vec<Vertex> {
    if input.is_empty() {
        return input;
    }
    let mut output = Vec::with_capacity(input.len() + 2);
    for i in 0..input.len() {
        let cur = input[i];
        let prev = input[(i + input.len() - 1) % input.len()];
        let cur_in = inside(cur.pos[0], cur.pos[2]);
        let prev_in = inside(prev.pos[0], prev.pos[2]);
        if cur_in {
            if !prev_in {
                output.push(intersect(prev, cur));
            }
            output.push(cur);
        } else if prev_in {
            output.push(intersect(prev, cur));
        }
    }
    output
}

fn intersect_x(a: Vertex, b: Vertex, x: f32) -> Vertex {
    let dx = b.pos[0] - a.pos[0];
    let t = if dx.abs() < 1e-12 {
        0.0
    } else {
        ((x - a.pos[0]) / dx).clamp(0.0, 1.0)
    };
    lerp_vertex(a, b, t)
}

fn intersect_z(a: Vertex, b: Vertex, z: f32) -> Vertex {
    let dz = b.pos[2] - a.pos[2];
    let t = if dz.abs() < 1e-12 {
        0.0
    } else {
        ((z - a.pos[2]) / dz).clamp(0.0, 1.0)
    };
    lerp_vertex(a, b, t)
}

fn lerp_vertex(a: Vertex, b: Vertex, t: f32) -> Vertex {
    Vertex {
        pos: [
            a.pos[0] + (b.pos[0] - a.pos[0]) * t,
            a.pos[1] + (b.pos[1] - a.pos[1]) * t,
            a.pos[2] + (b.pos[2] - a.pos[2]) * t,
        ],
        normal: [
            a.normal[0] + (b.normal[0] - a.normal[0]) * t,
            a.normal[1] + (b.normal[1] - a.normal[1]) * t,
            a.normal[2] + (b.normal[2] - a.normal[2]) * t,
        ],
        uv: [
            a.uv[0] + (b.uv[0] - a.uv[0]) * t,
            a.uv[1] + (b.uv[1] - a.uv[1]) * t,
        ],
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use game_shared::RoadSurface;

    fn quad_mesh(min_x: f32, max_x: f32, min_z: f32, max_z: f32) -> CpuRoadMesh {
        let mut m = CpuRoadMesh::new(RoadSurface::Asphalt);
        m.positions = vec![
            [min_x, 0.02, min_z],
            [max_x, 0.02, min_z],
            [max_x, 0.02, max_z],
            [min_x, 0.02, max_z],
        ];
        m.normals = vec![[0.0, 1.0, 0.0]; 4];
        m.uvs = vec![[0.0, 0.0], [1.0, 0.0], [1.0, 1.0], [0.0, 1.0]];
        m.indices = vec![0, 1, 2, 0, 2, 3];
        m
    }

    #[test]
    fn clip_fully_inside_keeps_area() {
        let mesh = quad_mesh(1.0, 3.0, 1.0, 3.0);
        let rect = ChunkClipRect {
            min_x: 0.0,
            max_x: 16.0,
            min_z: 0.0,
            max_z: 16.0,
        };
        let clipped = clip_mesh_to_rect(&mesh, rect).unwrap();
        assert!(!clipped.indices.is_empty());
        for p in &clipped.positions {
            assert!(rect.contains_xz(p[0], p[2]));
        }
    }

    #[test]
    fn clip_crossing_boundary_stays_inside() {
        let mesh = quad_mesh(-2.0, 4.0, 1.0, 3.0);
        let rect = ChunkClipRect {
            min_x: 0.0,
            max_x: 16.0,
            min_z: 0.0,
            max_z: 16.0,
        };
        let clipped = clip_mesh_to_rect(&mesh, rect).unwrap();
        assert!(!clipped.indices.is_empty());
        for p in &clipped.positions {
            assert!(p[0] >= rect.min_x - 1e-4 && p[0] <= rect.max_x + 1e-4);
            assert!(p[2] >= rect.min_z - 1e-4 && p[2] <= rect.max_z + 1e-4);
        }
        for tri in clipped.indices.chunks_exact(3) {
            let a = clipped.positions[tri[0] as usize];
            let b = clipped.positions[tri[1] as usize];
            let c = clipped.positions[tri[2] as usize];
            let cross = (b[0] - a[0]) * (c[2] - a[2]) - (b[2] - a[2]) * (c[0] - a[0]);
            assert!(cross.abs() > 1e-12);
        }
    }

    #[test]
    fn clip_fully_outside_empty() {
        let mesh = quad_mesh(20.0, 24.0, 20.0, 24.0);
        let rect = ChunkClipRect {
            min_x: 0.0,
            max_x: 16.0,
            min_z: 0.0,
            max_z: 16.0,
        };
        let clipped = clip_mesh_to_rect(&mesh, rect).unwrap();
        assert!(clipped.indices.is_empty());
    }
}
