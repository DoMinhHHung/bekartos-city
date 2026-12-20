use std::collections::BTreeMap;

use bevy::prelude::*;
use game_shared::{MapResource, RoadPoint};
use simulation::TrafficRuntime;
use simulation::traffic::SignalAspect;

type SignalKey = (i64, i64, u32);

#[derive(Resource, Default)]
struct TrafficSignalAssets {
    pole_mesh: Handle<Mesh>,
    housing_mesh: Handle<Mesh>,
    lens_mesh: Handle<Mesh>,
    pole_material: Handle<StandardMaterial>,
    housing_material: Handle<StandardMaterial>,
    off_material: Handle<StandardMaterial>,
    red_material: Handle<StandardMaterial>,
    amber_material: Handle<StandardMaterial>,
    green_material: Handle<StandardMaterial>,
}

#[derive(Resource, Default)]
struct TrafficSignalRegistry {
    roots: BTreeMap<SignalKey, Entity>,
}

#[derive(Component, Clone, Copy)]
struct TrafficSignalLens {
    key: SignalKey,
    aspect: SignalAspect,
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
    assets.off_material = materials.add(StandardMaterial {
        base_color: Color::srgb(0.035, 0.04, 0.045),
        unlit: true,
        ..default()
    });
    assets.red_material = materials.add(StandardMaterial {
        base_color: Color::srgb(1.0, 0.04, 0.025),
        unlit: true,
        ..default()
    });
    assets.amber_material = materials.add(StandardMaterial {
        base_color: Color::srgb(1.0, 0.52, 0.035),
        unlit: true,
        ..default()
    });
    assets.green_material = materials.add(StandardMaterial {
        base_color: Color::srgb(0.025, 0.9, 0.16),
        unlit: true,
        ..default()
    });
}

fn sync_traffic_signals(
    mut commands: Commands,
    map: Res<MapResource>,
    traffic: Res<TrafficRuntime>,
    assets: Res<TrafficSignalAssets>,
    mut registry: ResMut<TrafficSignalRegistry>,
    mut roots: Query<&mut Transform>,
    mut lenses: Query<(&TrafficSignalLens, &mut MeshMaterial3d<StandardMaterial>)>,
) {
    let mut desired = BTreeMap::new();
    for junction in traffic.signal_snapshots() {
        for arm in &junction.arms {
            let key = (junction.point.x(), junction.point.y(), arm.id.0);
            let (translation, yaw) =
                signal_transform(junction.point, arm.outward, map.tile_size_meters);
            desired.insert(key, (translation, yaw, arm.aspect));
        }
    }

    let stale: Vec<_> = registry
        .roots
        .keys()
        .filter(|key| !desired.contains_key(key))
        .copied()
        .collect();
    for key in stale {
        if let Some(entity) = registry.roots.remove(&key) {
            commands.entity(entity).despawn();
        }
    }

    for (&key, &(translation, yaw, _)) in &desired {
        if let Some(entity) = registry.roots.get(&key).copied() {
            if let Ok(mut transform) = roots.get_mut(entity) {
                transform.translation = translation;
                transform.rotation = Quat::from_rotation_y(yaw);
            }
            continue;
        }

        let root = commands
            .spawn(Transform {
                translation,
                rotation: Quat::from_rotation_y(yaw),
                ..default()
            })
            .id();
        commands.entity(root).with_children(|parent| {
            parent.spawn((
                Mesh3d(assets.pole_mesh.clone()),
                MeshMaterial3d(assets.pole_material.clone()),
                Transform::from_xyz(0.0, 2.3, 0.0),
            ));
            parent.spawn((
                Mesh3d(assets.housing_mesh.clone()),
                MeshMaterial3d(assets.housing_material.clone()),
                Transform::from_xyz(0.0, 4.0, -0.17),
            ));
            for (aspect, y) in [
                (SignalAspect::Red, 4.34),
                (SignalAspect::Amber, 4.0),
                (SignalAspect::Green, 3.66),
            ] {
                parent.spawn((
                    TrafficSignalLens { key, aspect },
                    Mesh3d(assets.lens_mesh.clone()),
                    MeshMaterial3d(assets.off_material.clone()),
                    Transform::from_xyz(0.0, y, -0.37),
                ));
            }
        });
        registry.roots.insert(key, root);
    }

    for (lens, mut material) in &mut lenses {
        let active = desired
            .get(&lens.key)
            .map_or(SignalAspect::Red, |(_, _, aspect)| *aspect);
        let target = if lens.aspect == active {
            match lens.aspect {
                SignalAspect::Red => &assets.red_material,
                SignalAspect::Amber => &assets.amber_material,
                SignalAspect::Green => &assets.green_material,
            }
        } else {
            &assets.off_material
        };
        if material.0 != *target {
            material.0 = target.clone();
        }
    }
}

fn signal_transform(
    point: RoadPoint,
    outward: (i64, i64),
    tile_size_meters: f32,
) -> (Vec3, f32) {
    let junction = road_point_to_world(point, tile_size_meters);
    let length = (outward.0 as f64).hypot(outward.1 as f64).max(1.0);
    let outward_x = outward.0 as f64 / length;
    let outward_z = -(outward.1 as f64) / length;
    let right_x = outward_z;
    let right_z = -outward_x;
    let approach_offset = 5.5_f64;
    let roadside_offset = 2.6_f64;
    let translation = junction
        + Vec3::new(
            (outward_x * approach_offset + right_x * roadside_offset) as f32,
            0.0,
            (outward_z * approach_offset + right_z * roadside_offset) as f32,
        );
    let yaw = (outward_x as f32).atan2(outward_z as f32);
    (translation, yaw)
}

fn road_point_to_world(point: RoadPoint, tile_size_meters: f32) -> Vec3 {
    let quanta = game_shared::ROAD_GEOMETRY_QUANTA_PER_TILE as f64;
    let x = (point.x() as f64 / quanta + 0.5) * f64::from(tile_size_meters);
    let z = -(point.y() as f64 / quanta + 0.5) * f64::from(tile_size_meters);
    Vec3::new(x as f32, 0.0, z as f32)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn signal_head_faces_the_approaching_traffic_lane() {
        let (east, yaw) = signal_transform(
            RoadPoint::new(0, 0).unwrap(),
            (256, 0),
            16.0,
        );
        assert!(east.x > 8.0, "east approach head is placed east of junction");
        let facing = Quat::from_rotation_y(yaw) * Vec3::NEG_Z;
        assert!(facing.x < -0.99, "east approach head faces west toward junction");

        let (_, north_yaw) = signal_transform(
            RoadPoint::new(0, 0).unwrap(),
            (0, 256),
            16.0,
        );
        let north_facing = Quat::from_rotation_y(north_yaw) * Vec3::NEG_Z;
        assert!(north_facing.z > 0.99, "north approach head faces south toward junction");
    }
}
