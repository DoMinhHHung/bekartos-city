use super::builder::{CpuRoadMesh, RoadMeshError, RoadMeshLimits};

#[derive(Clone, Copy, Debug)]
pub struct ChunkClipRect {
    pub min_x: f32,
    pub max_x: f32,
    pub min_z: f32,
    pub max_z: f32,
}

impl ChunkClipRect {
    #[cfg(test)]
    pub fn contains_xz(&self, x: f32, z: f32) -> bool {
        x >= self.min_x && x <= self.max_x && z >= self.min_z && z <= self.max_z
    }
}

pub fn clip_mesh_to_rect(
    mesh: &CpuRoadMesh,
    rect: ChunkClipRect,
) -> Result<CpuRoadMesh, RoadMeshError> {
    let limits = RoadMeshLimits::default();
    clip_mesh_to_rect_with_limits(mesh, rect, &limits)
}

pub fn clip_mesh_to_rect_with_limits(
    mesh: &CpuRoadMesh,
    rect: ChunkClipRect,
    limits: &RoadMeshLimits,
) -> Result<CpuRoadMesh, RoadMeshError> {
    if !rect.min_x.is_finite()
        || !rect.max_x.is_finite()
        || !rect.min_z.is_finite()
        || !rect.max_z.is_finite()
        || rect.min_x >= rect.max_x
        || rect.min_z >= rect.max_z
        || !mesh.indices.len().is_multiple_of(3)
        || mesh.positions.len() != mesh.normals.len()
        || mesh.positions.len() != mesh.uvs.len()
        || limits.max_vertices == 0
        || limits.max_vertices > u32::MAX as usize
        || limits.max_indices == 0
    {
        return Err(RoadMeshError::InvalidOptions);
    }

    // Validate once and compute the full layer bounds. Most mesh layers belong to
    // one chunk, so the common path can bypass per-triangle polygon clipping.
    let mut bounds = [
        f32::INFINITY,
        f32::NEG_INFINITY,
        f32::INFINITY,
        f32::NEG_INFINITY,
    ];
    for ((position, normal), uv) in mesh.positions.iter().zip(&mesh.normals).zip(&mesh.uvs) {
        if !position.iter().all(|value| value.is_finite())
            || !normal.iter().all(|value| value.is_finite())
            || !uv.iter().all(|value| value.is_finite())
        {
            return Err(RoadMeshError::NonFiniteOutput);
        }
        bounds[0] = bounds[0].min(position[0]);
        bounds[1] = bounds[1].max(position[0]);
        bounds[2] = bounds[2].min(position[2]);
        bounds[3] = bounds[3].max(position[2]);
    }
    for tri in mesh.indices.as_chunks::<3>().0 {
        if tri[0] == tri[1] || tri[1] == tri[2] || tri[0] == tri[2] {
            return Err(RoadMeshError::DegenerateTriangle);
        }
        for &index in tri {
            if usize::try_from(index).map_or(true, |index| index >= mesh.positions.len()) {
                return Err(RoadMeshError::DegenerateTriangle);
            }
        }
    }

    let mut out = CpuRoadMesh::new(mesh.surface);
    if mesh.indices.is_empty() || mesh.positions.is_empty() {
        return Ok(out);
    }
    if mesh.positions.len() > limits.max_vertices || mesh.indices.len() > limits.max_indices {
        return Err(RoadMeshError::BudgetExceeded);
    }
    if bounds[0] >= rect.min_x
        && bounds[1] <= rect.max_x
        && bounds[2] >= rect.min_z
        && bounds[3] <= rect.max_z
    {
        return Ok(mesh.clone());
    }

    out.positions
        .reserve(mesh.positions.len().min(limits.max_vertices));
    out.normals
        .reserve(mesh.normals.len().min(limits.max_vertices));
    out.uvs.reserve(mesh.uvs.len().min(limits.max_vertices));
    out.indices
        .reserve(mesh.indices.len().min(limits.max_indices));

    // Reuse both clipping buffers across triangles. No per-triangle Vec allocation.
    let mut polygon = Vec::with_capacity(8);
    let mut scratch = Vec::with_capacity(8);
    for tri in mesh.indices.as_chunks::<3>().0 {
        let indices = [
            usize::try_from(tri[0]).map_err(|_| RoadMeshError::DegenerateTriangle)?,
            usize::try_from(tri[1]).map_err(|_| RoadMeshError::DegenerateTriangle)?,
            usize::try_from(tri[2]).map_err(|_| RoadMeshError::DegenerateTriangle)?,
        ];
        let positions = [
            mesh.positions[indices[0]],
            mesh.positions[indices[1]],
            mesh.positions[indices[2]],
        ];
        let min_x = positions.iter().map(|p| p[0]).fold(f32::INFINITY, f32::min);
        let max_x = positions
            .iter()
            .map(|p| p[0])
            .fold(f32::NEG_INFINITY, f32::max);
        let min_z = positions.iter().map(|p| p[2]).fold(f32::INFINITY, f32::min);
        let max_z = positions
            .iter()
            .map(|p| p[2])
            .fold(f32::NEG_INFINITY, f32::max);
        if max_x < rect.min_x || min_x > rect.max_x || max_z < rect.min_z || min_z > rect.max_z {
            continue;
        }

        let wholly_inside = positions.iter().all(|p| {
            p[0] >= rect.min_x && p[0] <= rect.max_x && p[2] >= rect.min_z && p[2] <= rect.max_z
        });
        if wholly_inside {
            let next_vertices = out
                .positions
                .len()
                .checked_add(3)
                .ok_or(RoadMeshError::ArithmeticOverflow)?;
            let next_indices = out
                .indices
                .len()
                .checked_add(3)
                .ok_or(RoadMeshError::ArithmeticOverflow)?;
            if next_vertices > limits.max_vertices || next_indices > limits.max_indices {
                return Err(RoadMeshError::BudgetExceeded);
            }
            let base =
                u32::try_from(out.positions.len()).map_err(|_| RoadMeshError::BudgetExceeded)?;
            for index in indices {
                out.positions.push(mesh.positions[index]);
                out.normals.push(mesh.normals[index]);
                out.uvs.push(mesh.uvs[index]);
            }
            out.indices.extend_from_slice(&[base, base + 1, base + 2]);
            continue;
        }

        polygon.clear();
        for index in indices {
            polygon.push(Vertex {
                pos: mesh.positions[index],
                normal: mesh.normals[index],
                uv: mesh.uvs[index],
            });
        }

        clip_poly_xz_into(
            &polygon,
            &mut scratch,
            |x, _| x >= rect.min_x,
            |a, b| intersect_x(a, b, rect.min_x),
        );
        std::mem::swap(&mut polygon, &mut scratch);
        clip_poly_xz_into(
            &polygon,
            &mut scratch,
            |x, _| x <= rect.max_x,
            |a, b| intersect_x(a, b, rect.max_x),
        );
        std::mem::swap(&mut polygon, &mut scratch);
        clip_poly_xz_into(
            &polygon,
            &mut scratch,
            |_, z| z >= rect.min_z,
            |a, b| intersect_z(a, b, rect.min_z),
        );
        std::mem::swap(&mut polygon, &mut scratch);
        clip_poly_xz_into(
            &polygon,
            &mut scratch,
            |_, z| z <= rect.max_z,
            |a, b| intersect_z(a, b, rect.max_z),
        );
        std::mem::swap(&mut polygon, &mut scratch);
        if polygon.len() < 3 {
            continue;
        }

        let mut added_indices = 0usize;
        for index in 1..(polygon.len() - 1) {
            let a = polygon[0].pos;
            let b = polygon[index].pos;
            let c = polygon[index + 1].pos;
            let up_cross = (b[2] - a[2]) * (c[0] - a[0]) - (b[0] - a[0]) * (c[2] - a[2]);
            if !up_cross.is_finite() {
                return Err(RoadMeshError::NonFiniteOutput);
            }
            if up_cross.abs() > 1e-10 {
                added_indices = added_indices
                    .checked_add(3)
                    .ok_or(RoadMeshError::ArithmeticOverflow)?;
            }
        }
        if added_indices == 0 {
            continue;
        }

        let next_vertices = out
            .positions
            .len()
            .checked_add(polygon.len())
            .ok_or(RoadMeshError::ArithmeticOverflow)?;
        let next_indices = out
            .indices
            .len()
            .checked_add(added_indices)
            .ok_or(RoadMeshError::ArithmeticOverflow)?;
        if next_vertices > limits.max_vertices || next_indices > limits.max_indices {
            return Err(RoadMeshError::BudgetExceeded);
        }
        let base = u32::try_from(out.positions.len()).map_err(|_| RoadMeshError::BudgetExceeded)?;
        for vertex in &polygon {
            out.positions.push(vertex.pos);
            out.normals.push(vertex.normal);
            out.uvs.push(vertex.uv);
        }
        for index in 1..(polygon.len() - 1) {
            let a = polygon[0].pos;
            let b = polygon[index].pos;
            let c = polygon[index + 1].pos;
            let up_cross = (b[2] - a[2]) * (c[0] - a[0]) - (b[0] - a[0]) * (c[2] - a[2]);
            if up_cross.abs() <= 1e-10 {
                continue;
            }
            let second = base + u32::try_from(index).map_err(|_| RoadMeshError::BudgetExceeded)?;
            let third =
                base + u32::try_from(index + 1).map_err(|_| RoadMeshError::BudgetExceeded)?;
            if up_cross > 0.0 {
                out.indices.extend_from_slice(&[base, second, third]);
            } else {
                out.indices.extend_from_slice(&[base, third, second]);
            }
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

fn clip_poly_xz_into(
    input: &[Vertex],
    output: &mut Vec<Vertex>,
    inside: impl Fn(f32, f32) -> bool,
    intersect: impl Fn(Vertex, Vertex) -> Vertex,
) {
    output.clear();
    if input.is_empty() {
        return;
    }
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

fn normalize_normal(normal: [f32; 3]) -> [f32; 3] {
    let length_squared = normal[0] * normal[0] + normal[1] * normal[1] + normal[2] * normal[2];
    if length_squared > 1e-12 && length_squared.is_finite() {
        let inverse = length_squared.sqrt().recip();
        [
            normal[0] * inverse,
            normal[1] * inverse,
            normal[2] * inverse,
        ]
    } else {
        [0.0, 1.0, 0.0]
    }
}

fn lerp_vertex(a: Vertex, b: Vertex, t: f32) -> Vertex {
    Vertex {
        pos: [
            a.pos[0] + (b.pos[0] - a.pos[0]) * t,
            a.pos[1] + (b.pos[1] - a.pos[1]) * t,
            a.pos[2] + (b.pos[2] - a.pos[2]) * t,
        ],
        normal: normalize_normal([
            a.normal[0] + (b.normal[0] - a.normal[0]) * t,
            a.normal[1] + (b.normal[1] - a.normal[1]) * t,
            a.normal[2] + (b.normal[2] - a.normal[2]) * t,
        ]),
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
        for &[a_index, b_index, c_index] in clipped.indices.as_chunks::<3>().0 {
            let a = clipped.positions[a_index as usize];
            let b = clipped.positions[b_index as usize];
            let c = clipped.positions[c_index as usize];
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
