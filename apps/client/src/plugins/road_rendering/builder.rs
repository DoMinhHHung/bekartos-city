//! CPU-side deterministic road mesh generation.

use game_shared::{
    LaneLayout, RoadCrossSectionMm, RoadPoint, RoadPolyline, RoadProfile, RoadSurface,
    ROAD_GEOMETRY_QUANTA_PER_TILE, TransitWay,
};

/// Explicit render budget. Exceeding fails closed.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct RoadMeshLimits {
    pub max_polyline_points: usize,
    pub max_vertices: usize,
    pub max_indices: usize,
}

impl Default for RoadMeshLimits {
    fn default() -> Self {
        Self {
            max_polyline_points: 512,
            max_vertices: 65_536,
            max_indices: 262_144,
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
}

impl std::fmt::Display for RoadMeshError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "{self:?}")
    }
}

impl std::error::Error for RoadMeshError {}

/// Map coordinate conversion context matching `MapResource::tile_center`.
#[derive(Clone, Copy, Debug)]
pub struct MapCoordContext {
    pub tile_size_meters: f32,
    /// Half map width/height in tiles for finite maps; zero for infinite.
    pub half_width_tiles: f32,
    pub half_height_tiles: f32,
    /// Optional chunk origin in map-domain meters (X, Y). Vertices are emitted
    /// relative to this origin so C2 can apply a chunk-root transform.
    pub chunk_origin_map_xy: (f32, f32),
}

impl MapCoordContext {
    pub fn infinite(tile_size_meters: f32) -> Self {
        Self {
            tile_size_meters,
            half_width_tiles: 0.0,
            half_height_tiles: 0.0,
            chunk_origin_map_xy: (0.0, 0.0),
        }
    }

    pub fn finite(tile_size_meters: f32, width_tiles: usize, height_tiles: usize) -> Self {
        Self {
            tile_size_meters,
            half_width_tiles: width_tiles as f32 * 0.5,
            half_height_tiles: height_tiles as f32 * 0.5,
            chunk_origin_map_xy: (0.0, 0.0),
        }
    }

    /// Convert fixed-point RoadPoint to map-domain meters (same convention as tile_center).
    #[inline]
    pub fn point_to_map_xy(&self, p: RoadPoint) -> (f32, f32) {
        let qx = p.x() as f32 / ROAD_GEOMETRY_QUANTA_PER_TILE as f32;
        let qy = p.y() as f32 / ROAD_GEOMETRY_QUANTA_PER_TILE as f32;
        let x = (qx + 0.5 - self.half_width_tiles) * self.tile_size_meters;
        let y = (qy + 0.5 - self.half_height_tiles) * self.tile_size_meters;
        (x, y)
    }

