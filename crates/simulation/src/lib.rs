use bevy_app::{App, FixedUpdate, Plugin, Startup, Update};
use bevy_ecs::{
    prelude::{MessageReader, MessageWriter, Res, ResMut, SystemSet},
    schedule::IntoScheduleConfigs,
};
use bevy_time::{Fixed, Time};
use game_shared::{
    AppConfig, BuildKind, BuildRequested, MapResource, TileChanged, TimeResource,
};

#[derive(SystemSet, Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum SimulationSet {
    ApplyCommands,
}

#[derive(SystemSet, Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum SimulationStartupSet {
    InitializeWorld,
}

pub struct SimulationPlugin;

impl Plugin for SimulationPlugin {
    fn build(&self, app: &mut App) {
        app.init_resource::<AppConfig>()
            .init_resource::<MapResource>()
            .init_resource::<TimeResource>()
            .add_message::<BuildRequested>()
            .add_message::<TileChanged>()
            .insert_resource(Time::<Fixed>::from_hz(
                AppConfig::default().simulation_tick_hz,
            ))
            .configure_sets(Startup, SimulationStartupSet::InitializeWorld)
            .configure_sets(Update, SimulationSet::ApplyCommands)
            .add_systems(
                Startup,
                initialize_map.in_set(SimulationStartupSet::InitializeWorld),
            )
            .add_systems(
                Update,
                apply_build_requests.in_set(SimulationSet::ApplyCommands),
            )
            .add_systems(FixedUpdate, advance_simulation_time);
    }
}

fn initialize_map(mut map: ResMut<MapResource>, config: Res<AppConfig>) {
    if map.tiles.is_empty() {
        *map = MapResource::from_config(&config);
    }
}

fn apply_build_requests(
    mut requests: MessageReader<BuildRequested>,
    mut map: ResMut<MapResource>,
    mut changes: MessageWriter<TileChanged>,
) {
    for request in requests.read().copied() {
        if let Some(change) = apply_build_request(&mut map, request) {
            changes.write(change);
        }
    }
}

pub fn apply_build_request(map: &mut MapResource, request: BuildRequested) -> Option<TileChanged> {
    let tile = map.get_mut(request.position)?;
    let before = *tile;
    let mut after = before;

    match request.kind {
        BuildKind::Road => after.has_road = true,
        BuildKind::Zone(kind) => after.zone = kind,
        BuildKind::Clear => {
            after.zone = Default::default();
            after.has_road = false;
        }
    }

    if before == after {
        return None;
    }

    *tile = after;

    Some(TileChanged {
        position: request.position,
        before,
        after,
    })
}

fn advance_simulation_time(mut game_time: ResMut<TimeResource>, config: Res<AppConfig>) {
    if game_time.paused || config.simulation_tick_hz <= 0.0 {
        return;
    }

    game_time.tick = game_time.tick.saturating_add(1);
    game_time.game_seconds +=
        (1.0 / config.simulation_tick_hz) * f64::from(game_time.speed_multiplier);
}

#[cfg(test)]
mod tests {
    use super::*;
    use game_shared::{TileCoord, ZoneKind};

    #[test]
    fn accepted_build_request_changes_tile_and_returns_change_record() {
        let position = TileCoord { x: 3, y: 2 };
        let mut map = MapResource::new(8, 8, 16.0);

        let change = apply_build_request(
            &mut map,
            BuildRequested {
                position,
                kind: BuildKind::Zone(ZoneKind::Residential),
            },
        )
        .expect("valid zone placement should change the tile");

        assert_eq!(change.before.zone, ZoneKind::None);
        assert_eq!(change.after.zone, ZoneKind::Residential);
        assert_eq!(
            map.get(position).map(|tile| tile.zone),
            Some(ZoneKind::Residential)
        );
    }

    #[test]
    fn invalid_build_request_does_not_change_the_map() {
        let mut map = MapResource::new(4, 4, 16.0);
        let before = map.tiles.clone();

        let change = apply_build_request(
            &mut map,
            BuildRequested {
                position: TileCoord { x: 9, y: 0 },
                kind: BuildKind::Road,
            },
        );

        assert!(change.is_none());
        assert_eq!(map.tiles, before);
    }

    #[test]
    fn repeated_identical_request_is_a_no_op() {
        let position = TileCoord { x: 1, y: 1 };
        let mut map = MapResource::new(4, 4, 16.0);
        let request = BuildRequested {
            position,
            kind: BuildKind::Road,
        };

        assert!(apply_build_request(&mut map, request).is_some());
        assert!(apply_build_request(&mut map, request).is_none());
    }

    #[test]
    fn clearing_a_tile_preserves_generated_elevation() {
        let config = AppConfig {
            map_width_tiles: 8,
            map_height_tiles: 8,
            ..AppConfig::default()
        };
        let mut map = MapResource::from_config(&config);
        let position = TileCoord { x: 3, y: 4 };
        let elevation = map.get(position).expect("tile exists").elevation_meters;

        assert!(
            apply_build_request(
                &mut map,
                BuildRequested {
                    position,
                    kind: BuildKind::Zone(ZoneKind::Residential),
                }
            )
            .is_some()
        );
        assert!(
            apply_build_request(
                &mut map,
                BuildRequested {
                    position,
                    kind: BuildKind::Clear,
                }
            )
            .is_some()
        );
        assert_eq!(
            map.get(position).map(|tile| tile.elevation_meters),
            Some(elevation)
        );
    }
}
