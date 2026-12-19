use std::collections::{BTreeMap, BTreeSet, HashMap, HashSet, VecDeque};

type RoadMeshVisualFilter = Or<(With<RoadSurfaceVisual>, With<RoadMarkingVisual>)>;
type RoadMeshVisualQuery<'w, 's> = Query<'w, 's, (), RoadMeshVisualFilter>;

use super::road_rendering::{
    RoadChunkBuildDiagnostics, RoadMaterialPalette, RoadMeshAssetCache, RoadRenderIndex,
    build_chunk_road_buckets_with_index, cpu_mesh_to_bevy, road_halo_tiles,
    road_root_world_translation,
};
use bevy::{prelude::*, window::PrimaryWindow};
use game_shared::{
    BuildingId, ChunkCoord, MapResource, RoadGeometryNetwork, RoadGraph, RoadGraphChanged,
    RoadSegmentId, TileChanged, TileCoord, TileData, ZoneDensity, ZoneKind,
};
use simulation::SimulationStartupSet;

use super::{
    buildings::{
        BasePresentationColor, BuildingVisual, BuildingVisualPart, BuildingsUpdateSet,
        ClientBuildingIndex,
    },
    camera::{
        CAMERA_FAR, CAMERA_NEAR, CameraUpdateSet, CityCamera, ray_to_ground_xz, tile_to_ground_xz,
    },
    input::InputUpdateSet,
};

pub const DEFAULT_CHUNK_PADDING: i32 = 1;
pub const DEFAULT_LOAD_BUDGET_PER_FRAME: usize = 4;
pub const DEFAULT_RESIDENT_CHUNK_BUDGET: usize = 64;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum RemoveTarget {
    Building(BuildingId),
    Road(TileCoord),
    RoadGeometry {
        segment_id: RoadSegmentId,
        position: TileCoord,
    },
    Zone(TileCoord),
}

#[derive(Resource, Default, Clone, Copy, Debug, PartialEq, Eq)]
pub struct RemovePresentationState {
    pub active: bool,
    pub hover_target: Option<RemoveTarget>,
}

#[derive(Component)]
pub struct ChunkVisualRoot;

#[derive(Component)]
pub struct ChunkRoadVisualRoot;

#[derive(Component)]
pub struct TileVisual;

#[derive(Component)]
pub struct ZoneOverlayVisual;

#[derive(Component)]
pub struct RoadSurfaceVisual;

#[derive(Component)]
pub struct RoadMarkingVisual;

#[derive(Component)]
struct RemoveHoverVisual;

#[derive(Resource, Debug)]
pub struct ChunkRenderCache {
    pub resident: BTreeMap<ChunkCoord, Entity>,
    pub road_roots: BTreeMap<ChunkCoord, Entity>,
    pub load_queue: VecDeque<ChunkCoord>,
    pub dirty: BTreeSet<ChunkCoord>,
    pub road_dirty: BTreeSet<ChunkCoord>,
    pub protected: HashSet<ChunkCoord>,
    pub modal_protected: HashSet<ChunkCoord>,
    pub road_drag_protected: HashSet<ChunkCoord>,
    pub residency_generation: u64,
    pub resident_budget: usize,
    pub load_budget_per_frame: usize,
    pub dirty_rebuild_budget_per_frame: usize,
    pub road_rebuild_budget_per_frame: usize,
    pub padding: i32,
}

#[derive(Resource, Default, Clone, Debug)]
pub struct ChunkStreamingMetrics {
    pub resident_chunks: usize,
    pub resident_chunk_budget: usize,
    pub stored_chunks: usize,
    pub modified_chunks: usize,
    pub load_queue_len: usize,
    pub loaded_chunks_this_frame: usize,
    pub unloaded_chunks_this_frame: usize,
    pub dirty_rebuilds_this_frame: usize,
    pub road_rebuilds_this_frame: usize,
    pub render_mesh_entities: usize,
    pub estimated_tile_payload_bytes: usize,
    pub road_mesh_entities: usize,
    pub road_mesh_assets: usize,
    pub road_mesh_source_failures_this_frame: usize,
    pub road_mesh_budget_failures_this_frame: usize,
    pub road_mesh_junction_failures_this_frame: usize,
    pub road_vertices: usize,
    pub road_indices: usize,
    pub road_chunks_with_geometry: usize,
    pub road_materials: usize,
}

#[derive(Resource, Default, Clone, Copy)]
struct AppliedRemovePresentationState {
    initialized: bool,
    active: bool,
}

impl Default for ChunkRenderCache {
    fn default() -> Self {
        Self {
            resident: BTreeMap::new(),
            road_roots: BTreeMap::new(),
            load_queue: VecDeque::new(),
            dirty: BTreeSet::new(),
            road_dirty: BTreeSet::new(),
            protected: HashSet::new(),
            modal_protected: HashSet::new(),
            road_drag_protected: HashSet::new(),
            residency_generation: 0,
            resident_budget: DEFAULT_RESIDENT_CHUNK_BUDGET,
            load_budget_per_frame: DEFAULT_LOAD_BUDGET_PER_FRAME,
            dirty_rebuild_budget_per_frame: 2,
            road_rebuild_budget_per_frame: 2,
            padding: DEFAULT_CHUNK_PADDING,
        }
    }
}

type BaseMaterialKey = (u32, u32, u32, u32, bool);

#[derive(Resource, Default)]
struct ChunkBaseAssetCache {
    tile_size_bits: Option<u32>,
    tile_mesh: Option<Handle<Mesh>>,
    zone_mesh: Option<Handle<Mesh>>,
    materials: HashMap<BaseMaterialKey, Handle<StandardMaterial>>,
}

impl ChunkBaseAssetCache {
    fn meshes(
        &mut self,
        meshes: &mut Assets<Mesh>,
        tile_size: f32,
    ) -> (Handle<Mesh>, Handle<Mesh>) {
        if self.tile_size_bits != Some(tile_size.to_bits()) {
            if let Some(handle) = self.tile_mesh.take() {
                meshes.remove(handle.id());
            }
            if let Some(handle) = self.zone_mesh.take() {
                meshes.remove(handle.id());
            }
            let tile_visual_size = (tile_size - 0.75).max(1.0);
            let zone_size = (tile_size * 0.76).max(1.0);
            self.tile_mesh = Some(meshes.add(Cuboid::new(tile_visual_size, 0.2, tile_visual_size)));
            self.zone_mesh = Some(meshes.add(Cuboid::new(zone_size, 0.08, zone_size)));
            self.tile_size_bits = Some(tile_size.to_bits());
        }
        (
            self.tile_mesh
                .as_ref()
                .expect("tile mesh initialized")
                .clone(),
            self.zone_mesh
                .as_ref()
                .expect("zone mesh initialized")
                .clone(),
        )
    }
}

