use std::collections::{BTreeMap, BTreeSet, HashMap};

use bevy::prelude::*;
use game_shared::{
    BuildingChangeKind, BuildingChanged, BuildingId, BuildingKind, BuildingRecord,
    BuildingSnapshot, BuildingState, LotId, MapResource, RemovalPolicy,
};

use super::{
    camera::tile_to_ground_xz,
    map::{ChunkRenderCache, MapUpdateSet},
};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ClientBuildingEntry {
    pub id: BuildingId,
    pub lot: LotId,
    pub state: BuildingState,
    pub removal_policy: RemovalPolicy,
}

#[derive(Resource, Default, Debug)]
pub struct ClientBuildingIndex {
    by_id: BTreeMap<BuildingId, ClientBuildingEntry>,
    by_lot: BTreeMap<LotId, BuildingId>,
    snapshot_generation: Option<u64>,
    applied_residency_generation: Option<u64>,
}

impl ClientBuildingIndex {
    pub fn apply_change(&mut self, change: BuildingChanged) {
        match change.kind {
            BuildingChangeKind::Created | BuildingChangeKind::Updated => {
                if let Some(old_entry) = self.by_id.get(&change.id)
                    && old_entry.lot != change.lot
                {
                    self.by_lot.remove(&old_entry.lot);
                }
                if let Some(displaced_id) = self.by_lot.get(&change.lot).copied()
                    && displaced_id != change.id
                {
                    self.by_id.remove(&displaced_id);
                }
                self.by_id.insert(
                    change.id,
                    ClientBuildingEntry {
                        id: change.id,
                        lot: change.lot,
                        state: change.state,
                        removal_policy: change.removal_policy,
                    },
                );
                self.by_lot.insert(change.lot, change.id);
            }
            BuildingChangeKind::Removed => {
                if let Some(entry) = self.by_id.remove(&change.id)
                    && self.by_lot.get(&entry.lot) == Some(&change.id)
                {
                    self.by_lot.remove(&entry.lot);
                }
            }
        }
    }

    pub fn contains_id(&self, id: BuildingId) -> bool {
        self.by_id.contains_key(&id)
    }

    pub fn get(&self, id: BuildingId) -> Option<&ClientBuildingEntry> {
        self.by_id.get(&id)
    }

    pub fn id_at_lot(&self, lot: LotId) -> Option<BuildingId> {
        self.by_lot.get(&lot).copied()
    }

    #[cfg(test)]
    pub fn removal_policy(&self, id: BuildingId) -> Option<RemovalPolicy> {
        self.by_id.get(&id).map(|e| e.removal_policy)
    }

    pub fn iter(&self) -> impl Iterator<Item = &ClientBuildingEntry> {
        self.by_id.values()
    }

    #[cfg(test)]
    pub fn is_empty(&self) -> bool {
        self.by_id.is_empty()
    }
}

fn building_record_created(record: BuildingRecord) -> BuildingChanged {
    BuildingChanged {
        id: record.id,
        lot: record.lot,
        state: record.state,
        removal_policy: record.removal_policy,
        kind: BuildingChangeKind::Created,
    }
}

#[derive(Component, Clone, Copy, Debug)]
pub struct BuildingVisual {
    pub id: BuildingId,
    pub lot: LotId,
    pub body_height: f32,
    pub roof_height: f32,
}

#[derive(Component, Clone, Copy, Debug)]
pub struct BuildingVisualPart;

#[derive(Component, Clone, Copy, Debug)]
pub struct BasePresentationColor(pub Color);

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
enum BuildingVisualStyleKey {
    ResidentialLow,
    ResidentialHigh,
    CommercialLow,
    CommercialHigh,
    IndustrialLow,
    IndustrialHigh,
    Civic,
}

#[derive(Clone)]
struct CachedBuildingVisualAssets {
    body_mesh: Handle<Mesh>,
    roof_mesh: Handle<Mesh>,
    body_material: Handle<StandardMaterial>,
    roof_material: Handle<StandardMaterial>,
    body_color: Color,
    roof_color: Color,
    height: f32,
    roof_height: f32,
}

#[derive(Resource, Default)]
struct BuildingVisualAssetCache(BTreeMap<BuildingVisualStyleKey, CachedBuildingVisualAssets>);

fn building_visual_style_key(state: &BuildingState) -> BuildingVisualStyleKey {
    let high_density = state.capacity >= 20 || state.level.get() > 1;
    match (state.kind, high_density) {
        (BuildingKind::Residential, false) => BuildingVisualStyleKey::ResidentialLow,
        (BuildingKind::Residential, true) => BuildingVisualStyleKey::ResidentialHigh,
        (BuildingKind::Commercial, false) => BuildingVisualStyleKey::CommercialLow,
        (BuildingKind::Commercial, true) => BuildingVisualStyleKey::CommercialHigh,
        (BuildingKind::Industrial, false) => BuildingVisualStyleKey::IndustrialLow,
        (BuildingKind::Industrial, true) => BuildingVisualStyleKey::IndustrialHigh,
        (BuildingKind::Civic, _) => BuildingVisualStyleKey::Civic,
    }
}

