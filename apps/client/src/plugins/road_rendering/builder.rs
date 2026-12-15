use std::{collections::BTreeMap, sync::OnceLock};

use game_shared::{
    ROAD_GEOMETRY_QUANTA_PER_TILE, RoadPoint, RoadPolyline, RoadProfile, RoadProfileCatalog,
    RoadProfileId, RoadSurface, TransitWay,
};

#[derive(Clone, Copy, Debug, PartialEq)]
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
    InvalidOptions,
    InvalidProfile,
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
    pub finite_origin_quanta: (i64, i64),
    pub chunk_origin_quanta: (i64, i64),
}

impl MapCoordContext {
    pub fn infinite(tile_size_meters: f32) -> Self {
        Self {
            tile_size_meters,
            finite_origin_quanta: (0, 0),
            chunk_origin_quanta: (0, 0),
        }
    }

    #[cfg(test)]
    pub fn finite(tile_size_meters: f32, width_tiles: usize, height_tiles: usize) -> Self {
        let half_extent = |tiles: usize| {
            i64::try_from(tiles)
                .ok()
                .and_then(|value| value.checked_mul(ROAD_GEOMETRY_QUANTA_PER_TILE / 2))
                .unwrap_or(i64::MAX)
        };
        Self {
            tile_size_meters,
            finite_origin_quanta: (half_extent(width_tiles), half_extent(height_tiles)),
            chunk_origin_quanta: (0, 0),
        }
    }

    pub fn with_chunk_origin_quanta(mut self, qx: i64, qy: i64) -> Self {
        self.chunk_origin_quanta = (qx, qy);
        self
    }