#[derive(SystemSet, Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct MapUpdateSet;

pub struct MapPlugin;

impl Plugin for MapPlugin {
    fn build(&self, app: &mut App) {
        app.init_resource::<ChunkRenderCache>()
            .init_resource::<ChunkStreamingMetrics>()
            .init_resource::<RoadMaterialPalette>()
            .init_resource::<RoadMeshAssetCache>()
            .init_resource::<RoadRenderIndex>()
            .init_resource::<ChunkBaseAssetCache>()
            .init_resource::<RemovePresentationState>()
            .init_resource::<AppliedRemovePresentationState>()
            .add_systems(
                Startup,
                mark_initial_chunks.after(SimulationStartupSet::InitializeWorld),
            )
            .add_systems(
                Update,
                (
                    collect_dirty_chunks,
                    stream_chunks,
                    apply_remove_mode_presentation,
                )
                    .chain()
                    .in_set(MapUpdateSet)
                    .after(InputUpdateSet)
                    .after(CameraUpdateSet),
            )
            .add_systems(
                Update,
                sync_remove_hover_visual
                    .after(MapUpdateSet)
                    .after(BuildingsUpdateSet),
            );
    }
}

fn mark_initial_chunks(mut map: ResMut<MapResource>, mut cache: ResMut<ChunkRenderCache>) {
    for cy in -1..=0 {
        for cx in -1..=0 {
            let coord = ChunkCoord { x: cx, y: cy };
            if map.ensure_chunk(coord).is_some() {
                cache.load_queue.push_back(coord);
            }
        }
    }
}

fn collect_dirty_chunks(
    mut tile_changes: MessageReader<TileChanged>,
    mut road_changes: MessageReader<RoadGraphChanged>,
    map: Res<MapResource>,
    mut cache: ResMut<ChunkRenderCache>,
    mut road_index: ResMut<RoadRenderIndex>,
) {
    let halo = road_halo_tiles(map.tile_size_meters);
    let road_changed_positions: BTreeSet<_> =
        road_changes.read().map(|change| change.position).collect();
    if !road_changed_positions.is_empty() {
        road_index.invalidate();
    }
    let mut affected_road_chunks = BTreeSet::new();
    for position in &road_changed_positions {
        for dy in -halo..=halo {
            for dx in -halo..=halo {
                if let (Some(nx), Some(ny)) =
                    (position.x.checked_add(dx), position.y.checked_add(dy))
                    && let Some(chunk) = map.chunk_of(TileCoord { x: nx, y: ny })
                {
                    affected_road_chunks.insert(chunk);
                }
            }
        }
    }
    cache.road_dirty.extend(affected_road_chunks);
    let mut affected_base_chunks = BTreeSet::new();
    for change in tile_changes.read() {
        // Road-only tile changes use the road mesh path. Independent zone changes
        // at the same position still rebuild the base and zoning meshes.
        if tile_change_requires_base_chunk_dirty(change, &road_changed_positions)
            && let Some(chunk) = map.chunk_of(change.position)
        {
            affected_base_chunks.insert(chunk);
        }
    }
    cache.dirty.extend(affected_base_chunks);
}

fn tile_change_requires_base_chunk_dirty(
    change: &TileChanged,
    road_changed_positions: &BTreeSet<TileCoord>,
) -> bool {
    !road_changed_positions.contains(&change.position)
        || change.before.zone != change.after.zone
        || change.before.density != change.after.density
}

