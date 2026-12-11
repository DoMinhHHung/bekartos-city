use std::collections::{BTreeMap, BTreeSet, HashMap, HashSet, VecDeque};

use bevy::{prelude::*, window::PrimaryWindow};
use game_shared::{
    BuildingId, ChunkCoord, MapResource, RoadGraph, RoadGraphChanged, RoadNodeId, TileChanged,
    TileCoord, TileData, ZoneDensity, ZoneKind,
};
use simulation::SimulationStartupSet;

use super::{
    buildings::{BasePresentationColor, BuildingVisual, BuildingVisualPart},
    camera::{CameraUpdateSet, CityCamera, ray_to_ground_xz, tile_to_ground_xz},
    input::InputUpdateSet,
};

pub const DEFAULT_CHUNK_PADDING: i32 = 1;
pub const DEFAULT_LOAD_BUDGET_PER_FRAME: usize = 4;
pub const DEFAULT_RESIDENT_CHUNK_BUDGET: usize = 64;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum RemoveTarget {
    Building(BuildingId),
    Road(TileCoord),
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
    pub load_queue: VecDeque<ChunkCoord>,
    pub dirty: BTreeSet<ChunkCoord>,
    pub protected: HashSet<ChunkCoord>,
    pub modal_protected: HashSet<ChunkCoord>,
    pub road_drag_protected: HashSet<ChunkCoord>,
    pub residency_generation: u64,
    pub resident_budget: usize,
    pub load_budget_per_frame: usize,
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
    pub render_mesh_entities: usize,
    pub estimated_tile_payload_bytes: usize,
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
            load_queue: VecDeque::new(),
            dirty: BTreeSet::new(),
            protected: HashSet::new(),
            modal_protected: HashSet::new(),
            road_drag_protected: HashSet::new(),
            residency_generation: 0,
            resident_budget: DEFAULT_RESIDENT_CHUNK_BUDGET,
            load_budget_per_frame: DEFAULT_LOAD_BUDGET_PER_FRAME,
            padding: DEFAULT_CHUNK_PADDING,
        }
    }
}

#[derive(Clone, Copy)]
struct RoadVisualStyle {
    surface_size: Vec2,
    marking_size: Vec2,
}

#[derive(SystemSet, Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct MapUpdateSet;

pub struct MapPlugin;

impl Plugin for MapPlugin {
    fn build(&self, app: &mut App) {
        app.init_resource::<ChunkRenderCache>()
            .init_resource::<ChunkStreamingMetrics>()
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
                    sync_remove_hover_visual,
                )
                    .chain()
                    .in_set(MapUpdateSet)
                    .after(InputUpdateSet)
                    .after(CameraUpdateSet),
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
) {
    for change in tile_changes.read() {
        if let Some(chunk) = map.chunk_of(change.position) {
            cache.dirty.insert(chunk);
        }
    }
    for change in road_changes.read() {
        if let Some(chunk) = map.chunk_of(change.position) {
            cache.dirty.insert(chunk);
        }
        for (dx, dy) in [(-1, 0), (1, 0), (0, -1), (0, 1)] {
            if let (Some(nx), Some(ny)) = (
                change.position.x.checked_add(dx),
                change.position.y.checked_add(dy),
            ) && let Some(neighbor_chunk) = map.chunk_of(TileCoord { x: nx, y: ny })
            {
                cache.dirty.insert(neighbor_chunk);
            }
        }
    }
}

