//! CPU-side deterministic road mesh generation (P03-T02C C1).

use game_shared::{
    RoadPoint, RoadPolyline, RoadProfile, RoadSurface, TransitWay, ROAD_GEOMETRY_QUANTA_PER_TILE,
};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct RoadMeshLimits {
    pub max_polyline_points: usize,
    pub max_vertices: usize,
    pub max_indices: usize,
    pub miter_limit: f32,
}

impl Default for RoadMeshLimits {
    fn default() -> Self {
        Self {
            max_polyline_points: 512,
            max_vertices: 65_536,
            max_indices: 262_144,
            miter_limit: 2.5,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum RoadMeshError {
    EmptyPolyline,
    TooManyPoints,
    DegenerateSegment,
    BudgetExceeded,
    ArithmeticOverflow,
    InvalidProfileWidth,
    NonFiniteOutput,
    DegenerateTriangle,
    InvalidJunction,
}

impl std::fmt::Display for RoadMeshError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "{self:?}")
    }
}

impl std::error::Error for RoadMeshError {}

#[derive(Clone, Copy, Debug)]
pub struct MapCoordContext {
    pub tile_size_meters: f32,
    pub half_width_tiles: f32,
    pub half_height_tiles: f32,
    pub chunk_origin_quanta: (i64, i64),
}

impl MapCoordContext {
    pub fn infinite(tile_size_meters: f32) -> Self {
        Self {
            tile_size_meters,
            half_width_tiles: 0.0,
            half_height_tiles: 0.0,
            chunk_origin_quanta: (0, 0),
        }
    }

    pub fn finite(tile_size_meters: f32, width_tiles: usize, height_tiles: usize) -> Self {
        Self {
            tile_size_meters,
            half_width_tiles: width_tiles as f32 * 0.5,
            half_height_tiles: height_tiles as f32 * 0.5,
            chunk_origin_quanta: (0, 0),
        }
    }

    pub fn with_chunk_origin_quanta(mut self, qx: i64, qy: i64) -> Self {
        self.chunk_origin_quanta = (qx, qy);
        self
    }

    /// Integer quanta - finite origin - chunk origin, then f32 meters, then world -Z.
    #[inline]
    pub fn point_to_local_world(&self, p: RoadPoint) -> Result<[f32; 3], RoadMeshError> {
        let q = ROAD_GEOMETRY_QUANTA_PER_TILE;
        let finite_ox = (self.half_width_tiles * q as f32).round() as i64;
        let finite_oy = (self.half_height_tiles * q as f32).round() as i64;
        let x1 = p.x().checked_sub(finite_ox).ok_or(RoadMeshError::ArithmeticOverflow)?;
        let y1 = p.y().checked_sub(finite_oy).ok_or(RoadMeshError::ArithmeticOverflow)?;
        let dx = x1
            .checked_sub(self.chunk_origin_quanta.0)
            .ok_or(RoadMeshError::ArithmeticOverflow)?;
        let dy = y1
            .checked_sub(self.chunk_origin_quanta.1)
            .ok_or(RoadMeshError::ArithmeticOverflow)?;
        let map_x = (dx as f32 / q as f32 + 0.5) * self.tile_size_meters;
        let map_y = (dy as f32 / q as f32 + 0.5) * self.tile_size_meters;
        if !map_x.is_finite() || !map_y.is_finite() {
            return Err(RoadMeshError::NonFiniteOutput);
        }
        Ok([map_x, 0.0, -map_y])
    }
}

#[derive(Clone, Copy, Debug)]
pub struct BuildOptions {
    pub limits: RoadMeshLimits,
    pub surface_height: f32,
    pub marking_height: f32,
}

