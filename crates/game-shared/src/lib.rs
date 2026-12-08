use bevy_ecs::prelude::{Component, Message, Resource};
use bevy_math::Vec2;
use serde::{Deserialize, Serialize};

pub mod roads;
pub use roads::*;

pub const DEFAULT_MAP_WIDTH_TILES: usize = 64;
pub const DEFAULT_MAP_HEIGHT_TILES: usize = 64;
pub const DEFAULT_TILE_SIZE_METERS: f32 = 16.0;
pub const DEFAULT_CHUNK_SIZE_TILES: u32 = 16;
pub const DEFAULT_WORLD_SEED: u64 = 0xBEC_BA705;
pub const DEFAULT_TERRAIN_AMPLITUDE_METERS: f32 = 8.0;
pub const DEFAULT_SIMULATION_TICK_HZ: f64 = 10.0;
/// Inclusive lower bound for a usable simulation tick rate (Hz).
pub const MIN_SIMULATION_TICK_HZ: f64 = 1.0;
/// Inclusive upper bound for a usable simulation tick rate (Hz).
///
/// Caps the fixed clock so Bevy never receives an unrepresentably small duration.
pub const MAX_SIMULATION_TICK_HZ: f64 = 240.0;

#[derive(Resource, Clone, Debug)]
pub struct AppConfig {
    pub map_width_tiles: usize,
    pub map_height_tiles: usize,
    pub tile_size_meters: f32,
    pub chunk_size_tiles: u32,
    pub world_seed: u64,
    pub terrain_amplitude_meters: f32,
    pub simulation_tick_hz: f64,
}

impl Default for AppConfig {
    fn default() -> Self {
        Self {
            map_width_tiles: DEFAULT_MAP_WIDTH_TILES,
            map_height_tiles: DEFAULT_MAP_HEIGHT_TILES,
            tile_size_meters: DEFAULT_TILE_SIZE_METERS,
            chunk_size_tiles: DEFAULT_CHUNK_SIZE_TILES,
            world_seed: DEFAULT_WORLD_SEED,
            terrain_amplitude_meters: DEFAULT_TERRAIN_AMPLITUDE_METERS,
            simulation_tick_hz: DEFAULT_SIMULATION_TICK_HZ,
        }
    }
}

impl AppConfig {
    /// Whether `simulation_tick_hz` is finite and within [`MIN_SIMULATION_TICK_HZ`]..=[`MAX_SIMULATION_TICK_HZ`].
    pub fn has_valid_simulation_tick_hz(&self) -> bool {
        let hz = self.simulation_tick_hz;
        hz.is_finite() && (MIN_SIMULATION_TICK_HZ..=MAX_SIMULATION_TICK_HZ).contains(&hz)
    }

    /// Tick rate applied to Bevy's fixed clock.
    ///
    /// Invalid values (NaN, infinite, zero, negative, below 1 Hz, above 240 Hz) are
    /// replaced with [`DEFAULT_SIMULATION_TICK_HZ`] so the scheduler always receives a
    /// representable duration. Game-time advancement is gated separately and does not
    /// run for invalid configurations.
    pub fn effective_simulation_tick_hz(&self) -> f64 {
        if self.has_valid_simulation_tick_hz() {
            self.simulation_tick_hz
        } else {
            DEFAULT_SIMULATION_TICK_HZ
        }
    }
}

#[derive(
    Clone, Copy, Debug, Default, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize,
)]
pub struct TileCoord {
    pub x: i32,
    pub y: i32,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub struct ChunkCoord {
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
    pub chunk_size_tiles: u32,
    pub world_seed: u64,
    pub tiles: Vec<TileData>,
}

impl Default for MapResource {
    fn default() -> Self {
        Self {
            width_tiles: 0,
            height_tiles: 0,
            tile_size_meters: DEFAULT_TILE_SIZE_METERS,
            chunk_size_tiles: DEFAULT_CHUNK_SIZE_TILES,
            world_seed: DEFAULT_WORLD_SEED,
            tiles: Vec::new(),
        }
    }
}

impl MapResource {
    pub fn new(width_tiles: usize, height_tiles: usize, tile_size_meters: f32) -> Self {
        Self::with_world_settings(
            width_tiles,
            height_tiles,
            tile_size_meters,
            DEFAULT_CHUNK_SIZE_TILES,
            DEFAULT_WORLD_SEED,
        )
    }

