use std::{
    collections::{BTreeMap, BTreeSet},
    sync::OnceLock,
};

use bevy::prelude::*;
use game_shared::{
    ChunkCoord, MapResource, ROAD_GEOMETRY_QUANTA_PER_TILE, RoadEdge, RoadEdgeId,
    RoadGeometryNetwork, RoadGraph, RoadNodeId, RoadPoint, RoadPolyline, RoadProfile,
    RoadProfileCatalog, RoadProfileId, RoadSegmentId, RoadSurface, TileCoord,
};

use super::builder::{
    BuildOptions, CpuRoadMesh, JunctionArm, MapCoordContext, RoadMeshError, RoadMeshLimits,
    build_junction_patch, build_road_mesh_layers,
};
use super::clip::{ChunkClipRect, clip_mesh_to_rect};

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub enum RoadMaterialBucket {
    SurfaceDirt,
    SurfaceGravel,
    SurfaceAsphalt,
    SurfaceConcrete,
    MarkingLane,
    MarkingBus,
    MarkingBike,
    MarkingTram,
}

impl RoadMaterialBucket {
    pub fn from_surface(surface: RoadSurface) -> Self {
        match surface {
            RoadSurface::Dirt => Self::SurfaceDirt,
            RoadSurface::Gravel => Self::SurfaceGravel,
            RoadSurface::Asphalt => Self::SurfaceAsphalt,
            RoadSurface::Concrete => Self::SurfaceConcrete,
        }
    }

    pub fn is_surface(self) -> bool {
        matches!(
            self,
            Self::SurfaceDirt | Self::SurfaceGravel | Self::SurfaceAsphalt | Self::SurfaceConcrete
        )
    }

    pub fn color(self) -> Color {
        match self {
            Self::SurfaceDirt => Color::srgb(0.45, 0.32, 0.18),
            Self::SurfaceGravel => Color::srgb(0.55, 0.52, 0.48),
            Self::SurfaceAsphalt => Color::srgb(0.13, 0.14, 0.16),
            Self::SurfaceConcrete => Color::srgb(0.62, 0.62, 0.60),
            Self::MarkingLane => Color::srgb(0.92, 0.90, 0.72),
            Self::MarkingBus => Color::srgb(0.25, 0.45, 0.85),
            Self::MarkingBike => Color::srgb(0.25, 0.70, 0.35),
            Self::MarkingTram => Color::srgb(0.35, 0.35, 0.38),
        }
    }
}

#[derive(Resource, Default)]
pub struct RoadMaterialPalette {
    handles: BTreeMap<RoadMaterialBucket, Handle<StandardMaterial>>,
}

impl RoadMaterialPalette {
    pub fn get(
        &mut self,
        materials: &mut Assets<StandardMaterial>,
        bucket: RoadMaterialBucket,
    ) -> Handle<StandardMaterial> {
        self.handles
            .entry(bucket)
            .or_insert_with(|| {
                materials.add(StandardMaterial {
                    base_color: bucket.color(),
                    perceptual_roughness: 0.85,
                    metallic: 0.0,
                    ..default()
                })
            })
            .clone()
    }

    pub fn len(&self) -> usize {
        self.handles.len()
    }
}

#[derive(Default)]
struct ChunkMeshAssets {
    ids: Vec<AssetId<Mesh>>,
    vertices: usize,
    indices: usize,
}

#[derive(Resource, Default)]
pub struct RoadMeshAssetCache {
    by_chunk: BTreeMap<ChunkCoord, ChunkMeshAssets>,
    total_handles: usize,
    total_vertices: usize,
    total_indices: usize,
}

impl RoadMeshAssetCache {
    pub fn release_chunk(&mut self, meshes: &mut Assets<Mesh>, chunk: ChunkCoord) {
        if let Some(assets) = self.by_chunk.remove(&chunk) {
            let handle_count = assets.ids.len();
            for id in assets.ids {
                meshes.remove(id);
            }
            self.total_handles = self.total_handles.saturating_sub(handle_count);
            self.total_vertices = self.total_vertices.saturating_sub(assets.vertices);
            self.total_indices = self.total_indices.saturating_sub(assets.indices);
        }
    }

    pub fn record(
        &mut self,
        chunk: ChunkCoord,
        handle: &Handle<Mesh>,
        vertices: usize,
        indices: usize,
    ) {
        let entry = self.by_chunk.entry(chunk).or_default();
        entry.ids.push(handle.id());
        entry.vertices = entry.vertices.saturating_add(vertices);
        entry.indices = entry.indices.saturating_add(indices);
        self.total_handles = self.total_handles.saturating_add(1);
        self.total_vertices = self.total_vertices.saturating_add(vertices);
        self.total_indices = self.total_indices.saturating_add(indices);
    }

    pub fn total_handles(&self) -> usize {
        self.total_handles
    }

    pub fn total_vertices(&self) -> usize {
        self.total_vertices
    }

    pub fn total_indices(&self) -> usize {
        self.total_indices
    }

    pub fn chunk_count(&self) -> usize {
        self.by_chunk.len()
    }
}

#[derive(Resource, Default)]
pub struct RoadRenderIndex {
    version: Option<(u64, u32)>,
    curves_by_chunk: BTreeMap<ChunkCoord, BTreeSet<RoadSegmentId>>,
    adjacency_by_point: BTreeMap<RoadPoint, Vec<(RoadSegmentId, RoadPoint, RoadProfileId)>>,
    junctions_by_chunk: BTreeMap<ChunkCoord, BTreeSet<RoadPoint>>,
}

impl RoadRenderIndex {
    pub fn invalidate(&mut self) {
        self.version = None;
    }

