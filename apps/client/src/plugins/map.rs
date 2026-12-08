use std::collections::HashSet;

use bevy::prelude::*;
use game_shared::{ChunkCoord, MapResource, TileChanged, TileCoord, TileData, ZoneKind};
use simulation::SimulationStartupSet;

#[derive(Component)]
struct TileVisual {
    position: TileCoord,
    chunk: ChunkCoord,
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

    for chunk in map.chunk_coords() {
        let Some((minimum, maximum)) = map.chunk_bounds(chunk) else {
            continue;
        };

        for y in minimum.y..maximum.y {
            for x in minimum.x..maximum.x {
                let position = TileCoord { x, y };
                let Some(center) = map.tile_center(position) else {
                    continue;
                };
                let Some(tile) = map.get(position).copied() else {
                    continue;
                };

                commands.spawn((
                    Sprite::from_color(
                        tile_color(tile),
                        Vec2::splat((map.tile_size_meters - 0.75).max(1.0)),
                    ),
                    Transform::from_xyz(center.x, center.y, 0.0),
                    TileVisual { position, chunk },
                ));
            }
        }
    }
}

fn sync_tile_visuals(
    mut changes: MessageReader<TileChanged>,
    map: Res<MapResource>,
    mut visuals: Query<(&TileVisual, &mut Sprite)>,
) {
    let changed_chunks: HashSet<_> = changes
        .read()
        .filter_map(|change| map.chunk_of(change.position))
        .collect();

    if changed_chunks.is_empty() {
        return;
    }

    for (visual, mut sprite) in &mut visuals {
        if changed_chunks.contains(&visual.chunk)
            && let Some(tile) = map.get(visual.position)
        {
            sprite.color = tile_color(*tile);
        }
    }
}

fn tile_color(tile: TileData) -> Color {
    if tile.has_road {
        return Color::srgb(0.34, 0.36, 0.39);
    }

    match tile.zone {
        ZoneKind::Residential => Color::srgb(0.20, 0.52, 0.30),
        ZoneKind::Commercial => Color::srgb(0.20, 0.40, 0.72),
        ZoneKind::Industrial => Color::srgb(0.72, 0.52, 0.20),
        ZoneKind::None if tile.elevation_meters < -2.0 => Color::srgb(0.12, 0.27, 0.39),
        ZoneKind::None if tile.elevation_meters > 4.0 => Color::srgb(0.43, 0.45, 0.39),
        ZoneKind::None if tile.elevation_meters > 1.5 => Color::srgb(0.30, 0.40, 0.25),
        ZoneKind::None => Color::srgb(0.18, 0.25, 0.19),
    }
}
