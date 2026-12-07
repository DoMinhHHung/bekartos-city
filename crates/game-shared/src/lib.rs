use bevy_ecs::prelude::{Component, Message, Resource};
use bevy_math::Vec2;
use serde::{Deserialize, Serialize};

pub const DEFAULT_MAP_WIDTH_TILES: usize = 64;
pub const DEFAULT_MAP_HEIGHT_TILES: usize = 64;
pub const DEFAULT_TILE_SIZE_METERS: f32 = 16.0;
pub const DEFAULT_SIMULATION_TICK_HZ: f64 = 10.0;

#[derive(Resource, Clone, Debug)]
pub struct AppConfig {
    pub map_width_tiles: usize,
    pub map_height_tiles: usize,
    pub tile_size_meters: f32,
    pub simulation_tick_hz: f64,
}

impl Default for AppConfig {
    fn default() -> Self {
        Self {
            map_width_tiles: DEFAULT_MAP_WIDTH_TILES,
            map_height_tiles: DEFAULT_MAP_HEIGHT_TILES,
            tile_size_meters: DEFAULT_TILE_SIZE_METERS,
            simulation_tick_hz: DEFAULT_SIMULATION_TICK_HZ,
        }
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub struct TileCoord {
    pub x: i32,
    pub y: i32,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub enum ZoneKind {
    #[default]
    None,
    Residential,
    Commercial,
    Industrial,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub enum BuildingKind {
    #[default]
    Residential,
    Commercial,
    Industrial,
    Civic,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct TileData {
    pub elevation_meters: f32,
    pub zone: ZoneKind,
    pub has_road: bool,
}

#[derive(Resource, Clone, Debug)]
pub struct MapResource {
    pub width_tiles: usize,
    pub height_tiles: usize,
    pub tile_size_meters: f32,
    pub tiles: Vec<TileData>,
}

impl Default for MapResource {
    fn default() -> Self {
        Self {
            width_tiles: 0,
            height_tiles: 0,
            tile_size_meters: DEFAULT_TILE_SIZE_METERS,
            tiles: Vec::new(),
        }
    }
}

impl MapResource {
    pub fn new(width_tiles: usize, height_tiles: usize, tile_size_meters: f32) -> Self {
        let tile_count = width_tiles.saturating_mul(height_tiles);

        Self {
            width_tiles,
            height_tiles,
            tile_size_meters,
            tiles: vec![TileData::default(); tile_count],
        }
    }

    pub fn index_of(&self, position: TileCoord) -> Option<usize> {
        if position.x < 0 || position.y < 0 {
            return None;
        }

        let x = position.x as usize;
        let y = position.y as usize;

        if x >= self.width_tiles || y >= self.height_tiles {
            return None;
        }

        y.checked_mul(self.width_tiles)?.checked_add(x)
    }

    pub fn get(&self, position: TileCoord) -> Option<&TileData> {
        self.tiles.get(self.index_of(position)?)
    }

    pub fn get_mut(&mut self, position: TileCoord) -> Option<&mut TileData> {
        let index = self.index_of(position)?;
        self.tiles.get_mut(index)
    }

    pub fn tile_center(&self, position: TileCoord) -> Option<Vec2> {
        self.index_of(position)?;

        let x = (position.x as f32 + 0.5 - self.width_tiles as f32 * 0.5)
            * self.tile_size_meters;
        let y = (position.y as f32 + 0.5 - self.height_tiles as f32 * 0.5)
            * self.tile_size_meters;

        Some(Vec2::new(x, y))
    }

    pub fn world_to_tile(&self, world_position: Vec2) -> Option<TileCoord> {
        if !world_position.is_finite() || self.tile_size_meters <= 0.0 {
            return None;
        }

        let half_width = self.width_tiles as f32 * self.tile_size_meters * 0.5;
        let half_height = self.height_tiles as f32 * self.tile_size_meters * 0.5;
        let x = ((world_position.x + half_width) / self.tile_size_meters).floor() as i32;
        let y = ((world_position.y + half_height) / self.tile_size_meters).floor() as i32;
        let position = TileCoord { x, y };

        self.index_of(position)?;
        Some(position)
    }
}

#[derive(Resource, Clone, Debug)]
pub struct TimeResource {
    pub tick: u64,
    pub game_seconds: f64,
    pub paused: bool,
    pub speed_multiplier: f32,
}

impl Default for TimeResource {
    fn default() -> Self {
        Self {
            tick: 0,
            game_seconds: 0.0,
            paused: false,
            speed_multiplier: 1.0,
        }
    }
}

#[derive(Component, Clone, Copy, Debug, PartialEq, Eq)]
pub struct TilePosition(pub TileCoord);

#[derive(Component, Clone, Copy, Debug, PartialEq, Eq)]
pub struct Road {
    pub lanes: u8,
}

#[derive(Component, Clone, Copy, Debug, PartialEq, Eq)]
pub struct Zone {
    pub kind: ZoneKind,
}

#[derive(Component, Clone, Copy, Debug, PartialEq, Eq)]
pub struct Building {
    pub kind: BuildingKind,
    pub level: u8,
}

#[derive(Component, Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Population {
    pub residents: u32,
    pub jobs: u32,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub enum BuildKind {
    #[default]
    Road,
    Zone(ZoneKind),
    Clear,
}

#[derive(Message, Clone, Copy, Debug, PartialEq, Eq)]
pub struct BuildRequested {
    pub position: TileCoord,
    pub kind: BuildKind,
}

#[derive(Message, Clone, Copy, Debug, PartialEq)]
pub struct TileChanged {
    pub position: TileCoord,
    pub before: TileData,
    pub after: TileData,
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn tile_coordinate_round_trips_through_world_center() {
        let map = MapResource::new(64, 64, 16.0);
        let position = TileCoord { x: 17, y: 42 };

        let center = map.tile_center(position).expect("tile should be in bounds");

        assert_eq!(map.world_to_tile(center), Some(position));
    }

    #[test]
    fn map_rejects_out_of_bounds_coordinates() {
        let map = MapResource::new(4, 4, 16.0);

        assert!(map.get(TileCoord { x: -1, y: 0 }).is_none());
        assert!(map.get(TileCoord { x: 4, y: 0 }).is_none());
        assert!(map.get(TileCoord { x: 0, y: 4 }).is_none());
    }

    #[test]
    fn world_to_tile_rejects_positions_outside_map() {
        let map = MapResource::new(2, 2, 10.0);

        assert_eq!(map.world_to_tile(Vec2::new(10.0, 0.0)), None);
        assert_eq!(map.world_to_tile(Vec2::new(0.0, 10.0)), None);
    }
}
