use std::collections::HashSet;

use bevy::prelude::*;
use game_shared::{
    ChunkCoord, MapResource, RoadGraph, RoadGraphChanged, RoadNodeId, TileChanged, TileCoord,
    TileData, ZoneKind,
};
use simulation::SimulationStartupSet;

#[derive(Component)]
struct TileVisual {
    position: TileCoord,
    chunk: ChunkCoord,
}

#[derive(Component)]
struct ZoneOverlayVisual {
    position: TileCoord,
}

#[derive(Component)]
struct RoadSurfaceVisual {
    position: TileCoord,
}

#[derive(Component)]
struct RoadMarkingVisual {
    position: TileCoord,
}

#[derive(Clone, Copy)]
struct RoadVisualStyle {
    surface_size: Vec2,
    marking_size: Vec2,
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
            (sync_tile_visuals, sync_road_visuals)
                .after(simulation::SimulationSet::ApplyCommands),
        );
    }
}

fn spawn_map_visuals(mut commands: Commands, map: Res<MapResource>, roads: Res<RoadGraph>) {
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
                        terrain_color(tile),
                        Vec2::splat((map.tile_size_meters - 0.75).max(1.0)),
                    ),
                    Transform::from_xyz(center.x, center.y, 0.0),
                    TileVisual { position, chunk },
                ));

                if tile.zone != ZoneKind::None {
                    spawn_zone_overlay(
                        &mut commands,
                        position,
                        center,
                        map.tile_size_meters,
                        tile.zone,
                    );
                }

                if let Some(style) = road_visual_style(&roads, position, map.tile_size_meters) {
                    spawn_road_visuals(&mut commands, position, center, style);
                }
            }
        }
    }
}

fn sync_tile_visuals(
    mut commands: Commands,
    mut changes: MessageReader<TileChanged>,
    map: Res<MapResource>,
    mut tile_visuals: Query<(&TileVisual, &mut Sprite)>,
    mut zone_visuals: Query<(Entity, &ZoneOverlayVisual, &mut Sprite)>,
) {
    let changed_positions: HashSet<TileCoord> =
        changes.read().map(|change| change.position).collect();
    if changed_positions.is_empty() {
        return;
    }

    let changed_chunks: HashSet<_> = changed_positions
        .iter()
        .filter_map(|position| map.chunk_of(*position))
        .collect();

    for (visual, mut sprite) in &mut tile_visuals {
        if changed_chunks.contains(&visual.chunk)
            && let Some(tile) = map.get(visual.position)
        {
            sprite.color = terrain_color(*tile);
        }
    }

    let mut existing_zones = HashSet::new();
    for (entity, visual, mut sprite) in &mut zone_visuals {
        existing_zones.insert(visual.position);
        if !changed_positions.contains(&visual.position) {
            continue;
        }

        match map.get(visual.position).map(|tile| tile.zone) {
            Some(kind) if kind != ZoneKind::None => {
                sprite.color = zone_overlay_color(kind);
            }
            _ => {
                commands.entity(entity).despawn();
            }
        }
    }

    for position in changed_positions {
        if existing_zones.contains(&position) {
            continue;
        }

        let Some(tile) = map.get(position) else {
            continue;
        };
        if tile.zone == ZoneKind::None {
            continue;
        }
        if let Some(center) = map.tile_center(position) {
            spawn_zone_overlay(
                &mut commands,
                position,
                center,
                map.tile_size_meters,
                tile.zone,
            );
        }
    }
}

fn sync_road_visuals(
    mut commands: Commands,
    mut road_changes: MessageReader<RoadGraphChanged>,
    map: Res<MapResource>,
    roads: Res<RoadGraph>,
    mut road_surfaces: Query<(Entity, &RoadSurfaceVisual, &mut Sprite)>,
    mut road_markings: Query<(Entity, &RoadMarkingVisual, &mut Sprite)>,
) {
    let changed_positions: HashSet<TileCoord> =
        road_changes.read().map(|change| change.position).collect();
    if changed_positions.is_empty() {
        return;
    }

    let mut existing_roads = HashSet::new();
    for (entity, visual, mut sprite) in &mut road_surfaces {
        existing_roads.insert(visual.position);
        if !changed_positions.contains(&visual.position) {
            continue;
        }

        if let Some(style) = road_visual_style(&roads, visual.position, map.tile_size_meters) {
            sprite.custom_size = Some(style.surface_size);
        } else {
            commands.entity(entity).despawn();
        }
    }

    let mut existing_markings = HashSet::new();
    for (entity, visual, mut sprite) in &mut road_markings {
        existing_markings.insert(visual.position);
        if !changed_positions.contains(&visual.position) {
            continue;
        }

        if let Some(style) = road_visual_style(&roads, visual.position, map.tile_size_meters) {
            sprite.custom_size = Some(style.marking_size);
        } else {
            commands.entity(entity).despawn();
        }
    }

    for position in changed_positions {
        let Some(style) = road_visual_style(&roads, position, map.tile_size_meters) else {
            continue;
        };
        let Some(center) = map.tile_center(position) else {
            continue;
        };

        match (
            existing_roads.contains(&position),
            existing_markings.contains(&position),
        ) {
            (false, false) => spawn_road_visuals(&mut commands, position, center, style),
            (true, false) => spawn_road_marking(&mut commands, position, center, style),
            (false, true) => spawn_road_surface(&mut commands, position, center, style),
            (true, true) => {}
        }
    }
}

fn spawn_zone_overlay(
    commands: &mut Commands,
    position: TileCoord,
    center: Vec2,
    tile_size: f32,
    kind: ZoneKind,
) {
    commands.spawn((
        Sprite::from_color(
            zone_overlay_color(kind),
            Vec2::splat((tile_size * 0.76).max(1.0)),
        ),
        Transform::from_xyz(center.x, center.y, 0.35),
        ZoneOverlayVisual { position },
    ));
}

fn spawn_road_visuals(
    commands: &mut Commands,
    position: TileCoord,
    center: Vec2,
    style: RoadVisualStyle,
) {
    spawn_road_surface(commands, position, center, style);
    spawn_road_marking(commands, position, center, style);
}

fn spawn_road_surface(
    commands: &mut Commands,
    position: TileCoord,
    center: Vec2,
    style: RoadVisualStyle,
) {
    commands.spawn((
        Sprite::from_color(Color::srgb(0.13, 0.14, 0.16), style.surface_size),
        Transform::from_xyz(center.x, center.y, 0.55),
        RoadSurfaceVisual { position },
    ));
}

fn spawn_road_marking(
    commands: &mut Commands,
    position: TileCoord,
    center: Vec2,
    style: RoadVisualStyle,
) {
    commands.spawn((
        Sprite::from_color(Color::srgb(0.78, 0.76, 0.61), style.marking_size),
        Transform::from_xyz(center.x, center.y, 0.65),
        RoadMarkingVisual { position },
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

fn zone_overlay_color(kind: ZoneKind) -> Color {
    match kind {
        ZoneKind::Residential => Color::srgba(0.18, 0.78, 0.34, 0.48),
        ZoneKind::Commercial => Color::srgba(0.20, 0.48, 0.94, 0.48),
        ZoneKind::Industrial => Color::srgba(0.94, 0.66, 0.20, 0.48),
        ZoneKind::None => Color::srgba(0.0, 0.0, 0.0, 0.0),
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
