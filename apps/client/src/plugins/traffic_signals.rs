use std::collections::{BTreeMap, BTreeSet};

use bevy::prelude::*;
use game_shared::{
    MapResource, RoadClass, RoadGeometryNetwork, RoadGraph, RoadPoint, RoadProfileCatalog,
    RoadProfileId, TileCoord,
};

#[derive(Resource, Default)]
struct TrafficSignalAssets {
    pole_mesh: Handle<Mesh>,
    housing_mesh: Handle<Mesh>,
    lens_mesh: Handle<Mesh>,
    pole_material: Handle<StandardMaterial>,
    housing_material: Handle<StandardMaterial>,
    red_material: Handle<StandardMaterial>,
    amber_material: Handle<StandardMaterial>,
    green_material: Handle<StandardMaterial>,
}

#[derive(Resource, Default)]
struct TrafficSignalRegistry {
    roots: BTreeMap<(i64, i64), Entity>,
}

pub struct TrafficSignalsPlugin;

impl Plugin for TrafficSignalsPlugin {
    fn build(&self, app: &mut App) {
        app.init_resource::<TrafficSignalAssets>()
            .init_resource::<TrafficSignalRegistry>()
            .add_systems(Startup, setup_traffic_signal_assets)
            .add_systems(Update, sync_traffic_signals);
    }
}

fn setup_traffic_signal_assets(
    mut meshes: ResMut<Assets<Mesh>>,
    mut materials: ResMut<Assets<StandardMaterial>>,
    mut assets: ResMut<TrafficSignalAssets>,
) {
    assets.pole_mesh = meshes.add(Cuboid::new(0.16, 4.6, 0.16));
    assets.housing_mesh = meshes.add(Cuboid::new(0.48, 1.18, 0.34));
    assets.lens_mesh = meshes.add(Cuboid::new(0.22, 0.22, 0.06));
    assets.pole_material = materials.add(StandardMaterial {
        base_color: Color::srgb(0.20, 0.22, 0.24),
        unlit: true,
        ..default()
    });
    assets.housing_material = materials.add(StandardMaterial {
        base_color: Color::srgb(0.055, 0.065, 0.075),
        unlit: true,
        ..default()
    });
    assets.red_material = materials.add(StandardMaterial {
        base_color: Color::srgb(1.0, 0.04, 0.025),
        unlit: true,
        ..default()
    });
    assets.amber_material = materials.add(StandardMaterial {
        base_color: Color::srgb(0.32, 0.16, 0.025),
        unlit: true,
        ..default()
    });
    assets.green_material = materials.add(StandardMaterial {
        base_color: Color::srgb(0.025, 0.22, 0.065),
        unlit: true,
        ..default()
    });
}

fn sync_traffic_signals(
    mut commands: Commands,
    map: Res<MapResource>,
    roads: Res<RoadGraph>,
    geometry: Res<RoadGeometryNetwork>,
    assets: Res<TrafficSignalAssets>,
    mut registry: ResMut<TrafficSignalRegistry>,
) {
    let desired = signalized_junction_points(&roads, &geometry);
    let stale: Vec<_> = registry
        .roots
        .keys()
        .filter(|key| !desired.contains(key))
        .copied()
        .collect();

    for key in stale {
        if let Some(entity) = registry.roots.remove(&key) {
            commands.entity(entity).despawn();
        }
    }

    for key in desired {
        if registry.roots.contains_key(&key) {
            continue;
        }
        let origin = road_point_to_world(key, map.tile_size_meters);
        let root = commands.spawn(Transform::from_translation(origin)).id();
        commands.entity(root).with_children(|parent| {
            let fixtures = [
                (-5.5_f32, -5.5_f32, 0.0_f32),
                (5.5_f32, -5.5_f32, std::f32::consts::FRAC_PI_2),
                (5.5_f32, 5.5_f32, std::f32::consts::PI),
                (-5.5_f32, 5.5_f32, -std::f32::consts::FRAC_PI_2),
            ];
            for (x, z, yaw) in fixtures {
                parent
                    .spawn(Transform::from_xyz(x, 0.0, z).with_rotation(Quat::from_rotation_y(yaw)))
                    .with_children(|fixture| {
                        fixture.spawn((
                            Mesh3d(assets.pole_mesh.clone()),
                            MeshMaterial3d(assets.pole_material.clone()),
                            Transform::from_xyz(0.0, 2.3, 0.0),
                        ));
                        fixture.spawn((
                            Mesh3d(assets.housing_mesh.clone()),
                            MeshMaterial3d(assets.housing_material.clone()),
                            Transform::from_xyz(0.0, 4.0, -0.17),
                        ));
                        fixture.spawn((
                            Mesh3d(assets.lens_mesh.clone()),
                            MeshMaterial3d(assets.red_material.clone()),
                            Transform::from_xyz(0.0, 4.34, -0.37),
                        ));
                        fixture.spawn((
                            Mesh3d(assets.lens_mesh.clone()),
                            MeshMaterial3d(assets.amber_material.clone()),
                            Transform::from_xyz(0.0, 4.0, -0.37),
                        ));
                        fixture.spawn((
                            Mesh3d(assets.lens_mesh.clone()),
                            MeshMaterial3d(assets.green_material.clone()),
                            Transform::from_xyz(0.0, 3.66, -0.37),
                        ));
                    });
            }
        });
        registry.roots.insert(key, root);
    }
}

