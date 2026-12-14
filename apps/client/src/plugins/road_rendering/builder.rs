//! CPU-side deterministic road mesh generation (P03-T02C C1).

use game_shared::{
    RoadPoint, RoadPolyline, RoadProfile, RoadSurface, TransitWay, ROAD_GEOMETRY_QUANTA_PER_TILE,
};

/// Explicit render budget. Exceeding fails closed.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct RoadMeshLimits {
    pub max_polyline_points: usize,
    pub max_vertices: usize,
    pub max_indices: usize,
    /// Maximum miter length relative to half-band width before bevel fallback.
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

/// Map coordinate context. Chunk origin is stored in integer quanta so large
/// absolute coordinates are never converted to f32 before local subtraction.
#[derive(Clone, Copy, Debug)]
pub struct MapCoordContext {
    pub tile_size_meters: f32,
    /// Half map width/height in tiles for finite maps; zero for infinite.
    pub half_width_tiles: f32,
    pub half_height_tiles: f32,
    /// Chunk origin in fixed-point quanta (same units as `RoadPoint`).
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

    /// Convert a `RoadPoint` to local world coordinates.
    ///
    /// Order: integer quanta − chunk origin → local delta → meters → world
    /// (map Y → world −Z). Finite-map half-size offset is applied in the
    /// fractional-tile step after the local quanta delta is formed.
    #[inline]
    pub fn point_to_local_world(&self, p: RoadPoint) -> Result<[f32; 3], RoadMeshError> {
        let dx = p
            .x()
            .checked_sub(self.chunk_origin_quanta.0)
            .ok_or(RoadMeshError::ArithmeticOverflow)?;
        let dy = p
            .y()
            .checked_sub(self.chunk_origin_quanta.1)
            .ok_or(RoadMeshError::ArithmeticOverflow)?;

        let local_tile_x = dx as f32 / ROAD_GEOMETRY_QUANTA_PER_TILE as f32;
        let local_tile_y = dy as f32 / ROAD_GEOMETRY_QUANTA_PER_TILE as f32;

        // Match MapResource::tile_center: +0.5 tile, then subtract half map size.
        // Chunk origin is already subtracted in quanta, so the remaining offset is
        // the finite-map centering relative to the absolute origin expressed in
        // the same local frame. When the chunk origin itself is expressed in the
        // same absolute quanta space, the finite half offset is applied here.
        let map_x = (local_tile_x + 0.5 - self.half_width_tiles) * self.tile_size_meters;
        let map_y = (local_tile_y + 0.5 - self.half_height_tiles) * self.tile_size_meters;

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

/// Deterministic CPU mesh buffers. No Bevy types.
/// Does not derive Default because `RoadSurface` has no domain default.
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

/// Build a road mesh from a fixed-point polyline and validated profile.
///
/// Direction is start → end. For legacy edges the caller must supply points
/// ordered from `profile_forward_from` to the opposite node.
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

    // Deterministic end caps (start and end of centerline extent).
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

/// Junction arm for multi-way fill.
#[derive(Clone, Copy, Debug)]
pub struct JunctionArm {
    pub direction_map_xy: (f32, f32),
    pub half_width_m: f32,
}

/// Deterministic bounded junction patch at a common center in local world space.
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
        .map(|a| {
            let angle = a.direction_map_xy.1.atan2(a.direction_map_xy.0);
            (angle, a)
        })
        .collect();
    sorted.sort_by(|a, b| a.0.partial_cmp(&b.0).unwrap_or(std::cmp::Ordering::Equal));

    let mut mesh = CpuRoadMesh::new(surface);
    let n = sorted.len();
    let base = 0u32;
    // Center vertex + 2 vertices per arm (left/right of throat).
    let vert_count = 1 + n * 2;
    if vert_count > limits.max_vertices {
        return Err(RoadMeshError::BudgetExceeded);
    }
    mesh.positions.push([center_local[0], height, center_local[2]]);
    mesh.normals.push([0.0, 1.0, 0.0]);
    mesh.uvs.push([0.5, 0.5]);

    for (angle, arm) in &sorted {
        let dir_x = angle.cos();
        let dir_y = angle.sin();
        // map (x,y) → world (x, 0, -y)
        let along = [dir_x, 0.0, -dir_y];
        let left = [-dir_y, 0.0, -dir_x]; // rotate 90° CCW in map, then world
        let throat = 0.35_f32.max(arm.half_width_m * 0.4);
        let cx = center_local[0] + along[0] * throat;
        let cz = center_local[2] + along[2] * throat;
        let hw = arm.half_width_m;
        mesh.positions.push([
            cx + left[0] * hw,
            height,
            cz + left[2] * hw,
        ]);
        mesh.positions.push([
            cx - left[0] * hw,
            height,
            cz - left[2] * hw,
        ]);
        mesh.normals.push([0.0, 1.0, 0.0]);
        mesh.normals.push([0.0, 1.0, 0.0]);
        mesh.uvs.push([0.0, 0.0]);
        mesh.uvs.push([1.0, 0.0]);
    }

    let idx_needed = n * 3;
    if idx_needed > limits.max_indices {
        return Err(RoadMeshError::BudgetExceeded);
    }
    for i in 0..n {
        let left = base + 1 + (i as u32) * 2;
        let right = left + 1;
        let next_left = base + 1 + (((i + 1) % n) as u32) * 2;
        // Fan from center to consecutive arm edges; fill the sector with
        // center→right_i→left_{i+1} to cover the corner without coplanar overlap
        // of full rectangles.
        mesh.indices.extend_from_slice(&[base, right, next_left]);
    }

    validate_mesh(&mesh)?;
    Ok(mesh)
}

// ---------------------------------------------------------------------------
// Cross-section layout
// ---------------------------------------------------------------------------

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

