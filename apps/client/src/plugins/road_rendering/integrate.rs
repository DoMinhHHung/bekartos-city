//! MapPlugin integration helpers: collect, build and clip roads per chunk.

use std::collections::{BTreeMap, BTreeSet};

use bevy::prelude::*;
use game_shared::{
    ChunkCoord, MapResource, RoadEdge, RoadEdgeId, RoadGeometryNetwork, RoadGraph, RoadNodeId,
    RoadPoint, RoadPolyline, RoadProfile, RoadProfileCatalog, RoadSurface, TileCoord, TransitWay,
    ROAD_GEOMETRY_QUANTA_PER_TILE,
};

use super::builder::{build_road_mesh, BuildOptions, CpuRoadMesh, MapCoordContext};
use super::clip::{clip_mesh_to_rect, ChunkClipRect};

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

#[derive(Resource, Default)]
pub struct RoadMeshAssetCache {
    by_chunk: BTreeMap<ChunkCoord, Vec<AssetId<Mesh>>>,
    total_handles: usize,
}

impl RoadMeshAssetCache {
    pub fn release_chunk(&mut self, meshes: &mut Assets<Mesh>, chunk: ChunkCoord) {
        if let Some(ids) = self.by_chunk.remove(&chunk) {
            for id in ids {
                meshes.remove(id);
                self.total_handles = self.total_handles.saturating_sub(1);
            }
        }
    }

    pub fn record(&mut self, chunk: ChunkCoord, handle: &Handle<Mesh>) {
        self.by_chunk.entry(chunk).or_default().push(handle.id());
        self.total_handles = self.total_handles.saturating_add(1);
    }

    pub fn total_handles(&self) -> usize {
        self.total_handles
    }

    pub fn chunk_count(&self) -> usize {
        self.by_chunk.len()
    }
}

pub fn max_profile_half_width_m() -> f32 {
    let catalog = RoadProfileCatalog::builtin();
    let mut max_w = 0u32;
    for p in catalog.iter() {
        max_w = max_w.max(p.cross_section.total_width_mm);
    }
    max_w as f32 / 2000.0
}

pub fn profile_half_width_m(profile: &RoadProfile) -> f32 {
    profile.cross_section.total_width_mm as f32 / 2000.0
}

pub fn road_halo_tiles(tile_size_meters: f32) -> i32 {
    if !tile_size_meters.is_finite() || tile_size_meters <= 0.0 {
        return 1;
    }
    let half = max_profile_half_width_m();
    let tiles = (half / tile_size_meters).ceil() as i32;
    tiles.max(1)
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
    let origin_qx = (minimum.x as i64).checked_mul(ROAD_GEOMETRY_QUANTA_PER_TILE as i64)?;
    let origin_qy = (minimum.y as i64).checked_mul(ROAD_GEOMETRY_QUANTA_PER_TILE as i64)?;

    let mut coords = if map.is_infinite() {
        MapCoordContext::infinite(tile_size)
    } else {
        let (w, h) = map
            .bounds
            .map(|b| (b.width_tiles, b.height_tiles))
            .unwrap_or((0, 0));
        MapCoordContext::finite(tile_size, w, h)
    };
    coords = coords.with_chunk_origin_quanta(origin_qx, origin_qy);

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
    if !tile_size.is_finite() || tile_size <= 0.0 {
        return false;
    }
    let expand_tiles = (half_width_m / tile_size).ceil() as i32;
    let min_x = minimum.x.saturating_sub(expand_tiles);
    let max_x = maximum.x.saturating_add(expand_tiles);
    let min_y = minimum.y.saturating_sub(expand_tiles);
    let max_y = maximum.y.saturating_add(expand_tiles);
    for p in centerline.points() {
        let tx = (p.x() as f32 / ROAD_GEOMETRY_QUANTA_PER_TILE as f32).floor() as i32;
        let ty = (p.y() as f32 / ROAD_GEOMETRY_QUANTA_PER_TILE as f32).floor() as i32;
        if tx >= min_x && tx < max_x && ty >= min_y && ty < max_y {
            return true;
        }
    }
    false
}

fn mesh_empty(mesh: &CpuRoadMesh) -> bool {
    mesh.indices.is_empty() || mesh.positions.is_empty()
}