    pub fn rebuild_if_stale(&mut self, map: &MapResource, curves: &RoadGeometryNetwork) {
        let version = (curves.revision(), map.tile_size_meters.to_bits());
        if self.version == Some(version) {
            return;
        }

        self.curves_by_chunk.clear();
        self.adjacency_by_point.clear();
        self.junctions_by_chunk.clear();
        let tile_size = map.tile_size_meters;
        if !tile_size.is_finite() || tile_size <= 0.0 {
            self.version = Some(version);
            return;
        }

        let quantum = ROAD_GEOMETRY_QUANTA_PER_TILE;
        for record in curves.segments() {
            let Some(profile) = RoadProfileCatalog::builtin().get(record.profile_id()) else {
                continue;
            };
            let points = record.centerline().points();
            let Some(first) = points.first().copied() else {
                continue;
            };
            let (mut min_x, mut max_x, mut min_y, mut max_y) =
                (first.x(), first.x(), first.y(), first.y());
            for point in points.iter().skip(1) {
                min_x = min_x.min(point.x());
                max_x = max_x.max(point.x());
                min_y = min_y.min(point.y());
                max_y = max_y.max(point.y());
            }
            let halo = ((f64::from(profile_half_width_m(profile)) / f64::from(tile_size)).ceil()
                as i64)
                .saturating_add(1);
            let min_tile_x = min_x.div_euclid(quantum).saturating_sub(halo);
            let max_tile_x = max_x.div_euclid(quantum).saturating_add(halo);
            let min_tile_y = min_y.div_euclid(quantum).saturating_sub(halo);
            let max_tile_y = max_y.div_euclid(quantum).saturating_add(halo);

            for y in min_tile_y..=max_tile_y {
                let Ok(y) = i32::try_from(y) else { continue };
                for x in min_tile_x..=max_tile_x {
                    let Ok(x) = i32::try_from(x) else { continue };
                    if let Some(chunk) = map.chunk_of(TileCoord { x, y }) {
                        self.curves_by_chunk
                            .entry(chunk)
                            .or_default()
                            .insert(record.id());
                    }
                }
            }
        }

        if let Some(topology) = curves.topology() {
            let mut profile_by_segment = BTreeMap::new();
            for junction in topology.junctions() {
                for incident in junction.incidents() {
                    profile_by_segment.insert(incident.segment_id(), incident.profile_id());
                }
            }
            for edge in topology.topology_edges() {
                let Some(profile_id) = profile_by_segment.get(&edge.segment_id()).copied() else {
                    continue;
                };
                self.adjacency_by_point
                    .entry(edge.start())
                    .or_default()
                    .push((edge.segment_id(), edge.end(), profile_id));
                self.adjacency_by_point
                    .entry(edge.end())
                    .or_default()
                    .push((edge.segment_id(), edge.start(), profile_id));
            }

            let junction_halo =
                (((max_profile_half_width_m() + 0.35) / tile_size).ceil() as i64).saturating_add(1);
            for junction in topology.junctions() {
                let point = junction.point();
                let center_x = point.x().div_euclid(quantum);
                let center_y = point.y().div_euclid(quantum);
                for y in
                    center_y.saturating_sub(junction_halo)..=center_y.saturating_add(junction_halo)
                {
                    let Ok(y) = i32::try_from(y) else { continue };
                    for x in center_x.saturating_sub(junction_halo)
                        ..=center_x.saturating_add(junction_halo)
                    {
                        let Ok(x) = i32::try_from(x) else { continue };
                        if let Some(chunk) = map.chunk_of(TileCoord { x, y }) {
                            self.junctions_by_chunk
                                .entry(chunk)
                                .or_default()
                                .insert(point);
                        }
                    }
                }
            }
        }

        self.version = Some(version);
    }
}

pub fn profile_half_width_m(profile: &RoadProfile) -> f32 {
    let cs = profile.cross_section;
    let mm = |value: u32| value as f32 / 1000.0;
    let motor_lane = mm(cs.motor_lane_width_mm);
    let median = mm(cs.median_mm);

    let (left_base, right_base) = if profile.lanes.is_non_motorized() {
        let pedestrian_half = mm(cs.pedestrian_path_width_mm) * 0.5;
        let tram_half = mm(cs.tram_track_width_mm) * profile.transit.track_count() as f32 * 0.5;
        let half = pedestrian_half.max(tram_half);
        (half, half)
    } else if profile.lanes.is_one_way() {
        let half = motor_lane * profile.lanes.forward.max(profile.lanes.reverse) as f32 * 0.5;
        (half, half)
    } else {
        (
            median * 0.5 + motor_lane * profile.lanes.forward as f32,
            median * 0.5 + motor_lane * profile.lanes.reverse as f32,
        )
    };

    let left = left_base
        + mm(cs.shoulder_left_mm)
        + mm(cs.parking_left_mm)
        + mm(cs.bike_left_mm)
        + mm(cs.sidewalk_left_mm)
        + mm(cs.verge_left_mm);
    let right = right_base
        + mm(cs.shoulder_right_mm)
        + mm(cs.parking_right_mm)
        + mm(cs.bike_right_mm)
        + mm(cs.sidewalk_right_mm)
        + mm(cs.verge_right_mm);
    left.max(right)
}

pub fn max_profile_half_width_m() -> f32 {
    static MAX_WIDTH: OnceLock<f32> = OnceLock::new();
    *MAX_WIDTH.get_or_init(|| {
        RoadProfileCatalog::builtin()
            .iter()
            .map(profile_half_width_m)
            .fold(0.0_f32, f32::max)
    })
}

pub fn road_halo_tiles(tile_size_meters: f32) -> i32 {
    if !tile_size_meters.is_finite() || tile_size_meters <= 0.0 {
        return 1;
    }
    (max_profile_half_width_m() / tile_size_meters)
        .ceil()
        .max(1.0)
        .min(i32::MAX as f32) as i32
}

fn map_coord_context(
    map: &MapResource,
    chunk: ChunkCoord,
) -> Option<(MapCoordContext, ChunkClipRect)> {
    let (minimum, maximum) = map.chunk_bounds(chunk)?;
    let tile_size = map.tile_size_meters;
    if !tile_size.is_finite() || tile_size <= 0.0 {
        return None;
    }
    let origin_qx = i64::from(minimum.x).checked_mul(ROAD_GEOMETRY_QUANTA_PER_TILE)?;
    let origin_qy = i64::from(minimum.y).checked_mul(ROAD_GEOMETRY_QUANTA_PER_TILE)?;

    let coords =
        MapCoordContext::infinite(tile_size).with_chunk_origin_quanta(origin_qx, origin_qy);

    let width_tiles = (maximum.x as i64 - minimum.x as i64) as f32;
    let height_tiles = (maximum.y as i64 - minimum.y as i64) as f32;
    let rect = ChunkClipRect {
        min_x: 0.0,
        max_x: width_tiles * tile_size,
        min_z: -height_tiles * tile_size,
        max_z: 0.0,
    };
    Some((coords, rect))
}

pub fn road_root_world_translation(map: &MapResource, chunk: ChunkCoord) -> Option<Vec3> {
    let (minimum, _) = map.chunk_bounds(chunk)?;
    let tile_size = map.tile_size_meters;
    let c = map.tile_center(minimum)?;
    let world_x = c.x - tile_size * 0.5;
    let world_z = -c.y + tile_size * 0.5;
    Some(Vec3::new(world_x, 0.0, world_z))
}

pub fn collect_legacy_edges_for_chunk(
    map: &MapResource,
    roads: &RoadGraph,
    chunk: ChunkCoord,
) -> BTreeSet<RoadEdgeId> {
    let Some((minimum, maximum)) = map.chunk_bounds(chunk) else {
        return BTreeSet::new();
    };
    let halo = road_halo_tiles(map.tile_size_meters);
    let mut edges = BTreeSet::new();
    let min_x = minimum.x.saturating_sub(halo);
    let max_x = maximum.x.saturating_add(halo);
    let min_y = minimum.y.saturating_sub(halo);
    let max_y = maximum.y.saturating_add(halo);
    for y in min_y..max_y {
        for x in min_x..max_x {
            let id = RoadNodeId(TileCoord { x, y });
            if let Some(node) = roads.node(id) {
                for edge_id in node.connected_edges() {
                    edges.insert(*edge_id);
                }
            }
        }
    }
    edges
}

fn oriented_legacy_polyline(edge_id: RoadEdgeId, edge: &RoadEdge) -> Option<RoadPolyline> {
    let start = edge_id.start.0;
    let end = edge_id.end.0;
    let forward = edge.profile_forward_from.0;
    let (a, b) = if forward == start {
        (start, end)
    } else {
        (end, start)
    };
    let p0 = RoadPoint::from_tile(a);
    let p1 = RoadPoint::from_tile(b);
    RoadPolyline::new(vec![p0, p1]).ok()
}