#[allow(clippy::too_many_arguments)]
fn stream_chunks(
    mut commands: Commands,
    window: Single<&Window, With<PrimaryWindow>>,
    camera: Single<(&Camera, &Transform), With<CityCamera>>,
    mut map: ResMut<MapResource>,
    roads: Res<RoadGraph>,
    curves: Res<RoadGeometryNetwork>,
    mut cache: ResMut<ChunkRenderCache>,
    mut metrics: ResMut<ChunkStreamingMetrics>,
    mut meshes: ResMut<Assets<Mesh>>,
    mut materials: ResMut<Assets<StandardMaterial>>,
    mut road_palette: ResMut<RoadMaterialPalette>,
    mut road_assets: ResMut<RoadMeshAssetCache>,
    mut road_index: ResMut<RoadRenderIndex>,
    mut base_assets: ResMut<ChunkBaseAssetCache>,
    render_meshes: Query<(), With<Mesh3d>>,
    road_meshes: RoadMeshVisualQuery,
) {
    metrics.road_mesh_source_failures_this_frame = 0;
    metrics.road_mesh_budget_failures_this_frame = 0;
    metrics.road_mesh_junction_failures_this_frame = 0;
    road_index.rebuild_if_stale(&map, &curves);

    let (camera_ref, camera_transform) = *camera;
    let camera_global = GlobalTransform::from(*camera_transform);
    let visible = calculate_visible_chunks(
        camera_ref,
        &camera_global,
        window.width(),
        window.height(),
        &map,
        cache.padding,
    );

    let center_screen = Vec2::new(window.width() * 0.5, window.height() * 0.5);
    let center_chunk = camera_ref
        .viewport_to_world(&camera_global, center_screen)
        .ok()
        .and_then(ray_to_ground_xz)
        .and_then(|xz| map.world_to_chunk_unclamped(Vec2::new(xz.x, -xz.y)))
        .or_else(|| visible.first().copied())
        .unwrap_or(ChunkCoord { x: 0, y: 0 });

    let protected = effective_protected_chunks(&cache);
    let selected_visible =
        select_resident_chunks(visible, center_chunk, cache.resident_budget, &protected);
    let visible_set: HashSet<ChunkCoord> = selected_visible.iter().copied().collect();

    let mut resident_chunks: HashSet<ChunkCoord> = cache.resident.keys().copied().collect();
    cache.load_queue = prioritized_load_queue(&selected_visible, &resident_chunks);

    let mut residency_changed = false;
    let mut unloaded_this_frame = 0;
    let unload: Vec<ChunkCoord> = cache
        .resident
        .keys()
        .copied()
        .filter(|chunk| !visible_set.contains(chunk) && !protected.contains(chunk))
        .collect();
    for chunk in unload {
        if let Some(entity) = cache.resident.remove(&chunk) {
            commands.entity(entity).despawn();
            residency_changed = true;
            unloaded_this_frame += 1;
        }
        if let Some(road_root) = cache.road_roots.remove(&chunk) {
            commands.entity(road_root).despawn();
        }
        road_assets.release_chunk(&mut meshes, chunk);
        cache.dirty.remove(&chunk);
        cache.road_dirty.remove(&chunk);
        map.unload_unmodified_chunk(chunk);
    }

    resident_chunks = cache.resident.keys().copied().collect();
    let mut dirty_resident: Vec<ChunkCoord> = cache
        .dirty
        .iter()
        .copied()
        .filter(|chunk| resident_chunks.contains(chunk))
        .collect();
    dirty_resident.sort_by_key(|chunk| (chunk_distance_sq(*chunk, center_chunk), chunk.y, chunk.x));
    let mut dirty_rebuilds_this_frame = 0;
    for chunk in dirty_resident
        .into_iter()
        .take(cache.dirty_rebuild_budget_per_frame)
    {
        if let Some(spawned) = spawn_chunk_visual(
            &mut commands,
            &mut map,
            &roads,
            &curves,
            &mut meshes,
            &mut materials,
            &mut road_palette,
            &mut road_assets,
            &mut road_index,
            &mut base_assets,
            chunk,
        ) {
            if let Some(previous) = cache.resident.insert(chunk, spawned.root) {
                commands.entity(previous).despawn();
            }
            if let Some(previous) = cache.road_roots.remove(&chunk) {
                commands.entity(previous).despawn();
            }
            if let Some(road_root) = spawned.road_root {
                cache.road_roots.insert(chunk, road_root);
            }
            cache.dirty.remove(&chunk);
            cache.road_dirty.remove(&chunk);
            metrics.road_mesh_source_failures_this_frame = metrics
                .road_mesh_source_failures_this_frame
                .saturating_add(spawned.diagnostics.source_failures);
            metrics.road_mesh_budget_failures_this_frame = metrics
                .road_mesh_budget_failures_this_frame
                .saturating_add(spawned.diagnostics.budget_failures);
            metrics.road_mesh_junction_failures_this_frame = metrics
                .road_mesh_junction_failures_this_frame
                .saturating_add(spawned.diagnostics.junction_failures);
            residency_changed = true;
            dirty_rebuilds_this_frame += 1;
        }
    }

    let mut road_dirty_resident: Vec<ChunkCoord> = cache
        .road_dirty
        .iter()
        .copied()
        .filter(|chunk| resident_chunks.contains(chunk) && !cache.dirty.contains(chunk))
        .collect();
    road_dirty_resident
        .sort_by_key(|chunk| (chunk_distance_sq(*chunk, center_chunk), chunk.y, chunk.x));
    let mut road_rebuilds_this_frame = 0;
    for chunk in road_dirty_resident
        .into_iter()
        .take(cache.road_rebuild_budget_per_frame)
    {
        let Some((road_root, diagnostics)) = spawn_road_chunk_visual(
            &mut commands,
            &map,
            &roads,
            &curves,
            &mut meshes,
            &mut materials,
            &mut road_palette,
            &mut road_assets,
            &road_index,
            chunk,
        ) else {
            continue;
        };
        if let Some(previous) = cache.road_roots.insert(chunk, road_root) {
            commands.entity(previous).despawn();
        }
        cache.road_dirty.remove(&chunk);
        metrics.road_mesh_source_failures_this_frame = metrics
            .road_mesh_source_failures_this_frame
            .saturating_add(diagnostics.source_failures);
        metrics.road_mesh_budget_failures_this_frame = metrics
            .road_mesh_budget_failures_this_frame
            .saturating_add(diagnostics.budget_failures);
        metrics.road_mesh_junction_failures_this_frame = metrics
            .road_mesh_junction_failures_this_frame
            .saturating_add(diagnostics.junction_failures);
        road_rebuilds_this_frame += 1;
    }

    let load_limit = cache.resident_budget.max(protected.len()).max(1);
    let mut loaded = 0;
    while loaded < cache.load_budget_per_frame && cache.resident.len() < load_limit {
        let Some(chunk) = cache.load_queue.pop_front() else {
            break;
        };
        if cache.resident.contains_key(&chunk) || !visible_set.contains(&chunk) {
            continue;
        }
        if let Some(spawned) = spawn_chunk_visual(
            &mut commands,
            &mut map,
            &roads,
            &curves,
            &mut meshes,
            &mut materials,
            &mut road_palette,
            &mut road_assets,
            &mut road_index,
            &mut base_assets,
            chunk,
        ) {
            cache.resident.insert(chunk, spawned.root);
            if let Some(road_root) = spawned.road_root {
                cache.road_roots.insert(chunk, road_root);
            }
            cache.dirty.remove(&chunk);
            cache.road_dirty.remove(&chunk);
            metrics.road_mesh_source_failures_this_frame = metrics
                .road_mesh_source_failures_this_frame
                .saturating_add(spawned.diagnostics.source_failures);
            metrics.road_mesh_budget_failures_this_frame = metrics
                .road_mesh_budget_failures_this_frame
                .saturating_add(spawned.diagnostics.budget_failures);
            metrics.road_mesh_junction_failures_this_frame = metrics
                .road_mesh_junction_failures_this_frame
                .saturating_add(spawned.diagnostics.junction_failures);
            loaded += 1;
            residency_changed = true;
        }
    }

    if residency_changed {
        cache.residency_generation = cache.residency_generation.saturating_add(1);
    }

    metrics.resident_chunks = cache.resident.len();
    metrics.resident_chunk_budget = cache.resident_budget.max(protected.len());
    metrics.load_queue_len = cache.load_queue.len();
    metrics.loaded_chunks_this_frame = loaded;
    metrics.unloaded_chunks_this_frame = unloaded_this_frame;
    metrics.dirty_rebuilds_this_frame = dirty_rebuilds_this_frame;
    metrics.road_rebuilds_this_frame = road_rebuilds_this_frame;

    metrics.render_mesh_entities = render_meshes.count();
    metrics.road_mesh_entities = road_meshes.count();
    metrics.road_mesh_assets = road_assets.total_handles();
    metrics.road_vertices = road_assets.total_vertices();
    metrics.road_indices = road_assets.total_indices();
    metrics.road_chunks_with_geometry = road_assets.chunk_count();
    metrics.road_materials = road_palette.len();
    if residency_changed || map.is_changed() {
        metrics.stored_chunks = map.chunks.len();
        metrics.modified_chunks = map
            .chunks
            .values()
            .filter(|chunk| chunk.has_modifications())
            .count();
        metrics.estimated_tile_payload_bytes = map
            .chunks
            .values()
            .map(|chunk| chunk.tiles.capacity() * std::mem::size_of::<TileData>())
            .sum();
    }
}