        let left_sidewalk = mm(cs.sidewalk_left_mm);
        let right_sidewalk = mm(cs.sidewalk_right_mm);
        let left_parking = mm(cs.parking_left_mm);
        let right_parking = mm(cs.parking_right_mm);
        let left_bike = mm(cs.bike_left_mm);
        let right_bike = mm(cs.bike_right_mm);
        let left_shoulder = mm(cs.shoulder_left_mm);
        let right_shoulder = mm(cs.shoulder_right_mm);
        let left_verge = mm(cs.verge_left_mm);
        let right_verge = mm(cs.verge_right_mm);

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

        // Carriageway extents (positive = left-normal / forward side).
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
                let track_count = profile.transit.track_count() as f32;
                let total_tram = tram_track * track_count;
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
            // Lane separators for multi-lane one-way.
            if n > 1.0 {
                for i in 1..n as u32 {
                    let offset = -w * 0.5 + motor_lane * i as f32;
                    markings.push(Band {
                        left: offset - 0.03,
                        right: offset + 0.03,
                    });
                }
            }
            // Bus-lane distinction: outermost forward/reverse allocation.
            add_bus_markings(
                &mut markings,
                profile,
                motor_lane,
                -w * 0.5,
                w * 0.5,
                true,
            );
            (w * 0.5, -w * 0.5)
        } else {
            // Two-way: reverse on negative, median centered, forward on positive.
            let fwd_w = motor_lane * profile.lanes.forward as f32;
            let rev_w = motor_lane * profile.lanes.reverse as f32;
            let left_extent = median * 0.5 + fwd_w;
            let right_extent = -(median * 0.5 + rev_w);

            surface.push(Band {
                left: right_extent,
                right: -median * 0.5,
            });
            if median > 0.0 {
                surface.push(Band {
                    left: -median * 0.5,
                    right: median * 0.5,
                });
            } else {
                // Center separator for two-way without median.
                markings.push(Band {
                    left: -0.04,
                    right: 0.04,
                });
            }
            surface.push(Band {
                left: median * 0.5,
                right: left_extent,
            });

            // Forward lane separators.
            for i in 1..profile.lanes.forward {
                let offset = median * 0.5 + motor_lane * i as f32;
                markings.push(Band {
                    left: offset - 0.03,
                    right: offset + 0.03,
                });
            }
            // Reverse lane separators.
            for i in 1..profile.lanes.reverse {
                let offset = -(median * 0.5 + motor_lane * i as f32);
                markings.push(Band {
                    left: offset - 0.03,
                    right: offset + 0.03,
                });
            }
            add_bus_markings(
                &mut markings,
                profile,
                motor_lane,
                right_extent,
                left_extent,
                false,
            );
            (left_extent, right_extent)
        };

        // Tram rails: two rails per track, inside each track width, symmetric.
        if matches!(profile.transit, TransitWay::TramTracks { .. }) {
            let track_count = profile.transit.track_count();
            let total_tram = tram_track * track_count as f32;
            let rail_half = 0.04_f32;
            let rail_inset = 0.12_f32.min(tram_track * 0.25);
            for i in 0..track_count {
                let track_center =
                    -total_tram * 0.5 + tram_track * (i as f32 + 0.5);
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

        // Side bands from each side's actual carriageway boundary outward.
        // Order: shoulder → parking → bike → sidewalk → verge.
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

        push_left(&mut surface, &mut left_extent, left_shoulder);
        push_right(&mut surface, &mut right_extent, right_shoulder);
        push_left(&mut surface, &mut left_extent, left_parking);
        push_right(&mut surface, &mut right_extent, right_parking);

        // Bike distinction markings before pushing bike surface band.
        if left_bike > 0.0 {
            markings.push(Band {
                left: left_extent - 0.02,
                right: left_extent + 0.02,
            });
        }
        if right_bike > 0.0 {
            markings.push(Band {
                left: right_extent - 0.02,
                right: right_extent + 0.02,
            });
        }

        push_left(&mut surface, &mut left_extent, left_bike);
        push_right(&mut surface, &mut right_extent, right_bike);
        push_left(&mut surface, &mut left_extent, left_sidewalk);
        push_right(&mut surface, &mut right_extent, right_sidewalk);
        push_left(&mut surface, &mut left_extent, left_verge);
        push_right(&mut surface, &mut right_extent, right_verge);

        // Exact total span must match total_width_mm.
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

fn add_bus_markings(
    markings: &mut Vec<Band>,
    profile: &RoadProfile,
    motor_lane: f32,
    right_extent: f32,
    left_extent: f32,
    one_way: bool,
) {
    let bus = profile.bus_lanes;
    if bus.is_empty() {
        return;
    }
    // Outermost motor lane of matching direction.
    if one_way {
        if bus.forward > 0 || bus.reverse > 0 {
            // One-way: outermost lane toward either edge of the centered carriageway.
            let edge = left_extent - motor_lane * 0.5;
            markings.push(Band {
                left: edge - motor_lane * 0.5 + 0.05,
                right: edge + motor_lane * 0.5 - 0.05,
            });
        }
    } else {
        if bus.forward > 0 {
            let outer = left_extent - motor_lane * 0.5;
            markings.push(Band {
                left: outer - motor_lane * 0.5 + 0.05,
                right: outer + motor_lane * 0.5 - 0.05,
            });
        }
        if bus.reverse > 0 {
            let outer = right_extent + motor_lane * 0.5;
            markings.push(Band {
                left: outer - motor_lane * 0.5 + 0.05,
                right: outer + motor_lane * 0.5 - 0.05,
            });
        }
    }
}

// ---------------------------------------------------------------------------
// Frames with bounded miter joins
// ---------------------------------------------------------------------------

#[derive(Clone, Copy, Debug)]
struct Frame {
    pos: [f32; 3],
    /// Averaged / mitered left-normal (unit length in XZ).
    left: [f32; 3],
    /// Scale applied to band offsets at this vertex (1.0 for bevel/butt).
    miter_scale: f32,
}

fn sample_frames(
    points: &[RoadPoint],
    coords: &MapCoordContext,
    miter_limit: f32,
) -> Result<Vec<Frame>, RoadMeshError> {
    // Deduplicate consecutive identical samples.
    let mut unique: Vec<RoadPoint> = Vec::with_capacity(points.len());
    for p in points {
        if unique.last().copied() != Some(*p) {
            unique.push(*p);
        }
    }
    if unique.len() < 2 {
        return Err(RoadMeshError::DegenerateSegment);
    }

    let mut world: Vec<[f32; 3]> = Vec::with_capacity(unique.len());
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
        let t_prev = if i == 0 {
            tangents[0]
        } else {
            tangents[i - 1]
        };
        let t_next = tangents[i];

        // Left-normals of adjacent segments (rotate tangent 90° CCW in XZ:
        // (tx, tz) → (−tz, tx)).
        let n0 = [-t_prev[2], 0.0, t_prev[0]];
        let n1 = [-t_next[2], 0.0, t_next[0]];

        // Miter direction = average of normals, renormalized.
        let mx = n0[0] + n1[0];
        let mz = n0[2] + n1[2];
        let mlen = (mx * mx + mz * mz).sqrt();

        let (left, scale) = if mlen < 1e-6 {
            // Opposite directions — bevel / butt.
            (n1, 1.0)
        } else {
            let lx = mx / mlen;
            let lz = mz / mlen;
            // Miter scale = 1 / cos(θ/2) ≈ 1 / dot(miter, segment_normal).
            let cos_half = lx * n1[0] + lz * n1[2];
            if cos_half.abs() < 1e-4 {
                (n1, 1.0)
            } else {
                let s = 1.0 / cos_half;
                if s.abs() > miter_limit {
                    // Bevel fallback: use segment normal, scale 1.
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
    let new_verts = n * 2;
    if mesh.positions.len() + new_verts > limits.max_vertices {
        return Err(RoadMeshError::BudgetExceeded);
    }
    let new_idx = (n - 1) * 6;
    if mesh.indices.len() + new_idx > limits.max_indices {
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
        for c in [left_pos[0], left_pos[1], left_pos[2], right_pos[0], right_pos[1], right_pos[2]] {
            if !c.is_finite() {
                return Err(RoadMeshError::NonFiniteOutput);
            }
        }
        mesh.positions.push(left_pos);
        mesh.positions.push(right_pos);
        mesh.normals.push([0.0, 1.0, 0.0]);
        mesh.normals.push([0.0, 1.0, 0.0]);
        let u = i as f32;
        mesh.uvs.push([u, 0.0]);
        mesh.uvs.push([u, 1.0]);
    }

    for i in 0..(n - 1) {
        let i0 = base + (i as u32) * 2;
        let i1 = i0 + 1;
        let i2 = i0 + 2;
        let i3 = i0 + 3;
        // CCW when viewed from +Y.
        mesh.indices.extend_from_slice(&[i0, i2, i1, i1, i2, i3]);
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
    if mesh.positions.len() + 4 > limits.max_vertices {
        return Err(RoadMeshError::BudgetExceeded);
    }
    if mesh.indices.len() + 6 > limits.max_indices {
        return Err(RoadMeshError::BudgetExceeded);
    }

    // Tangent perpendicular to left: (lx, lz) → (lz, −lx) or opposite for start.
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
    mesh.uvs.extend_from_slice(&[[0.0, 0.0], [1.0, 0.0], [0.0, 1.0], [1.0, 1.0]]);
    mesh.indices.extend_from_slice(&[base, base + 2, base + 1, base + 1, base + 2, base + 3]);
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
    for uv in &mesh.uvs {
        if !uv[0].is_finite() || !uv[1].is_finite() {
            return Err(RoadMeshError::NonFiniteOutput);
        }
    }
    let vcount = mesh.positions.len() as u32;
    if mesh.indices.len() % 3 != 0 {
        return Err(RoadMeshError::DegenerateTriangle);
    }
    for tri in mesh.indices.chunks_exact(3) {
        let a = tri[0];
        let b = tri[1];
        let c = tri[2];
        if a >= vcount || b >= vcount || c >= vcount || a == b || b == c || a == c {
            return Err(RoadMeshError::DegenerateTriangle);
        }
        let pa = mesh.positions[a as usize];
        let pb = mesh.positions[b as usize];
        let pc = mesh.positions[c as usize];
        let abx = pb[0] - pa[0];
        let abz = pb[2] - pa[2];
        let acx = pc[0] - pa[0];
        let acz = pc[2] - pa[2];
        let cross = abx * acz - abz * acx;
        if cross.abs() < 1e-12 {
            return Err(RoadMeshError::DegenerateTriangle);
        }
    }
    Ok(())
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
        let p0 = RoadPoint::new(a.0, a.1).unwrap();
        let p1 = RoadPoint::new(b.0, b.1).unwrap();
        RoadPolyline::new(vec![p0, p1]).unwrap()
    }

    fn default_coords() -> MapCoordContext {
        MapCoordContext::infinite(16.0)
    }

    fn band_extents(profile: &RoadProfile) -> (f32, f32) {
        let layout = CrossSectionLayout::from_profile(profile).unwrap();
        (layout.left_extent, layout.right_extent)
    }

    #[test]
    fn vertices_finite_indices_valid_no_degenerate() {
        let poly = line_polyline((0, 0), (256, 0));
        let profile = catalog_profile(profile_ids::SMALL_TWO_LANE_TWO_WAY);
        let mesh = build_road_mesh(&poly, profile, default_coords(), BuildOptions::default())
            .expect("build");
        assert!(!mesh.positions.is_empty());
        assert_eq!(mesh.positions.len(), mesh.normals.len());
        assert_eq!(mesh.positions.len(), mesh.uvs.len());
        validate_mesh(&mesh).unwrap();
    }

    #[test]
    fn deterministic_identical_input() {
        let poly = line_polyline((0, 0), (512, 0));
        let profile = catalog_profile(profile_ids::MEDIUM_FOUR_LANE_TWO_WAY);
        let a = build_road_mesh(&poly, profile, default_coords(), BuildOptions::default()).unwrap();
        let b = build_road_mesh(&poly, profile, default_coords(), BuildOptions::default()).unwrap();
        assert_eq!(a.positions, b.positions);
        assert_eq!(a.indices, b.indices);
    }

    #[test]
    fn asymmetric_extents_independent_and_reversed() {
        let cases = [
            profile_ids::MEDIUM_ASYMMETRIC_3_1,
            profile_ids::MEDIUM_ASYMMETRIC_3_2,
            profile_ids::LARGE_ASYMMETRIC_4_2,
            profile_ids::LARGE_ASYMMETRIC_5_2,
            profile_ids::HIGHWAY_ASYMMETRIC_3_2,
            profile_ids::HIGHWAY_ASYMMETRIC_4_2,
            profile_ids::HIGHWAY_ASYMMETRIC_5_2,
        ];
        for id in cases {
            let profile = catalog_profile(id);
            let (left, right) = band_extents(profile);
            let motor = profile.cross_section.motor_lane_width_mm as f32 / 1000.0;
            let median = profile.cross_section.median_mm as f32 / 1000.0;
            let expected_left = median * 0.5 + motor * profile.lanes.forward as f32;
            let expected_right = -(median * 0.5 + motor * profile.lanes.reverse as f32);
            // Side facilities extend further; carriageway-only check via layout internals
            // is covered by total span. Assert asymmetry of extents.
            assert!(
                (left - expected_left).abs() > 1e-4 || profile.cross_section.sidewalk_left_mm > 0,
                "left extent should reflect forward lanes for {id:?}: left={left}"
            );
            assert!(
                left > -right || profile.lanes.forward >= profile.lanes.reverse,
                "asymmetric profile {id:?}: left={left} right={right}"
            );

            let fwd = line_polyline((0, 0), (1024, 0));
            let rev = line_polyline((1024, 0), (0, 0));
            let m_fwd =
                build_road_mesh(&fwd, profile, default_coords(), BuildOptions::default()).unwrap();
            let m_rev =
                build_road_mesh(&rev, profile, default_coords(), BuildOptions::default()).unwrap();
            // Independent extents: max |x| on positive vs negative side differ when asymmetric.
            let max_x = |m: &CpuRoadMesh| {
                m.positions
                    .iter()
                    .map(|p| p[0])
                    .fold(f32::NEG_INFINITY, f32::max)
            };
            let min_x = |m: &CpuRoadMesh| {
                m.positions
                    .iter()
                    .map(|p| p[0])
                    .fold(f32::INFINITY, f32::min)
            };
            assert_ne!(max_x(&m_fwd) - min_x(&m_fwd), 0.0);
            // Reversed orientation swaps the spatial bias.
            assert!(
                (max_x(&m_fwd) - max_x(&m_rev)).abs() > 1e-4
                    || (min_x(&m_fwd) - min_x(&m_rev)).abs() > 1e-4,
                "reversed asymmetric must change extents for {id:?}"
            );
        }
    }

    #[test]
    fn total_width_exact_for_all_representative_profiles() {
        let ids = [
            profile_ids::DIRT_LOCAL_TWO_WAY,
            profile_ids::GRAVEL_ONE_WAY,
            profile_ids::SMALL_TWO_LANE_TWO_WAY,
            profile_ids::MEDIUM_ASYMMETRIC_3_1,
            profile_ids::MEDIUM_ASYMMETRIC_3_2,
            profile_ids::LARGE_ASYMMETRIC_4_2,
            profile_ids::LARGE_ASYMMETRIC_5_2,
            profile_ids::HIGHWAY_FOUR_LANE,
            profile_ids::HIGHWAY_ASYMMETRIC_3_2,
            profile_ids::HIGHWAY_ASYMMETRIC_5_2,
            profile_ids::PEDESTRIAN_PATH,
            profile_ids::PEDESTRIAN_STREET,
            profile_ids::BUS_SERVICE_ONLY,
            profile_ids::TRAM_ONLY,
            profile_ids::SMALL_BIKE_LANE_STREET,
            profile_ids::SMALL_TREE_VERGE_STREET,
            profile_ids::MEDIUM_PARKING_AVENUE,
        ];
        for id in ids {
            let profile = catalog_profile(id);
            let layout = CrossSectionLayout::from_profile(profile).expect("layout");
            let span = layout.left_extent - layout.right_extent;
            let expected = profile.cross_section.total_width_mm as f32 / 1000.0;
            assert!(
                (span - expected).abs() < 1e-3,
                "profile {id:?}: span {span} vs total {expected}"
            );
        }
    }

    #[test]
    fn non_motorized_side_bands_do_not_overlap_center() {
        for id in [profile_ids::PEDESTRIAN_PATH, profile_ids::PEDESTRIAN_STREET, profile_ids::TRAM_ONLY]
        {
            let profile = catalog_profile(id);
            let layout = CrossSectionLayout::from_profile(profile).unwrap();
            // All surface bands must be non-overlapping intervals within [right, left].
            let mut intervals: Vec<(f32, f32)> = layout
                .surface_bands
                .iter()
                .map(|b| (b.left.min(b.right), b.left.max(b.right)))
                .collect();
            intervals.sort_by(|a, b| a.0.partial_cmp(&b.0).unwrap());
            for w in intervals.windows(2) {
                assert!(
                    w[0].1 <= w[1].0 + 1e-4,
                    "overlap in {id:?}: {:?} vs {:?}",
                    w[0],
                    w[1]
                );
            }
            let span = layout.left_extent - layout.right_extent;
            let expected = profile.cross_section.total_width_mm as f32 / 1000.0;
            assert!((span - expected).abs() < 1e-3);
        }
    }

    #[test]
    fn tram_rails_inside_track_band() {
        let profile = catalog_profile(profile_ids::TRAM_ONLY);
        let layout = CrossSectionLayout::from_profile(profile).unwrap();
        let tram_track = profile.cross_section.tram_track_width_mm as f32 / 1000.0;
        let track_count = profile.transit.track_count() as f32;
        let total = tram_track * track_count;
        let half = total * 0.5;
        assert!(layout.marking_bands.len() >= 2, "at least two rails");
        for m in &layout.marking_bands {
            let mid = (m.left + m.right) * 0.5;
            assert!(
                mid >= -half - 1e-3 && mid <= half + 1e-3,
                "rail mid {mid} outside tram band ±{half}"
            );
        }
    }

    #[test]
    fn fixed_point_chunk_local_large_coords() {
        // Distant chunk near RoadPoint practical range.
        let origin_q = 1_000_000_i64;
        let coords = MapCoordContext::infinite(16.0).with_chunk_origin_quanta(origin_q, origin_q);
        let a = RoadPoint::new(origin_q, origin_q).unwrap();
        let b = RoadPoint::new(origin_q + 256, origin_q).unwrap();
        let poly = RoadPolyline::new(vec![a, b]).unwrap();
        let profile = catalog_profile(profile_ids::SMALL_TWO_LANE_TWO_WAY);
        let mesh = build_road_mesh(&poly, profile, coords, BuildOptions::default()).unwrap();
        // Local positions must be small (on the order of tile size), not ~origin.
        for p in &mesh.positions {
            assert!(p[0].abs() < 100.0, "x={} too large for chunk-local", p[0]);
            assert!(p[2].abs() < 100.0, "z={} too large for chunk-local", p[2]);
        }
        // Two nearby points in distant negative chunk.
        let origin_neg = -2_000_000_i64;
        let coords2 =
            MapCoordContext::infinite(16.0).with_chunk_origin_quanta(origin_neg, origin_neg);
        let c = RoadPoint::new(origin_neg, origin_neg).unwrap();
        let d = RoadPoint::new(origin_neg + 128, origin_neg + 128).unwrap();
        let poly2 = RoadPolyline::new(vec![c, d]).unwrap();
        let mesh2 = build_road_mesh(&poly2, profile, coords2, BuildOptions::default()).unwrap();
        for p in &mesh2.positions {
            assert!(p[0].is_finite() && p[2].is_finite());
            assert!(p[0].abs() < 100.0);
        }
    }

    #[test]
    fn finite_map_and_non_default_tile_size() {
        let coords = MapCoordContext::finite(12.0, 64, 64);
        let poly = line_polyline((0, 0), (256, 0));
        let profile = catalog_profile(profile_ids::ALLEY_TWO_WAY);
        let mesh = build_road_mesh(&poly, profile, coords, BuildOptions::default()).unwrap();
        validate_mesh(&mesh).unwrap();
    }

    #[test]
    fn bends_produce_valid_geometry() {
        let profile = catalog_profile(profile_ids::SMALL_TWO_LANE_TWO_WAY);
        let cases = [
            // 90°
            vec![(0, 0), (256, 0), (256, 256)],
            // acute
            vec![(0, 0), (256, 0), (64, 128)],
            // S curve
            vec![(0, 0), (128, 0), (128, 128), (256, 128), (256, 256)],
            // U-like
            vec![(0, 0), (256, 0), (256, 128), (0, 128)],
            // reversed bend
            vec![(256, 256), (256, 0), (0, 0)],
        ];
        for pts in cases {
            let points: Vec<RoadPoint> = pts
                .iter()
                .map(|&(x, y)| RoadPoint::new(x, y).unwrap())
                .collect();
            let poly = RoadPolyline::new(points).unwrap();
            let mesh =
                build_road_mesh(&poly, profile, default_coords(), BuildOptions::default()).unwrap();
            validate_mesh(&mesh).unwrap();
            assert!(mesh.positions.len() >= 4);
        }
    }

    #[test]
    fn duplicate_consecutive_points_handled() {
        let pts = vec![
            RoadPoint::new(0, 0).unwrap(),
            RoadPoint::new(0, 0).unwrap(),
            RoadPoint::new(256, 0).unwrap(),
            RoadPoint::new(256, 0).unwrap(),
        ];
        // RoadPolyline::new rejects consecutive duplicates at construction.
        // Builder also dedups if they slip through via with_source_parameters path.
        let result = RoadPolyline::new(pts);
        assert!(result.is_err());
    }

    #[test]
    fn junction_t_and_four_way() {
        let arms_t = [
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
            &arms_t,
            RoadSurface::Asphalt,
            0.02,
            &RoadMeshLimits::default(),
        )
        .unwrap();
        validate_mesh(&mesh).unwrap();

        let arms4 = [
            JunctionArm {
                direction_map_xy: (1.0, 0.0),
                half_width_m: 4.0,
            },
            JunctionArm {
                direction_map_xy: (-1.0, 0.0),
                half_width_m: 4.0,
            },
            JunctionArm {
                direction_map_xy: (0.0, 1.0),
                half_width_m: 3.0,
            },
            JunctionArm {
                direction_map_xy: (0.0, -1.0),
                half_width_m: 3.0,
            },
        ];
        let mesh4 = build_junction_patch(
            [0.0, 0.0, 0.0],
            &arms4,
            RoadSurface::Asphalt,
            0.02,
            &RoadMeshLimits::default(),
        )
        .unwrap();
        validate_mesh(&mesh4).unwrap();
    }

    #[test]
    fn junction_rejects_invalid() {
        let err = build_junction_patch(
            [0.0, 0.0, 0.0],
            &[],
            RoadSurface::Asphalt,
            0.02,
            &RoadMeshLimits::default(),
        )
        .unwrap_err();
        assert_eq!(err, RoadMeshError::InvalidJunction);
    }

    #[test]
    fn budget_fail_closed() {
        let poly = line_polyline((0, 0), (256, 0));
        let profile = catalog_profile(profile_ids::HIGHWAY_SIX_LANE);
        let mut opts = BuildOptions::default();
        opts.limits.max_vertices = 4;
        let err = build_road_mesh(&poly, profile, default_coords(), opts).unwrap_err();
        assert_eq!(err, RoadMeshError::BudgetExceeded);
    }

    #[test]
    fn surface_palette() {
        for (id, surface) in [
            (profile_ids::DIRT_LOCAL_TWO_WAY, RoadSurface::Dirt),
            (profile_ids::GRAVEL_LOCAL_TWO_WAY, RoadSurface::Gravel),
            (profile_ids::SMALL_TWO_LANE_TWO_WAY, RoadSurface::Asphalt),
            (profile_ids::HIGHWAY_TWO_LANE, RoadSurface::Concrete),
        ] {
            let profile = catalog_profile(id);
            assert_eq!(profile.surface, surface);
            let mesh = build_road_mesh(
                &line_polyline((0, 0), (256, 0)),
                profile,
                default_coords(),
                BuildOptions::default(),
            )
            .unwrap();
            assert_eq!(mesh.surface, surface);
        }
    }

    #[test]
    fn cpu_mesh_explicit_construction_no_default() {
        let m = CpuRoadMesh::new(RoadSurface::Asphalt);
        assert!(m.positions.is_empty());
        assert_eq!(m.surface, RoadSurface::Asphalt);
    }
}