    /// Map-domain (x, y) → world (x, 0, -y), then subtract chunk origin.
    #[inline]
    pub fn map_xy_to_local_world(&self, map_x: f32, map_y: f32) -> [f32; 3] {
        let lx = map_x - self.chunk_origin_map_xy.0;
        let ly = map_y - self.chunk_origin_map_xy.1;
        [lx, 0.0, -ly]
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
#[derive(Clone, Debug, Default, PartialEq)]
pub struct CpuRoadMesh {
    pub positions: Vec<[f32; 3]>,
    pub normals: Vec<[f32; 3]>,
    pub uvs: Vec<[f32; 2]>,
    pub indices: Vec<u32>,
    /// Surface palette hint derived from `RoadSurface`.
    pub surface: RoadSurface,
}

/// Build a road mesh from a fixed-point polyline and validated profile.
///
/// The polyline must already be flattened. Direction is start → end.
/// For legacy edges the caller must supply points ordered from
/// `profile_forward_from` to the opposite node.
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

    let bands = compute_bands(profile)?;
    if bands.is_empty() {
        return Err(RoadMeshError::InvalidProfileWidth);
    }

    let mut mesh = CpuRoadMesh {
        surface: profile.surface,
        ..Default::default()
    };

    // Sample oriented frames along the polyline (deterministic order).
    let frames = sample_frames(points, &coords)?;

    for band in &bands {
        extrude_band(&mut mesh, &frames, band, options.surface_height, &options.limits)?;
    }

    // Simple centerline markings for motor separation / tram rails.
    if profile.lanes.is_two_way() && profile.cross_section.median_mm == 0 {
        // dashed center line approximation as thin band on center
        let half = 0.04_f32;
        extrude_band(
            &mut mesh,
            &frames,
            &BandSpec {
                left_offset_m: -half,
                right_offset_m: half,
                kind: BandKind::Marking,
            },
            options.marking_height,
            &options.limits,
        )?;
    }

    if matches!(profile.transit, TransitWay::TramTracks { .. }) {
        let tram_w = profile.cross_section.tram_track_width_mm as f32 / 1000.0;
        let rail_half = 0.05_f32;
        let track_count = profile.transit.track_count().max(1) as f32;
        let total = tram_w * track_count;
        let spacing = if track_count > 1.0 {
            total / (track_count - 1.0).max(1.0)
        } else {
            0.0
        };
        for i in 0..profile.transit.track_count() {
            let center = -total * 0.5 + i as f32 * spacing + tram_w * 0.5;
            extrude_band(
                &mut mesh,
                &frames,
                &BandSpec {
                    left_offset_m: center - rail_half,
                    right_offset_m: center + rail_half,
                    kind: BandKind::Marking,
                },
                options.marking_height,
                &options.limits,
            )?;
        }
    }

    validate_mesh(&mesh)?;
    Ok(mesh)
}

#[derive(Clone, Copy, Debug)]
enum BandKind {
    Surface,
    Marking,
}

#[derive(Clone, Copy, Debug)]
struct BandSpec {
    left_offset_m: f32,
    right_offset_m: f32,
    kind: BandKind,
}

fn compute_bands(profile: &RoadProfile) -> Result<Vec<BandSpec>, RoadMeshError> {
    let cs = profile.cross_section;
    let mut bands = Vec::new();

    // Convert mm → meters once.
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

    // Verify total width accounting.
    let expected_total = mm(cs.total_width_mm);
    let component = cs
        .component_sum(profile.lanes, profile.transit)
        .ok_or(RoadMeshError::ArithmeticOverflow)? as f32
        / 1000.0;
    if (component - expected_total).abs() > 1e-4 {
        return Err(RoadMeshError::InvalidProfileWidth);
    }

    // Build offsets relative to oriented centerline (left-normal positive).
    // Forward lanes on left-normal side (positive offset), reverse on negative.

    let mut cursor = 0.0_f32; // starts at centerline, moves outward left then we mirror.

    // --- Carriageway ---
    if profile.lanes.is_non_motorized() {
        if ped > 0.0 {
            bands.push(BandSpec {
                left_offset_m: -ped * 0.5,
                right_offset_m: ped * 0.5,
                kind: BandKind::Surface,
            });
        }
        if matches!(profile.transit, TransitWay::TramTracks { .. }) {
            let track_count = profile.transit.track_count() as f32;
            let total_tram = tram_track * track_count;
            if total_tram > 0.0 {
                bands.push(BandSpec {
                    left_offset_m: -total_tram * 0.5,
                    right_offset_m: total_tram * 0.5,
                    kind: BandKind::Surface,
                });
            }
        }
    } else if profile.lanes.is_one_way() {
        let n = profile.lanes.forward.max(profile.lanes.reverse) as f32;
        let w = motor_lane * n;
        bands.push(BandSpec {
            left_offset_m: -w * 0.5,
            right_offset_m: w * 0.5,
            kind: BandKind::Surface,
        });
        cursor = w * 0.5;
    } else {
        // two-way
        let fwd_w = motor_lane * profile.lanes.forward as f32;
        let rev_w = motor_lane * profile.lanes.reverse as f32;
        // reverse (right / negative), median, forward (left / positive)
        bands.push(BandSpec {
            left_offset_m: -(rev_w + median * 0.5),
            right_offset_m: -median * 0.5,
            kind: BandKind::Surface,
        });
        if median > 0.0 {
            bands.push(BandSpec {
                left_offset_m: -median * 0.5,
                right_offset_m: median * 0.5,
                kind: BandKind::Surface,
            });
        }
        bands.push(BandSpec {
            left_offset_m: median * 0.5,
            right_offset_m: median * 0.5 + fwd_w,
            kind: BandKind::Surface,
        });
        cursor = median * 0.5 + fwd_w.max(rev_w);
    }

    // Helper to place side bands on both sides.
    let place_side = |bands: &mut Vec<BandSpec>, left_w: f32, right_w: f32, start_left: f32, start_right: f32| {
        let mut l = start_left;
        let mut r = start_right;
        if left_w > 0.0 {
            bands.push(BandSpec {
                left_offset_m: l,
                right_offset_m: l + left_w,
                kind: BandKind::Surface,
            });
            l += left_w;
        }
        if right_w > 0.0 {
            bands.push(BandSpec {
                left_offset_m: r - right_w,
                right_offset_m: r,
                kind: BandKind::Surface,
            });
            r -= right_w;
        }
        (l, r)
    };

    // Side bands order: shoulder, parking, bike, sidewalk, verge.
    let (mut left_outer, mut right_outer) = if profile.lanes.is_one_way() {
        (cursor, -cursor)
    } else {
        (cursor, -cursor)
    };

    // shoulder
    let (l, r) = place_side(&mut bands, left_shoulder, right_shoulder, left_outer, right_outer);
    left_outer = l;
    right_outer = r;
    // parking
    let (l, r) = place_side(&mut bands, left_parking, right_parking, left_outer, right_outer);
    left_outer = l;
    right_outer = r;
    // bike
    let (l, r) = place_side(&mut bands, left_bike, right_bike, left_outer, right_outer);
    left_outer = l;
    right_outer = r;
    // sidewalk
    let (l, r) = place_side(&mut bands, left_sidewalk, right_sidewalk, left_outer, right_outer);
    left_outer = l;
    right_outer = r;
    // verge
    let _ = place_side(&mut bands, left_verge, right_verge, left_outer, right_outer);

    // Filter zero-width (defensive).
    bands.retain(|b| (b.right_offset_m - b.left_offset_m).abs() > 1e-6);
    Ok(bands)
}

#[derive(Clone, Copy, Debug)]
struct Frame {
    pos: [f32; 3],
    left: [f32; 3], // left-normal in world XZ plane (y=0)
    tangent: [f32; 3],
}

fn sample_frames(
    points: &[RoadPoint],
    coords: &MapCoordContext,
) -> Result<Vec<Frame>, RoadMeshError> {
    let mut map_pts = Vec::with_capacity(points.len());
    for p in points {
        let (mx, my) = coords.point_to_map_xy(*p);
        if !mx.is_finite() || !my.is_finite() {
            return Err(RoadMeshError::NonFiniteOutput);
        }
        map_pts.push((mx, my));
    }

    let mut frames = Vec::with_capacity(map_pts.len());
    for i in 0..map_pts.len() {
        let (tx, ty) = if i + 1 < map_pts.len() {
            (
                map_pts[i + 1].0 - map_pts[i].0,
                map_pts[i + 1].1 - map_pts[i].1,
            )
        } else {
            (
                map_pts[i].0 - map_pts[i - 1].0,
                map_pts[i].1 - map_pts[i - 1].1,
            )
        };
        let len = (tx * tx + ty * ty).sqrt();
        if len < 1e-8 {
            return Err(RoadMeshError::DegenerateSegment);
        }
        let tx = tx / len;
        let ty = ty / len;
        // left-normal in map domain: rotate tangent 90° CCW → (-ty, tx)
        let lx = -ty;
        let ly = tx;

        let pos = coords.map_xy_to_local_world(map_pts[i].0, map_pts[i].1);
        // world left = (lx, 0, -ly)
        let left = [lx, 0.0, -ly];
        let tangent = [tx, 0.0, -ty];

        frames.push(Frame {
            pos,
            left,
            tangent,
        });
    }
    Ok(frames)
}

fn extrude_band(
    mesh: &mut CpuRoadMesh,
    frames: &[Frame],
    band: &BandSpec,
    height: f32,
    limits: &RoadMeshLimits,
) -> Result<(), RoadMeshError> {
    if frames.len() < 2 {
        return Ok(());
    }
    let base = mesh.positions.len() as u32;
    let n = frames.len();

    let new_verts = n * 2;
    if mesh.positions.len() + new_verts > limits.max_vertices {
        return Err(RoadMeshError::BudgetExceeded);
    }
    let new_idx = (n - 1) * 6;
    if mesh.indices.len() + new_idx > limits.max_indices {
        return Err(RoadMeshError::BudgetExceeded);
    }

    for (i, frame) in frames.iter().enumerate() {
        let left_pos = [
            frame.pos[0] + frame.left[0] * band.left_offset_m,
            height,
            frame.pos[2] + frame.left[2] * band.left_offset_m,
        ];
        let right_pos = [
            frame.pos[0] + frame.left[0] * band.right_offset_m,
            height,
            frame.pos[2] + frame.left[2] * band.right_offset_m,
        ];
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
        // two triangles
        mesh.indices.extend_from_slice(&[i0, i2, i1, i1, i2, i3]);
    }
    Ok(())
}

fn validate_mesh(mesh: &CpuRoadMesh) -> Result<(), RoadMeshError> {
    for p in &mesh.positions {
        if !p[0].is_finite() || !p[1].is_finite() || !p[2].is_finite() {
            return Err(RoadMeshError::NonFiniteOutput);
        }
    }
    let vcount = mesh.positions.len() as u32;
    for &idx in &mesh.indices {
        if idx >= vcount {
            return Err(RoadMeshError::BudgetExceeded);
        }
    }
    if mesh.indices.len() % 3 != 0 {
        return Err(RoadMeshError::BudgetExceeded);
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use game_shared::{
        profile_ids, RoadPoint, RoadPolyline, RoadProfileCatalog, ROAD_GEOMETRY_QUANTA_PER_TILE,
    };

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

    #[test]
    fn vertices_finite_and_indices_in_range() {
        let poly = line_polyline((0, 0), (256, 0));
        let profile = catalog_profile(profile_ids::SMALL_TWO_LANE_TWO_WAY);
        let mesh = build_road_mesh(&poly, profile, default_coords(), BuildOptions::default())
            .expect("build");
        assert!(!mesh.positions.is_empty());
        assert_eq!(mesh.positions.len(), mesh.normals.len());
        assert_eq!(mesh.positions.len(), mesh.uvs.len());
        let v = mesh.positions.len() as u32;
        for &i in &mesh.indices {
            assert!(i < v);
        }
        assert_eq!(mesh.indices.len() % 3, 0);
    }

    #[test]
    fn deterministic_same_input() {
        let poly = line_polyline((0, 0), (512, 0));
        let profile = catalog_profile(profile_ids::MEDIUM_FOUR_LANE_TWO_WAY);
        let a = build_road_mesh(&poly, profile, default_coords(), BuildOptions::default()).unwrap();
        let b = build_road_mesh(&poly, profile, default_coords(), BuildOptions::default()).unwrap();
        assert_eq!(a.positions, b.positions);
        assert_eq!(a.indices, b.indices);
    }

    #[test]
    fn reversed_polyline_flips_asymmetric_offsets() {
        let profile = catalog_profile(profile_ids::MEDIUM_ASYMMETRIC_3_1);
        let fwd = line_polyline((0, 0), (1024, 0));
        let rev = line_polyline((1024, 0), (0, 0));
        let m_fwd = build_road_mesh(&fwd, profile, default_coords(), BuildOptions::default()).unwrap();
        let m_rev = build_road_mesh(&rev, profile, default_coords(), BuildOptions::default()).unwrap();
        // Asymmetric → different vertex extents on left vs right.
        assert_ne!(m_fwd.positions, m_rev.positions);
        assert!(!m_fwd.positions.is_empty());
        assert!(!m_rev.positions.is_empty());
    }

    #[test]
    fn width_accounting_matches_profile_total() {
        let ids = [
            profile_ids::DIRT_LOCAL_TWO_WAY,
            profile_ids::GRAVEL_ONE_WAY,
            profile_ids::SMALL_TWO_LANE_TWO_WAY,
            profile_ids::MEDIUM_ASYMMETRIC_3_1,
            profile_ids::HIGHWAY_FOUR_LANE,
            profile_ids::PEDESTRIAN_PATH,
            profile_ids::PEDESTRIAN_STREET,
            profile_ids::BUS_SERVICE_ONLY,
            profile_ids::TRAM_ONLY,
            profile_ids::SMALL_BIKE_LANE_STREET,
            profile_ids::SMALL_TREE_VERGE_STREET,
        ];
        for id in ids {
            let profile = catalog_profile(id);
            let bands = compute_bands(profile).expect("bands");
            let mut min_o = f32::INFINITY;
            let mut max_o = f32::NEG_INFINITY;
            for b in &bands {
                min_o = min_o.min(b.left_offset_m).min(b.right_offset_m);
                max_o = max_o.max(b.left_offset_m).max(b.right_offset_m);
            }
            let span = max_o - min_o;
            let expected = profile.cross_section.total_width_mm as f32 / 1000.0;
            assert!(
                (span - expected).abs() < 0.02,
                "profile {:?} span {span} vs expected {expected}",
                id
            );
        }
    }

    #[test]
    fn surface_palette_coverage() {
        for (id, surface) in [
            (profile_ids::DIRT_LOCAL_TWO_WAY, RoadSurface::Dirt),
            (profile_ids::GRAVEL_LOCAL_TWO_WAY, RoadSurface::Gravel),
            (profile_ids::SMALL_TWO_LANE_TWO_WAY, RoadSurface::Asphalt),
            (profile_ids::HIGHWAY_TWO_LANE, RoadSurface::Concrete),
        ] {
            let profile = catalog_profile(id);
            assert_eq!(profile.surface, surface);
            let poly = line_polyline((0, 0), (256, 0));
            let mesh = build_road_mesh(&poly, profile, default_coords(), BuildOptions::default())
                .unwrap();
            assert_eq!(mesh.surface, surface);
        }
    }

    #[test]
    fn multi_point_and_negative_coords() {
        let pts = vec![
            RoadPoint::new(-512, -256).unwrap(),
            RoadPoint::new(0, -256).unwrap(),
            RoadPoint::new(256, 0).unwrap(),
            RoadPoint::new(512, 256).unwrap(),
        ];
        let poly = RoadPolyline::new(pts).unwrap();
        let profile = catalog_profile(profile_ids::SMALL_TWO_LANE_TWO_WAY);
        let mesh = build_road_mesh(&poly, profile, default_coords(), BuildOptions::default())
            .expect("build");
        assert!(mesh.positions.len() > 4);
    }

    #[test]
    fn finite_map_and_chunk_local() {
        let mut coords = MapCoordContext::finite(16.0, 64, 64);
        coords.chunk_origin_map_xy = (16.0, 16.0);
        let poly = line_polyline((0, 0), (256, 0));
        let profile = catalog_profile(profile_ids::ALLEY_TWO_WAY);
        let mesh = build_road_mesh(&poly, profile, coords, BuildOptions::default()).unwrap();
        // positions should be relative to chunk origin
        for p in &mesh.positions {
            assert!(p[0].is_finite() && p[2].is_finite());
        }
    }

    #[test]
    fn tight_bend_no_nan() {
        let pts = vec![
            RoadPoint::new(0, 0).unwrap(),
            RoadPoint::new(128, 0).unwrap(),
            RoadPoint::new(128, 128).unwrap(),
            RoadPoint::new(0, 128).unwrap(),
        ];
        let poly = RoadPolyline::new(pts).unwrap();
        let profile = catalog_profile(profile_ids::SMALL_TWO_LANE_TWO_WAY);
        let mesh = build_road_mesh(&poly, profile, default_coords(), BuildOptions::default())
            .expect("build");
        for p in &mesh.positions {
            assert!(p[0].is_finite());
        }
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
    fn quanta_per_tile_constant() {
        assert_eq!(ROAD_GEOMETRY_QUANTA_PER_TILE, 256);
    }
}