fn chunk_distance_sq(chunk: ChunkCoord, center: ChunkCoord) -> u128 {
    let dx = i128::from(chunk.x) - i128::from(center.x);
    let dy = i128::from(chunk.y) - i128::from(center.y);
    (dx * dx + dy * dy) as u128
}

fn effective_protected_chunks(cache: &ChunkRenderCache) -> HashSet<ChunkCoord> {
    cache
        .protected
        .union(&cache.modal_protected)
        .copied()
        .chain(cache.road_drag_protected.iter().copied())
        .collect()
}

fn select_resident_chunks(
    mut candidates: Vec<ChunkCoord>,
    center: ChunkCoord,
    budget: usize,
    protected: &HashSet<ChunkCoord>,
) -> Vec<ChunkCoord> {
    let distance = |chunk: ChunkCoord| {
        let dx = i128::from(chunk.x) - i128::from(center.x);
        let dy = i128::from(chunk.y) - i128::from(center.y);
        (dx * dx + dy * dy) as u128
    };
    candidates.sort_by_key(|chunk| (distance(*chunk), chunk.y, chunk.x));

    let limit = budget.max(protected.len()).max(1);
    let unprotected_slots = limit.saturating_sub(protected.len());
    let mut selected: Vec<ChunkCoord> = candidates
        .into_iter()
        .filter(|chunk| !protected.contains(chunk))
        .take(unprotected_slots)
        .collect();
    selected.extend(protected.iter().copied());
    selected.sort_by_key(|chunk| (distance(*chunk), chunk.y, chunk.x));
    selected.dedup();
    selected
}

fn prioritized_load_queue(
    selected_visible: &[ChunkCoord],
    resident_chunks: &HashSet<ChunkCoord>,
) -> VecDeque<ChunkCoord> {
    selected_visible
        .iter()
        .copied()
        .filter(|chunk| !resident_chunks.contains(chunk))
        .collect()
}

#[cfg(test)]
mod chunk_budget_tests {
    use super::*;

    #[test]
    fn zone_changes_are_not_discarded_when_road_and_tile_events_share_a_tile() {
        let position = TileCoord { x: 7, y: 9 };
        let road_positions = BTreeSet::from([position]);
        let before = TileData {
            has_road: true,
            ..default()
        };
        let changed_zone = TileData {
            has_road: true,
            zone: ZoneKind::Residential,
            density: ZoneDensity::High,
            ..default()
        };
        let zone_change = TileChanged {
            position,
            before,
            after: changed_zone,
        };
        assert!(tile_change_requires_base_chunk_dirty(
            &zone_change,
            &road_positions
        ));

        let road_only = TileChanged {
            position,
            before: TileData::default(),
            after: TileData {
                has_road: true,
                ..default()
            },
        };
        assert!(!tile_change_requires_base_chunk_dirty(
            &road_only,
            &road_positions
        ));

        let unrelated_zone = TileChanged {
            position: TileCoord { x: 8, y: 9 },
            before: TileData::default(),
            after: changed_zone,
        };
        assert!(tile_change_requires_base_chunk_dirty(
            &unrelated_zone,
            &road_positions
        ));
    }

    #[test]
    fn visible_chunk_selection_is_nearest_first_and_respects_resident_budget() {
        let center = ChunkCoord { x: 0, y: 0 };
        let candidates = (-5..=5)
            .flat_map(|y| (-5..=5).map(move |x| ChunkCoord { x, y }))
            .collect();
        let selected = select_resident_chunks(candidates, center, 12, &HashSet::new());
        assert_eq!(selected.len(), 12);
        assert!(selected.contains(&center));
        assert_eq!(selected[0], center);
    }

    #[test]
    fn operation_pins_are_union_not_replacement_of_external_pins() {
        let mut cache = ChunkRenderCache::default();
        let external = ChunkCoord { x: -2, y: 3 };
        let modal = ChunkCoord { x: 4, y: -1 };
        cache.protected.insert(external);
        cache.modal_protected.insert(modal);
        let effective = effective_protected_chunks(&cache);
        assert!(effective.contains(&external));
        assert!(effective.contains(&modal));
        cache.modal_protected.clear();
        cache.road_drag_protected.insert(modal);
        let effective = effective_protected_chunks(&cache);
        assert!(effective.contains(&external));
        assert!(effective.contains(&modal));
    }

    #[test]
    fn load_queue_is_rebuilt_in_current_nearest_first_order() {
        let nearest = ChunkCoord { x: 0, y: 0 };
        let next = ChunkCoord { x: 1, y: 0 };
        let stale = ChunkCoord { x: 8, y: 8 };
        let resident = HashSet::from([next]);
        let queue = prioritized_load_queue(&[nearest, next, stale], &resident);
        assert_eq!(queue.into_iter().collect::<Vec<_>>(), vec![nearest, stale]);
    }

    #[test]
    fn protected_chunks_are_retained_even_when_they_exceed_the_budget() {
        let center = ChunkCoord { x: 0, y: 0 };
        let mut protected = HashSet::new();
        protected.insert(ChunkCoord { x: -4, y: 2 });
        protected.insert(ChunkCoord { x: 3, y: 5 });
        let selected = select_resident_chunks(Vec::new(), center, 1, &protected);
        assert_eq!(selected.len(), 2);
        assert!(protected.iter().all(|chunk| selected.contains(chunk)));
    }
}

#[cfg(test)]
mod remove_hover_sync_tests {
    use super::should_sync_remove_hover_visual;

    #[test]
    fn hover_sync_retries_after_residency_changes_or_a_late_building_visual() {
        assert!(should_sync_remove_hover_visual(false, true, false));
        assert!(should_sync_remove_hover_visual(false, false, true));
        assert!(should_sync_remove_hover_visual(true, false, false));
        assert!(!should_sync_remove_hover_visual(false, false, false));
    }
}

#[cfg(test)]
mod visible_chunk_tests {
    use super::super::camera::{
        CAMERA_NEAR, CAMERA_ORBIT_DISTANCE, CameraRigState, DEFAULT_CAMERA_YAW_RAD,
    };
    use super::*;