fn road_point_to_world(point: (i64, i64), tile_size_meters: f32) -> Vec3 {
    let quanta = game_shared::ROAD_GEOMETRY_QUANTA_PER_TILE as f64;
    let x = (point.0 as f64 / quanta + 0.5) * f64::from(tile_size_meters);
    let z = -(point.1 as f64 / quanta + 0.5) * f64::from(tile_size_meters);
    Vec3::new(x as f32, 0.0, z as f32)
}

fn signalized_junction_points(
    roads: &RoadGraph,
    geometry: &RoadGeometryNetwork,
) -> BTreeSet<(i64, i64)> {
    let mut points = BTreeSet::new();

    if let Some(topology) = geometry.topology() {
        for junction in topology.junctions() {
            let profiles: Vec<_> = junction
                .incidents()
                .iter()
                .map(|incident| incident.profile_id())
                .collect();
            if is_signalized_intersection(&profiles) {
                let point = junction.point();
                points.insert((point.x(), point.y()));
            }
        }
        return points;
    }

    let mut incidents: BTreeMap<(i32, i32), Vec<RoadProfileId>> = BTreeMap::new();
    for edge in roads.edges() {
        incidents
            .entry((edge.id.start.0.x, edge.id.start.0.y))
            .or_default()
            .push(edge.profile_id);
        incidents
            .entry((edge.id.end.0.x, edge.id.end.0.y))
            .or_default()
            .push(edge.profile_id);
    }
    for ((x, y), profiles) in incidents {
        if is_signalized_intersection(&profiles) {
            let point = RoadPoint::from_tile(TileCoord { x, y });
            points.insert((point.x(), point.y()));
        }
    }
    points
}

fn is_signalized_intersection(profiles: &[RoadProfileId]) -> bool {
    profiles.len() >= 3
        && profiles.iter().any(|profile_id| {
            RoadProfileCatalog::builtin()
                .get(*profile_id)
                .is_some_and(|profile| {
                    matches!(
                        profile.class,
                        RoadClass::Small | RoadClass::Medium | RoadClass::Large
                    )
                })
        })
}

#[cfg(test)]
mod tests {
    use super::*;
    use game_shared::profile_ids;

    #[test]
    fn three_way_urban_junction_requires_traffic_signals() {
        assert!(is_signalized_intersection(&[
            profile_ids::SMALL_TWO_LANE_TWO_WAY,
            profile_ids::SMALL_TWO_LANE_TWO_WAY,
            profile_ids::MEDIUM_FOUR_LANE_TWO_WAY,
        ]));
    }

    #[test]
    fn free_flow_highway_merges_do_not_get_traffic_signals() {
        assert!(!is_signalized_intersection(&[
            profile_ids::HIGHWAY_ONE_WAY_CARRIAGEWAY,
            profile_ids::HIGHWAY_ONE_WAY_CARRIAGEWAY,
            profile_ids::HIGHWAY_ONE_WAY_RAMP,
        ]));
    }

    #[test]
    fn two_incident_road_continuations_do_not_get_traffic_signals() {
        assert!(!is_signalized_intersection(&[
            profile_ids::SMALL_TWO_LANE_TWO_WAY,
            profile_ids::SMALL_TWO_LANE_TWO_WAY,
        ]));
    }
}