#[allow(clippy::too_many_arguments)]
fn stream_chunks(
    mut commands: Commands,
    window: Single<&Window, With<PrimaryWindow>>,
    camera: Single<(&Camera, &Transform), With<CityCamera>>,
    mut map: ResMut<MapResource>,
    roads: Res<RoadGraph>,
    mut cache: ResMut<ChunkRenderCache>,
    mut metrics: ResMut<ChunkStreamingMetrics>,
    mut meshes: ResMut<Assets<Mesh>>,
    mut materials: ResMut<Assets<StandardMaterial>>,
    render_meshes: Query<(), With<Mesh3d>>,
) {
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
        .and_then(|xz| map.world_to_tile(Vec2::new(xz.x, -xz.y)))
        .and_then(|tile| map.chunk_of(tile))
        .unwrap_or(ChunkCoord { x: 0, y: 0 });

    let protected = effective_protected_chunks(&cache);
    let selected_visible =
        select_resident_chunks(visible, center_chunk, cache.resident_budget, &protected);
    let visible_set: HashSet<ChunkCoord> = selected_visible.iter().copied().collect();

    let mut resident_chunks: HashSet<ChunkCoord> = cache.resident.keys().copied().collect();
    cache
        .load_queue
        .retain(|chunk| visible_set.contains(chunk) && !resident_chunks.contains(chunk));
    let queued: HashSet<ChunkCoord> = cache.load_queue.iter().copied().collect();
    for chunk in selected_visible.iter().copied() {
        if !cache.resident.contains_key(&chunk) && !queued.contains(&chunk) {
            cache.load_queue.push_back(chunk);
        }
    }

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
        cache.dirty.remove(&chunk);
        map.unload_unmodified_chunk(chunk);
    }

    resident_chunks = cache.resident.keys().copied().collect();
    let dirty_resident: Vec<ChunkCoord> = cache
        .dirty
        .iter()
        .copied()
        .filter(|chunk| resident_chunks.contains(chunk))
        .collect();
    let mut dirty_rebuilds_this_frame = 0;
    for chunk in dirty_resident {
        if let Some(entity) = spawn_chunk_visual(
            &mut commands,
            &mut map,
            &roads,
            &mut meshes,
            &mut materials,
            chunk,
        ) {
            if let Some(previous) = cache.resident.insert(chunk, entity) {
                commands.entity(previous).despawn();
            }
            cache.dirty.remove(&chunk);
            residency_changed = true;
            dirty_rebuilds_this_frame += 1;
        }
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
        if let Some(entity) = spawn_chunk_visual(
            &mut commands,
            &mut map,
            &roads,
            &mut meshes,
            &mut materials,
            chunk,
        ) {
            cache.resident.insert(chunk, entity);
            cache.dirty.remove(&chunk);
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

    metrics.render_mesh_entities = render_meshes.iter().count();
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

#[cfg(test)]
mod chunk_budget_tests {
    use super::*;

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

fn spawn_chunk_visual(
    commands: &mut Commands,
    map: &mut MapResource,
    roads: &RoadGraph,
    meshes: &mut Assets<Mesh>,
    materials: &mut Assets<StandardMaterial>,
    chunk: ChunkCoord,
) -> Option<Entity> {
    map.ensure_chunk(chunk)?;
    let (minimum, maximum) = map.chunk_bounds(chunk)?;

    let tile_size = map.tile_size_meters;
    let tile_visual_size = (tile_size - 0.75).max(1.0);
    let tile_mesh = meshes.add(Cuboid::new(tile_visual_size, 0.2, tile_visual_size));
    let zone_size = (tile_size * 0.76).max(1.0);
    let zone_mesh = meshes.add(Cuboid::new(zone_size, 0.08, zone_size));
    let mut material_cache = HashMap::new();
    let mut surface_mesh_cache = HashMap::new();
    let mut marking_mesh_cache = HashMap::new();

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
                        cached_material(materials, &mut material_cache, terrain, false);
                    parent.spawn((
                        Mesh3d(tile_mesh.clone()),
                        MeshMaterial3d(terrain_material),
                        Transform::from_xyz(xz.x, 0.0, xz.y),
                        TileVisual,
                        BasePresentationColor(terrain),
                    ));

                    if tile.zone != ZoneKind::None {
                        let zone_color = zone_overlay_color(tile.zone, tile.density);
                        let zone_material =
                            cached_material(materials, &mut material_cache, zone_color, true);
                        parent.spawn((
                            Mesh3d(zone_mesh.clone()),
                            MeshMaterial3d(zone_material),
                            Transform::from_xyz(xz.x, 0.14, xz.y),
                            ZoneOverlayVisual,
                            BasePresentationColor(zone_color),
                        ));
                    }

                    if let Some(style) = road_visual_style(roads, position, tile_size) {
                        let road_color = Color::srgb(0.13, 0.14, 0.16);
                        let surface_key = (
                            style.surface_size.x.to_bits(),
                            style.surface_size.y.to_bits(),
                        );
                        let road_mesh = surface_mesh_cache
                            .entry(surface_key)
                            .or_insert_with(|| {
                                meshes.add(Cuboid::new(
                                    style.surface_size.x,
                                    0.10,
                                    style.surface_size.y,
                                ))
                            })
                            .clone();
                        let road_material =
                            cached_material(materials, &mut material_cache, road_color, false);
                        parent.spawn((
                            Mesh3d(road_mesh),
                            MeshMaterial3d(road_material),
                            Transform::from_xyz(xz.x, 0.16, xz.y),
                            RoadSurfaceVisual,
                            BasePresentationColor(road_color),
                        ));

                        let marking_color = Color::srgb(0.78, 0.76, 0.61);
                        let marking_key = (
                            style.marking_size.x.to_bits(),
                            style.marking_size.y.to_bits(),
                        );
                        let marking_mesh = marking_mesh_cache
                            .entry(marking_key)
                            .or_insert_with(|| {
                                meshes.add(Cuboid::new(
                                    style.marking_size.x,
                                    0.04,
                                    style.marking_size.y,
                                ))
                            })
                            .clone();
                        let marking_material =
                            cached_material(materials, &mut material_cache, marking_color, false);
                        parent.spawn((
                            Mesh3d(marking_mesh),
                            MeshMaterial3d(marking_material),
                            Transform::from_xyz(xz.x, 0.22, xz.y),
                            RoadMarkingVisual,
                            BasePresentationColor(marking_color),
                        ));
                    }
                }
            }
        })
        .id();

    Some(root)
}