    fn vertical_frustum(
        minimum_x: f32,
        maximum_x: f32,
        minimum_map_y: f32,
        maximum_map_y: f32,
    ) -> ([Vec3; 4], [Vec3; 4]) {
        let near = [
            Vec3::new(minimum_x, 1.0, -minimum_map_y),
            Vec3::new(maximum_x, 1.0, -minimum_map_y),
            Vec3::new(minimum_x, 1.0, -maximum_map_y),
            Vec3::new(maximum_x, 1.0, -maximum_map_y),
        ];
        let far = near.map(|point| Vec3::new(point.x, -1.0, point.z));
        (near, far)
    }

    fn camera_frustum(
        rig: CameraRigState,
        viewport_width: f32,
        viewport_height: f32,
    ) -> ([Vec3; 4], [Vec3; 4]) {
        let transform = rig.compute_transform();
        let forward = transform.rotation * -Vec3::Z;
        let right = transform.rotation * Vec3::X;
        let up = transform.rotation * Vec3::Y;
        let corners = [
            Vec2::new(0.0, 0.0),
            Vec2::new(viewport_width, 0.0),
            Vec2::new(0.0, viewport_height),
            Vec2::new(viewport_width, viewport_height),
        ];
        let near = corners.map(|corner| {
            transform.translation
                + forward * CAMERA_NEAR
                + right * ((corner.x - viewport_width * 0.5) * rig.zoom_scale)
                + up * ((viewport_height * 0.5 - corner.y) * rig.zoom_scale)
        });
        let far_distance = CAMERA_FAR - CAMERA_NEAR;
        let far = near.map(|point| point + forward * far_distance);
        (near, far)
    }

    #[test]
    fn shallow_pitch_max_zoom_keeps_the_center_chunk_visible() {
        let map = MapResource::from_config(&game_shared::AppConfig::default());
        let rig = CameraRigState {
            focus: Vec2::ZERO,
            yaw: DEFAULT_CAMERA_YAW_RAD,
            pitch: -0.35,
            zoom_scale: 4.0,
        };
        assert_eq!(CAMERA_ORBIT_DISTANCE, 500.0);
        let (near, far) = camera_frustum(rig, 1280.0, 720.0);
        let visible = visible_chunks_from_frustum(near, far, &map, 1);
        assert!(
            visible.contains(&ChunkCoord { x: 0, y: 0 }),
            "the ground footprint must contain the center chunk: {visible:?}"
        );
    }

    #[test]
    fn finite_map_is_clipped_as_a_region_not_by_its_viewport_corners() {
        let map = MapResource::new(64, 64, 16.0);
        let (near, far) = vertical_frustum(-640.0, 640.0, -640.0, 640.0);
        for (x, y) in [
            (-640.0, -640.0),
            (640.0, -640.0),
            (-640.0, 640.0),
            (640.0, 640.0),
        ] {
            assert_eq!(map.world_to_tile(Vec2::new(x, y)), None);
        }
        let visible = visible_chunks_from_frustum(near, far, &map, 0);
        assert_eq!(visible.len(), 16);
        assert!(
            map.chunk_coords()
                .iter()
                .all(|chunk| visible.contains(chunk))
        );
    }

    #[test]
    fn infinite_map_keeps_visible_chunks_outside_the_initial_origin_region() {
        let map = MapResource::from_config(&game_shared::AppConfig::default());
        let (near, far) = vertical_frustum(15_500.0, 16_500.0, 15_500.0, 16_500.0);
        let visible = visible_chunks_from_frustum(near, far, &map, 0);
        let target = map
            .world_to_chunk_unclamped(Vec2::new(16_000.0, 16_000.0))
            .expect("distant chunk is representable");
        assert!(visible.contains(&target));
    }

    #[test]
    fn frustum_without_a_ground_intersection_returns_no_chunks() {
        let map = MapResource::from_config(&game_shared::AppConfig::default());
        let near = [
            Vec3::new(-2.0, 10.0, -2.0),
            Vec3::new(2.0, 10.0, -2.0),
            Vec3::new(-2.0, 10.0, 2.0),
            Vec3::new(2.0, 10.0, 2.0),
        ];
        let far = near.map(|point| point + Vec3::Y * 100.0);
        assert!(visible_chunks_from_frustum(near, far, &map, 1).is_empty());
    }
}

struct ChunkVisualSpawn {
    root: Entity,
    road_root: Option<Entity>,
    diagnostics: RoadChunkBuildDiagnostics,
}

#[allow(clippy::too_many_arguments)]
fn spawn_chunk_visual(
    commands: &mut Commands,
    map: &mut MapResource,
    roads: &RoadGraph,
    curves: &RoadGeometryNetwork,
    meshes: &mut Assets<Mesh>,
    materials: &mut Assets<StandardMaterial>,
    road_palette: &mut RoadMaterialPalette,
    road_assets: &mut RoadMeshAssetCache,
    road_index: &mut RoadRenderIndex,
    base_assets: &mut ChunkBaseAssetCache,
    chunk: ChunkCoord,
) -> Option<ChunkVisualSpawn> {
    map.ensure_chunk(chunk)?;
    let (minimum, maximum) = map.chunk_bounds(chunk)?;
    let tile_size = map.tile_size_meters;
    let (tile_mesh, zone_mesh) = base_assets.meshes(meshes, tile_size);

    let root = commands
        .spawn((ChunkVisualRoot, Transform::default(), Visibility::Visible))
        .with_children(|parent| {
            for y in minimum.y..maximum.y {
                for x in minimum.x..maximum.x {
                    let position = TileCoord { x, y };
                    let Some(xz) = tile_to_ground_xz(position, map) else {
                        continue;
                    };
                    let Some(tile) = map.tile(position) else {
                        continue;
                    };

                    let terrain = terrain_color(tile);
                    let terrain_material =
                        cached_material(materials, &mut base_assets.materials, terrain, false);
                    parent.spawn((
                        Mesh3d(tile_mesh.clone()),
                        MeshMaterial3d(terrain_material),
                        Transform::from_xyz(xz.x, 0.0, xz.y),
                        TileVisual,
                        BasePresentationColor(terrain),
                    ));

                    if tile.zone != ZoneKind::None {
                        let zone_color = zone_overlay_color(tile.zone, tile.density);
                        let zone_material = cached_material(
                            materials,
                            &mut base_assets.materials,
                            zone_color,
                            true,
                        );
                        parent.spawn((
                            Mesh3d(zone_mesh.clone()),
                            MeshMaterial3d(zone_material),
                            Transform::from_xyz(xz.x, 0.14, xz.y),
                            ZoneOverlayVisual,
                            BasePresentationColor(zone_color),
                        ));
                    }
                }
            }
        })
        .id();

    let road = spawn_road_chunk_visual(
        commands,
        map,
        roads,
        curves,
        meshes,
        materials,
        road_palette,
        road_assets,
        road_index,
        chunk,
    );
    let (road_root, diagnostics) = match road {
        Some((entity, diagnostics)) => (Some(entity), diagnostics),
        None => (None, RoadChunkBuildDiagnostics::default()),
    };
    Some(ChunkVisualSpawn {
        root,
        road_root,
        diagnostics,
    })
}