    #[inline]
    pub fn point_to_local_world(&self, p: RoadPoint) -> Result<[f32; 3], RoadMeshError> {
        if !self.tile_size_meters.is_finite() || self.tile_size_meters <= 0.0 {
            return Err(RoadMeshError::InvalidOptions);
        }
        let q = ROAD_GEOMETRY_QUANTA_PER_TILE;
        let x1 = p
            .x()
            .checked_sub(self.finite_origin_quanta.0)
            .ok_or(RoadMeshError::ArithmeticOverflow)?;
        let y1 = p
            .y()
            .checked_sub(self.finite_origin_quanta.1)
            .ok_or(RoadMeshError::ArithmeticOverflow)?;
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
            surface_height: 0.12,
            marking_height: 0.13,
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

#[derive(Clone, Debug, PartialEq)]
pub struct CpuRoadMeshLayers {
    pub surface: CpuRoadMesh,
    pub lane_markings: CpuRoadMesh,
    pub bus_markings: CpuRoadMesh,
    pub bike_markings: CpuRoadMesh,
    pub tram_markings: CpuRoadMesh,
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

#[derive(Clone)]
struct CrossSectionLayout {
    surface_bands: Vec<Band>,
    lane_markings: Vec<Band>,
    bus_markings: Vec<Band>,
    bike_markings: Vec<Band>,
    tram_markings: Vec<Band>,
    left_extent: f32,
    right_extent: f32,
}

impl CrossSectionLayout {
    fn cached(profile: &RoadProfile) -> Result<&'static Self, RoadMeshError> {
        static LAYOUTS: OnceLock<
            BTreeMap<RoadProfileId, Result<CrossSectionLayout, RoadMeshError>>,
        > = OnceLock::new();
        let layouts = LAYOUTS.get_or_init(|| {
            RoadProfileCatalog::builtin()
                .iter()
                .map(|candidate| (candidate.id, Self::from_profile(candidate)))
                .collect()
        });
        layouts
            .get(&profile.id)
            .ok_or(RoadMeshError::InvalidProfile)?
            .as_ref()
            .map_err(|error| *error)
    }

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
        let mut lane_markings = Vec::new();
        let mut bus_markings = Vec::new();
        let mut bike_markings = Vec::new();
        let mut tram_markings = Vec::new();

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
                lane_markings.push(Band {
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
                lane_markings.push(Band {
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
                lane_markings.push(Band {
                    left: offset - 0.03,
                    right: offset + 0.03,
                });
            }
            for i in 1..profile.lanes.reverse {
                let offset = -(median * 0.5 + motor_lane * i as f32);
                lane_markings.push(Band {
                    left: offset - 0.03,
                    right: offset + 0.03,
                });
            }
            (le, re)
        };

        let marking_half_width = 0.04_f32;
        if profile.lanes.is_one_way() {
            let lane_count = profile.lanes.forward.max(profile.lanes.reverse);
            let bus_count = profile.bus_lanes.forward.max(profile.bus_lanes.reverse);
            if bus_count > 0 {
                let carriageway_half = motor_lane * lane_count as f32 * 0.5;
                let bus_inner = carriageway_half - motor_lane * bus_count as f32;
                if bus_inner > marking_half_width * 2.0 {
                    bus_markings.push(Band {
                        left: bus_inner - marking_half_width,
                        right: bus_inner + marking_half_width,
                    });
                    bus_markings.push(Band {
                        left: -bus_inner - marking_half_width,
                        right: -bus_inner + marking_half_width,
                    });
                }
                bus_markings.push(Band {
                    left: carriageway_half - marking_half_width * 2.0,
                    right: carriageway_half - marking_half_width,
                });
                bus_markings.push(Band {
                    left: -carriageway_half + marking_half_width,
                    right: -carriageway_half + marking_half_width * 2.0,
                });
            }
        } else {
            if profile.bus_lanes.forward > 0 {
                let inner = median * 0.5
                    + motor_lane * (profile.lanes.forward - profile.bus_lanes.forward) as f32;
                let outer = median * 0.5 + motor_lane * profile.lanes.forward as f32;
                if inner.abs() > marking_half_width * 2.0 {
                    bus_markings.push(Band {
                        left: inner - marking_half_width,
                        right: inner + marking_half_width,
                    });
                }
                bus_markings.push(Band {
                    left: outer - marking_half_width * 2.0,
                    right: outer - marking_half_width,
                });
            }
            if profile.bus_lanes.reverse > 0 {
                let inner = -(median * 0.5
                    + motor_lane * (profile.lanes.reverse - profile.bus_lanes.reverse) as f32);
                let outer = -(median * 0.5 + motor_lane * profile.lanes.reverse as f32);
                if inner.abs() > marking_half_width * 2.0 {
                    bus_markings.push(Band {
                        left: inner - marking_half_width,
                        right: inner + marking_half_width,
                    });
                }
                bus_markings.push(Band {
                    left: outer + marking_half_width,
                    right: outer + marking_half_width * 2.0,
                });
            }
        }

        if matches!(profile.transit, TransitWay::TramTracks { .. }) {
            let track_count = profile.transit.track_count();
            let total_tram = tram_track * track_count as f32;
            let rail_half = 0.04_f32;
            let rail_offset = (tram_track * 0.25).min(0.75);
            for i in 0..track_count {
                let track_center = -total_tram * 0.5 + tram_track * (i as f32 + 0.5);
                let left_rail = track_center - rail_offset;
                let right_rail = track_center + rail_offset;
                tram_markings.push(Band {
                    left: left_rail - rail_half,
                    right: left_rail + rail_half,
                });
                tram_markings.push(Band {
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
        let bike_left = mm(cs.bike_left_mm);
        let bike_right = mm(cs.bike_right_mm);
        if bike_left > 0.0 {
            bike_markings.push(Band {
                left: left_extent - 0.04,
                right: left_extent + 0.04,
            });
            bike_markings.push(Band {
                left: left_extent + bike_left - 0.04,
                right: left_extent + bike_left + 0.04,
            });
        }
        if bike_right > 0.0 {
            bike_markings.push(Band {
                left: right_extent - 0.04,
                right: right_extent + 0.04,
            });
            bike_markings.push(Band {
                left: right_extent - bike_right - 0.04,
                right: right_extent - bike_right + 0.04,
            });
        }
        push_left(&mut surface, &mut left_extent, bike_left);
        push_right(&mut surface, &mut right_extent, bike_right);
        push_left(&mut surface, &mut left_extent, mm(cs.sidewalk_left_mm));
        push_right(&mut surface, &mut right_extent, mm(cs.sidewalk_right_mm));
        push_left(&mut surface, &mut left_extent, mm(cs.verge_left_mm));
        push_right(&mut surface, &mut right_extent, mm(cs.verge_right_mm));

        let span = left_extent - right_extent;
        if (span - expected_total).abs() > 1e-3 {
            return Err(RoadMeshError::InvalidProfileWidth);
        }
        let retain_valid = |bands: &mut Vec<Band>| {
            bands.retain(|b| (b.right - b.left).abs() > 1e-6);
        };
        retain_valid(&mut surface);
        retain_valid(&mut lane_markings);
        retain_valid(&mut bus_markings);
        retain_valid(&mut bike_markings);
        retain_valid(&mut tram_markings);
        Ok(Self {
            surface_bands: surface,
            lane_markings,
            bus_markings,
            bike_markings,
            tram_markings,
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
    if !miter_limit.is_finite() || miter_limit < 1.0 {
        return Err(RoadMeshError::InvalidOptions);
    }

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
        if !len.is_finite() || len < 1e-8 {
            return Err(RoadMeshError::DegenerateSegment);
        }
        tangents.push([dx / len, 0.0, dz / len]);
    }

    let mut frames = Vec::with_capacity(n.saturating_mul(2));
    for i in 0..n {
        let t_prev = if i == 0 { tangents[0] } else { tangents[i - 1] };
        let t_next = tangents[i];
        let n0 = [t_prev[2], 0.0, -t_prev[0]];
        let n1 = [t_next[2], 0.0, -t_next[0]];

        if i == 0 || i + 1 == n {
            frames.push(Frame {
                pos: world[i],
                left: n1,
                miter_scale: 1.0,
            });
            continue;
        }

        let dot = t_prev[0] * t_next[0] + t_prev[2] * t_next[2];
        if !dot.is_finite() || dot <= -0.9999 {
            return Err(RoadMeshError::DegenerateSegment);
        }

        let mx = n0[0] + n1[0];
        let mz = n0[2] + n1[2];
        let mlen = (mx * mx + mz * mz).sqrt();
        if mlen < 1e-6 {
            return Err(RoadMeshError::DegenerateSegment);
        }

        let lx = mx / mlen;
        let lz = mz / mlen;
        let cos_half = lx * n1[0] + lz * n1[2];
        if !cos_half.is_finite() || cos_half.abs() < 1e-4 {
            frames.push(Frame {
                pos: world[i],
                left: n0,
                miter_scale: 1.0,
            });
            frames.push(Frame {
                pos: world[i],
                left: n1,
                miter_scale: 1.0,
            });
            continue;
        }

        let scale = 1.0 / cos_half;
        if !scale.is_finite() || scale.abs() > miter_limit {
            frames.push(Frame {
                pos: world[i],
                left: n0,
                miter_scale: 1.0,
            });
            frames.push(Frame {
                pos: world[i],
                left: n1,
                miter_scale: 1.0,
            });
        } else {
            frames.push(Frame {
                pos: world[i],
                left: [lx, 0.0, lz],
                miter_scale: scale,
            });
        }
    }
    Ok(frames)
}

fn frame_positions_match(a: &Frame, b: &Frame) -> bool {
    (a.pos[0] - b.pos[0]).abs() <= 1e-6 && (a.pos[2] - b.pos[2]).abs() <= 1e-6
}

fn append_upward_triangle(
    mesh: &mut CpuRoadMesh,
    a: u32,
    b: u32,
    c: u32,
    limits: &RoadMeshLimits,
) -> Result<(), RoadMeshError> {
    if mesh
        .indices
        .len()
        .checked_add(3)
        .ok_or(RoadMeshError::ArithmeticOverflow)?
        > limits.max_indices
    {
        return Err(RoadMeshError::BudgetExceeded);
    }
    let pa = mesh.positions[a as usize];
    let pb = mesh.positions[b as usize];
    let pc = mesh.positions[c as usize];
    let cross_y = (pb[2] - pa[2]) * (pc[0] - pa[0]) - (pb[0] - pa[0]) * (pc[2] - pa[2]);
    if !cross_y.is_finite() {
        return Err(RoadMeshError::NonFiniteOutput);
    }
    if cross_y.abs() <= 1e-10 {
        return Ok(());
    }
    if cross_y > 0.0 {
        mesh.indices.extend_from_slice(&[a, b, c]);
    } else {
        mesh.indices.extend_from_slice(&[a, c, b]);
    }
    Ok(())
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
    let vertex_add = n.checked_mul(2).ok_or(RoadMeshError::ArithmeticOverflow)?;
    let index_add = (n - 1)
        .checked_mul(6)
        .ok_or(RoadMeshError::ArithmeticOverflow)?;
    if mesh
        .positions
        .len()
        .checked_add(vertex_add)
        .ok_or(RoadMeshError::ArithmeticOverflow)?
        > limits.max_vertices
    {
        return Err(RoadMeshError::BudgetExceeded);
    }
    if mesh
        .indices
        .len()
        .checked_add(index_add)
        .ok_or(RoadMeshError::ArithmeticOverflow)?
        > limits.max_indices
    {
        return Err(RoadMeshError::BudgetExceeded);
    }
    let base = u32::try_from(mesh.positions.len()).map_err(|_| RoadMeshError::BudgetExceeded)?;
    let low_offset = left_offset.min(right_offset);
    let high_offset = left_offset.max(right_offset);
    for (i, frame) in frames.iter().enumerate() {
        let s = frame.miter_scale;
        let lo = low_offset * s;
        let ro = high_offset * s;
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
        let next = &frames[i + 1];
        let bevel_pair =
            (frame_positions_match(&frames[i], next)) && low_offset < 0.0 && high_offset > 0.0;
        append_upward_triangle(mesh, i0, i0 + 1, i0 + 2, limits)?;
        if bevel_pair {
            append_upward_triangle(mesh, i0, i0 + 3, i0 + 1, limits)?;
        } else {
            append_upward_triangle(mesh, i0 + 1, i0 + 3, i0 + 2, limits)?;
        }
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
    if mesh
        .positions
        .len()
        .checked_add(4)
        .ok_or(RoadMeshError::ArithmeticOverflow)?
        > limits.max_vertices
        || mesh
            .indices
            .len()
            .checked_add(6)
            .ok_or(RoadMeshError::ArithmeticOverflow)?
            > limits.max_indices
    {
        return Err(RoadMeshError::BudgetExceeded);
    }

    let (tx, tz) = if is_start {
        (frame.left[2], -frame.left[0])
    } else {
        (-frame.left[2], frame.left[0])
    };
    let depth = 0.08_f32;
    let low = left_extent.min(right_extent);
    let high = left_extent.max(right_extent);
    let p0 = [
        frame.pos[0] + frame.left[0] * low,
        height,
        frame.pos[2] + frame.left[2] * low,
    ];
    let p1 = [
        frame.pos[0] + frame.left[0] * high,
        height,
        frame.pos[2] + frame.left[2] * high,
    ];
    let p2 = [p0[0] + tx * depth, height, p0[2] + tz * depth];
    let p3 = [p1[0] + tx * depth, height, p1[2] + tz * depth];
    let base = u32::try_from(mesh.positions.len()).map_err(|_| RoadMeshError::BudgetExceeded)?;
    mesh.positions.extend_from_slice(&[p0, p1, p2, p3]);
    mesh.normals.extend_from_slice(&[[0.0, 1.0, 0.0]; 4]);
    mesh.uvs
        .extend_from_slice(&[[0.0, 0.0], [1.0, 0.0], [0.0, 1.0], [1.0, 1.0]]);
    if is_start {
        mesh.indices
            .extend_from_slice(&[base, base + 1, base + 2, base + 1, base + 3, base + 2]);
    } else {
        mesh.indices
            .extend_from_slice(&[base, base + 2, base + 1, base + 1, base + 2, base + 3]);
    }
    Ok(())
}

fn validate_mesh(mesh: &CpuRoadMesh) -> Result<(), RoadMeshError> {
    if mesh.positions.len() != mesh.normals.len() || mesh.positions.len() != mesh.uvs.len() {
        return Err(RoadMeshError::NonFiniteOutput);
    }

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
    for uv in &mesh.uvs {
        if !uv[0].is_finite() || !uv[1].is_finite() {
            return Err(RoadMeshError::NonFiniteOutput);
        }
    }

    if !mesh.indices.len().is_multiple_of(3) {
        return Err(RoadMeshError::DegenerateTriangle);
    }
    let vcount = u32::try_from(mesh.positions.len()).map_err(|_| RoadMeshError::BudgetExceeded)?;
    for &[a, b, c] in mesh.indices.as_chunks::<3>().0 {
        if a >= vcount || b >= vcount || c >= vcount || a == b || b == c || a == c {
            return Err(RoadMeshError::DegenerateTriangle);
        }
        let pa = mesh.positions[a as usize];
        let pb = mesh.positions[b as usize];
        let pc = mesh.positions[c as usize];
        let cross_y = (pb[2] - pa[2]) * (pc[0] - pa[0]) - (pb[0] - pa[0]) * (pc[2] - pa[2]);
        if !cross_y.is_finite() || cross_y <= 1e-10 {
            return Err(RoadMeshError::DegenerateTriangle);
        }
    }
    Ok(())
}

pub fn build_road_mesh_layers(
    polyline: &RoadPolyline,
    profile: &RoadProfile,
    coords: MapCoordContext,
    options: BuildOptions,
) -> Result<CpuRoadMeshLayers, RoadMeshError> {
    let points = polyline.points();
    if points.len() < 2 {
        return Err(RoadMeshError::EmptyPolyline);
    }
    if points.len() > options.limits.max_polyline_points {
        return Err(RoadMeshError::TooManyPoints);
    }
    if options.limits.max_vertices == 0
        || options.limits.max_vertices > u32::MAX as usize
        || options.limits.max_indices == 0
        || options.limits.max_polyline_points < 2
        || !options.surface_height.is_finite()
        || !options.marking_height.is_finite()
        || !options.limits.miter_limit.is_finite()
        || options.limits.miter_limit < 1.0
    {
        return Err(RoadMeshError::InvalidOptions);
    }
    RoadProfileCatalog::ensure_builtin_valid().map_err(|_| RoadMeshError::InvalidProfile)?;
    let layout = CrossSectionLayout::cached(profile)?;
    let frames = sample_frames(points, &coords, options.limits.miter_limit)?;

    let mut layers = CpuRoadMeshLayers {
        surface: CpuRoadMesh::new(profile.surface),
        lane_markings: CpuRoadMesh::new(profile.surface),
        bus_markings: CpuRoadMesh::new(profile.surface),
        bike_markings: CpuRoadMesh::new(profile.surface),
        tram_markings: CpuRoadMesh::new(profile.surface),
    };

    for band in &layout.surface_bands {
        extrude_band_joined(
            &mut layers.surface,
            &frames,
            band.left,
            band.right,
            options.surface_height,
            &options.limits,
        )?;
    }
    for band in &layout.lane_markings {
        extrude_band_joined(
            &mut layers.lane_markings,
            &frames,
            band.left,
            band.right,
            options.marking_height,
            &options.limits,
        )?;
    }
    for band in &layout.bus_markings {
        extrude_band_joined(
            &mut layers.bus_markings,
            &frames,
            band.left,
            band.right,
            options.marking_height,
            &options.limits,
        )?;
    }
    for band in &layout.bike_markings {
        extrude_band_joined(
            &mut layers.bike_markings,
            &frames,
            band.left,
            band.right,
            options.marking_height,
            &options.limits,
        )?;
    }
    for band in &layout.tram_markings {
        extrude_band_joined(
            &mut layers.tram_markings,
            &frames,
            band.left,
            band.right,
            options.marking_height,
            &options.limits,
        )?;
    }

    if let (Some(first), Some(last)) = (frames.first(), frames.last()) {
        add_end_cap(
            &mut layers.surface,
            first,
            layout.left_extent,
            layout.right_extent,
            options.surface_height,
            true,
            &options.limits,
        )?;
        add_end_cap(
            &mut layers.surface,
            last,
            layout.left_extent,
            layout.right_extent,
            options.surface_height,
            false,
            &options.limits,
        )?;
    }

    let total_vertices = [
        &layers.surface,
        &layers.lane_markings,
        &layers.bus_markings,
        &layers.bike_markings,
        &layers.tram_markings,
    ]
    .into_iter()
    .try_fold(0usize, |sum, mesh| sum.checked_add(mesh.positions.len()))
    .ok_or(RoadMeshError::ArithmeticOverflow)?;
    let total_indices = [
        &layers.surface,
        &layers.lane_markings,
        &layers.bus_markings,
        &layers.bike_markings,
        &layers.tram_markings,
    ]
    .into_iter()
    .try_fold(0usize, |sum, mesh| sum.checked_add(mesh.indices.len()))
    .ok_or(RoadMeshError::ArithmeticOverflow)?;
    if total_vertices > options.limits.max_vertices || total_indices > options.limits.max_indices {
        return Err(RoadMeshError::BudgetExceeded);
    }

    for mesh in [
        &layers.surface,
        &layers.lane_markings,
        &layers.bus_markings,
        &layers.bike_markings,
        &layers.tram_markings,
    ] {
        validate_mesh(mesh)?;
    }
    Ok(layers)
}

#[cfg(test)]
fn append_mesh(
    destination: &mut CpuRoadMesh,
    source: &CpuRoadMesh,
    limits: &RoadMeshLimits,
) -> Result<(), RoadMeshError> {
    let next_vertices = destination
        .positions
        .len()
        .checked_add(source.positions.len())
        .ok_or(RoadMeshError::ArithmeticOverflow)?;
    let next_indices = destination
        .indices
        .len()
        .checked_add(source.indices.len())
        .ok_or(RoadMeshError::ArithmeticOverflow)?;
    if next_vertices > limits.max_vertices || next_indices > limits.max_indices {
        return Err(RoadMeshError::BudgetExceeded);
    }
    let base =
        u32::try_from(destination.positions.len()).map_err(|_| RoadMeshError::BudgetExceeded)?;
    destination.positions.extend_from_slice(&source.positions);
    destination.normals.extend_from_slice(&source.normals);
    destination.uvs.extend_from_slice(&source.uvs);
    for index in &source.indices {
        destination.indices.push(
            index
                .checked_add(base)
                .ok_or(RoadMeshError::ArithmeticOverflow)?,
        );
    }
    Ok(())
}

#[cfg(test)]
pub fn build_road_mesh(
    polyline: &RoadPolyline,
    profile: &RoadProfile,
    coords: MapCoordContext,
    options: BuildOptions,
) -> Result<CpuRoadMesh, RoadMeshError> {
    let layers = build_road_mesh_layers(polyline, profile, coords, options)?;
    let mut combined = CpuRoadMesh::new(profile.surface);
    append_mesh(&mut combined, &layers.surface, &options.limits)?;
    append_mesh(&mut combined, &layers.lane_markings, &options.limits)?;
    append_mesh(&mut combined, &layers.bus_markings, &options.limits)?;
    append_mesh(&mut combined, &layers.bike_markings, &options.limits)?;
    append_mesh(&mut combined, &layers.tram_markings, &options.limits)?;
    validate_mesh(&combined)?;
    Ok(combined)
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
    if !(2..=8).contains(&arms.len())
        || !center_local[0].is_finite()
        || !center_local[1].is_finite()
        || !center_local[2].is_finite()
        || !height.is_finite()
    {
        return Err(RoadMeshError::InvalidJunction);
    }

    let mut sorted: Vec<(f32, JunctionArm)> = Vec::with_capacity(arms.len());
    for arm in arms {
        let (dx, dy) = arm.direction_map_xy;
        let length = (dx * dx + dy * dy).sqrt();
        if !dx.is_finite()
            || !dy.is_finite()
            || !length.is_finite()
            || length < 1e-6
            || arm.half_width_m <= 0.0
            || !arm.half_width_m.is_finite()
        {
            return Err(RoadMeshError::InvalidJunction);
        }
        let angle = dy.atan2(dx);
        if sorted.iter().any(|(existing, _)| {
            let delta = (angle - *existing).abs();
            delta.min(std::f32::consts::TAU - delta) < 1e-4
        }) {
            return Err(RoadMeshError::InvalidJunction);
        }
        sorted.push((angle, *arm));
    }
    sorted.sort_by(|a, b| a.0.partial_cmp(&b.0).unwrap_or(std::cmp::Ordering::Equal));

    if sorted.len() == 2 {
        let (a, b) = (sorted[0].1.direction_map_xy, sorted[1].1.direction_map_xy);
        let cross = a.0 * b.1 - a.1 * b.0;
        let scale = (a.0 * a.0 + a.1 * a.1).sqrt() * (b.0 * b.0 + b.1 * b.1).sqrt();
        if !cross.is_finite() || cross.abs() <= scale * 1e-4 {
            return Err(RoadMeshError::InvalidJunction);
        }
    }

    let boundary_capacity = sorted
        .len()
        .checked_mul(2)
        .ok_or(RoadMeshError::ArithmeticOverflow)?;
    let vertex_count = boundary_capacity
        .checked_add(1)
        .ok_or(RoadMeshError::ArithmeticOverflow)?;
    let index_count = boundary_capacity
        .checked_mul(3)
        .ok_or(RoadMeshError::ArithmeticOverflow)?;
    if vertex_count > limits.max_vertices || index_count > limits.max_indices {
        return Err(RoadMeshError::BudgetExceeded);
    }

    // Sort actual outer corners: left/right pair order is not a polygon order at acute nodes.
    let mut boundary = Vec::with_capacity(boundary_capacity);
    for (angle, arm) in &sorted {
        let along = [angle.cos(), 0.0, -angle.sin()];
        let left = [-angle.sin(), 0.0, -angle.cos()];
        let throat = 0.35_f32.max(arm.half_width_m * 0.4);
        let cx = center_local[0] + along[0] * throat;
        let cz = center_local[2] + along[2] * throat;
        for side in [-1.0_f32, 1.0_f32] {
            let point = [
                cx + left[0] * arm.half_width_m * side,
                height,
                cz + left[2] * arm.half_width_m * side,
            ];
            let angle = (point[2] - center_local[2]).atan2(point[0] - center_local[0]);
            boundary.push((angle, point));
        }
    }
    boundary.sort_by(|a, b| a.0.partial_cmp(&b.0).unwrap_or(std::cmp::Ordering::Equal));

    let mut mesh = CpuRoadMesh::new(surface);
    mesh.positions
        .push([center_local[0], height, center_local[2]]);
    mesh.normals.push([0.0, 1.0, 0.0]);
    mesh.uvs.push([0.5, 0.5]);
    for (index, (_, point)) in boundary.iter().enumerate() {
        if !point.iter().all(|value| value.is_finite()) {
            return Err(RoadMeshError::NonFiniteOutput);
        }
        mesh.positions.push(*point);
        mesh.normals.push([0.0, 1.0, 0.0]);
        mesh.uvs
            .push([index as f32 / boundary_capacity as f32, 1.0]);
    }

    for index in 0..boundary_capacity {
        let next = (index + 1) % boundary_capacity;
        let a = mesh.positions[0];
        let b = mesh.positions[index + 1];
        let c = mesh.positions[next + 1];
        let cross_y = (b[2] - a[2]) * (c[0] - a[0]) - (b[0] - a[0]) * (c[2] - a[2]);
        if !cross_y.is_finite() || cross_y.abs() <= 1e-6 {
            return Err(RoadMeshError::DegenerateTriangle);
        }
        let first = u32::try_from(index + 1).map_err(|_| RoadMeshError::BudgetExceeded)?;
        let second = u32::try_from(next + 1).map_err(|_| RoadMeshError::BudgetExceeded)?;
        if cross_y > 0.0 {
            mesh.indices.extend_from_slice(&[0, first, second]);
        } else {
            mesh.indices.extend_from_slice(&[0, second, first]);
        }
    }
    validate_mesh(&mesh)?;
    Ok(mesh)
}
#[cfg(test)]
mod tests {
    use super::*;
    use game_shared::{RoadPoint, RoadPolyline, RoadProfileCatalog, profile_ids};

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
    fn default_road_layers_are_above_terrain_and_separated() {
        let options = BuildOptions::default();
        assert!(options.surface_height > 0.1);
        assert!(options.marking_height > options.surface_height);
        assert!((options.surface_height - 0.12).abs() < f32::EPSILON);
        assert!((options.marking_height - 0.13).abs() < f32::EPSILON);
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
            profile_ids::SMALL_PARKING_STREET,
            profile_ids::SMALL_BIKE_LANE_STREET,
            profile_ids::SMALL_TREE_VERGE_STREET,
            profile_ids::SMALL_GRASS_VERGE_STREET,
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
        let bounds_z = |m: &CpuRoadMesh| {
            let min = m
                .positions
                .iter()
                .map(|p| p[2])
                .fold(f32::INFINITY, f32::min);
            let max = m
                .positions
                .iter()
                .map(|p| p[2])
                .fold(f32::NEG_INFINITY, f32::max);
            (min, max)
        };
        let (fwd_min, fwd_max) = bounds_z(&fwd);
        let (rev_min, rev_max) = bounds_z(&rev);
        assert!((fwd_min - rev_min).abs() > 1e-4 || (fwd_max - rev_max).abs() > 1e-4);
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
    fn acute_three_arm_junction_keeps_all_triangles_upward() {
        let arms = [
            JunctionArm {
                direction_map_xy: (1.0, 0.0),
                half_width_m: 5.0,
            },
            JunctionArm {
                direction_map_xy: (2.0, 1.0),
                half_width_m: 5.0,
            },
            JunctionArm {
                direction_map_xy: (-1.0, 0.0),
                half_width_m: 5.0,
            },
        ];
        let mesh = build_junction_patch(
            [0.0, 0.0, 0.0],
            &arms,
            RoadSurface::Asphalt,
            0.125,
            &RoadMeshLimits::default(),
        )
        .unwrap();
        assert_eq!(mesh.indices.len(), 18);
        validate_mesh(&mesh).unwrap();
    }

    #[test]
    fn non_collinear_two_arm_bend_can_be_filled() {
        let arms = [
            JunctionArm {
                direction_map_xy: (1.0, 0.0),
                half_width_m: 3.0,
            },
            JunctionArm {
                direction_map_xy: (0.0, 1.0),
                half_width_m: 3.0,
            },
        ];
        let mesh = build_junction_patch(
            [0.0, 0.0, 0.0],
            &arms,
            RoadSurface::Asphalt,
            0.125,
            &RoadMeshLimits::default(),
        )
        .unwrap();
        assert_eq!(mesh.indices.len(), 24);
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
    fn end_caps_extend_outward_for_both_polyline_directions() {
        let profile = catalog_profile(profile_ids::SMALL_TWO_LANE_TWO_WAY);
        let forward = build_road_mesh_layers(
            &line_polyline((0, 0), (256, 0)),
            profile,
            default_coords(),
            BuildOptions::default(),
        )
        .unwrap()
        .surface;
        let split = forward.positions.len() - 8;
        assert!(forward.positions[split + 2][0] < forward.positions[split][0]);
        assert!(forward.positions[split + 6][0] > forward.positions[split + 4][0]);

        let reverse = build_road_mesh_layers(
            &line_polyline((256, 0), (0, 0)),
            profile,
            default_coords(),
            BuildOptions::default(),
        )
        .unwrap()
        .surface;
        let split = reverse.positions.len() - 8;
        assert!(reverse.positions[split + 2][0] > reverse.positions[split][0]);
        assert!(reverse.positions[split + 6][0] < reverse.positions[split + 4][0]);
    }

    #[test]
    fn s_and_u_shaped_polylines_stay_bounded_and_upward() {
        let profile = catalog_profile(profile_ids::MEDIUM_ASYMMETRIC_3_1);
        let polylines = [
            RoadPolyline::new(vec![
                RoadPoint::new(0, 0).unwrap(),
                RoadPoint::new(256, 0).unwrap(),
                RoadPoint::new(512, 128).unwrap(),
                RoadPoint::new(768, 256).unwrap(),
                RoadPoint::new(1024, 128).unwrap(),
                RoadPoint::new(1280, 0).unwrap(),
                RoadPoint::new(1536, 0).unwrap(),
            ])
            .unwrap(),
            RoadPolyline::new(vec![
                RoadPoint::new(0, 0).unwrap(),
                RoadPoint::new(256, 0).unwrap(),
                RoadPoint::new(512, 64).unwrap(),
                RoadPoint::new(768, 192).unwrap(),
                RoadPoint::new(768, 448).unwrap(),
                RoadPoint::new(512, 576).unwrap(),
                RoadPoint::new(256, 640).unwrap(),
                RoadPoint::new(0, 640).unwrap(),
            ])
            .unwrap(),
        ];
        for polyline in polylines {
            let mesh = build_road_mesh(
                &polyline,
                profile,
                default_coords(),
                BuildOptions::default(),
            )
            .unwrap();
            validate_mesh(&mesh).unwrap();
        }
    }

    #[test]
    fn junction_four_way_supports_unequal_arm_widths() {
        let arms = [
            JunctionArm {
                direction_map_xy: (1.0, 0.0),
                half_width_m: 2.0,
            },
            JunctionArm {
                direction_map_xy: (0.0, 1.0),
                half_width_m: 3.0,
            },
            JunctionArm {
                direction_map_xy: (-1.0, 0.0),
                half_width_m: 1.5,
            },
            JunctionArm {
                direction_map_xy: (0.0, -1.0),
                half_width_m: 2.5,
            },
        ];
        let mesh = build_junction_patch(
            [12.0, 0.0, -8.0],
            &arms,
            RoadSurface::Asphalt,
            0.02,
            &RoadMeshLimits::default(),
        )
        .unwrap();
        assert_eq!(mesh.indices.len(), 12);
        validate_mesh(&mesh).unwrap();
    }

    #[test]
    fn finite_and_negative_coordinate_conversion_matches_tile_centers() {
        let finite = MapCoordContext::finite(16.0, 8, 4);
        let center = finite
            .point_to_local_world(RoadPoint::from_tile(game_shared::TileCoord { x: 0, y: 0 }))
            .unwrap();
        assert!((center[0] + 56.0).abs() < 1e-5);
        assert!((center[2] - 24.0).abs() < 1e-5);

        let negative = MapCoordContext::infinite(16.0)
            .point_to_local_world(RoadPoint::new(-256, -256).unwrap())
            .unwrap();
        assert!((negative[0] + 8.0).abs() < 1e-5);
        assert!((negative[2] - 8.0).abs() < 1e-5);
    }

    #[test]
    fn finite_origin_keeps_half_tile_precision_at_large_map_sizes() {
        let width = 16_777_217_usize;
        let center_tile = (width / 2) as i32;
        let coords = MapCoordContext::finite(16.0, width, 4);
        let world = coords
            .point_to_local_world(RoadPoint::from_tile(game_shared::TileCoord {
                x: center_tile,
                y: 0,
            }))
            .unwrap();
        assert!(world[0].abs() < 1e-5);
    }

    #[test]
    fn bus_lane_markings_use_allocated_outer_lanes() {
        let profile = catalog_profile(profile_ids::BUS_SERVICE_ONLY);
        let layout = CrossSectionLayout::from_profile(profile).unwrap();
        let lane_width = profile.cross_section.motor_lane_width_mm as f32 / 1000.0;
        let expected_outer = lane_width - 0.06;
        let centers: Vec<f32> = layout
            .bus_markings
            .iter()
            .map(|band| (band.left + band.right) * 0.5)
            .collect();
        assert!(
            centers
                .iter()
                .any(|center| (*center - expected_outer).abs() < 1e-3)
        );
        assert!(
            centers
                .iter()
                .any(|center| (*center + expected_outer).abs() < 1e-3)
        );
    }

    #[test]
    fn tram_rails_are_two_per_track_and_symmetric() {
        let profile = catalog_profile(profile_ids::TRAM_ONLY);
        let layout = CrossSectionLayout::from_profile(profile).unwrap();
        let rails: Vec<f32> = layout
            .tram_markings
            .iter()
            .filter(|band| ((band.right - band.left) - 0.08).abs() < 1e-4)
            .map(|band| (band.left + band.right) * 0.5)
            .collect();
        assert_eq!(rails.len(), 4);
        assert!((rails.iter().sum::<f32>()).abs() < 1e-4);
        assert!(rails.iter().all(|rail| rail.abs() < 3.0));
    }

    #[test]
    fn forward_lanes_use_map_left_when_world_z_is_inverted() {
        let points = line_polyline((0, 0), (256, 0));
        let frames = sample_frames(
            points.points(),
            &default_coords(),
            RoadMeshLimits::default().miter_limit,
        )
        .unwrap();
        assert!(frames[0].left[2] < 0.0);

        let profile = catalog_profile(profile_ids::MEDIUM_ASYMMETRIC_3_1);
        let mesh =
            build_road_mesh(&points, profile, default_coords(), BuildOptions::default()).unwrap();
        let min_z = mesh
            .positions
            .iter()
            .map(|p| p[2])
            .fold(f32::INFINITY, f32::min);
        let max_z = mesh
            .positions
            .iter()
            .map(|p| p[2])
            .fold(f32::NEG_INFINITY, f32::max);
        assert!(min_z.abs() > max_z.abs());
    }

    #[test]
    fn sharp_bend_uses_two_frame_bevel_and_valid_upward_triangles() {
        let points = RoadPolyline::new(vec![
            RoadPoint::new(0, 0).unwrap(),
            RoadPoint::new(256, 0).unwrap(),
            RoadPoint::new(128, 64).unwrap(),
        ])
        .unwrap();
        let frames = sample_frames(
            points.points(),
            &default_coords(),
            RoadMeshLimits::default().miter_limit,
        )
        .unwrap();
        assert_eq!(frames.len(), 4);
        assert!(frame_positions_match(&frames[1], &frames[2]));

        let mesh = build_road_mesh(
            &points,
            catalog_profile(profile_ids::MEDIUM_ASYMMETRIC_3_1),
            default_coords(),
            BuildOptions::default(),
        )
        .unwrap();
        validate_mesh(&mesh).unwrap();
    }

    #[test]
    fn invalid_coordinate_and_miter_options_fail_closed() {
        let bad_coords = MapCoordContext::infinite(f32::NAN);
        assert_eq!(
            bad_coords.point_to_local_world(RoadPoint::new(0, 0).unwrap()),
            Err(RoadMeshError::InvalidOptions)
        );

        let mut options = BuildOptions::default();
        options.limits.miter_limit = f32::NAN;
        assert_eq!(
            build_road_mesh(
                &line_polyline((0, 0), (256, 0)),
                catalog_profile(profile_ids::SMALL_TWO_LANE_TWO_WAY),
                default_coords(),
                options,
            )
            .unwrap_err(),
            RoadMeshError::InvalidOptions
        );
    }

    #[test]
    fn junction_rejects_zero_and_duplicate_directions() {
        let invalid_zero = [
            JunctionArm {
                direction_map_xy: (1.0, 0.0),
                half_width_m: 2.0,
            },
            JunctionArm {
                direction_map_xy: (-1.0, 0.0),
                half_width_m: 2.0,
            },
            JunctionArm {
                direction_map_xy: (0.0, 0.0),
                half_width_m: 2.0,
            },
        ];
        assert_eq!(
            build_junction_patch(
                [0.0, 0.0, 0.0],
                &invalid_zero,
                RoadSurface::Asphalt,
                0.02,
                &RoadMeshLimits::default(),
            )
            .unwrap_err(),
            RoadMeshError::InvalidJunction
        );

        let duplicate = [
            JunctionArm {
                direction_map_xy: (1.0, 0.0),
                half_width_m: 2.0,
            },
            JunctionArm {
                direction_map_xy: (2.0, 0.0),
                half_width_m: 2.5,
            },
            JunctionArm {
                direction_map_xy: (0.0, 1.0),
                half_width_m: 2.0,
            },
        ];
        assert_eq!(
            build_junction_patch(
                [0.0, 0.0, 0.0],
                &duplicate,
                RoadSurface::Asphalt,
                0.02,
                &RoadMeshLimits::default(),
            )
            .unwrap_err(),
            RoadMeshError::InvalidJunction
        );
    }

    #[test]
    fn road_mesh_layers_preserve_lane_bus_bike_and_tram_categories() {
        let bus = build_road_mesh_layers(
            &line_polyline((0, 0), (256, 0)),
            catalog_profile(profile_ids::BUS_SERVICE_ONLY),
            default_coords(),
            BuildOptions::default(),
        )
        .unwrap();
        assert!(!bus.surface.indices.is_empty());
        assert!(!bus.bus_markings.indices.is_empty());
        assert!(!bus.lane_markings.indices.is_empty());
        assert!(bus.bike_markings.indices.is_empty());
        assert!(bus.tram_markings.indices.is_empty());

        let bike = build_road_mesh_layers(
            &line_polyline((0, 0), (256, 0)),
            catalog_profile(profile_ids::SMALL_BIKE_LANE_STREET),
            default_coords(),
            BuildOptions::default(),
        )
        .unwrap();
        assert!(!bike.bike_markings.indices.is_empty());

        let tram = build_road_mesh_layers(
            &line_polyline((0, 0), (256, 0)),
            catalog_profile(profile_ids::TRAM_ONLY),
            default_coords(),
            BuildOptions::default(),
        )
        .unwrap();
        assert!(!tram.tram_markings.indices.is_empty());
        assert!(tram.bus_markings.indices.is_empty());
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
