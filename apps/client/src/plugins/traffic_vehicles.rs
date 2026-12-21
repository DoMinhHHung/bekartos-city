use std::collections::{BTreeMap, BTreeSet};

use bevy::prelude::*;
use game_shared::{MapResource, RoadPoint};
use simulation::traffic::VehicleClass;
use simulation::{TrafficRuntime, TrafficVehicleRenderSnapshot};

#[derive(Resource, Default)]
struct TrafficVehicleAssets {
    body_mesh: Handle<Mesh>,
    cabin_mesh: Handle<Mesh>,
    wheel_mesh: Handle<Mesh>,
    car_material: Handle<StandardMaterial>,
    service_material: Handle<StandardMaterial>,
    bus_material: Handle<StandardMaterial>,
    delivery_material: Handle<StandardMaterial>,
    cabin_material: Handle<StandardMaterial>,
    wheel_material: Handle<StandardMaterial>,
}

#[derive(Resource, Default)]
struct TrafficVehicleRegistry {
    entities: BTreeMap<simulation::traffic::VehicleId, Entity>,
}

pub struct TrafficVehiclesPlugin;

impl Plugin for TrafficVehiclesPlugin {
    fn build(&self, app: &mut App) {
        app.init_resource::<TrafficVehicleAssets>()
            .init_resource::<TrafficVehicleRegistry>()
            .add_systems(Startup, setup_traffic_vehicle_assets)
            .add_systems(Update, sync_traffic_vehicles);
    }
}

fn setup_traffic_vehicle_assets(
    mut meshes: ResMut<Assets<Mesh>>,
    mut materials: ResMut<Assets<StandardMaterial>>,
    mut assets: ResMut<TrafficVehicleAssets>,
) {
    assets.body_mesh = meshes.add(Cuboid::new(2.0, 0.85, 4.2));
    assets.cabin_mesh = meshes.add(Cuboid::new(1.55, 0.68, 2.25));
    assets.wheel_mesh = meshes.add(Cylinder::new(0.38, 0.22));
    assets.car_material = materials.add(StandardMaterial {
        base_color: Color::srgb(0.12, 0.34, 0.68),
        metallic: 0.25,
        perceptual_roughness: 0.48,
        ..default()
    });
    assets.service_material = materials.add(StandardMaterial {
        base_color: Color::srgb(0.92, 0.68, 0.12),
        metallic: 0.08,
        perceptual_roughness: 0.62,
        ..default()
    });
    assets.bus_material = materials.add(StandardMaterial {
        base_color: Color::srgb(0.12, 0.58, 0.62),
        metallic: 0.08,
        perceptual_roughness: 0.58,
        ..default()
    });
    assets.delivery_material = materials.add(StandardMaterial {
        base_color: Color::srgb(0.78, 0.30, 0.12),
        metallic: 0.08,
        perceptual_roughness: 0.62,
        ..default()
    });
    assets.cabin_material = materials.add(StandardMaterial {
        base_color: Color::srgb(0.09, 0.13, 0.17),
        metallic: 0.12,
        perceptual_roughness: 0.3,
        ..default()
    });
    assets.wheel_material = materials.add(StandardMaterial {
        base_color: Color::srgb(0.025, 0.03, 0.035),
        perceptual_roughness: 0.95,
        ..default()
    });
}

fn vehicle_material(
    class: VehicleClass,
    assets: &TrafficVehicleAssets,
) -> Handle<StandardMaterial> {
    match class {
        VehicleClass::PrivateCar => assets.car_material.clone(),
        VehicleClass::Service => assets.service_material.clone(),
        VehicleClass::Bus => assets.bus_material.clone(),
        VehicleClass::Delivery => assets.delivery_material.clone(),
    }
}

fn vehicle_scale(class: VehicleClass) -> Vec3 {
    match class {
        VehicleClass::PrivateCar => Vec3::ONE,
        VehicleClass::Service => Vec3::new(1.08, 1.0, 1.12),
        VehicleClass::Bus => Vec3::new(1.18, 1.08, 2.2),
        VehicleClass::Delivery => Vec3::new(1.1, 1.15, 1.48),
    }
}

fn vehicle_transform(snapshot: &TrafficVehicleRenderSnapshot, map: &MapResource) -> Transform {
    let position = road_point_to_world(snapshot.position, map.tile_size_meters);
    let direction = Vec3::new(
        snapshot.direction.0 as f32,
        0.0,
        -(snapshot.direction.1 as f32),
    )
    .normalize_or_zero();
    let rotation = if direction.length_squared() > 0.0 {
        Quat::from_rotation_arc(Vec3::NEG_Z, direction)
    } else {
        Quat::IDENTITY
    };

    Transform {
        translation: position + Vec3::Y * 0.58,
        rotation,
        scale: vehicle_scale(snapshot.class),
    }
}

fn interpolated_vehicle_transform(
    current: &TrafficVehicleRenderSnapshot,
    previous: Option<&TrafficVehicleRenderSnapshot>,
    map: &MapResource,
    alpha: f32,
) -> Transform {
    let current_transform = vehicle_transform(current, map);
    let Some(previous) = previous.filter(|previous| previous.class == current.class) else {
        return current_transform;
    };
    let previous_transform = vehicle_transform(previous, map);
    Transform {
        translation: previous_transform
            .translation
            .lerp(current_transform.translation, alpha),
        rotation: previous_transform
            .rotation
            .slerp(current_transform.rotation, alpha),
        scale: current_transform.scale,
    }
}