#[derive(SystemSet, Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub(super) struct BuildingsUpdateSet;

pub struct BuildingsPlugin;

impl Plugin for BuildingsPlugin {
    fn build(&self, app: &mut App) {
        app.init_resource::<ClientBuildingIndex>()
            .init_resource::<BuildingVisualAssetCache>()
            .add_systems(
                Update,
                sync_building_visuals
                    .after(MapUpdateSet)
                    .in_set(BuildingsUpdateSet),
            );
    }
}

#[allow(clippy::too_many_arguments)]
fn sync_building_visuals(
    mut commands: Commands,
    mut changes: MessageReader<BuildingChanged>,
    mut index: ResMut<ClientBuildingIndex>,
    map: Res<MapResource>,
    snapshot: Res<BuildingSnapshot>,
    cache: Res<ChunkRenderCache>,
    mut meshes: ResMut<Assets<Mesh>>,
    mut materials: ResMut<Assets<StandardMaterial>>,
    mut asset_cache: ResMut<BuildingVisualAssetCache>,
    existing_roots: Query<(Entity, &BuildingVisual)>,
) {
    let residency_changed = index.applied_residency_generation != Some(cache.residency_generation);
    let mut dirty_ids = BTreeSet::<BuildingId>::new();

    if index.snapshot_generation != Some(snapshot.generation) {
        let previous_ids: BTreeSet<BuildingId> = index.by_id.keys().copied().collect();
        index.by_id.clear();
        index.by_lot.clear();

        for record in snapshot.iter().copied() {
            index.apply_change(building_record_created(record));
        }

        let current_ids: BTreeSet<BuildingId> = index.by_id.keys().copied().collect();
        dirty_ids.extend(previous_ids.union(&current_ids).copied());
        index.snapshot_generation = Some(snapshot.generation);
    }

    for event in changes.read().copied() {
        index.apply_change(event);
        dirty_ids.insert(event.id);
    }

    if dirty_ids.is_empty() && !residency_changed {
        return;
    }

    let mut root_by_id = HashMap::<BuildingId, Entity>::new();
    for (entity, visual) in &existing_roots {
        if !index.contains_id(visual.id) || root_by_id.contains_key(&visual.id) {
            commands.entity(entity).despawn();
        } else {
            root_by_id.insert(visual.id, entity);
        }
    }
    let mut present_ids: std::collections::BTreeSet<BuildingId> =
        root_by_id.keys().copied().collect();

    for id in dirty_ids {
        if let Some(entity) = root_by_id.remove(&id) {
            commands.entity(entity).despawn();
        }
        present_ids.remove(&id);

        let Some(entry) = index.get(id).copied() else {
            continue;
        };
        let Some(chunk) = map.chunk_of(entry.lot.tile()) else {
            continue;
        };
        if !cache.resident.contains_key(&chunk) {
            continue;
        }
        let Some(xz) = tile_to_ground_xz(entry.lot.tile(), &map) else {
            continue;
        };

        spawn_building_visual(
            &mut commands,
            &mut meshes,
            &mut materials,
            &mut asset_cache,
            entry,
            xz,
            map.tile_size_meters,
        );
        present_ids.insert(id);
    }

    if residency_changed {
        let entries: Vec<ClientBuildingEntry> = index.iter().copied().collect();
        for entry in entries {
            let is_resident = map
                .chunk_of(entry.lot.tile())
                .is_some_and(|chunk| cache.resident.contains_key(&chunk));
            let already_present = present_ids.contains(&entry.id);

            if !is_resident {
                if let Some(entity) = root_by_id.remove(&entry.id) {
                    commands.entity(entity).despawn();
                }
                present_ids.remove(&entry.id);
                continue;
            }
            if already_present {
                continue;
            }

            let Some(xz) = tile_to_ground_xz(entry.lot.tile(), &map) else {
                continue;
            };
            spawn_building_visual(
                &mut commands,
                &mut meshes,
                &mut materials,
                &mut asset_cache,
                entry,
                xz,
                map.tile_size_meters,
            );
            present_ids.insert(entry.id);
        }
        index.applied_residency_generation = Some(cache.residency_generation);
    }
}