#[allow(clippy::too_many_arguments)]
fn spawn_road_chunk_visual(
    commands: &mut Commands,
    map: &MapResource,
    roads: &RoadGraph,
    curves: &RoadGeometryNetwork,
    meshes: &mut Assets<Mesh>,
    materials: &mut Assets<StandardMaterial>,
    road_palette: &mut RoadMaterialPalette,
    road_assets: &mut RoadMeshAssetCache,
    road_index: &RoadRenderIndex,
    chunk: ChunkCoord,
) -> Option<(Entity, RoadChunkBuildDiagnostics)> {
    let road_origin = road_root_world_translation(map, chunk)?;
    road_assets.release_chunk(meshes, chunk);
    let road_build = build_chunk_road_buckets_with_index(map, roads, curves, chunk, road_index);
    let diagnostics = road_build.diagnostics;
    let root = commands
        .spawn((
            ChunkRoadVisualRoot,
            Transform::from_translation(road_origin),
            Visibility::Visible,
        ))
        .with_children(|road_parent| {
            for (bucket, cpu) in road_build.buckets {
                if cpu.indices.is_empty() || cpu.positions.is_empty() {
                    continue;
                }
                let vertex_count = cpu.positions.len();
                let index_count = cpu.indices.len();
                let handle = meshes.add(cpu_mesh_to_bevy(cpu));
                road_assets.record(chunk, &handle, vertex_count, index_count);
                let material = road_palette.get(materials, bucket);
                if bucket.is_surface() {
                    road_parent.spawn((
                        Mesh3d(handle),
                        MeshMaterial3d(material),
                        Transform::default(),
                        RoadSurfaceVisual,
                        BasePresentationColor(bucket.color()),
                    ));
                } else {
                    road_parent.spawn((
                        Mesh3d(handle),
                        MeshMaterial3d(material),
                        Transform::default(),
                        RoadMarkingVisual,
                        BasePresentationColor(bucket.color()),
                    ));
                }
            }
        })
        .id();
    Some((root, diagnostics))
}

fn cached_material(
    materials: &mut Assets<StandardMaterial>,
    cache: &mut HashMap<BaseMaterialKey, Handle<StandardMaterial>>,
    color: Color,
    transparent: bool,
) -> Handle<StandardMaterial> {
    let rgba = color.to_srgba();
    let key = (
        rgba.red.to_bits(),
        rgba.green.to_bits(),
        rgba.blue.to_bits(),
        rgba.alpha.to_bits(),
        transparent,
    );
    cache
        .entry(key)
        .or_insert_with(|| {
            let mut material = StandardMaterial {
                base_color: color,
                unlit: true,
                ..default()
            };
            if transparent {
                material.alpha_mode = AlphaMode::Blend;
            }
            materials.add(material)
        })
        .clone()
}

fn ground_plane_frustum_intersections(near: [Vec3; 4], far: [Vec3; 4]) -> Vec<Vec3> {
    const EDGES: [(usize, usize); 12] = [
        (0, 1),
        (1, 3),
        (3, 2),
        (2, 0),
        (4, 5),
        (5, 7),
        (7, 6),
        (6, 4),
        (0, 4),
        (1, 5),
        (2, 6),
        (3, 7),
    ];
    const PLANE_EPSILON: f32 = 1e-4;

    let vertices = [
        near[0], near[1], near[2], near[3], far[0], far[1], far[2], far[3],
    ];
    let mut intersections = Vec::with_capacity(8);
    for (start, end) in EDGES {
        let a = vertices[start];
        let b = vertices[end];
        let a_on_plane = a.y.abs() <= PLANE_EPSILON;
        let b_on_plane = b.y.abs() <= PLANE_EPSILON;

        if a_on_plane {
            intersections.push(Vec3::new(a.x, 0.0, a.z));
        }
        if b_on_plane {
            intersections.push(Vec3::new(b.x, 0.0, b.z));
        }
        if (a.y < -PLANE_EPSILON && b.y > PLANE_EPSILON)
            || (a.y > PLANE_EPSILON && b.y < -PLANE_EPSILON)
        {
            let amount = a.y / (a.y - b.y);
            let point = a.lerp(b, amount);
            intersections.push(Vec3::new(point.x, 0.0, point.z));
        }
    }
    intersections
}

fn visible_chunks_from_frustum(
    near: [Vec3; 4],
    far: [Vec3; 4],
    map: &MapResource,
    padding: i32,
) -> Vec<ChunkCoord> {
    let intersections = ground_plane_frustum_intersections(near, far);
    if intersections.is_empty() {
        return Vec::new();
    }

    let mut min_x = i32::MAX;
    let mut max_x = i32::MIN;
    let mut min_y = i32::MAX;
    let mut max_y = i32::MIN;
    for point in intersections {
        let Some(chunk) = map.world_to_chunk_unclamped(Vec2::new(point.x, -point.z)) else {
            continue;
        };
        min_x = min_x.min(chunk.x);
        max_x = max_x.max(chunk.x);
        min_y = min_y.min(chunk.y);
        max_y = max_y.max(chunk.y);
    }
    if min_x == i32::MAX {
        return Vec::new();
    }

    let pad = padding.max(0);
    let mut result = Vec::new();
    for cy in min_y.saturating_sub(pad)..=max_y.saturating_add(pad) {
        for cx in min_x.saturating_sub(pad)..=max_x.saturating_add(pad) {
            let coord = ChunkCoord { x: cx, y: cy };
            if map.chunk_bounds(coord).is_some() {
                result.push(coord);
            }
        }
    }
    result
}

