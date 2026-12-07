use std::collections::HashSet;

use bevy::prelude::*;
use game_shared::{MapResource, TileChanged, TileCoord, TileData, ZoneKind};
use simulation::SimulationStartupSet;

#[derive(Component)]
struct TileVisual {
    position: TileCoord,
}

pub struct MapPlugin;

impl Plugin for MapPlugin {
    fn build(&self, app: &mut App) {
        app.add_systems(
            Startup,
            spawn_map_visuals.after(SimulationStartupSet::InitializeWorld),
        )
        .add_systems(
            Update,
            sync_tile_visuals.after(simulation::SimulationSet::ApplyCommands),
        );
    }
}

fn spawn_map_visuals(mut commands: Commands, map: Res<MapResource>) {
    let map_size = Vec2::new(
        map.width_tiles as f32 * map.tile_size_meters,
        map.height_tiles as f32 * map.tile_size_meters,
    );

    commands.spawn((
        Sprite::from_color(Color::srgb(0.07, 0.08, 0.10), map_size),
        Transform::from_xyz(0.0, 0.0, -1.0),
    ));

    for y in 0..map.height_tiles {
        for x in 0..map.width_tiles {
            let position = TileCoord {
                x: x as i32,
                y: y as i32,
            };
            let Some(center) = map.tile_center(position) else {
                continue;
            };
            let tile = map.get(position).copied().unwrap_or_default();

            commands.spawn((
                Sprite::from_color(
                    tile_color(tile),
                    Vec2::splat((map.tile_size_meters - 0.75).max(1.0)),
                ),
                Transform::from_xyz(center.x, center.y, 0.0),
                TileVisual { position },
            ));
        }
    }
}

fn sync_tile_visuals(
    mut changes: MessageReader<TileChanged>,
    map: Res<MapResource>,
    mut visuals: Query<(&TileVisual, &mut Sprite)>,
) {
    let changed_positions: HashSet<_> =
        changes.read().map(|change| change.position).collect();

    if changed_positions.is_empty() {
        return;
    }

    for (visual, mut sprite) in &mut visuals {
        if changed_positions.contains(&visual.position) {
            if let Some(tile) = map.get(visual.position) {
                sprite.color = tile_color(*tile);
            }
        }
    }
}

fn tile_color(tile: TileData) -> Color {
    if tile.has_road {
        return Color::srgb(0.34, 0.36, 0.39);
    }

    match tile.zone {
        ZoneKind::None => Color::srgb(0.18, 0.25, 0.19),
        ZoneKind::Residential => Color::srgb(0.20, 0.52, 0.30),
        ZoneKind::Commercial => Color::srgb(0.20, 0.40, 0.72),
        ZoneKind::Industrial => Color::srgb(0.72, 0.52, 0.20),
    }
}