fn cached_material(
    materials: &mut Assets<StandardMaterial>,
    cache: &mut HashMap<(u32, u32, u32, u32, bool), Handle<StandardMaterial>>,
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

pub fn calculate_visible_chunks(
    camera: &Camera,
    camera_transform: &GlobalTransform,
    viewport_width: f32,
    viewport_height: f32,
    map: &MapResource,
    padding: i32,
) -> Vec<ChunkCoord> {
    let corners = [
        Vec2::new(0.0, 0.0),
        Vec2::new(viewport_width, 0.0),
        Vec2::new(0.0, viewport_height),
        Vec2::new(viewport_width, viewport_height),
    ];

    let mut min_x = i32::MAX;
    let mut max_x = i32::MIN;
    let mut min_y = i32::MAX;
    let mut max_y = i32::MIN;
    let mut any_hit = false;

    for corner in corners {
        let Ok(ray) = camera.viewport_to_world(camera_transform, corner) else {
            continue;
        };
        let Some(xz) = ray_to_ground_xz(ray) else {
            continue;
        };
        let Some(tile) = map.world_to_tile(Vec2::new(xz.x, -xz.y)) else {
            continue;
        };
        let Some(chunk) = map.chunk_of(tile) else {
            continue;
        };
        min_x = min_x.min(chunk.x);
        max_x = max_x.max(chunk.x);
        min_y = min_y.min(chunk.y);
        max_y = max_y.max(chunk.y);
        any_hit = true;
    }

    if !any_hit {
        return vec![ChunkCoord { x: 0, y: 0 }];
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
    for (base, handle) in visuals {
        if let Some(mut material) = materials.get_mut(&handle.0) {
            material.base_color = if grayscale {
                to_grayscale(base.0)
            } else {
                base.0
            };
        }
    }
}

fn sync_remove_hover_visual(
    mut commands: Commands,
    presentation: Res<RemovePresentationState>,
    map: Res<MapResource>,
    buildings: Query<&BuildingVisual>,
    existing: Query<Entity, With<RemoveHoverVisual>>,
    mut meshes: ResMut<Assets<Mesh>>,
    mut materials: ResMut<Assets<StandardMaterial>>,
) {
    if !presentation.is_changed() {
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

fn road_visual_style(
    roads: &RoadGraph,
    position: TileCoord,
    tile_size: f32,
) -> Option<RoadVisualStyle> {
    let node = roads.node(RoadNodeId(position))?;
    let mut horizontal = false;
    let mut vertical = false;

    for edge in node.connected_edges() {
        if edge.start.0.y == edge.end.0.y {
            horizontal = true;
        } else if edge.start.0.x == edge.end.0.x {
            vertical = true;
        }
    }

    if !horizontal && !vertical {
        return None;
    }

    let surface_size = match (horizontal, vertical) {
        (true, true) => Vec2::splat(tile_size * 0.92),
        (true, false) => Vec2::new(tile_size + 0.5, tile_size * 0.64),
        (false, true) => Vec2::new(tile_size * 0.64, tile_size + 0.5),
        (false, false) => return None,
    };
    let marking_size = match (horizontal, vertical) {
        (true, true) => Vec2::splat((tile_size * 0.14).max(1.0)),
        (true, false) => Vec2::new(tile_size * 0.52, (tile_size * 0.035).max(1.0)),
        (false, true) => Vec2::new((tile_size * 0.035).max(1.0), tile_size * 0.52),
        (false, false) => return None,
    };

    Some(RoadVisualStyle {
        surface_size,
        marking_size,
    })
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