/// Split a combined C1 mesh into surface vs marking by vertex height.
fn split_by_height(mesh: &CpuRoadMesh, surface_h: f32, marking_h: f32) -> (CpuRoadMesh, CpuRoadMesh) {
    let mid = (surface_h + marking_h) * 0.5;
    let mut surface = CpuRoadMesh::new(mesh.surface);
    let mut markings = CpuRoadMesh::new(mesh.surface);
    for tri in mesh.indices.chunks_exact(3) {
        let ys = [
            mesh.positions[tri[0] as usize][1],
            mesh.positions[tri[1] as usize][1],
            mesh.positions[tri[2] as usize][1],
        ];
        let avg = (ys[0] + ys[1] + ys[2]) / 3.0;
        let dest = if avg >= mid {
            &mut markings
        } else {
            &mut surface
        };
        let base = dest.positions.len() as u32;
        for &idx in tri {
            dest.positions.push(mesh.positions[idx as usize]);
            dest.normals.push(mesh.normals[idx as usize]);
            dest.uvs.push(mesh.uvs[idx as usize]);
        }
        dest.indices.extend_from_slice(&[base, base + 1, base + 2]);
    }
    (surface, markings)
}

pub fn build_chunk_road_buckets(
    map: &MapResource,
    roads: &RoadGraph,
    curves: &RoadGeometryNetwork,
    chunk: ChunkCoord,
) -> BTreeMap<RoadMaterialBucket, CpuRoadMesh> {
    let mut buckets: BTreeMap<RoadMaterialBucket, CpuRoadMesh> = BTreeMap::new();
    let Some((coords, rect)) = map_coord_context(map, chunk) else {
        return buckets;
    };
    let catalog = RoadProfileCatalog::builtin();
    let options = BuildOptions::default();

    for edge_id in collect_legacy_edges_for_chunk(map, roads, chunk) {
        let Some(edge) = roads.edge(edge_id) else {
            continue;
        };
        let Some(profile) = catalog.get(edge.profile_id) else {
            continue;
        };
        let Some(poly) = oriented_legacy_polyline(edge_id, edge) else {
            continue;
        };
        if !centerline_touches_chunk(&poly, map, chunk, profile_half_width_m(profile)) {
            continue;
        }
        append_to_buckets(&mut buckets, &poly, profile, coords, options, rect);
    }

    for record in curves.segments() {
        let Some(profile) = catalog.get(record.profile_id()) else {
            continue;
        };
        let poly = record.centerline();
        if !centerline_touches_chunk(poly, map, chunk, profile_half_width_m(profile)) {
            continue;
        }
        append_to_buckets(&mut buckets, poly, profile, coords, options, rect);
    }

    buckets.retain(|_, mesh| !mesh_empty(mesh));
    buckets
}

fn append_to_buckets(
    buckets: &mut BTreeMap<RoadMaterialBucket, CpuRoadMesh>,
    poly: &RoadPolyline,
    profile: &RoadProfile,
    coords: MapCoordContext,
    options: BuildOptions,
    rect: ChunkClipRect,
) {
    let Ok(combined) = build_road_mesh(poly, profile, coords, options) else {
        return;
    };
    let (surface, markings) =
        split_by_height(&combined, options.surface_height, options.marking_height);
    let surface_bucket = RoadMaterialBucket::from_surface(profile.surface);
    if let Ok(clipped) = clip_mesh_to_rect(&surface, rect) {
        if !mesh_empty(&clipped) {
            merge_into(
                buckets
                    .entry(surface_bucket)
                    .or_insert_with(|| CpuRoadMesh::new(profile.surface)),
                &clipped,
            );
        }
    }
    let marking_bucket = if matches!(profile.transit, TransitWay::TramTracks { .. }) {
        RoadMaterialBucket::MarkingTram
    } else if profile.bus_lanes.total() > 0 {
        RoadMaterialBucket::MarkingBus
    } else if profile.cross_section.bike_any() {
        RoadMaterialBucket::MarkingBike
    } else {
        RoadMaterialBucket::MarkingLane
    };
    if let Ok(clipped) = clip_mesh_to_rect(&markings, rect) {
        if !mesh_empty(&clipped) {
            merge_into(
                buckets
                    .entry(marking_bucket)
                    .or_insert_with(|| CpuRoadMesh::new(profile.surface)),
                &clipped,
            );
        }
    }
}

fn merge_into(dst: &mut CpuRoadMesh, src: &CpuRoadMesh) {
    let base = dst.positions.len() as u32;
    dst.positions.extend_from_slice(&src.positions);
    dst.normals.extend_from_slice(&src.normals);
    dst.uvs.extend_from_slice(&src.uvs);
    dst.indices.extend(src.indices.iter().map(|i| i + base));
}