pub fn calculate_visible_chunks(
    camera: &Camera,
    camera_transform: &GlobalTransform,
    viewport_width: f32,
    viewport_height: f32,
    map: &MapResource,
    padding: i32,
) -> Vec<ChunkCoord> {
    if !viewport_width.is_finite()
        || !viewport_height.is_finite()
        || viewport_width <= 0.0
        || viewport_height <= 0.0
    {
        return Vec::new();
    }
    let corners = [
        Vec2::new(0.0, 0.0),
        Vec2::new(viewport_width, 0.0),
        Vec2::new(0.0, viewport_height),
        Vec2::new(viewport_width, viewport_height),
    ];
    let mut near = [Vec3::ZERO; 4];
    let mut far = [Vec3::ZERO; 4];
    for (index, corner) in corners.into_iter().enumerate() {
        let Ok(ray) = camera.viewport_to_world(camera_transform, corner) else {
            return Vec::new();
        };
        near[index] = ray.origin;
        far[index] = ray.origin + ray.direction.as_vec3() * (CAMERA_FAR - CAMERA_NEAR);
    }
    visible_chunks_from_frustum(near, far, map, padding)
}

#[allow(clippy::too_many_arguments, clippy::type_complexity)]
fn apply_remove_mode_presentation(
    presentation: Res<RemovePresentationState>,
    mut applied: ResMut<AppliedRemovePresentationState>,
    mut materials: ResMut<Assets<StandardMaterial>>,
    tiles: Query<(&BasePresentationColor, &MeshMaterial3d<StandardMaterial>), With<TileVisual>>,
    zones: Query<
        (&BasePresentationColor, &MeshMaterial3d<StandardMaterial>),
        (With<ZoneOverlayVisual>, Without<TileVisual>),
    >,
    roads: Query<
        (&BasePresentationColor, &MeshMaterial3d<StandardMaterial>),
        (
            With<RoadSurfaceVisual>,
            Without<TileVisual>,
            Without<ZoneOverlayVisual>,
        ),
    >,
    markings: Query<
        (&BasePresentationColor, &MeshMaterial3d<StandardMaterial>),
        (
            With<RoadMarkingVisual>,
            Without<TileVisual>,
            Without<ZoneOverlayVisual>,
            Without<RoadSurfaceVisual>,
        ),
    >,
    buildings: Query<
        (&BasePresentationColor, &MeshMaterial3d<StandardMaterial>),
        (
            With<BuildingVisualPart>,
            Without<TileVisual>,
            Without<ZoneOverlayVisual>,
            Without<RoadSurfaceVisual>,
            Without<RoadMarkingVisual>,
        ),
    >,
    added_tiles: Query<
        (&BasePresentationColor, &MeshMaterial3d<StandardMaterial>),
        (With<TileVisual>, Added<BasePresentationColor>),
    >,
    added_zones: Query<
        (&BasePresentationColor, &MeshMaterial3d<StandardMaterial>),
        (
            With<ZoneOverlayVisual>,
            Without<TileVisual>,
            Added<BasePresentationColor>,
        ),
    >,
    added_roads: Query<
        (&BasePresentationColor, &MeshMaterial3d<StandardMaterial>),
        (
            With<RoadSurfaceVisual>,
            Without<TileVisual>,
            Without<ZoneOverlayVisual>,
            Added<BasePresentationColor>,
        ),
    >,
    added_markings: Query<
        (&BasePresentationColor, &MeshMaterial3d<StandardMaterial>),
        (
            With<RoadMarkingVisual>,
            Without<TileVisual>,
            Without<ZoneOverlayVisual>,
            Without<RoadSurfaceVisual>,
            Added<BasePresentationColor>,
        ),
    >,
    added_buildings: Query<
        (&BasePresentationColor, &MeshMaterial3d<StandardMaterial>),
        (
            With<BuildingVisualPart>,
            Without<TileVisual>,
            Without<ZoneOverlayVisual>,
            Without<RoadSurfaceVisual>,
            Without<RoadMarkingVisual>,
            Added<BasePresentationColor>,
        ),
    >,
) {
    let mode_changed = !applied.initialized || applied.active != presentation.active;
    let any_new_visuals = !added_tiles.is_empty()
        || !added_zones.is_empty()
        || !added_roads.is_empty()
        || !added_markings.is_empty()
        || !added_buildings.is_empty();
    if !mode_changed && !any_new_visuals {
        return;
    }

    if mode_changed {
        apply_presentation_color(&mut materials, tiles, presentation.active);
        apply_presentation_color(&mut materials, zones, presentation.active);
        apply_presentation_color(&mut materials, roads, presentation.active);
        apply_presentation_color(&mut materials, markings, presentation.active);
        apply_presentation_color(&mut materials, buildings, presentation.active);
    } else {
        apply_presentation_color(&mut materials, added_tiles, presentation.active);
        apply_presentation_color(&mut materials, added_zones, presentation.active);
        apply_presentation_color(&mut materials, added_roads, presentation.active);
        apply_presentation_color(&mut materials, added_markings, presentation.active);
        apply_presentation_color(&mut materials, added_buildings, presentation.active);
    }

    applied.initialized = true;
    applied.active = presentation.active;
}

fn apply_presentation_color<'a>(
    materials: &mut Assets<StandardMaterial>,
    visuals: impl IntoIterator<
        Item = (
            &'a BasePresentationColor,
            &'a MeshMaterial3d<StandardMaterial>,
        ),
    >,
    grayscale: bool,
) {
    // Chunk tiles share a small material palette. Update each distinct asset once,
    // rather than repeatedly mutating the same StandardMaterial per entity.
    let mut updates = HashMap::new();
    for (base, handle) in visuals {
        updates.entry(handle.0.id()).or_insert_with(|| {
            if grayscale {
                to_grayscale(base.0)
            } else {
                base.0
            }
        });
    }
    for (asset_id, color) in updates {
        if let Some(mut material) = materials.get_mut(asset_id) {
            material.base_color = color;
        }
    }
}

fn should_sync_remove_hover_visual(
    presentation_changed: bool,
    residency_changed: bool,
    building_visual_missing: bool,
) -> bool {
    presentation_changed || residency_changed || building_visual_missing
}