    pub fn with_world_settings(
        width_tiles: usize,
        height_tiles: usize,
        tile_size_meters: f32,
        chunk_size_tiles: u32,
        world_seed: u64,
    ) -> Self {
        let tile_count = width_tiles.saturating_mul(height_tiles);

        Self {
            width_tiles,
            height_tiles,
            tile_size_meters,
            chunk_size_tiles: chunk_size_tiles.max(1),
            world_seed,
            tiles: vec![TileData::default(); tile_count],
        }
    }

    pub fn from_config(config: &AppConfig) -> Self {
        let mut map = Self::with_world_settings(
            config.map_width_tiles,
            config.map_height_tiles,
            config.tile_size_meters,
            config.chunk_size_tiles,
            config.world_seed,
        );
        map.generate_terrain(config.terrain_amplitude_meters);
        map
    }

    pub fn generate_terrain(&mut self, amplitude_meters: f32) {
        let amplitude = if amplitude_meters.is_finite() {
            amplitude_meters.max(0.0)
        } else {
            0.0
        };

        for y in 0..self.height_tiles {
            for x in 0..self.width_tiles {
                let broad = sample_value_noise(x as f32 * 0.045, y as f32 * 0.045, self.world_seed);
                let detail = sample_value_noise(
                    x as f32 * 0.12,
                    y as f32 * 0.12,
                    self.world_seed ^ 0x9E37_79B9_7F4A_7C15,
                );
                let elevation = (broad * 0.75 + detail * 0.25) * amplitude;

                if let Some(tile) = self.get_mut(TileCoord {
                    x: x as i32,
                    y: y as i32,
                }) {
                    tile.elevation_meters = elevation;
                }
            }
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

        if !self.tile_size_meters.is_finite() || self.tile_size_meters <= 0.0 {
            return None;
        }

        let x = (position.x as f32 + 0.5 - self.width_tiles as f32 * 0.5) * self.tile_size_meters;
        let y = (position.y as f32 + 0.5 - self.height_tiles as f32 * 0.5) * self.tile_size_meters;

        Some(Vec2::new(x, y))
    }

    pub fn world_to_tile(&self, world_position: Vec2) -> Option<TileCoord> {
        if !world_position.is_finite()
            || !self.tile_size_meters.is_finite()
            || self.tile_size_meters <= 0.0
        {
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

    pub fn chunk_of(&self, position: TileCoord) -> Option<ChunkCoord> {
        self.index_of(position)?;

        let chunk_size = i32::try_from(self.chunk_size_tiles.max(1)).ok()?;
        Some(ChunkCoord {
            x: position.x.div_euclid(chunk_size),
            y: position.y.div_euclid(chunk_size),
        })
    }

    pub fn chunk_grid_size(&self) -> (usize, usize) {
        let chunk_size = self.chunk_size_tiles.max(1) as usize;
        (
            self.width_tiles.div_ceil(chunk_size),
            self.height_tiles.div_ceil(chunk_size),
        )
    }

    pub fn chunk_coords(&self) -> Vec<ChunkCoord> {
        let (chunks_wide, chunks_high) = self.chunk_grid_size();
        let mut chunks = Vec::with_capacity(chunks_wide.saturating_mul(chunks_high));

        for y in 0..chunks_high {
            for x in 0..chunks_wide {
                let (Ok(x), Ok(y)) = (i32::try_from(x), i32::try_from(y)) else {
                    continue;
                };
                chunks.push(ChunkCoord { x, y });
            }
        }

        chunks
    }

    pub fn chunk_bounds(&self, chunk: ChunkCoord) -> Option<(TileCoord, TileCoord)> {
        if chunk.x < 0 || chunk.y < 0 {
            return None;
        }

        let chunk_size = i64::from(self.chunk_size_tiles.max(1));
        let start_x = i64::from(chunk.x).checked_mul(chunk_size)?;
        let start_y = i64::from(chunk.y).checked_mul(chunk_size)?;
        let width = i64::try_from(self.width_tiles).ok()?;
        let height = i64::try_from(self.height_tiles).ok()?;

        if start_x >= width || start_y >= height {
            return None;
        }

        let end_x = start_x.checked_add(chunk_size)?.min(width);
        let end_y = start_y.checked_add(chunk_size)?.min(height);

        Some((
            TileCoord {
                x: i32::try_from(start_x).ok()?,
                y: i32::try_from(start_y).ok()?,
            },
            TileCoord {
                x: i32::try_from(end_x).ok()?,
                y: i32::try_from(end_y).ok()?,
            },
        ))
    }
}

fn sample_value_noise(x: f32, y: f32, seed: u64) -> f32 {
    let x0 = x.floor() as i64;
    let y0 = y.floor() as i64;
    let tx = smooth_step(x - x.floor());
    let ty = smooth_step(y - y.floor());

    let top = lerp(
        lattice_value(x0, y0, seed),
        lattice_value(x0 + 1, y0, seed),
        tx,
    );
    let bottom = lerp(
        lattice_value(x0, y0 + 1, seed),
        lattice_value(x0 + 1, y0 + 1, seed),
        tx,
    );

    lerp(top, bottom, ty)
}

fn lattice_value(x: i64, y: i64, seed: u64) -> f32 {
    let mut value = seed
        ^ (x as u64).wrapping_mul(0x9E37_79B9_7F4A_7C15)
        ^ (y as u64).wrapping_mul(0xD1B5_4A32_D192_ED03);
    value = (value ^ (value >> 30)).wrapping_mul(0xBF58_476D_1CE4_E5B9);
    value = (value ^ (value >> 27)).wrapping_mul(0x94D0_49BB_1331_11EB);
    value ^= value >> 31;

    let normalized = (value >> 40) as f32 / 16_777_215.0;
    normalized * 2.0 - 1.0
}

fn smooth_step(value: f32) -> f32 {
    value * value * (3.0 - 2.0 * value)
}

fn lerp(start: f32, end: f32, amount: f32) -> f32 {
    start + (end - start) * amount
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
        let map = MapResource::new(37, 29, 16.0);

        for y in 0..map.height_tiles {
            for x in 0..map.width_tiles {
                let position = TileCoord {
                    x: x as i32,
                    y: y as i32,
                };
                let center = map.tile_center(position).expect("tile should be in bounds");
                assert_eq!(map.world_to_tile(center), Some(position));
            }
        }
    }

    #[test]
    fn chunk_bounds_partition_partial_edge_chunks_without_gaps_or_duplicates() {
        let map = MapResource::with_world_settings(33, 18, 16.0, 16, DEFAULT_WORLD_SEED);
        let (chunks_wide, chunks_high) = map.chunk_grid_size();
        assert_eq!((chunks_wide, chunks_high), (3, 2));
        let mut visits = vec![0_u8; map.width_tiles * map.height_tiles];

        for chunk in map.chunk_coords() {
            let (minimum, maximum) = map.chunk_bounds(chunk).expect("chunk should be in bounds");
            for y in minimum.y..maximum.y {
                for x in minimum.x..maximum.x {
                    let index = map
                        .index_of(TileCoord { x, y })
                        .expect("chunk tile should be in map bounds");
                    visits[index] = visits[index].saturating_add(1);
                    assert_eq!(map.chunk_of(TileCoord { x, y }), Some(chunk));
                }
            }
        }

        assert!(visits.iter().all(|visits| *visits == 1));
    }

    #[test]
    fn chunk_lookup_rejects_invalid_tiles_and_chunks() {
        let map = MapResource::new(32, 32, 16.0);
        assert_eq!(map.chunk_of(TileCoord { x: -1, y: 0 }), None);
        assert_eq!(
            map.chunk_of(TileCoord { x: 16, y: 31 }),
            Some(ChunkCoord { x: 1, y: 1 })
        );
        assert_eq!(map.chunk_bounds(ChunkCoord { x: -1, y: 0 }), None);
        assert_eq!(map.chunk_bounds(ChunkCoord { x: 2, y: 0 }), None);
    }

    #[test]
    fn terrain_generation_is_reproducible_for_a_seed() {
        let config = AppConfig {
            map_width_tiles: 32,
            map_height_tiles: 24,
            ..AppConfig::default()
        };
        let first = MapResource::from_config(&config);
        let second = MapResource::from_config(&config);
        assert_eq!(first.tiles, second.tiles);
        assert!(first.tiles.iter().any(|tile| tile.elevation_meters != 0.0));
    }

    #[test]
    fn terrain_generation_changes_when_the_seed_changes() {
        let config = AppConfig {
            map_width_tiles: 32,
            map_height_tiles: 24,
            ..AppConfig::default()
        };
        let first = MapResource::from_config(&config);
        let second = MapResource::from_config(&AppConfig {
            world_seed: config.world_seed.wrapping_add(1),
            ..config
        });
        assert_ne!(first.tiles, second.tiles);
    }

    #[test]
    fn world_to_tile_rejects_invalid_positions_and_tile_sizes() {
        let mut map = MapResource::new(2, 2, 10.0);
        assert_eq!(map.world_to_tile(Vec2::new(10.0, 0.0)), None);
        assert_eq!(map.world_to_tile(Vec2::new(f32::NAN, 0.0)), None);
        map.tile_size_meters = 0.0;
        assert_eq!(map.world_to_tile(Vec2::ZERO), None);
        assert_eq!(map.tile_center(TileCoord { x: 0, y: 0 }), None);
    }
}