fn centerline_touches_chunk(
    centerline: &RoadPolyline,
    map: &MapResource,
    chunk: ChunkCoord,
    half_width_m: f32,
) -> bool {
    let Some((minimum, maximum)) = map.chunk_bounds(chunk) else {
        return false;
    };
    let tile_size = map.tile_size_meters;
    if !tile_size.is_finite() || tile_size <= 0.0 || !half_width_m.is_finite() || half_width_m < 0.0
    {
        return false;
    }

    let expansion = ((f64::from(half_width_m) / f64::from(tile_size))
        * ROAD_GEOMETRY_QUANTA_PER_TILE as f64)
        .ceil()
        .min(i64::MAX as f64) as i64;
    let Some(min_x) = i64::from(minimum.x)
        .checked_mul(ROAD_GEOMETRY_QUANTA_PER_TILE)
        .and_then(|value| value.checked_sub(ROAD_GEOMETRY_QUANTA_PER_TILE / 2))
        .and_then(|value| value.checked_sub(expansion))
    else {
        return false;
    };
    let Some(max_x) = i64::from(maximum.x)
        .checked_mul(ROAD_GEOMETRY_QUANTA_PER_TILE)
        .and_then(|value| value.checked_sub(ROAD_GEOMETRY_QUANTA_PER_TILE / 2))
        .and_then(|value| value.checked_add(expansion))
    else {
        return false;
    };
    let Some(min_y) = i64::from(minimum.y)
        .checked_mul(ROAD_GEOMETRY_QUANTA_PER_TILE)
        .and_then(|value| value.checked_sub(ROAD_GEOMETRY_QUANTA_PER_TILE / 2))
        .and_then(|value| value.checked_sub(expansion))
    else {
        return false;
    };
    let Some(max_y) = i64::from(maximum.y)
        .checked_mul(ROAD_GEOMETRY_QUANTA_PER_TILE)
        .and_then(|value| value.checked_sub(ROAD_GEOMETRY_QUANTA_PER_TILE / 2))
        .and_then(|value| value.checked_add(expansion))
    else {
        return false;
    };

    centerline.points().windows(2).any(|pair| {
        let a = pair[0];
        let b = pair[1];
        let segment_min_x = a.x().min(b.x());
        let segment_max_x = a.x().max(b.x());
        let segment_min_y = a.y().min(b.y());
        let segment_max_y = a.y().max(b.y());
        segment_max_x >= min_x
            && segment_min_x <= max_x
            && segment_max_y >= min_y
            && segment_min_y <= max_y
    })
}