#[allow(clippy::too_many_arguments)]
fn sync_remove_hover_visual(
    mut commands: Commands,
    presentation: Res<RemovePresentationState>,
    map: Res<MapResource>,
    cache: Res<ChunkRenderCache>,
    building_index: Res<ClientBuildingIndex>,
    buildings: Query<&BuildingVisual>,
    existing: Query<Entity, With<RemoveHoverVisual>>,
    mut last_residency_generation: Local<Option<u64>>,
    mut meshes: ResMut<Assets<Mesh>>,
    mut materials: ResMut<Assets<StandardMaterial>>,
) {
    let residency_changed = *last_residency_generation != Some(cache.residency_generation);
    *last_residency_generation = Some(cache.residency_generation);
    let building_visual_missing = match presentation.hover_target {
        Some(RemoveTarget::Building(id)) if presentation.active => {
            building_index
                .get(id)
                .and_then(|entry| map.chunk_of(entry.lot.tile()))
                .is_some_and(|chunk| cache.resident.contains_key(&chunk))
                && !buildings.iter().any(|visual| visual.id == id)
        }
        _ => false,
    };
    if !should_sync_remove_hover_visual(
        presentation.is_changed(),
        residency_changed,
        building_visual_missing,
    ) {
        return;
    }

    for entity in &existing {
        commands.entity(entity).despawn();
    }

    if !presentation.active {
        return;
    }

    let (tile, building_height) = match presentation.hover_target {
        Some(RemoveTarget::Road(position) | RemoveTarget::Zone(position)) => (position, None),
        Some(RemoveTarget::RoadGeometry { position, .. }) => (position, None),
        Some(RemoveTarget::Building(id)) => {
            let Some(visual) = buildings.iter().find(|visual| visual.id == id) else {
                return;
            };
            (
                visual.lot.tile(),
                Some(visual.body_height + visual.roof_height),
            )
        }
        None => return,
    };
    let Some(xz) = tile_to_ground_xz(tile, &map) else {
        return;
    };

    let tile_size = map.tile_size_meters;
    let (mesh, translation) = match building_height {
        Some(height) => {
            let shell_height = height + 0.36;
            let footprint = (tile_size * 0.78).max(2.0);
            (
                meshes.add(Cuboid::new(footprint, shell_height, footprint)),
                Vec3::new(xz.x, shell_height * 0.5 + 0.18, xz.y),
            )
        }
        None => {
            let size = (tile_size * 0.86).max(1.0);
            (
                meshes.add(Cuboid::new(size, 0.12, size)),
                Vec3::new(xz.x, 0.34, xz.y),
            )
        }
    };

    commands.spawn((
        RemoveHoverVisual,
        Mesh3d(mesh),
        MeshMaterial3d(materials.add(StandardMaterial {
            base_color: Color::srgba(0.98, 0.04, 0.03, 0.32),
            unlit: true,
            alpha_mode: AlphaMode::Blend,
            ..default()
        })),
        Transform::from_translation(translation),
        Visibility::Visible,
    ));
}

fn zone_overlay_color(kind: ZoneKind, density: ZoneDensity) -> Color {
    match (kind, density) {
        (ZoneKind::Residential, ZoneDensity::Low) => Color::srgba(0.18, 0.78, 0.34, 0.48),
        (ZoneKind::Residential, ZoneDensity::High) => Color::srgba(0.10, 0.55, 0.22, 0.48),
        (ZoneKind::Commercial, ZoneDensity::Low) => Color::srgba(0.20, 0.48, 0.94, 0.48),
        (ZoneKind::Commercial, ZoneDensity::High) => Color::srgba(0.12, 0.30, 0.65, 0.48),
        (ZoneKind::Industrial, ZoneDensity::Low) => Color::srgba(0.94, 0.66, 0.20, 0.48),
        (ZoneKind::Industrial, ZoneDensity::High) => Color::srgba(0.70, 0.48, 0.14, 0.48),
        (ZoneKind::None, _) => Color::srgba(0.0, 0.0, 0.0, 0.0),
    }
}

fn terrain_color(tile: TileData) -> Color {
    match tile.elevation_meters {
        elevation if elevation < -2.0 => Color::srgb(0.12, 0.27, 0.39),
        elevation if elevation > 4.0 => Color::srgb(0.43, 0.45, 0.39),
        elevation if elevation > 1.5 => Color::srgb(0.30, 0.40, 0.25),
        _ => Color::srgb(0.18, 0.25, 0.19),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use bevy::asset::{AssetApp, AssetPlugin};

    #[test]
    fn chunk_base_assets_are_shared_and_replaced_without_asset_growth() {
        let mut app = App::new();
        app.add_plugins(MinimalPlugins);
        app.add_plugins(AssetPlugin::default());
        app.init_asset::<Mesh>();
        app.init_asset::<StandardMaterial>();

        let mut cache = ChunkBaseAssetCache::default();
        let (first_tile, first_zone, second_tile, second_zone) = {
            let mut meshes = app.world_mut().resource_mut::<Assets<Mesh>>();
            let first = cache.meshes(&mut meshes, 16.0);
            assert_eq!(meshes.len(), 2);
            let repeated = cache.meshes(&mut meshes, 16.0);
            assert_eq!(first.0.id(), repeated.0.id());
            assert_eq!(first.1.id(), repeated.1.id());
            assert_eq!(meshes.len(), 2);

            let resized = cache.meshes(&mut meshes, 24.0);
            assert_ne!(first.0.id(), resized.0.id());
            assert_ne!(first.1.id(), resized.1.id());
            assert!(meshes.get(first.0.id()).is_none());
            assert!(meshes.get(first.1.id()).is_none());
            assert!(meshes.get(resized.0.id()).is_some());
            assert!(meshes.get(resized.1.id()).is_some());
            assert_eq!(meshes.len(), 2);
            (first.0, first.1, resized.0, resized.1)
        };

        assert_ne!(first_tile.id(), second_tile.id());
        assert_ne!(first_zone.id(), second_zone.id());

        {
            let mut materials = app.world_mut().resource_mut::<Assets<StandardMaterial>>();
            let mut material_cache = HashMap::new();
            let terrain = Color::srgb(0.18, 0.25, 0.19);
            let first = cached_material(&mut materials, &mut material_cache, terrain, false);
            for _ in 0..32 {
                let repeated = cached_material(&mut materials, &mut material_cache, terrain, false);
                assert_eq!(first.id(), repeated.id());
            }
            let overlay = cached_material(&mut materials, &mut material_cache, terrain, true);
            assert_ne!(first.id(), overlay.id());
            assert_eq!(material_cache.len(), 2);
            assert_eq!(materials.len(), 2);
        }
    }

    #[test]
    fn grayscale_conversion_preserves_alpha_and_neutralizes_rgb() {
        let red = Color::srgba(0.9, 0.2, 0.1, 0.48);
        let gray = to_grayscale(red).to_srgba();
        assert!((gray.red - gray.green).abs() < 1e-6);
        assert!((gray.green - gray.blue).abs() < 1e-6);
        assert!((gray.alpha - 0.48).abs() < 1e-6);
    }
}

fn to_grayscale(color: Color) -> Color {
    let rgba = color.to_srgba();
    let luma = 0.299 * rgba.red + 0.587 * rgba.green + 0.114 * rgba.blue;
    Color::srgba(luma, luma, luma, rgba.alpha)
}