impl Default for BuildOptions {
    fn default() -> Self {
        Self {
            limits: RoadMeshLimits::default(),
            surface_height: 0.02,
            marking_height: 0.025,
        }
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct CpuRoadMesh {
    pub positions: Vec<[f32; 3]>,
    pub normals: Vec<[f32; 3]>,
    pub uvs: Vec<[f32; 2]>,
    pub indices: Vec<u32>,
    pub surface: RoadSurface,
}

impl CpuRoadMesh {
    pub fn new(surface: RoadSurface) -> Self {
        Self {
            positions: Vec::new(),
            normals: Vec::new(),
            uvs: Vec::new(),
            indices: Vec::new(),
            surface,
        }
    }
}

#[derive(Clone, Copy, Debug)]
struct Band {
    left: f32,
    right: f32,
}

struct CrossSectionLayout {
    surface_bands: Vec<Band>,
    marking_bands: Vec<Band>,
    left_extent: f32,
    right_extent: f32,
}

impl CrossSectionLayout {
    fn from_profile(profile: &RoadProfile) -> Result<Self, RoadMeshError> {
        let cs = profile.cross_section;
        let mm = |v: u32| v as f32 / 1000.0;
        let motor_lane = mm(cs.motor_lane_width_mm);
        let median = mm(cs.median_mm);
        let ped = mm(cs.pedestrian_path_width_mm);
        let tram_track = mm(cs.tram_track_width_mm);
        let expected_total = mm(cs.total_width_mm);
        let component = cs
            .component_sum(profile.lanes, profile.transit)
            .ok_or(RoadMeshError::ArithmeticOverflow)? as f32
            / 1000.0;
        if (component - expected_total).abs() > 1e-4 {
            return Err(RoadMeshError::InvalidProfileWidth);
        }

        let mut surface = Vec::new();
        let mut markings = Vec::new();

        let (mut left_extent, mut right_extent) = if profile.lanes.is_non_motorized() {
            let mut half = 0.0_f32;
            if ped > 0.0 {
                surface.push(Band {
                    left: -ped * 0.5,
                    right: ped * 0.5,
                });
                half = half.max(ped * 0.5);
            }
            if matches!(profile.transit, TransitWay::TramTracks { .. }) {
                let total_tram = tram_track * profile.transit.track_count() as f32;
                if total_tram > 0.0 {
                    surface.push(Band {
                        left: -total_tram * 0.5,
                        right: total_tram * 0.5,
                    });
                    half = half.max(total_tram * 0.5);
                }
            }
            (half, -half)
        } else if profile.lanes.is_one_way() {
            let n = profile.lanes.forward.max(profile.lanes.reverse) as f32;
            let w = motor_lane * n;
            surface.push(Band {
                left: -w * 0.5,
                right: w * 0.5,
            });
            for i in 1..(n as u32) {
                let offset = -w * 0.5 + motor_lane * i as f32;
                markings.push(Band {
                    left: offset - 0.03,
                    right: offset + 0.03,
                });
            }
            (w * 0.5, -w * 0.5)
        } else {
            let fwd_w = motor_lane * profile.lanes.forward as f32;
            let rev_w = motor_lane * profile.lanes.reverse as f32;
            let le = median * 0.5 + fwd_w;
            let re = -(median * 0.5 + rev_w);
            surface.push(Band {
                left: re,
                right: -median * 0.5,
            });
            if median > 0.0 {
                surface.push(Band {
                    left: -median * 0.5,
                    right: median * 0.5,
                });
            } else {
                markings.push(Band {
                    left: -0.04,
                    right: 0.04,
                });
            }
            surface.push(Band {
                left: median * 0.5,
                right: le,
            });
            for i in 1..profile.lanes.forward {
                let offset = median * 0.5 + motor_lane * i as f32;
                markings.push(Band {
                    left: offset - 0.03,
                    right: offset + 0.03,
                });
            }
            for i in 1..profile.lanes.reverse {
                let offset = -(median * 0.5 + motor_lane * i as f32);
                markings.push(Band {
                    left: offset - 0.03,
                    right: offset + 0.03,
                });
            }
            (le, re)
        };

        if matches!(profile.transit, TransitWay::TramTracks { .. }) {
            let track_count = profile.transit.track_count();
            let total_tram = tram_track * track_count as f32;
            let rail_half = 0.04_f32;
            let rail_inset = 0.12_f32.min(tram_track * 0.25);
            for i in 0..track_count {
                let track_center = -total_tram * 0.5 + tram_track * (i as f32 + 0.5);
                let left_rail = track_center - tram_track * 0.5 + rail_inset;
                let right_rail = track_center + tram_track * 0.5 - rail_inset;
                markings.push(Band {
                    left: left_rail - rail_half,
                    right: left_rail + rail_half,
                });
                markings.push(Band {
                    left: right_rail - rail_half,
                    right: right_rail + rail_half,
                });
            }
        }

        let push_left = |bands: &mut Vec<Band>, extent: &mut f32, w: f32| {
            if w > 0.0 {
                bands.push(Band {
                    left: *extent,
                    right: *extent + w,
                });
                *extent += w;
            }
        };
        let push_right = |bands: &mut Vec<Band>, extent: &mut f32, w: f32| {
            if w > 0.0 {
                bands.push(Band {
                    left: *extent - w,
                    right: *extent,
                });
                *extent -= w;
            }
        };

        push_left(&mut surface, &mut left_extent, mm(cs.shoulder_left_mm));
        push_right(&mut surface, &mut right_extent, mm(cs.shoulder_right_mm));
        push_left(&mut surface, &mut left_extent, mm(cs.parking_left_mm));
        push_right(&mut surface, &mut right_extent, mm(cs.parking_right_mm));
        if mm(cs.bike_left_mm) > 0.0 {
            markings.push(Band {
                left: left_extent - 0.02,
                right: left_extent + 0.02,
            });
        }
        if mm(cs.bike_right_mm) > 0.0 {
            markings.push(Band {
                left: right_extent - 0.02,
                right: right_extent + 0.02,
            });
        }
        push_left(&mut surface, &mut left_extent, mm(cs.bike_left_mm));
        push_right(&mut surface, &mut right_extent, mm(cs.bike_right_mm));
        push_left(&mut surface, &mut left_extent, mm(cs.sidewalk_left_mm));
        push_right(&mut surface, &mut right_extent, mm(cs.sidewalk_right_mm));
        push_left(&mut surface, &mut left_extent, mm(cs.verge_left_mm));
        push_right(&mut surface, &mut right_extent, mm(cs.verge_right_mm));

        let span = left_extent - right_extent;
        if (span - expected_total).abs() > 1e-3 {
            return Err(RoadMeshError::InvalidProfileWidth);
        }
        surface.retain(|b| (b.right - b.left).abs() > 1e-6);
        markings.retain(|b| (b.right - b.left).abs() > 1e-6);
        Ok(Self {
            surface_bands: surface,
            marking_bands: markings,
            left_extent,
            right_extent,
        })
    }
}

#[derive(Clone, Copy, Debug)]
struct Frame {
    pos: [f32; 3],
    left: [f32; 3],
    miter_scale: f32,
}

fn sample_frames(
    points: &[RoadPoint],
    coords: &MapCoordContext,
    miter_limit: f32,
) -> Result<Vec<Frame>, RoadMeshError> {
    let mut unique: Vec<RoadPoint> = Vec::with_capacity(points.len());
    for p in points {
        if unique.last().copied() != Some(*p) {
            unique.push(*p);
        }
    }
    if unique.len() < 2 {
        return Err(RoadMeshError::DegenerateSegment);
    }
    let mut world = Vec::with_capacity(unique.len());
    for p in &unique {
        world.push(coords.point_to_local_world(*p)?);
    }
    let n = world.len();
    let mut tangents = Vec::with_capacity(n);
    for i in 0..n {
        let (dx, dz) = if i + 1 < n {
            (world[i + 1][0] - world[i][0], world[i + 1][2] - world[i][2])
        } else {
            (world[i][0] - world[i - 1][0], world[i][2] - world[i - 1][2])
        };
        let len = (dx * dx + dz * dz).sqrt();
        if len < 1e-8 {
            return Err(RoadMeshError::DegenerateSegment);
        }
        tangents.push([dx / len, 0.0, dz / len]);
    }
    let mut frames = Vec::with_capacity(n);
    for i in 0..n {
        let t_prev = if i == 0 { tangents[0] } else { tangents[i - 1] };
        let t_next = tangents[i];
        let n0 = [-t_prev[2], 0.0, t_prev[0]];
        let n1 = [-t_next[2], 0.0, t_next[0]];
        let mx = n0[0] + n1[0];
        let mz = n0[2] + n1[2];
        let mlen = (mx * mx + mz * mz).sqrt();
        let (left, scale) = if mlen < 1e-6 {
            (n1, 1.0)
        } else {
            let lx = mx / mlen;
            let lz = mz / mlen;
            let cos_half = lx * n1[0] + lz * n1[2];
            if cos_half.abs() < 1e-4 {
                (n1, 1.0)
            } else {
                let s = 1.0 / cos_half;
                if s.abs() > miter_limit {
                    (n1, 1.0)
                } else {
                    ([lx, 0.0, lz], s)
                }
            }
        };
        frames.push(Frame {
            pos: world[i],
            left,
            miter_scale: scale,
        });
    }
    Ok(frames)
}

fn extrude_band_joined(
    mesh: &mut CpuRoadMesh,
    frames: &[Frame],
    left_offset: f32,
    right_offset: f32,
    height: f32,
    limits: &RoadMeshLimits,
) -> Result<(), RoadMeshError> {
    if frames.len() < 2 {
        return Ok(());
    }
    let n = frames.len();
    if mesh.positions.len() + n * 2 > limits.max_vertices {
        return Err(RoadMeshError::BudgetExceeded);
    }
    if mesh.indices.len() + (n - 1) * 6 > limits.max_indices {
        return Err(RoadMeshError::BudgetExceeded);
    }
    let base = mesh.positions.len() as u32;
    for (i, frame) in frames.iter().enumerate() {
        let s = frame.miter_scale;
        let lo = left_offset * s;
        let ro = right_offset * s;
        let left_pos = [
            frame.pos[0] + frame.left[0] * lo,
            height,
            frame.pos[2] + frame.left[2] * lo,
        ];
        let right_pos = [
            frame.pos[0] + frame.left[0] * ro,
            height,
            frame.pos[2] + frame.left[2] * ro,
        ];
        for c in [
            left_pos[0],
            left_pos[1],
            left_pos[2],
            right_pos[0],
            right_pos[1],
            right_pos[2],
        ] {
            if !c.is_finite() {
                return Err(RoadMeshError::NonFiniteOutput);
            }
        }
        mesh.positions.push(left_pos);
        mesh.positions.push(right_pos);
        mesh.normals.push([0.0, 1.0, 0.0]);
        mesh.normals.push([0.0, 1.0, 0.0]);
        mesh.uvs.push([i as f32, 0.0]);
        mesh.uvs.push([i as f32, 1.0]);
    }
    for i in 0..(n - 1) {
        let i0 = base + (i as u32) * 2;
        mesh.indices
            .extend_from_slice(&[i0, i0 + 2, i0 + 1, i0 + 1, i0 + 2, i0 + 3]);
    }
    Ok(())
}

fn add_end_cap(
    mesh: &mut CpuRoadMesh,
    frame: &Frame,
    left_extent: f32,
    right_extent: f32,
    height: f32,
    is_start: bool,
    limits: &RoadMeshLimits,
) -> Result<(), RoadMeshError> {
    if mesh.positions.len() + 4 > limits.max_vertices || mesh.indices.len() + 6 > limits.max_indices
    {
        return Err(RoadMeshError::BudgetExceeded);
    }
    let tx = if is_start {
        frame.left[2]
    } else {
        -frame.left[2]
    };
    let tz = if is_start {
        -frame.left[0]
    } else {
        frame.left[0]
    };
    let depth = 0.08_f32;
    let l0 = [
        frame.pos[0] + frame.left[0] * left_extent,
        height,
        frame.pos[2] + frame.left[2] * left_extent,
    ];
    let r0 = [
        frame.pos[0] + frame.left[0] * right_extent,
        height,
        frame.pos[2] + frame.left[2] * right_extent,
    ];
    let l1 = [l0[0] + tx * depth, height, l0[2] + tz * depth];
    let r1 = [r0[0] + tx * depth, height, r0[2] + tz * depth];
    let base = mesh.positions.len() as u32;
    mesh.positions.extend_from_slice(&[l0, r0, l1, r1]);
    mesh.normals.extend_from_slice(&[[0.0, 1.0, 0.0]; 4]);
    mesh.uvs
        .extend_from_slice(&[[0.0, 0.0], [1.0, 0.0], [0.0, 1.0], [1.0, 1.0]]);
    mesh.indices
        .extend_from_slice(&[base, base + 2, base + 1, base + 1, base + 2, base + 3]);
    Ok(())
}

fn validate_mesh(mesh: &CpuRoadMesh) -> Result<(), RoadMeshError> {
    for p in &mesh.positions {
        if !p[0].is_finite() || !p[1].is_finite() || !p[2].is_finite() {
            return Err(RoadMeshError::NonFiniteOutput);
        }
    }
    for n in &mesh.normals {
        if !n[0].is_finite() || !n[1].is_finite() || !n[2].is_finite() {
            return Err(RoadMeshError::NonFiniteOutput);
        }
    }
    let vcount = mesh.positions.len() as u32;
    if mesh.indices.len() % 3 != 0 {
        return Err(RoadMeshError::DegenerateTriangle);
    }
    for tri in mesh.indices.chunks_exact(3) {
        let (a, b, c) = (tri[0], tri[1], tri[2]);
        if a >= vcount || b >= vcount || c >= vcount || a == b || b == c || a == c {
            return Err(RoadMeshError::DegenerateTriangle);
        }
        let pa = mesh.positions[a as usize];
        let pb = mesh.positions[b as usize];
        let pc = mesh.positions[c as usize];
        let cross = (pb[0] - pa[0]) * (pc[2] - pa[2]) - (pb[2] - pa[2]) * (pc[0] - pa[0]);
        if cross.abs() < 1e-12 {
            return Err(RoadMeshError::DegenerateTriangle);
        }
    }
    Ok(())
}

pub fn build_road_mesh(
    polyline: &RoadPolyline,
    profile: &RoadProfile,
    coords: MapCoordContext,
    options: BuildOptions,
) -> Result<CpuRoadMesh, RoadMeshError> {
    let points = polyline.points();
    if points.len() < 2 {
        return Err(RoadMeshError::EmptyPolyline);
    }
    if points.len() > options.limits.max_polyline_points {
        return Err(RoadMeshError::TooManyPoints);
    }
    let layout = CrossSectionLayout::from_profile(profile)?;
    let frames = sample_frames(points, &coords, options.limits.miter_limit)?;
    let mut mesh = CpuRoadMesh::new(profile.surface);
    for band in &layout.surface_bands {
        extrude_band_joined(
            &mut mesh,
            &frames,
            band.left,
            band.right,
            options.surface_height,
            &options.limits,
        )?;
    }
    for band in &layout.marking_bands {
        extrude_band_joined(
            &mut mesh,
            &frames,
            band.left,
            band.right,
            options.marking_height,
            &options.limits,
        )?;
    }
    if let (Some(first), Some(last)) = (frames.first(), frames.last()) {
        add_end_cap(
            &mut mesh,
            first,
            layout.left_extent,
            layout.right_extent,
            options.surface_height,
            true,
            &options.limits,
        )?;
        add_end_cap(
            &mut mesh,
            last,
            layout.left_extent,
            layout.right_extent,
            options.surface_height,
            false,
            &options.limits,
        )?;
    }
    validate_mesh(&mesh)?;
    Ok(mesh)
}

#[derive(Clone, Copy, Debug)]
pub struct JunctionArm {
    pub direction_map_xy: (f32, f32),
    pub half_width_m: f32,
}

pub fn build_junction_patch(
    center_local: [f32; 3],
    arms: &[JunctionArm],
    surface: RoadSurface,
    height: f32,
    limits: &RoadMeshLimits,
) -> Result<CpuRoadMesh, RoadMeshError> {
    if !(3..=8).contains(&arms.len()) {
        return Err(RoadMeshError::InvalidJunction);
    }
    for arm in arms {
        if !arm.direction_map_xy.0.is_finite()
            || !arm.direction_map_xy.1.is_finite()
            || arm.half_width_m <= 0.0
            || !arm.half_width_m.is_finite()
        {
            return Err(RoadMeshError::InvalidJunction);
        }
    }
    let mut sorted: Vec<(f32, JunctionArm)> = arms
        .iter()
        .copied()
        .map(|a| (a.direction_map_xy.1.atan2(a.direction_map_xy.0), a))
        .collect();
    sorted.sort_by(|a, b| a.0.partial_cmp(&b.0).unwrap_or(std::cmp::Ordering::Equal));
    let n = sorted.len();
    if 1 + n * 2 > limits.max_vertices || n * 3 > limits.max_indices {
        return Err(RoadMeshError::BudgetExceeded);
    }
    let mut mesh = CpuRoadMesh::new(surface);
    mesh.positions
        .push([center_local[0], height, center_local[2]]);
    mesh.normals.push([0.0, 1.0, 0.0]);
    mesh.uvs.push([0.5, 0.5]);
    for (angle, arm) in &sorted {
        let dir_x = angle.cos();
        let dir_y = angle.sin();
        let along = [dir_x, 0.0, -dir_y];
        let left = [-dir_y, 0.0, -dir_x];
        let throat = 0.35_f32.max(arm.half_width_m * 0.4);
        let cx = center_local[0] + along[0] * throat;
        let cz = center_local[2] + along[2] * throat;
        let hw = arm.half_width_m;
        mesh.positions
            .push([cx + left[0] * hw, height, cz + left[2] * hw]);
        mesh.positions
            .push([cx - left[0] * hw, height, cz - left[2] * hw]);
        mesh.normals.push([0.0, 1.0, 0.0]);
        mesh.normals.push([0.0, 1.0, 0.0]);
        mesh.uvs.push([0.0, 0.0]);
        mesh.uvs.push([1.0, 0.0]);
    }
    for i in 0..n {
        let right = 1 + (i as u32) * 2 + 1;
        let next_left = 1 + (((i + 1) % n) as u32) * 2;
        mesh.indices.extend_from_slice(&[0, right, next_left]);
    }
    validate_mesh(&mesh)?;
    Ok(mesh)
}

#[cfg(test)]
mod tests {
    use super::*;
    use game_shared::{profile_ids, RoadPoint, RoadPolyline, RoadProfileCatalog};

    fn catalog_profile(id: game_shared::RoadProfileId) -> &'static RoadProfile {
        RoadProfileCatalog::builtin()
            .get(id)
            .expect("built-in profile")
    }

    fn line_polyline(a: (i64, i64), b: (i64, i64)) -> RoadPolyline {
        RoadPolyline::new(vec![
            RoadPoint::new(a.0, a.1).unwrap(),
            RoadPoint::new(b.0, b.1).unwrap(),
        ])
        .unwrap()
    }

    fn default_coords() -> MapCoordContext {
        MapCoordContext::infinite(16.0)
    }

    #[test]
    fn vertices_finite_indices_valid() {
        let mesh = build_road_mesh(
            &line_polyline((0, 0), (256, 0)),
            catalog_profile(profile_ids::SMALL_TWO_LANE_TWO_WAY),
            default_coords(),
            BuildOptions::default(),
        )
        .unwrap();
        validate_mesh(&mesh).unwrap();
    }

    #[test]
    fn deterministic() {
        let poly = line_polyline((0, 0), (512, 0));
        let profile = catalog_profile(profile_ids::MEDIUM_FOUR_LANE_TWO_WAY);
        let a = build_road_mesh(&poly, profile, default_coords(), BuildOptions::default()).unwrap();
        let b = build_road_mesh(&poly, profile, default_coords(), BuildOptions::default()).unwrap();
        assert_eq!(a.positions, b.positions);
    }

    #[test]
    fn total_width_exact() {
        for id in [
            profile_ids::MEDIUM_ASYMMETRIC_3_1,
            profile_ids::MEDIUM_ASYMMETRIC_3_2,
            profile_ids::LARGE_ASYMMETRIC_4_2,
            profile_ids::HIGHWAY_ASYMMETRIC_5_2,
            profile_ids::PEDESTRIAN_PATH,
            profile_ids::TRAM_ONLY,
            profile_ids::PEDESTRIAN_STREET,
        ] {
            let profile = catalog_profile(id);
            let layout = CrossSectionLayout::from_profile(profile).unwrap();
            let span = layout.left_extent - layout.right_extent;
            let expected = profile.cross_section.total_width_mm as f32 / 1000.0;
            assert!(
                (span - expected).abs() < 1e-3,
                "{id:?}: {span} vs {expected}"
            );
        }
    }

    #[test]
    fn asymmetric_reversed_changes_extents() {
        let profile = catalog_profile(profile_ids::MEDIUM_ASYMMETRIC_3_1);
        let fwd = build_road_mesh(
            &line_polyline((0, 0), (1024, 0)),
            profile,
            default_coords(),
            BuildOptions::default(),
        )
        .unwrap();
        let rev = build_road_mesh(
            &line_polyline((1024, 0), (0, 0)),
            profile,
            default_coords(),
            BuildOptions::default(),
        )
        .unwrap();
        let max_x =
            |m: &CpuRoadMesh| m.positions.iter().map(|p| p[0]).fold(f32::NEG_INFINITY, f32::max);
        let min_x = |m: &CpuRoadMesh| m.positions.iter().map(|p| p[0]).fold(f32::INFINITY, f32::min);
        assert!(
            (max_x(&fwd) - max_x(&rev)).abs() > 1e-4 || (min_x(&fwd) - min_x(&rev)).abs() > 1e-4
        );
    }

    #[test]
    fn chunk_local_large_coords() {
        let origin = 1_000_000_i64;
        let coords = MapCoordContext::infinite(16.0).with_chunk_origin_quanta(origin, origin);
        let poly = RoadPolyline::new(vec![
            RoadPoint::new(origin, origin).unwrap(),
            RoadPoint::new(origin + 256, origin).unwrap(),
        ])
        .unwrap();
        let mesh = build_road_mesh(
            &poly,
            catalog_profile(profile_ids::SMALL_TWO_LANE_TWO_WAY),
            coords,
            BuildOptions::default(),
        )
        .unwrap();
        for p in &mesh.positions {
            assert!(p[0].abs() < 100.0);
        }
    }

    #[test]
    fn bends_valid() {
        let profile = catalog_profile(profile_ids::SMALL_TWO_LANE_TWO_WAY);
        let pts = vec![
            RoadPoint::new(0, 0).unwrap(),
            RoadPoint::new(256, 0).unwrap(),
            RoadPoint::new(256, 256).unwrap(),
        ];
        let mesh = build_road_mesh(
            &RoadPolyline::new(pts).unwrap(),
            profile,
            default_coords(),
            BuildOptions::default(),
        )
        .unwrap();
        validate_mesh(&mesh).unwrap();
    }

    #[test]
    fn junction_t() {
        let arms = [
            JunctionArm {
                direction_map_xy: (1.0, 0.0),
                half_width_m: 3.0,
            },
            JunctionArm {
                direction_map_xy: (-1.0, 0.0),
                half_width_m: 3.0,
            },
            JunctionArm {
                direction_map_xy: (0.0, 1.0),
                half_width_m: 2.5,
            },
        ];
        let mesh = build_junction_patch(
            [0.0, 0.0, 0.0],
            &arms,
            RoadSurface::Asphalt,
            0.02,
            &RoadMeshLimits::default(),
        )
        .unwrap();
        validate_mesh(&mesh).unwrap();
    }

    #[test]
    fn budget_fail_closed() {
        let mut opts = BuildOptions::default();
        opts.limits.max_vertices = 4;
        let err = build_road_mesh(
            &line_polyline((0, 0), (256, 0)),
            catalog_profile(profile_ids::HIGHWAY_SIX_LANE),
            default_coords(),
            opts,
        )
        .unwrap_err();
        assert_eq!(err, RoadMeshError::BudgetExceeded);
    }

    #[test]
    fn no_default_on_cpu_mesh() {
        let m = CpuRoadMesh::new(RoadSurface::Asphalt);
        assert!(m.positions.is_empty());
    }
}