fn mesh_empty(mesh: &CpuRoadMesh) -> bool {
    mesh.indices.is_empty() || mesh.positions.is_empty()
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct RoadChunkBuildDiagnostics {
    pub source_failures: usize,
    pub budget_failures: usize,
    pub junction_failures: usize,
}

#[derive(Default)]
pub struct RoadChunkBuildReport {
    pub buckets: BTreeMap<RoadMaterialBucket, CpuRoadMesh>,
    pub diagnostics: RoadChunkBuildDiagnostics,
}

#[cfg(test)]
fn build_chunk_road_buckets(
    map: &MapResource,
    roads: &RoadGraph,
    curves: &RoadGeometryNetwork,
    chunk: ChunkCoord,
) -> BTreeMap<RoadMaterialBucket, CpuRoadMesh> {
    build_chunk_road_buckets_with_diagnostics(map, roads, curves, chunk).buckets
}

#[cfg(test)]
fn build_chunk_road_buckets_with_diagnostics(
    map: &MapResource,
    roads: &RoadGraph,
    curves: &RoadGeometryNetwork,
    chunk: ChunkCoord,
) -> RoadChunkBuildReport {
    let mut index = RoadRenderIndex::default();
    index.rebuild_if_stale(map, curves);
    build_chunk_road_buckets_with_index(map, roads, curves, chunk, &index)
}

pub fn build_chunk_road_buckets_with_index(
    map: &MapResource,
    roads: &RoadGraph,
    curves: &RoadGeometryNetwork,
    chunk: ChunkCoord,
    road_index: &RoadRenderIndex,
) -> RoadChunkBuildReport {
    let Some((coords, rect)) = map_coord_context(map, chunk) else {
        return RoadChunkBuildReport::default();
    };
    let catalog = RoadProfileCatalog::builtin();
    let options = BuildOptions::default();
    let legacy_edges = collect_legacy_edges_for_chunk(map, roads, chunk);
    let mut report = RoadChunkBuildReport::default();

    let (legacy_chains, invalid_legacy_sources) = collect_legacy_chains(roads, &legacy_edges);
    report.diagnostics.source_failures = report
        .diagnostics
        .source_failures
        .saturating_add(invalid_legacy_sources);
    for (profile_id, poly) in legacy_chains {
        let Some(profile) = catalog.get(profile_id) else {
            report.diagnostics.source_failures =
                report.diagnostics.source_failures.saturating_add(1);
            continue;
        };
        if !centerline_touches_chunk(&poly, map, chunk, profile_half_width_m(profile)) {
            continue;
        }
        if let Err(error) =
            append_to_buckets(&mut report.buckets, &poly, profile, coords, options, rect)
        {
            report.diagnostics.source_failures =
                report.diagnostics.source_failures.saturating_add(1);
            if error == RoadMeshError::BudgetExceeded {
                report.diagnostics.budget_failures =
                    report.diagnostics.budget_failures.saturating_add(1);
            }
        }
    }

    for segment_id in road_index.curves_by_chunk.get(&chunk).into_iter().flatten() {
        let Some(record) = curves.segment(*segment_id) else {
            continue;
        };
        let Some(profile) = catalog.get(record.profile_id()) else {
            report.diagnostics.source_failures =
                report.diagnostics.source_failures.saturating_add(1);
            continue;
        };
        if let Err(error) = append_to_buckets(
            &mut report.buckets,
            record.centerline(),
            profile,
            coords,
            options,
            rect,
        ) {
            report.diagnostics.source_failures =
                report.diagnostics.source_failures.saturating_add(1);
            if error == RoadMeshError::BudgetExceeded {
                report.diagnostics.budget_failures =
                    report.diagnostics.budget_failures.saturating_add(1);
            }
        }
    }

    report.diagnostics.junction_failures = append_endpoint_junctions(
        &mut report.buckets,
        roads,
        curves,
        &legacy_edges,
        coords,
        rect,
        chunk,
        road_index,
    );
    report.buckets.retain(|_, mesh| !mesh_empty(mesh));
    report
}

fn collect_legacy_chains(
    roads: &RoadGraph,
    candidates: &BTreeSet<RoadEdgeId>,
) -> (Vec<(RoadProfileId, RoadPolyline)>, usize) {
    let mut remaining = candidates.clone();
    let mut chains = Vec::new();
    let mut failures = 0usize;

    while let Some(seed) = remaining.iter().next().copied() {
        remaining.remove(&seed);
        let Some(edge) = roads.edge(seed) else {
            failures = failures.saturating_add(1);
            continue;
        };
        let profile_id = edge.profile_id;
        let Some(seed_polyline) = oriented_legacy_polyline(seed, edge) else {
            failures = failures.saturating_add(1);
            continue;
        };
        let mut points = seed_polyline.points().to_vec();

        // Continue through intersections only along the same directed line.
        // Side branches remain separate sources and are joined by the junction patch.
        while points.len() < 512 {
            let Some(end) = points.last().copied() else {
                break;
            };
            let previous = points[points.len() - 2];
            let Some(wanted_direction) =
                direction_key(end.x() - previous.x(), end.y() - previous.y())
            else {
                break;
            };
            let Ok(tile) = end.to_tile_coord() else {
                break;
            };
            let Some(node) = roads.node(RoadNodeId(tile)) else {
                break;
            };

            let next = node.connected_edges().copied().find(|id| {
                if !remaining.contains(id) {
                    return false;
                }
                let Some(candidate) = roads.edge(*id) else {
                    return false;
                };
                if candidate.profile_id != profile_id {
                    return false;
                }
                let Some(polyline) = oriented_legacy_polyline(*id, candidate) else {
                    return false;
                };
                let candidate_points = polyline.points();
                candidate_points.first().copied() == Some(end)
                    && candidate_points.len() == 2
                    && direction_key(
                        candidate_points[1].x() - candidate_points[0].x(),
                        candidate_points[1].y() - candidate_points[0].y(),
                    ) == Some(wanted_direction)
            });
            let Some(next) = next else { break };
            let Some(next_edge) = roads.edge(next) else {
                remaining.remove(&next);
                failures = failures.saturating_add(1);
                continue;
            };
            let Some(polyline) = oriented_legacy_polyline(next, next_edge) else {
                break;
            };
            remaining.remove(&next);
            points.extend_from_slice(&polyline.points()[1..]);
        }

        // Backward extension uses the same orientation rule so asymmetric lane
        // layouts are never reversed just to produce a longer visual batch.
        while points.len() < 512 {
            let Some(start) = points.first().copied() else {
                break;
            };
            let Some(next_point) = points.get(1).copied() else {
                break;
            };
            let Some(wanted_direction) =
                direction_key(next_point.x() - start.x(), next_point.y() - start.y())
            else {
                break;
            };
            let Ok(tile) = start.to_tile_coord() else {
                break;
            };
            let Some(node) = roads.node(RoadNodeId(tile)) else {
                break;
            };

            let next = node.connected_edges().copied().find(|id| {
                if !remaining.contains(id) {
                    return false;
                }
                let Some(candidate) = roads.edge(*id) else {
                    return false;
                };
                if candidate.profile_id != profile_id {
                    return false;
                }
                let Some(polyline) = oriented_legacy_polyline(*id, candidate) else {
                    return false;
                };
                let candidate_points = polyline.points();
                candidate_points.last().copied() == Some(start)
                    && candidate_points.len() == 2
                    && direction_key(
                        candidate_points[1].x() - candidate_points[0].x(),
                        candidate_points[1].y() - candidate_points[0].y(),
                    ) == Some(wanted_direction)
            });
            let Some(next) = next else { break };
            let Some(next_edge) = roads.edge(next) else {
                remaining.remove(&next);
                failures = failures.saturating_add(1);
                continue;
            };
            let Some(polyline) = oriented_legacy_polyline(next, next_edge) else {
                break;
            };
            remaining.remove(&next);
            let mut extended = polyline.points()[..polyline.points().len() - 1].to_vec();
            extended.extend(points);
            points = extended;
        }

        match RoadPolyline::new(points) {
            Ok(polyline) => chains.push((profile_id, polyline)),
            Err(_) => failures = failures.saturating_add(1),
        }
    }

    (chains, failures)
}

fn append_to_buckets(
    buckets: &mut BTreeMap<RoadMaterialBucket, CpuRoadMesh>,
    poly: &RoadPolyline,
    profile: &RoadProfile,
    coords: MapCoordContext,
    options: BuildOptions,
    rect: ChunkClipRect,
) -> Result<(), RoadMeshError> {
    let layers = build_road_mesh_layers(poly, profile, coords, options)?;
    let mut pending = BTreeMap::new();
    let surface_bucket = RoadMaterialBucket::from_surface(profile.surface);
    append_clipped_layer(
        &mut pending,
        surface_bucket,
        &layers.surface,
        rect,
        profile.surface,
    )?;
    append_clipped_layer(
        &mut pending,
        RoadMaterialBucket::MarkingLane,
        &layers.lane_markings,
        rect,
        profile.surface,
    )?;
    append_clipped_layer(
        &mut pending,
        RoadMaterialBucket::MarkingBus,
        &layers.bus_markings,
        rect,
        profile.surface,
    )?;
    append_clipped_layer(
        &mut pending,
        RoadMaterialBucket::MarkingBike,
        &layers.bike_markings,
        rect,
        profile.surface,
    )?;
    append_clipped_layer(
        &mut pending,
        RoadMaterialBucket::MarkingTram,
        &layers.tram_markings,
        rect,
        profile.surface,
    )?;
    merge_pending_buckets(buckets, pending)
}

fn merge_pending_buckets(
    destination: &mut BTreeMap<RoadMaterialBucket, CpuRoadMesh>,
    pending: BTreeMap<RoadMaterialBucket, CpuRoadMesh>,
) -> Result<(), RoadMeshError> {
    let limits = RoadMeshLimits::default();
    for (bucket, source) in &pending {
        let existing = destination.get(bucket);
        let vertices = existing
            .map_or(0, |mesh| mesh.positions.len())
            .checked_add(source.positions.len())
            .ok_or(RoadMeshError::ArithmeticOverflow)?;
        let indices = existing
            .map_or(0, |mesh| mesh.indices.len())
            .checked_add(source.indices.len())
            .ok_or(RoadMeshError::ArithmeticOverflow)?;
        if vertices > limits.max_vertices || indices > limits.max_indices {
            return Err(RoadMeshError::BudgetExceeded);
        }
    }
    for (bucket, source) in pending {
        let target = destination
            .entry(bucket)
            .or_insert_with(|| CpuRoadMesh::new(source.surface));
        merge_into(target, &source)?;
    }
    Ok(())
}

fn append_clipped_layer(
    buckets: &mut BTreeMap<RoadMaterialBucket, CpuRoadMesh>,
    bucket: RoadMaterialBucket,
    source: &CpuRoadMesh,
    rect: ChunkClipRect,
    surface: RoadSurface,
) -> Result<(), RoadMeshError> {
    if mesh_empty(source) {
        return Ok(());
    }
    let clipped = clip_mesh_to_rect(source, rect)?;
    if mesh_empty(&clipped) {
        return Ok(());
    }
    let destination = buckets
        .entry(bucket)
        .or_insert_with(|| CpuRoadMesh::new(surface));
    merge_into(destination, &clipped)
}

#[allow(clippy::too_many_arguments)]
fn append_endpoint_junctions(
    buckets: &mut BTreeMap<RoadMaterialBucket, CpuRoadMesh>,
    roads: &RoadGraph,
    curves: &RoadGeometryNetwork,
    legacy_edges: &BTreeSet<RoadEdgeId>,
    coords: MapCoordContext,
    rect: ChunkClipRect,
    chunk: ChunkCoord,
    road_index: &RoadRenderIndex,
) -> usize {
    if !curves.is_empty() && curves.topology().is_some() {
        return append_topology_junctions(buckets, coords, rect, chunk, road_index);
    }
    append_legacy_endpoint_junctions(buckets, roads, legacy_edges, coords, rect)
}

fn append_topology_junctions(
    buckets: &mut BTreeMap<RoadMaterialBucket, CpuRoadMesh>,
    coords: MapCoordContext,
    rect: ChunkClipRect,
    chunk: ChunkCoord,
    road_index: &RoadRenderIndex,
) -> usize {
    let mut failures: usize = 0;
    let catalog = RoadProfileCatalog::builtin();

    for point in road_index
        .junctions_by_chunk
        .get(&chunk)
        .into_iter()
        .flatten()
        .copied()
    {
        let Ok(center) = coords.point_to_local_world(point) else {
            failures = failures.saturating_add(1);
            continue;
        };
        let mut arm_widths: BTreeMap<(i64, i64), f32> = BTreeMap::new();
        let mut surface = None;

        if let Some(adjacent_edges) = road_index.adjacency_by_point.get(&point) {
            for (_segment_id, other, profile_id) in adjacent_edges {
                let Some(profile) = catalog.get(*profile_id) else {
                    failures = failures.saturating_add(1);
                    continue;
                };
                let (Some(dx), Some(dy)) = (
                    other.x().checked_sub(point.x()),
                    other.y().checked_sub(point.y()),
                ) else {
                    failures = failures.saturating_add(1);
                    continue;
                };
                let Some(key) = direction_key(dx, dy) else {
                    continue;
                };
                let half_width = profile_half_width_m(profile);
                arm_widths
                    .entry(key)
                    .and_modify(|width| *width = width.max(half_width))
                    .or_insert(half_width);
                if surface.is_none() {
                    surface = Some(profile.surface);
                }
            }
        }

        if !(3..=8).contains(&arm_widths.len()) {
            continue;
        }
        let arms: Vec<JunctionArm> = arm_widths
            .into_iter()
            .map(|((dx, dy), half_width_m)| JunctionArm {
                direction_map_xy: (dx as f32, dy as f32),
                half_width_m,
            })
            .collect();
        let surface = surface.unwrap_or(RoadSurface::Asphalt);
        let options = BuildOptions::default();
        let Ok(patch) = build_junction_patch(
            center,
            &arms,
            surface,
            options.surface_height + 0.005,
            &RoadMeshLimits::default(),
        ) else {
            failures = failures.saturating_add(1);
            continue;
        };
        if append_clipped_layer(
            buckets,
            RoadMaterialBucket::from_surface(surface),
            &patch,
            rect,
            surface,
        )
        .is_err()
        {
            failures = failures.saturating_add(1);
        }
    }
    failures
}

fn append_legacy_endpoint_junctions(
    buckets: &mut BTreeMap<RoadMaterialBucket, CpuRoadMesh>,
    roads: &RoadGraph,
    legacy_edges: &BTreeSet<RoadEdgeId>,
    coords: MapCoordContext,
    rect: ChunkClipRect,
) -> usize {
    let mut failures: usize = 0;
    let catalog = RoadProfileCatalog::builtin();
    let mut junction_points = BTreeSet::new();
    for edge_id in legacy_edges {
        junction_points.insert(RoadPoint::from_tile(edge_id.start.0));
        junction_points.insert(RoadPoint::from_tile(edge_id.end.0));
    }

    for point in junction_points {
        let Ok(tile) = point.to_tile_coord() else {
            continue;
        };
        let Some(node) = roads.node(RoadNodeId(tile)) else {
            continue;
        };
        if !(2..=8).contains(&node.degree()) {
            continue;
        }

        let mut arm_widths: BTreeMap<(i64, i64), f32> = BTreeMap::new();
        let mut surface = None;
        for edge_id in node.connected_edges() {
            let Some(edge) = roads.edge(*edge_id) else {
                continue;
            };
            let Some(profile) = catalog.get(edge.profile_id) else {
                continue;
            };
            let other = if edge_id.start.0 == tile {
                edge_id.end.0
            } else if edge_id.end.0 == tile {
                edge_id.start.0
            } else {
                continue;
            };
            let dx = i64::from(other.x) - i64::from(tile.x);
            let dy = i64::from(other.y) - i64::from(tile.y);
            if let Some(key) = direction_key(dx, dy) {
                arm_widths
                    .entry(key)
                    .and_modify(|width| *width = width.max(profile_half_width_m(profile)))
                    .or_insert_with(|| profile_half_width_m(profile));
            }
            if surface.is_none() {
                surface = Some(profile.surface);
            }
        }

        if !(2..=8).contains(&arm_widths.len()) {
            continue;
        }
        if arm_widths.len() == 2 {
            let mut directions = arm_widths.keys();
            let Some(first) = directions.next() else {
                continue;
            };
            let Some(second) = directions.next() else {
                continue;
            };
            if first.0 * second.1 - first.1 * second.0 == 0 {
                continue;
            }
        }
        let Ok(center) = coords.point_to_local_world(point) else {
            failures = failures.saturating_add(1);
            continue;
        };
        let arms: Vec<JunctionArm> = arm_widths
            .into_iter()
            .map(|((dx, dy), half_width_m)| JunctionArm {
                direction_map_xy: (dx as f32, dy as f32),
                half_width_m,
            })
            .collect();
        let surface = surface.unwrap_or(RoadSurface::Asphalt);
        let options = BuildOptions::default();
        let Ok(patch) = build_junction_patch(
            center,
            &arms,
            surface,
            options.surface_height + 0.005,
            &RoadMeshLimits::default(),
        ) else {
            failures = failures.saturating_add(1);
            continue;
        };
        if append_clipped_layer(
            buckets,
            RoadMaterialBucket::from_surface(surface),
            &patch,
            rect,
            surface,
        )
        .is_err()
        {
            failures = failures.saturating_add(1);
        }
    }
    failures
}

fn direction_key(dx: i64, dy: i64) -> Option<(i64, i64)> {
    if dx == 0 && dy == 0 {
        return None;
    }
    let mut a = dx.unsigned_abs();
    let mut b = dy.unsigned_abs();
    while b != 0 {
        let remainder = a % b;
        a = b;
        b = remainder;
    }
    let divisor = i64::try_from(a).ok()?;
    Some((dx / divisor, dy / divisor))
}

fn merge_into(dst: &mut CpuRoadMesh, src: &CpuRoadMesh) -> Result<(), RoadMeshError> {
    let next_vertices = dst
        .positions
        .len()
        .checked_add(src.positions.len())
        .ok_or(RoadMeshError::ArithmeticOverflow)?;
    let next_indices = dst
        .indices
        .len()
        .checked_add(src.indices.len())
        .ok_or(RoadMeshError::ArithmeticOverflow)?;
    let limits = RoadMeshLimits::default();
    if next_vertices > limits.max_vertices || next_indices > limits.max_indices {
        return Err(RoadMeshError::BudgetExceeded);
    }
    let base = u32::try_from(dst.positions.len()).map_err(|_| RoadMeshError::BudgetExceeded)?;
    dst.positions.extend_from_slice(&src.positions);
    dst.normals.extend_from_slice(&src.normals);
    dst.uvs.extend_from_slice(&src.uvs);
    for index in &src.indices {
        dst.indices.push(
            index
                .checked_add(base)
                .ok_or(RoadMeshError::ArithmeticOverflow)?,
        );
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::super::adapter::cpu_mesh_to_bevy;
    use super::*;
    use game_shared::{AppConfig, RoadCurve, RoadGeometryNetwork, RoadType, profile_ids};

    #[test]
    fn chunk_mesh_asset_handles_stay_bounded_across_rebuild_and_unload_cycles() {
        use bevy::asset::AssetApp;

        let mut app = App::new();
        app.add_plugins(MinimalPlugins);
        app.add_plugins(AssetPlugin::default());
        app.init_asset::<Mesh>();

        let mut cache = RoadMeshAssetCache::default();
        let chunk = ChunkCoord { x: 0, y: 0 };
        let retained_chunk = ChunkCoord { x: 1, y: 0 };
        let mut previous_handles = Vec::new();

        let retained_id = {
            let mut meshes = app.world_mut().resource_mut::<Assets<Mesh>>();
            let retained = meshes.add(cpu_mesh_to_bevy(CpuRoadMesh::new(RoadSurface::Asphalt)));
            let retained_id = retained.id();
            cache.record(retained_chunk, &retained, 3, 3);

            for _ in 0..16 {
                cache.release_chunk(&mut meshes, chunk);
                let surface = meshes.add(cpu_mesh_to_bevy(CpuRoadMesh::new(RoadSurface::Asphalt)));
                let marking = meshes.add(cpu_mesh_to_bevy(CpuRoadMesh::new(RoadSurface::Asphalt)));
                previous_handles.push(surface.clone());
                previous_handles.push(marking.clone());
                cache.record(chunk, &surface, 4, 6);
                cache.record(chunk, &marking, 2, 3);

                assert_eq!(cache.total_handles(), 3);
                assert_eq!(cache.total_vertices(), 9);
                assert_eq!(cache.total_indices(), 12);
                assert_eq!(cache.chunk_count(), 2);
                assert!(meshes.get(retained.id()).is_some());
            }

            cache.release_chunk(&mut meshes, chunk);
            assert!(
                previous_handles
                    .iter()
                    .all(|handle| meshes.get(handle.id()).is_none())
            );
            assert!(meshes.get(retained.id()).is_some());
            retained_id
        };

        assert_eq!(
            Some(retained_id),
            cache
                .by_chunk
                .get(&retained_chunk)
                .and_then(|entry| entry.ids.first().copied()),
        );
        assert_eq!(cache.total_handles(), 1);
        assert_eq!(cache.total_vertices(), 3);
        assert_eq!(cache.total_indices(), 3);
        assert_eq!(cache.chunk_count(), 1);

        {
            let mut meshes = app.world_mut().resource_mut::<Assets<Mesh>>();
            cache.release_chunk(&mut meshes, retained_chunk);
        }
        assert_eq!(cache.total_handles(), 0);
        assert_eq!(cache.total_vertices(), 0);
        assert_eq!(cache.total_indices(), 0);
        assert_eq!(cache.chunk_count(), 0);
    }

    #[test]
    fn source_bucket_merge_is_atomic_when_one_material_bucket_exceeds_its_budget() {
        let mut destination = BTreeMap::new();
        let mut full_lane = CpuRoadMesh::new(RoadSurface::Asphalt);
        full_lane.positions = vec![[0.0, 0.0, 0.0]; RoadMeshLimits::default().max_vertices];
        full_lane.normals = vec![[0.0, 1.0, 0.0]; RoadMeshLimits::default().max_vertices];
        full_lane.uvs = vec![[0.0, 0.0]; RoadMeshLimits::default().max_vertices];
        destination.insert(RoadMaterialBucket::MarkingLane, full_lane);
        let before = destination.clone();

        let mut pending = BTreeMap::new();
        let mut surface = CpuRoadMesh::new(RoadSurface::Asphalt);
        surface.positions.push([0.0, 0.0, 0.0]);
        surface.normals.push([0.0, 1.0, 0.0]);
        surface.uvs.push([0.0, 0.0]);
        pending.insert(RoadMaterialBucket::SurfaceAsphalt, surface);

        let mut lane = CpuRoadMesh::new(RoadSurface::Asphalt);
        lane.positions.push([0.0, 0.0, 0.0]);
        lane.normals.push([0.0, 1.0, 0.0]);
        lane.uvs.push([0.0, 0.0]);
        pending.insert(RoadMaterialBucket::MarkingLane, lane);

        assert_eq!(
            merge_pending_buckets(&mut destination, pending),
            Err(RoadMeshError::BudgetExceeded)
        );
        assert_eq!(destination, before);
    }

    #[test]
    fn chunk_local_coordinates_do_not_apply_finite_origin_twice() {
        let finite = MapResource::new(33, 17, 16.0);
        for chunk in [ChunkCoord { x: 0, y: 0 }, ChunkCoord { x: 2, y: 1 }] {
            let (minimum, _) = finite.chunk_bounds(chunk).unwrap();
            let (coords, _) = map_coord_context(&finite, chunk).unwrap();
            let local = coords
                .point_to_local_world(RoadPoint::from_tile(minimum))
                .unwrap();
            let root = road_root_world_translation(&finite, chunk).unwrap();
            let center = finite.tile_center(minimum).unwrap();
            assert!((root.x + local[0] - center.x).abs() < 1e-4);
            assert!((root.z + local[2] + center.y).abs() < 1e-4);
        }

        let infinite = MapResource::from_config(&AppConfig::default());
        let chunk = ChunkCoord { x: -2, y: 3 };
        let (minimum, _) = infinite.chunk_bounds(chunk).unwrap();
        let (coords, _) = map_coord_context(&infinite, chunk).unwrap();
        let local = coords
            .point_to_local_world(RoadPoint::from_tile(minimum))
            .unwrap();
        let root = road_root_world_translation(&infinite, chunk).unwrap();
        let center = infinite.tile_center(minimum).unwrap();
        assert!((root.x + local[0] - center.x).abs() < 1e-4);
        assert!((root.z + local[2] + center.y).abs() < 1e-4);
    }

    #[test]
    fn segment_aabb_culling_keeps_crossing_lines_without_interior_vertices() {
        let map = MapResource::from_config(&AppConfig::default());
        let polyline = RoadPolyline::new(vec![
            RoadPoint::from_tile(TileCoord { x: -1, y: 8 }),
            RoadPoint::from_tile(TileCoord { x: 17, y: 8 }),
        ])
        .unwrap();
        assert!(centerline_touches_chunk(
            &polyline,
            &map,
            ChunkCoord { x: 0, y: 0 },
            0.0,
        ));
    }

    #[test]
    fn segment_aabb_culling_uses_integer_quanta_at_large_coordinates() {
        let map = MapResource::from_config(&AppConfig::default());
        let chunk = ChunkCoord {
            x: 125_000_000,
            y: -125_000_000,
        };
        let polyline = RoadPolyline::new(vec![
            RoadPoint::from_tile(TileCoord {
                x: 1_999_999_999,
                y: -1_999_999_999,
            }),
            RoadPoint::from_tile(TileCoord {
                x: 2_000_000_017,
                y: -1_999_999_999,
            }),
        ])
        .unwrap();
        assert!(centerline_touches_chunk(&polyline, &map, chunk, 0.0));
    }

    #[test]
    fn chunk_road_buckets_keep_lane_facility_categories_separate() {
        let mut map = MapResource::new(32, 32, 16.0);
        let mut roads = RoadGraph::default();
        let geometry = RoadGeometryNetwork::default();
        let start = TileCoord { x: 4, y: 8 };
        let end = TileCoord { x: 8, y: 8 };
        let plan = roads
            .plan_profile_segment(&map, start, end, game_shared::profile_ids::BUS_SERVICE_ONLY)
            .unwrap();
        roads.apply_segment(&mut map, plan).unwrap();
        let buckets =
            build_chunk_road_buckets(&map, &roads, &geometry, map.chunk_of(start).unwrap());
        assert!(buckets.contains_key(&RoadMaterialBucket::SurfaceAsphalt));
        assert!(buckets.contains_key(&RoadMaterialBucket::MarkingBus));
        assert!(buckets.contains_key(&RoadMaterialBucket::MarkingLane));
        assert!(!buckets.contains_key(&RoadMaterialBucket::MarkingBike));
        assert!(!buckets.contains_key(&RoadMaterialBucket::MarkingTram));
    }

    #[test]
    fn legacy_road_crossing_three_chunks_is_clipped_into_each_chunk() {
        let mut map = MapResource::new(64, 32, 16.0);
        let mut roads = RoadGraph::default();
        let curves = RoadGeometryNetwork::default();
        let start = TileCoord { x: 8, y: 8 };
        let end = TileCoord { x: 40, y: 8 };
        let plan = roads
            .plan_profile_segment(&map, start, end, profile_ids::SMALL_TWO_LANE_TWO_WAY)
            .unwrap();
        roads.apply_segment(&mut map, plan).unwrap();

        for tile in [start, TileCoord { x: 24, y: 8 }, end] {
            let chunk = map.chunk_of(tile).unwrap();
            let buckets = build_chunk_road_buckets(&map, &roads, &curves, chunk);
            let surface = buckets
                .get(&RoadMaterialBucket::SurfaceAsphalt)
                .expect("road surface must reach each traversed chunk");
            let (_, rect) = map_coord_context(&map, chunk).unwrap();
            assert!(!surface.indices.is_empty());
            assert!(
                surface
                    .positions
                    .iter()
                    .all(|position| { rect.contains_xz(position[0], position[2]) })
            );
        }
    }

    #[test]
    fn committed_curve_renders_across_chunks_and_removal_clears_every_chunk() {
        let map = MapResource::new(64, 32, 16.0);
        let mut roads = RoadGraph::default();
        let mut geometry = RoadGeometryNetwork::default();
        let segment_id = roads.reserve_segment_id().unwrap();
        let curve = RoadCurve::quadratic(
            RoadPoint::from_tile(TileCoord { x: 15, y: 8 }),
            RoadPoint::new(16 * 256, 8 * 256 + 64).unwrap(),
            RoadPoint::from_tile(TileCoord { x: 17, y: 8 }),
        )
        .unwrap();
        let add = geometry
            .prepare_add(
                &map,
                &roads,
                segment_id,
                curve,
                profile_ids::SMALL_TWO_LANE_TWO_WAY,
            )
            .unwrap();
        geometry.commit_add(&map, &roads, add).unwrap();

        let chunks = [
            map.chunk_of(TileCoord { x: 15, y: 8 }).unwrap(),
            map.chunk_of(TileCoord { x: 16, y: 8 }).unwrap(),
        ];
        for chunk in chunks {
            let buckets = build_chunk_road_buckets(&map, &roads, &geometry, chunk);
            assert!(
                buckets
                    .get(&RoadMaterialBucket::SurfaceAsphalt)
                    .is_some_and(|mesh| !mesh.indices.is_empty()),
                "curved road should render in chunk {chunk:?}"
            );
        }

        let remove = geometry.prepare_remove(&roads, segment_id).unwrap();
        geometry.commit_remove(&roads, remove).unwrap();
        for chunk in chunks {
            assert!(
                build_chunk_road_buckets(&map, &roads, &geometry, chunk).is_empty(),
                "removed curve must leave no road mesh in chunk {chunk:?}"
            );
        }
    }

    #[test]
    fn curve_crossing_legacy_segment_uses_authoritative_split_topology_for_patch() {
        let mut map = MapResource::new(32, 32, 16.0);
        let mut roads = RoadGraph::default();
        let mut curves = RoadGeometryNetwork::default();
        let legacy_start = TileCoord { x: 8, y: 12 };
        let legacy_end = TileCoord { x: 16, y: 12 };
        let center = TileCoord { x: 12, y: 12 };
        let plan = roads
            .plan_segment(&map, legacy_start, legacy_end, RoadType::Local)
            .unwrap();
        roads.apply_segment(&mut map, plan).unwrap();

        let curve = RoadCurve::line(
            RoadPoint::from_tile(TileCoord { x: 12, y: 8 }),
            RoadPoint::from_tile(TileCoord { x: 12, y: 16 }),
        )
        .unwrap();
        let segment_id = roads.reserve_segment_id().unwrap();
        let plan = curves
            .prepare_add(
                &map,
                &roads,
                segment_id,
                curve,
                profile_ids::SMALL_TWO_LANE_TWO_WAY,
            )
            .unwrap();
        curves.commit_add(&map, &roads, plan).unwrap();

        let topology = curves.topology().expect("curve commit refreshes topology");
        let junction = topology
            .junctions()
            .iter()
            .find(|junction| junction.point() == RoadPoint::from_tile(center))
            .expect("mid-segment crossing is authoritative topology");
        assert_eq!(junction.incidents().len(), 2);

        let chunk = map.chunk_of(center).unwrap();
        let edges = collect_legacy_edges_for_chunk(&map, &roads, chunk);
        let (coords, rect) = map_coord_context(&map, chunk).unwrap();
        let mut buckets = BTreeMap::new();
        let mut road_index = RoadRenderIndex::default();
        road_index.rebuild_if_stale(&map, &curves);
        let failures = append_endpoint_junctions(
            &mut buckets,
            &roads,
            &curves,
            &edges,
            coords,
            rect,
            chunk,
            &road_index,
        );

        assert_eq!(failures, 0);
        let patch = buckets
            .get(&RoadMaterialBucket::SurfaceAsphalt)
            .expect("crossing needs a surface patch");
        assert!(patch.positions.len() >= 9);
        assert!(patch.indices.len() >= 12);
    }

    #[test]
    fn curve_endpoint_joins_legacy_arms_with_a_shared_junction_patch() {
        let mut map = MapResource::new(32, 32, 16.0);
        let mut roads = RoadGraph::default();
        let mut curves = RoadGeometryNetwork::default();
        let center = TileCoord { x: 12, y: 12 };
        for end in [TileCoord { x: 8, y: 12 }, TileCoord { x: 16, y: 12 }] {
            let plan = roads
                .plan_segment(&map, center, end, RoadType::Local)
                .unwrap();
            roads.apply_segment(&mut map, plan).unwrap();
        }
        let curve = RoadCurve::quadratic(
            RoadPoint::from_tile(center),
            RoadPoint::from_tile(TileCoord { x: 12, y: 14 }),
            RoadPoint::from_tile(TileCoord { x: 12, y: 16 }),
        )
        .unwrap();
        let segment_id = roads.reserve_segment_id().unwrap();
        let plan = curves
            .prepare_add(
                &map,
                &roads,
                segment_id,
                curve,
                profile_ids::SMALL_TWO_LANE_TWO_WAY,
            )
            .unwrap();
        curves.commit_add(&map, &roads, plan).unwrap();

        let chunk = map.chunk_of(center).unwrap();
        let edges = collect_legacy_edges_for_chunk(&map, &roads, chunk);
        let (coords, rect) = map_coord_context(&map, chunk).unwrap();
        let mut buckets = BTreeMap::new();
        let mut road_index = RoadRenderIndex::default();
        road_index.rebuild_if_stale(&map, &curves);
        let failures = append_endpoint_junctions(
            &mut buckets,
            &roads,
            &curves,
            &edges,
            coords,
            rect,
            chunk,
            &road_index,
        );

        assert_eq!(failures, 0);
        let patch = buckets
            .get(&RoadMaterialBucket::SurfaceAsphalt)
            .expect("mixed road endpoint patch must use the surface bucket");
        assert!(patch.positions.len() >= 7);
        assert!(patch.indices.len() >= 9);
        assert_eq!(patch.positions.len() % 2, 1);
        assert_eq!(patch.indices.len() % 3, 0);
    }

    #[test]
    fn wide_legacy_road_is_not_culled_from_neighbor_chunk() {
        let map = MapResource::new(64, 32, 16.0);
        let centerline = RoadPolyline::new(vec![
            RoadPoint::from_tile(TileCoord { x: 15, y: 4 }),
            RoadPoint::from_tile(TileCoord { x: 15, y: 5 }),
        ])
        .unwrap();
        let profile = RoadProfileCatalog::builtin()
            .get(profile_ids::MEDIUM_FOUR_LANE_TWO_WAY)
            .unwrap();
        assert!(centerline_touches_chunk(
            &centerline,
            &map,
            ChunkCoord { x: 1, y: 0 },
            profile_half_width_m(profile),
        ));
    }

    #[test]
    fn legacy_t_junction_builds_patch_from_empty_bucket_without_mutation() {
        let mut map = MapResource::new(32, 32, 16.0);
        let mut roads = RoadGraph::default();
        let geometry = RoadGeometryNetwork::default();
        let center = TileCoord { x: 12, y: 12 };
        for end in [
            TileCoord { x: 16, y: 12 },
            TileCoord { x: 8, y: 12 },
            TileCoord { x: 12, y: 16 },
        ] {
            let plan = roads
                .plan_segment(&map, center, end, RoadType::Local)
                .unwrap();
            roads.apply_segment(&mut map, plan).unwrap();
        }

        let before_edges = roads.edge_count();
        let chunk = map.chunk_of(center).unwrap();
        let edges = collect_legacy_edges_for_chunk(&map, &roads, chunk);
        let (coords, rect) = map_coord_context(&map, chunk).unwrap();
        let mut road_index = RoadRenderIndex::default();
        road_index.rebuild_if_stale(&map, &geometry);
        let mut buckets = BTreeMap::new();
        let failures = append_endpoint_junctions(
            &mut buckets,
            &roads,
            &geometry,
            &edges,
            coords,
            rect,
            chunk,
            &road_index,
        );

        assert_eq!(failures, 0);
        let patch = buckets
            .get(&RoadMaterialBucket::SurfaceAsphalt)
            .expect("T-junction patch must populate an empty surface bucket");
        assert!(patch.positions.len() >= 7);
        assert!(patch.indices.len() >= 9);
        assert_eq!(patch.indices.len() % 3, 0);
        assert_eq!(roads.edge_count(), before_edges);
    }

    #[test]
    fn legacy_degree_two_bend_emits_patch_without_preexisting_bucket_mesh() {
        let mut map = MapResource::new(32, 32, 16.0);
        let mut roads = RoadGraph::default();
        let curves = RoadGeometryNetwork::default();
        let center = TileCoord { x: 12, y: 12 };
        for end in [TileCoord { x: 16, y: 12 }, TileCoord { x: 12, y: 16 }] {
            let plan = roads
                .plan_segment(&map, center, end, RoadType::Local)
                .unwrap();
            roads.apply_segment(&mut map, plan).unwrap();
        }
        let chunk = map.chunk_of(center).unwrap();
        let edges = collect_legacy_edges_for_chunk(&map, &roads, chunk);
        let (coords, rect) = map_coord_context(&map, chunk).unwrap();
        let mut index = RoadRenderIndex::default();
        index.rebuild_if_stale(&map, &curves);
        let mut buckets = BTreeMap::new();

        let failures = append_endpoint_junctions(
            &mut buckets,
            &roads,
            &curves,
            &edges,
            coords,
            rect,
            chunk,
            &index,
        );

        assert_eq!(failures, 0);
        let patch = buckets
            .get(&RoadMaterialBucket::SurfaceAsphalt)
            .expect("bend patch");
        assert!(!patch.indices.is_empty());
        assert_eq!(patch.indices.len() % 3, 0);
    }

    #[test]
    fn legacy_collinear_edges_merge_through_degree_four_junctions() {
        let mut map = MapResource::new(32, 32, 16.0);
        let mut roads = RoadGraph::default();
        let center = TileCoord { x: 12, y: 12 };
        for (start, end) in [
            (TileCoord { x: 8, y: 12 }, center),
            (center, TileCoord { x: 16, y: 12 }),
            (TileCoord { x: 12, y: 8 }, center),
            (center, TileCoord { x: 12, y: 16 }),
        ] {
            let plan = roads
                .plan_segment(&map, start, end, RoadType::Local)
                .unwrap();
            roads.apply_segment(&mut map, plan).unwrap();
        }

        assert_eq!(roads.node(RoadNodeId(center)).unwrap().degree(), 4);
        let edges = collect_legacy_edges_for_chunk(&map, &roads, map.chunk_of(center).unwrap());
        let (chains, failures) = collect_legacy_chains(&roads, &edges);
        assert_eq!(failures, 0);
        assert_eq!(
            chains.len(),
            2,
            "horizontal and vertical runs remain separate"
        );
        assert!(chains.iter().all(|(_, chain)| chain.points().len() >= 3));
    }
}