fn spawn_building_visual(
    commands: &mut Commands,
    meshes: &mut Assets<Mesh>,
    materials: &mut Assets<StandardMaterial>,
    asset_cache: &mut BuildingVisualAssetCache,
    entry: ClientBuildingEntry,
    xz: Vec2,
    tile_size: f32,
) {
    let key = building_visual_style_key(&entry.state);
    let assets = asset_cache
        .0
        .entry(key)
        .or_insert_with(|| {
            let (body_color, roof_color, height) = building_style(&entry.state, tile_size);
            let footprint = (tile_size * 0.66).max(2.0);
            let roof_footprint = (footprint * 0.82).max(1.5);
            let roof_height = (height * 0.18).max(0.8);
            CachedBuildingVisualAssets {
                body_mesh: meshes.add(Cuboid::new(footprint, height, footprint)),
                roof_mesh: meshes.add(Cuboid::new(roof_footprint, roof_height, roof_footprint)),
                body_material: materials.add(StandardMaterial {
                    base_color: body_color,
                    unlit: true,
                    ..default()
                }),
                roof_material: materials.add(StandardMaterial {
                    base_color: roof_color,
                    unlit: true,
                    ..default()
                }),
                body_color,
                roof_color,
                height,
                roof_height,
            }
        })
        .clone();
    let height = assets.height;
    let roof_height = assets.roof_height;

    commands
        .spawn((
            BuildingVisual {
                id: entry.id,
                lot: entry.lot,
                body_height: height,
                roof_height,
            },
            Transform::from_xyz(xz.x, 0.0, xz.y),
            Visibility::Visible,
        ))
        .with_children(|parent| {
            parent.spawn((
                Mesh3d(assets.body_mesh.clone()),
                MeshMaterial3d(assets.body_material.clone()),
                Transform::from_xyz(0.0, height * 0.5 + 0.15, 0.0),
                BuildingVisualPart,
                BasePresentationColor(assets.body_color),
            ));
            parent.spawn((
                Mesh3d(assets.roof_mesh.clone()),
                MeshMaterial3d(assets.roof_material.clone()),
                Transform::from_xyz(0.0, height + roof_height * 0.5 + 0.15, 0.0),
                BuildingVisualPart,
                BasePresentationColor(assets.roof_color),
            ));
        });
}

fn building_style(state: &BuildingState, tile_size: f32) -> (Color, Color, f32) {
    let high_density = state.capacity >= 20 || state.level.get() > 1;
    let height = if high_density {
        tile_size * 1.45
    } else {
        tile_size * 0.62
    };
    match (state.kind, high_density) {
        (BuildingKind::Residential, false) => (
            Color::srgb(0.42, 0.78, 0.52),
            Color::srgb(0.76, 0.34, 0.28),
            height,
        ),
        (BuildingKind::Residential, true) => (
            Color::srgb(0.24, 0.64, 0.38),
            Color::srgb(0.84, 0.88, 0.86),
            height,
        ),
        (BuildingKind::Commercial, false) => (
            Color::srgb(0.32, 0.58, 0.90),
            Color::srgb(0.75, 0.85, 0.96),
            height,
        ),
        (BuildingKind::Commercial, true) => (
            Color::srgb(0.20, 0.42, 0.82),
            Color::srgb(0.86, 0.92, 1.0),
            height,
        ),
        (BuildingKind::Industrial, false) => (
            Color::srgb(0.84, 0.62, 0.26),
            Color::srgb(0.45, 0.43, 0.40),
            height,
        ),
        (BuildingKind::Industrial, true) => (
            Color::srgb(0.70, 0.46, 0.18),
            Color::srgb(0.32, 0.32, 0.34),
            height,
        ),
        (BuildingKind::Civic, _) => (
            Color::srgb(0.76, 0.76, 0.84),
            Color::srgb(0.92, 0.92, 0.96),
            height,
        ),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use game_shared::{BuildingLevel, ConstructionState, TileCoord, ZoneDensity, ZoneKind};

    #[test]
    fn client_index_syncs_and_rejects_stale_targets_by_building_id() {
        let mut index = ClientBuildingIndex::default();
        let lot = LotId::from_tile(TileCoord { x: 2, y: 3 });
        let id = BuildingId::new(7).expect("non-zero building ID");
        let state = BuildingState::for_zone(ZoneKind::Residential, ZoneDensity::High).unwrap();

        index.apply_change(BuildingChanged {
            id,
            lot,
            state,
            removal_policy: RemovalPolicy::RequireConfirmation,
            kind: BuildingChangeKind::Created,
        });
        assert!(index.contains_id(id));
        assert_eq!(index.id_at_lot(lot), Some(id));
        assert_eq!(
            index.removal_policy(id),
            Some(RemovalPolicy::RequireConfirmation)
        );

        let updated = BuildingState {
            level: BuildingLevel::new(2).unwrap(),
            construction: ConstructionState::Complete,
            ..state
        };
        index.apply_change(BuildingChanged {
            id,
            lot,
            state: updated,
            removal_policy: RemovalPolicy::RequireConfirmation,
            kind: BuildingChangeKind::Updated,
        });
        assert_eq!(index.get(id).map(|e| e.state.level.get()), Some(2));

        let replacement_id = BuildingId::new(8).expect("non-zero building ID");
        index.apply_change(BuildingChanged {
            id: replacement_id,
            lot,
            state,
            removal_policy: RemovalPolicy::Immediate,
            kind: BuildingChangeKind::Created,
        });
        assert!(!index.contains_id(id));
        assert_eq!(index.id_at_lot(lot), Some(replacement_id));
        assert_eq!(
            index.removal_policy(replacement_id),
            Some(RemovalPolicy::Immediate)
        );

        index.apply_change(BuildingChanged {
            id: replacement_id,
            lot,
            state,
            removal_policy: RemovalPolicy::Immediate,
            kind: BuildingChangeKind::Removed,
        });
        assert!(!index.contains_id(replacement_id));
        assert_eq!(index.id_at_lot(lot), None);
        assert!(index.is_empty());
    }
}