fn road_point_to_world(point: RoadPoint, tile_size_meters: f32) -> Vec3 {
    let quanta = game_shared::ROAD_GEOMETRY_QUANTA_PER_TILE as f64;
    let x = (point.x() as f64 / quanta + 0.5) * f64::from(tile_size_meters);
    let z = -(point.y() as f64 / quanta + 0.5) * f64::from(tile_size_meters);
    Vec3::new(x as f32, 0.0, z as f32)
}

fn sync_traffic_vehicles(
    mut commands: Commands,
    map: Res<MapResource>,
    traffic: Res<TrafficRuntime>,
    assets: Res<TrafficVehicleAssets>,
    fixed_time: Res<Time<Fixed>>,
    mut registry: ResMut<TrafficVehicleRegistry>,
    mut transforms: Query<&mut Transform>,
) {
    let alpha = fixed_time.overstep_fraction().clamp(0.0, 1.0);
    let previous_by_id: BTreeMap<_, _> = traffic
        .previous_vehicle_snapshots()
        .iter()
        .map(|snapshot| (snapshot.id, snapshot))
        .collect();
    let desired_ids: BTreeSet<_> = traffic
        .vehicle_snapshots()
        .iter()
        .map(|snapshot| snapshot.id)
        .collect();

    let stale: Vec<_> = registry
        .entities
        .keys()
        .filter(|id| !desired_ids.contains(id))
        .copied()
        .collect();
    for id in stale {
        if let Some(entity) = registry.entities.remove(&id) {
            commands.entity(entity).despawn();
        }
    }

    for snapshot in traffic.vehicle_snapshots() {
        let transform = interpolated_vehicle_transform(
            snapshot,
            previous_by_id.get(&snapshot.id).copied(),
            &map,
            alpha,
        );
        if let Some(entity) = registry.entities.get(&snapshot.id).copied() {
            if let Ok(mut current) = transforms.get_mut(entity) {
                *current = transform;
                continue;
            }
            registry.entities.remove(&snapshot.id);
        }

        let root = commands.spawn(transform).id();
        let body_material = vehicle_material(snapshot.class, &assets);
        commands.entity(root).with_children(|parent| {
            parent.spawn((
                Mesh3d(assets.body_mesh.clone()),
                MeshMaterial3d(body_material),
                Transform::IDENTITY,
            ));
            parent.spawn((
                Mesh3d(assets.cabin_mesh.clone()),
                MeshMaterial3d(assets.cabin_material.clone()),
                Transform::from_xyz(0.0, 0.68, -0.18),
            ));
            for (x, z) in [(-0.78, -1.25), (0.78, -1.25), (-0.78, 1.25), (0.78, 1.25)] {
                parent.spawn((
                    Mesh3d(assets.wheel_mesh.clone()),
                    MeshMaterial3d(assets.wheel_material.clone()),
                    Transform::from_xyz(x, -0.18, z)
                        .with_rotation(Quat::from_rotation_z(std::f32::consts::FRAC_PI_2)),
                ));
            }
        });
        registry.entities.insert(snapshot.id, root);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn snapshot(direction: (i64, i64)) -> TrafficVehicleRenderSnapshot {
        TrafficVehicleRenderSnapshot {
            id: simulation::traffic::VehicleId(std::num::NonZeroU64::new(1).unwrap()),
            class: VehicleClass::PrivateCar,
            position: RoadPoint::new(0, 0).unwrap(),
            direction,
            lane_index: 0,
            speed_mmps: 5_000,
        }
    }

    #[test]
    fn vehicle_heading_follows_the_directed_road_tangent() {
        let map = MapResource::default();
        let east = vehicle_transform(&snapshot((256, 0)), &map);
        let east_forward = east.rotation * Vec3::NEG_Z;
        assert!(east_forward.x > 0.99);

        let north = vehicle_transform(&snapshot((0, 256)), &map);
        let north_forward = north.rotation * Vec3::NEG_Z;
        assert!(north_forward.z < -0.99);
    }

    #[test]
    fn render_interpolation_blends_pose_without_mutating_simulation_snapshots() {
        let map = MapResource::default();
        let previous = snapshot((256, 0));
        let mut current = snapshot((0, 256));
        current.position = RoadPoint::new(256, 256).unwrap();

        let previous_transform = vehicle_transform(&previous, &map);
        let current_transform = vehicle_transform(&current, &map);
        let at_previous = interpolated_vehicle_transform(&current, Some(&previous), &map, 0.0);
        let at_current = interpolated_vehicle_transform(&current, Some(&previous), &map, 1.0);
        let halfway = interpolated_vehicle_transform(&current, Some(&previous), &map, 0.5);

        assert_eq!(at_previous.translation, previous_transform.translation);
        assert_eq!(at_current.translation, current_transform.translation);
        assert_eq!(
            halfway.translation,
            previous_transform
                .translation
                .lerp(current_transform.translation, 0.5)
        );
        assert_eq!(previous.position, RoadPoint::new(0, 0).unwrap());
    }

    #[test]
    fn vehicle_classes_have_distinct_world_dimensions() {
        assert!(vehicle_scale(VehicleClass::Bus).z > vehicle_scale(VehicleClass::PrivateCar).z);
        assert!(
            vehicle_scale(VehicleClass::Delivery).z > vehicle_scale(VehicleClass::PrivateCar).z
        );
    }
}
