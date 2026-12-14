use std::{
    collections::{BTreeMap, BTreeSet},
    ops::{Deref, DerefMut},
};

use bevy_ecs::prelude::{Component, Message, Resource};
use bevy_math::Vec2;
use serde::{Deserialize, Serialize};

pub mod buildings;
pub mod lots;
pub mod road_footprint;
pub mod road_geometry;
pub mod road_network;
pub mod road_profiles;
pub mod road_topology;
pub mod roads;

pub use buildings::*;
pub use lots::*;
pub use road_footprint::*;
pub use road_geometry::*;
pub use road_network::*;
pub use road_profiles::*;
pub use road_topology::*;
pub use roads::*;

pub const DEFAULT_MAP_WIDTH_TILES: usize = 64;
pub const DEFAULT_MAP_HEIGHT_TILES: usize = 64;
pub const DEFAULT_TILE_SIZE_METERS: f32 = 16.0;
pub const DEFAULT_CHUNK_SIZE_TILES: u32 = 16;
pub const MAX_CHUNK_SIZE_TILES: u32 = 64;

pub const fn normalize_chunk_size(value: u32) -> u32 {
    if value == 0 {
        1
    } else if value > MAX_CHUNK_SIZE_TILES {
        MAX_CHUNK_SIZE_TILES
    } else {
        value
    }
}
pub const DEFAULT_WORLD_SEED: u64 = 0xBEC_BA705;
pub const DEFAULT_TERRAIN_AMPLITUDE_METERS: f32 = 8.0;
pub const DEFAULT_SIMULATION_TICK_HZ: f64 = 10.0;
pub const MIN_SIMULATION_TICK_HZ: f64 = 1.0;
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
    pub infinite_world: bool,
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
            infinite_world: true,
        }
    }
}

impl AppConfig {
    pub fn has_valid_simulation_tick_hz(&self) -> bool {
        let hz = self.simulation_tick_hz;
        hz.is_finite() && (MIN_SIMULATION_TICK_HZ..=MAX_SIMULATION_TICK_HZ).contains(&hz)
    }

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

#[derive(
    Clone, Copy, Debug, Default, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize,
)]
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

#[derive(
    Clone, Copy, Debug, Default, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize,
)]
pub enum ZoneDensity {
    #[default]
    Low,
    High,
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
    pub density: ZoneDensity,
    pub has_road: bool,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct MapBounds {
    pub width_tiles: usize,
    pub height_tiles: usize,
}

pub struct TrackedTileMut<'a> {
    tile: &'a mut TileData,
    before: TileData,
    modified_tiles: &'a mut BTreeSet<usize>,
    index: usize,
}

impl Deref for TrackedTileMut<'_> {
    type Target = TileData;

    fn deref(&self) -> &Self::Target {
        self.tile
    }
}

impl DerefMut for TrackedTileMut<'_> {
    fn deref_mut(&mut self) -> &mut Self::Target {
        self.tile
    }
}

impl Drop for TrackedTileMut<'_> {
    fn drop(&mut self) {
        if *self.tile != self.before {
            self.modified_tiles.insert(self.index);
        }
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct ChunkData {
    pub coord: ChunkCoord,
    pub chunk_size_tiles: u32,
    pub tiles: Vec<TileData>,
    pub modified_tiles: BTreeSet<usize>,
}

impl ChunkData {
    pub fn new_generated(
        coord: ChunkCoord,
        chunk_size_tiles: u32,
        world_seed: u64,
        terrain_amplitude_meters: f32,
    ) -> Option<Self> {
        let size = normalize_chunk_size(chunk_size_tiles);
        let size_usize = usize::try_from(size).ok()?;
        let tile_count = size_usize.checked_mul(size_usize)?;
        let mut tiles = Vec::with_capacity(tile_count);
        let size_i64 = i64::from(size);
        let base_x = i64::from(coord.x).checked_mul(size_i64)?;
        let base_y = i64::from(coord.y).checked_mul(size_i64)?;

        for ly in 0..size_usize {
            for lx in 0..size_usize {
                let wx = base_x.checked_add(lx as i64)?;
                let wy = base_y.checked_add(ly as i64)?;
                let elevation_meters =
                    generate_elevation_i64(wx, wy, world_seed, terrain_amplitude_meters);
                tiles.push(TileData {
                    elevation_meters,
                    zone: ZoneKind::None,
                    density: ZoneDensity::Low,
                    has_road: false,
                });
            }
        }

        Some(Self {
            coord,
            chunk_size_tiles: size,
            tiles,
            modified_tiles: BTreeSet::new(),
        })
    }

    pub fn local_index(&self, local_x: usize, local_y: usize) -> Option<usize> {
        let size = normalize_chunk_size(self.chunk_size_tiles) as usize;
        if local_x >= size || local_y >= size {
            return None;
        }
        local_y.checked_mul(size)?.checked_add(local_x)
    }

    pub fn get_local(&self, local_x: usize, local_y: usize) -> Option<&TileData> {
        let idx = self.local_index(local_x, local_y)?;
        self.tiles.get(idx)
    }

    pub fn get_local_mut_modified(
        &mut self,
        local_x: usize,
        local_y: usize,
    ) -> Option<TrackedTileMut<'_>> {
        let index = self.local_index(local_x, local_y)?;
        let tile = self.tiles.get_mut(index)?;
        let before = *tile;
        Some(TrackedTileMut {
            tile,
            before,
            modified_tiles: &mut self.modified_tiles,
            index,
        })
    }

    pub fn has_modifications(&self) -> bool {
        !self.modified_tiles.is_empty()
    }
}

#[derive(Resource, Clone, Debug, PartialEq)]
pub struct MapResource {
    pub width_tiles: usize,
    pub height_tiles: usize,
    pub tile_size_meters: f32,
    pub chunk_size_tiles: u32,
    pub world_seed: u64,
    pub terrain_amplitude_meters: f32,
    pub bounds: Option<MapBounds>,
    pub chunks: BTreeMap<ChunkCoord, ChunkData>,
}

impl Default for MapResource {
    fn default() -> Self {
        Self {
            width_tiles: 0,
            height_tiles: 0,
            tile_size_meters: DEFAULT_TILE_SIZE_METERS,
            chunk_size_tiles: DEFAULT_CHUNK_SIZE_TILES,
            world_seed: DEFAULT_WORLD_SEED,
            terrain_amplitude_meters: DEFAULT_TERRAIN_AMPLITUDE_METERS,
            bounds: None,
            chunks: BTreeMap::new(),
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
        let mut map = Self {
            width_tiles,
            height_tiles,
            tile_size_meters,
            chunk_size_tiles: normalize_chunk_size(chunk_size_tiles),
            world_seed,
            terrain_amplitude_meters: DEFAULT_TERRAIN_AMPLITUDE_METERS,
            bounds: Some(MapBounds {
                width_tiles,
                height_tiles,
            }),
            chunks: BTreeMap::new(),
        };
        map.populate_bounded_chunks();
        map
    }

    pub fn infinite(
        tile_size_meters: f32,
        chunk_size_tiles: u32,
        world_seed: u64,
        terrain_amplitude_meters: f32,
    ) -> Self {
        Self {
            width_tiles: 0,
            height_tiles: 0,
            tile_size_meters,
            chunk_size_tiles: normalize_chunk_size(chunk_size_tiles),
            world_seed,
            terrain_amplitude_meters,
            bounds: None,
            chunks: BTreeMap::new(),
        }
    }

    pub fn from_config(config: &AppConfig) -> Self {
        if config.infinite_world {
            Self::infinite(
                config.tile_size_meters,
                config.chunk_size_tiles,
                config.world_seed,
                config.terrain_amplitude_meters,
            )
        } else {
            let mut map = Self {
                width_tiles: config.map_width_tiles,
                height_tiles: config.map_height_tiles,
                tile_size_meters: config.tile_size_meters,
                chunk_size_tiles: normalize_chunk_size(config.chunk_size_tiles),
                world_seed: config.world_seed,
                terrain_amplitude_meters: config.terrain_amplitude_meters,
                bounds: Some(MapBounds {
                    width_tiles: config.map_width_tiles,
                    height_tiles: config.map_height_tiles,
                }),
                chunks: BTreeMap::new(),
            };
            map.populate_bounded_chunks();
            map
        }
    }

    fn populate_bounded_chunks(&mut self) {
        let chunks = self.chunk_coords();
        for coord in chunks {
            self.ensure_chunk(coord);
        }
    }

    pub fn is_infinite(&self) -> bool {
        self.bounds.is_none()
    }

    pub fn is_empty(&self) -> bool {
        match self.bounds {
            Some(b) => b.width_tiles == 0 || b.height_tiles == 0,
            None => false,
        }
    }

    pub fn is_in_bounds(&self, position: TileCoord) -> bool {
        if let Some(bounds) = self.bounds {
            if position.x < 0 || position.y < 0 {
                return false;
            }
            let x = position.x as usize;
            let y = position.y as usize;
            return x < bounds.width_tiles && y < bounds.height_tiles;
        }
        self.chunk_and_local_of(position).is_some()
    }

    pub fn chunk_and_local_of(&self, position: TileCoord) -> Option<(ChunkCoord, usize, usize)> {
        if let Some(bounds) = self.bounds
            && (position.x < 0
                || position.y < 0
                || (position.x as usize) >= bounds.width_tiles
                || (position.y as usize) >= bounds.height_tiles)
        {
            return None;
        }
        let cs = i32::try_from(normalize_chunk_size(self.chunk_size_tiles)).ok()?;
        let cx = position.x.div_euclid(cs);
        let cy = position.y.div_euclid(cs);
        let lx = usize::try_from(position.x.rem_euclid(cs)).ok()?;
        let ly = usize::try_from(position.y.rem_euclid(cs)).ok()?;
        let cs_i64 = i64::from(cs);
        i64::from(cx).checked_mul(cs_i64)?.checked_add(lx as i64)?;
        i64::from(cy).checked_mul(cs_i64)?.checked_add(ly as i64)?;
        Some((ChunkCoord { x: cx, y: cy }, lx, ly))
    }

    pub fn generate_terrain(&mut self, amplitude_meters: f32) {
        self.terrain_amplitude_meters = amplitude_meters;
        for (coord, chunk) in &mut self.chunks {
            let size = normalize_chunk_size(chunk.chunk_size_tiles) as usize;
            let size_i64 = i64::from(normalize_chunk_size(chunk.chunk_size_tiles));
            let base_x = i64::from(coord.x).saturating_mul(size_i64);
            let base_y = i64::from(coord.y).saturating_mul(size_i64);
            for ly in 0..size {
                for lx in 0..size {
                    let Some(idx) = chunk.local_index(lx, ly) else {
                        continue;
                    };
                    if chunk.modified_tiles.contains(&idx) {
                        continue;
                    }
                    if let Some(tile) = chunk.tiles.get_mut(idx) {
                        tile.elevation_meters = generate_elevation_i64(
                            base_x.saturating_add(lx as i64),
                            base_y.saturating_add(ly as i64),
                            self.world_seed,
                            amplitude_meters,
                        );
                    }
                }
            }
        }
    }

    pub fn ensure_chunk(&mut self, chunk: ChunkCoord) -> Option<&ChunkData> {
        if let Some(bounds) = self.bounds {
            if chunk.x < 0 || chunk.y < 0 {
                return None;
            }
            let cs = i64::from(normalize_chunk_size(self.chunk_size_tiles));
            let start_x = i64::from(chunk.x).checked_mul(cs)?;
            let start_y = i64::from(chunk.y).checked_mul(cs)?;
            let w = i64::try_from(bounds.width_tiles).ok()?;
            let h = i64::try_from(bounds.height_tiles).ok()?;
            if start_x >= w || start_y >= h {
                return None;
            }
        }

        if !self.chunks.contains_key(&chunk) {
            let generated = ChunkData::new_generated(
                chunk,
                self.chunk_size_tiles,
                self.world_seed,
                self.terrain_amplitude_meters,
            )?;
            self.chunks.insert(chunk, generated);
        }
        self.chunks.get(&chunk)
    }

    pub fn unload_unmodified_chunk(&mut self, chunk: ChunkCoord) -> bool {
        if let Some(data) = self.chunks.get(&chunk)
            && !data.has_modifications()
        {
            self.chunks.remove(&chunk);
            return true;
        }
        false
    }

    pub fn index_of(&self, position: TileCoord) -> Option<usize> {
        let bounds = self.bounds?;
        if position.x < 0 || position.y < 0 {
            return None;
        }
        let x = position.x as usize;
        let y = position.y as usize;
        if x >= bounds.width_tiles || y >= bounds.height_tiles {
            return None;
        }
        y.checked_mul(bounds.width_tiles)?.checked_add(x)
    }

    /// Returns a tile only when its authoritative chunk is currently resident.
    ///
    /// Use [`MapResource::tile`] for read-only access to generated, non-resident terrain.
    pub fn get(&self, position: TileCoord) -> Option<&TileData> {
        let (chunk, lx, ly) = self.chunk_and_local_of(position)?;
        self.chunks.get(&chunk)?.get_local(lx, ly)
    }

    /// Returns stored tile data or generated terrain without loading a chunk.
    pub fn tile(&self, position: TileCoord) -> Option<TileData> {
        let (chunk, lx, ly) = self.chunk_and_local_of(position)?;
        if let Some(resident) = self.chunks.get(&chunk) {
            return resident.get_local(lx, ly).copied();
        }
        Some(TileData {
            elevation_meters: generate_elevation_i64(
                i64::from(position.x),
                i64::from(position.y),
                self.world_seed,
                self.terrain_amplitude_meters,
            ),
            zone: ZoneKind::None,
            density: ZoneDensity::Low,
            has_road: false,
        })
    }

    pub fn get_mut(&mut self, position: TileCoord) -> Option<TrackedTileMut<'_>> {
        let (chunk, lx, ly) = self.chunk_and_local_of(position)?;
        self.ensure_chunk(chunk)?;
        self.chunks.get_mut(&chunk)?.get_local_mut_modified(lx, ly)
    }

    /// Creates an isolated map view containing only chunks touched by the supplied tiles.
    ///
    /// Simulation transactions use this to preserve rollback without cloning the full world.
    pub fn stage_chunks_for_positions(
        &self,
        positions: impl IntoIterator<Item = TileCoord>,
    ) -> Self {
        let mut chunks = BTreeMap::new();
        for position in positions {
            let Some((coord, _, _)) = self.chunk_and_local_of(position) else {
                continue;
            };
            if let Some(chunk) = self.chunks.get(&coord) {
                chunks.entry(coord).or_insert_with(|| chunk.clone());
            }
        }
        Self {
            width_tiles: self.width_tiles,
            height_tiles: self.height_tiles,
            tile_size_meters: self.tile_size_meters,
            chunk_size_tiles: self.chunk_size_tiles,
            world_seed: self.world_seed,
            terrain_amplitude_meters: self.terrain_amplitude_meters,
            bounds: self.bounds,
            chunks,
        }
    }

    /// Commits only the staged chunks, leaving all unrelated resident chunks untouched.
    ///
    /// Returns false when the stage was created from a different map configuration.
    pub fn commit_staged_chunks(&mut self, staged: Self) -> bool {
        if self.width_tiles != staged.width_tiles
            || self.height_tiles != staged.height_tiles
            || self.tile_size_meters.to_bits() != staged.tile_size_meters.to_bits()
            || self.chunk_size_tiles != staged.chunk_size_tiles
            || self.world_seed != staged.world_seed
            || self.terrain_amplitude_meters.to_bits()
                != staged.terrain_amplitude_meters.to_bits()
            || self.bounds != staged.bounds
        {
            return false;
        }
        self.chunks.extend(staged.chunks);
        true
    }

    pub fn iter_resident_tiles(&self) -> impl Iterator<Item = (TileCoord, &TileData)> {
        let size = normalize_chunk_size(self.chunk_size_tiles) as usize;
        let size_i64 = size as i64;
        self.chunks.iter().flat_map(move |(chunk_coord, chunk)| {
            let base_x = i64::from(chunk_coord.x) * size_i64;
            let base_y = i64::from(chunk_coord.y) * size_i64;
            let bounds = self.bounds;
            chunk
                .tiles
                .iter()
                .enumerate()
                .filter_map(move |(idx, tile)| {
                    let lx = i64::try_from(idx % size).ok()?;
                    let ly = i64::try_from(idx / size).ok()?;
                    let x = i32::try_from(base_x.checked_add(lx)?).ok()?;
                    let y = i32::try_from(base_y.checked_add(ly)?).ok()?;
                    let pos = TileCoord { x, y };
                    if let Some(b) = bounds
                        && (pos.x < 0
                            || pos.y < 0
                            || (pos.x as usize) >= b.width_tiles
                            || (pos.y as usize) >= b.height_tiles)
                    {
                        return None;
                    }
                    Some((pos, tile))
                })
        })
    }

    pub fn tile_center(&self, position: TileCoord) -> Option<Vec2> {
        if !self.is_in_bounds(position) {
            return None;
        }
        if !self.tile_size_meters.is_finite() || self.tile_size_meters <= 0.0 {
            return None;
        }

        let (offset_x, offset_y) = match self.bounds {
            Some(b) => (b.width_tiles as f32 * 0.5, b.height_tiles as f32 * 0.5),
            None => (0.0, 0.0),
        };
        let x = (position.x as f32 + 0.5 - offset_x) * self.tile_size_meters;
        let y = (position.y as f32 + 0.5 - offset_y) * self.tile_size_meters;

        let center = Vec2::new(x, y);
        center.is_finite().then_some(center)
    }

    pub fn world_to_tile(&self, world_position: Vec2) -> Option<TileCoord> {
        if !world_position.is_finite()
            || !self.tile_size_meters.is_finite()
            || self.tile_size_meters <= 0.0
        {
            return None;
        }

        let (half_width, half_height) = match self.bounds {
            Some(b) => (
                b.width_tiles as f32 * self.tile_size_meters * 0.5,
                b.height_tiles as f32 * self.tile_size_meters * 0.5,
            ),
            None => (0.0, 0.0),
        };
        let fx = ((world_position.x + half_width) / self.tile_size_meters).floor();
        let fy = ((world_position.y + half_height) / self.tile_size_meters).floor();
        if !fx.is_finite()
            || !fy.is_finite()
            || fx < i32::MIN as f32
            || fx >= 2_147_483_648.0
            || fy < i32::MIN as f32
            || fy >= 2_147_483_648.0
        {
            return None;
        }

        let position = TileCoord {
            x: fx as i32,
            y: fy as i32,
        };
        if !self.is_in_bounds(position) {
            return None;
        }
        Some(position)
    }

    /// Converts world coordinates to a chunk without applying finite map bounds.
    ///
    /// This is intended for viewport footprints that may straddle or surround a
    /// finite map. The caller can clip candidate chunks with `chunk_bounds`.
    pub fn world_to_chunk_unclamped(&self, world_position: Vec2) -> Option<ChunkCoord> {
        if !world_position.is_finite()
            || !self.tile_size_meters.is_finite()
            || self.tile_size_meters <= 0.0
        {
            return None;
        }

        let tile_size = f64::from(self.tile_size_meters);
        let (half_width, half_height) = match self.bounds {
            Some(bounds) => (
                bounds.width_tiles as f64 * tile_size * 0.5,
                bounds.height_tiles as f64 * tile_size * 0.5,
            ),
            None => (0.0, 0.0),
        };
        let tile_x = ((f64::from(world_position.x) + half_width) / tile_size).floor();
        let tile_y = ((f64::from(world_position.y) + half_height) / tile_size).floor();
        const I64_UPPER_EXCLUSIVE: f64 = 9_223_372_036_854_775_808.0;
        if !tile_x.is_finite()
            || !tile_y.is_finite()
            || tile_x < i64::MIN as f64
            || tile_x >= I64_UPPER_EXCLUSIVE
            || tile_y < i64::MIN as f64
            || tile_y >= I64_UPPER_EXCLUSIVE
        {
            return None;
        }

        let chunk_size = i64::from(normalize_chunk_size(self.chunk_size_tiles));
        let chunk_x = (tile_x as i64).div_euclid(chunk_size);
        let chunk_y = (tile_y as i64).div_euclid(chunk_size);
        Some(ChunkCoord {
            x: i32::try_from(chunk_x).ok()?,
            y: i32::try_from(chunk_y).ok()?,
        })
    }

    pub fn chunk_of(&self, position: TileCoord) -> Option<ChunkCoord> {
        let (chunk, _, _) = self.chunk_and_local_of(position)?;
        Some(chunk)
    }

    pub fn chunk_grid_size(&self) -> (usize, usize) {
        let Some(bounds) = self.bounds else {
            return (0, 0);
        };
        let chunk_size = normalize_chunk_size(self.chunk_size_tiles) as usize;
        (
            bounds.width_tiles.div_ceil(chunk_size),
            bounds.height_tiles.div_ceil(chunk_size),
        )
    }

    pub fn chunk_coords(&self) -> Vec<ChunkCoord> {
        if self.bounds.is_none() {
            return self.chunks.keys().copied().collect();
        }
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
        let chunk_size = i64::from(normalize_chunk_size(self.chunk_size_tiles));
        let start_x = i64::from(chunk.x).checked_mul(chunk_size)?;
        let start_y = i64::from(chunk.y).checked_mul(chunk_size)?;

        if let Some(bounds) = self.bounds {
            if chunk.x < 0 || chunk.y < 0 {
                return None;
            }
            let width = i64::try_from(bounds.width_tiles).ok()?;
            let height = i64::try_from(bounds.height_tiles).ok()?;

            if start_x >= width || start_y >= height {
                return None;
            }

            let end_x = start_x.checked_add(chunk_size)?.min(width);
            let end_y = start_y.checked_add(chunk_size)?.min(height);

            return Some((
                TileCoord {
                    x: i32::try_from(start_x).ok()?,
                    y: i32::try_from(start_y).ok()?,
                },
                TileCoord {
                    x: i32::try_from(end_x).ok()?,
                    y: i32::try_from(end_y).ok()?,
                },
            ));
        }

        let end_x = start_x.checked_add(chunk_size)?;
        let end_y = start_y.checked_add(chunk_size)?;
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

pub fn generate_elevation_i64(x: i64, y: i64, world_seed: u64, amplitude_meters: f32) -> f32 {
    let amplitude = if amplitude_meters.is_finite() {
        amplitude_meters.max(0.0)
    } else {
        0.0
    };
    let broad = sample_value_noise(x as f32 * 0.045, y as f32 * 0.045, world_seed);
    let detail = sample_value_noise(
        x as f32 * 0.12,
        y as f32 * 0.12,
        world_seed ^ 0x9E37_79B9_7F4A_7C15,
    );
    (broad * 0.75 + detail * 0.25) * amplitude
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
    Zone(ZoneKind, ZoneDensity),
    Clear,
    Remove,
}

/// Returns whether a zone/clear command would mutate a tile's zone state.
pub fn build_request_changes_zone(tile: TileData, kind: BuildKind) -> bool {
    match kind {
        BuildKind::Zone(zone, density) => {
            let density = if zone == ZoneKind::None {
                ZoneDensity::Low
            } else {
                density
            };
            tile.zone != zone || tile.density != density
        }
        BuildKind::Clear | BuildKind::Remove => {
            !tile.has_road && (tile.zone != ZoneKind::None || tile.density != ZoneDensity::Low)
        }
        BuildKind::Road => false,
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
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
    fn iter_resident_tiles_uses_i64_near_i32_minimum() {
        let config = AppConfig {
            chunk_size_tiles: 3,
            ..AppConfig::default()
        };
        let mut map = MapResource::from_config(&config);
        let minimum = TileCoord { x: i32::MIN, y: 0 };
        let chunk = map.chunk_of(minimum).expect("tile belongs to a chunk");
        map.ensure_chunk(chunk).expect("chunk should load");

        let tiles: Vec<_> = map.iter_resident_tiles().collect();
        assert_eq!(tiles.len(), 6);
        assert!(tiles.iter().any(|(position, _)| position.x == i32::MIN));
        assert!(tiles.iter().any(|(position, _)| position.x == i32::MIN + 1));
    }

    #[test]
    fn build_request_zone_predicate_normalizes_none_density_and_detects_clear() {
        let mut tile = TileData {
            zone: ZoneKind::Residential,
            density: ZoneDensity::High,
            ..TileData::default()
        };
        assert!(build_request_changes_zone(
            tile,
            BuildKind::Zone(ZoneKind::None, ZoneDensity::High)
        ));
        tile.zone = ZoneKind::None;
        tile.density = ZoneDensity::Low;
        assert!(!build_request_changes_zone(
            tile,
            BuildKind::Zone(ZoneKind::None, ZoneDensity::High)
        ));
        tile.density = ZoneDensity::High;
        assert!(build_request_changes_zone(tile, BuildKind::Clear));
        tile.density = ZoneDensity::Low;
        assert!(!build_request_changes_zone(tile, BuildKind::Clear));
    }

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
    fn unclamped_world_to_chunk_keeps_chunks_outside_finite_bounds() {
        let map = MapResource::new(64, 64, 16.0);
        let outside = map
            .world_to_chunk_unclamped(Vec2::new(640.0, 0.0))
            .expect("coordinate is representable");
        assert_eq!(outside, ChunkCoord { x: 4, y: 2 });
        assert_eq!(map.chunk_bounds(outside), None);
    }

    #[test]
    fn unclamped_world_to_chunk_uses_euclidean_division_for_negative_edges() {
        let map = MapResource::from_config(&AppConfig::default());
        let left_of_origin = map
            .world_to_chunk_unclamped(Vec2::new(-0.01, -0.01))
            .expect("finite negative coordinate");
        assert_eq!(left_of_origin, ChunkCoord { x: -1, y: -1 });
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
            infinite_world: false,
            ..AppConfig::default()
        };
        let first = MapResource::from_config(&config);
        let second = MapResource::from_config(&config);
        assert_eq!(first.chunks, second.chunks);
        assert!(
            first
                .iter_resident_tiles()
                .any(|(_, tile)| tile.elevation_meters != 0.0)
        );
    }

    #[test]
    fn terrain_generation_changes_when_the_seed_changes() {
        let config = AppConfig {
            map_width_tiles: 32,
            map_height_tiles: 24,
            infinite_world: false,
            ..AppConfig::default()
        };
        let first = MapResource::from_config(&config);
        let second = MapResource::from_config(&AppConfig {
            world_seed: config.world_seed.wrapping_add(1),
            ..config
        });
        assert_ne!(first.chunks, second.chunks);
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

    #[test]
    fn sparse_infinite_world_supports_negative_and_positive_coordinates() {
        let mut map = MapResource::from_config(&AppConfig::default());
        assert!(map.is_infinite());
        assert_eq!(map.chunks.len(), 0);

        let negative = TileCoord { x: -1, y: -17 };
        assert_eq!(map.chunk_of(negative), Some(ChunkCoord { x: -1, y: -2 }));

        let center = map.tile_center(negative).expect("center valid");
        assert_eq!(map.world_to_tile(center), Some(negative));

        let read_only_elev = map.tile(negative).expect("tile valid").elevation_meters;
        assert_eq!(map.get(negative), None, "get only reads resident chunks");
        assert!(map.tile(negative).is_some(), "tile reads generated terrain");
        assert_eq!(map.chunks.len(), 0);

        let mut tile_mut = map.get_mut(negative).expect("lazily creates chunk");
        assert_eq!(tile_mut.elevation_meters, read_only_elev);
        tile_mut.zone = ZoneKind::Residential;
        drop(tile_mut);
        assert_eq!(map.chunks.len(), 1);

        let untouched = ChunkCoord { x: 4, y: -3 };
        map.ensure_chunk(untouched);
        assert!(map.unload_unmodified_chunk(untouched));
        assert!(!map.unload_unmodified_chunk(ChunkCoord { x: -1, y: -2 }));
        assert_eq!(
            map.tile(negative).map(|t| t.zone),
            Some(ZoneKind::Residential)
        );
    }

    #[test]
    fn sparse_world_deterministic_regardless_of_chunk_load_order() {
        let mut a = MapResource::from_config(&AppConfig::default());
        let mut b = MapResource::from_config(&AppConfig::default());

        a.ensure_chunk(ChunkCoord { x: -3, y: 2 });
        a.ensure_chunk(ChunkCoord { x: 0, y: 0 });
        b.ensure_chunk(ChunkCoord { x: 0, y: 0 });
        b.ensure_chunk(ChunkCoord { x: -3, y: 2 });

        assert_eq!(
            a.chunks.get(&ChunkCoord { x: -3, y: 2 }),
            b.chunks.get(&ChunkCoord { x: -3, y: 2 })
        );
        assert_eq!(
            a.chunks.get(&ChunkCoord { x: 0, y: 0 }),
            b.chunks.get(&ChunkCoord { x: 0, y: 0 })
        );
    }
}
#[cfg(test)]
mod chunk_limit_tests {
    use super::*;

    #[test]
    fn chunk_size_is_clamped_before_allocation() {
        let chunk = ChunkData::new_generated(
            ChunkCoord { x: 0, y: 0 },
            u32::MAX,
            DEFAULT_WORLD_SEED,
            DEFAULT_TERRAIN_AMPLITUDE_METERS,
        )
        .unwrap();
        assert_eq!(chunk.chunk_size_tiles, MAX_CHUNK_SIZE_TILES);
        assert_eq!(chunk.tiles.len(), (MAX_CHUNK_SIZE_TILES as usize).pow(2));
    }

    #[test]
    fn world_to_tile_rejects_the_unrepresentable_positive_i32_endpoint() {
        let map = MapResource::from_config(&AppConfig::default());
        let upper = 2_147_483_648.0_f32 * map.tile_size_meters;
        assert_eq!(map.world_to_tile(Vec2::new(upper, 0.0)), None);
    }
}

#[cfg(test)]
mod modified_chunk_lifecycle_tests {
    use super::*;

    #[test]
    fn modified_authoritative_chunk_is_retained_when_render_residency_unloads() {
        let mut map = MapResource::from_config(&AppConfig::default());
        let tile = TileCoord { x: -17, y: 5 };
        let chunk = map
            .chunk_of(tile)
            .expect("infinite world accepts negative coordinates");

        let mut changed = map
            .get_mut(tile)
            .expect("tile should materialize its chunk");
        changed.zone = ZoneKind::Residential;
        changed.density = ZoneDensity::High;
        drop(changed);

        assert!(
            map.chunks
                .get(&chunk)
                .is_some_and(ChunkData::has_modifications),
            "a player edit must mark the authoritative chunk as modified"
        );
        assert!(
            !map.unload_unmodified_chunk(chunk),
            "render unload must not drop authoritative data containing player edits"
        );

        map.ensure_chunk(chunk)
            .expect("the retained chunk remains addressable");
        let restored = map
            .get(tile)
            .expect("edited tile remains in the retained chunk");
        assert_eq!(restored.zone, ZoneKind::Residential);
        assert_eq!(restored.density, ZoneDensity::High);
    }

    #[test]
    fn staged_chunk_transaction_clones_and_commits_only_touched_chunks() {
        let mut map = MapResource::from_config(&AppConfig::default());
        let touched = TileCoord { x: -17, y: 5 };
        let untouched = TileCoord { x: 80, y: 80 };
        let untouched_chunk = map.chunk_of(untouched).unwrap();
        map.ensure_chunk(map.chunk_of(touched).unwrap());
        map.ensure_chunk(untouched_chunk);
        let untouched_before = map.chunks.get(&untouched_chunk).unwrap().clone();

        let mut staged = map.stage_chunks_for_positions([touched]);
        assert_eq!(staged.chunks.len(), 1);
        {
            let mut tile = staged.get_mut(touched).unwrap();
            tile.zone = ZoneKind::Residential;
        }
        assert_eq!(map.tile(touched).unwrap().zone, ZoneKind::None);
        assert!(map.commit_staged_chunks(staged));

        assert_eq!(map.tile(touched).unwrap().zone, ZoneKind::Residential);
        assert_eq!(map.chunks.get(&untouched_chunk), Some(&untouched_before));
    }

    #[test]
    fn merely_borrowing_a_tile_does_not_mark_its_chunk_modified() {
        let mut map = MapResource::from_config(&AppConfig::default());
        let tile = TileCoord { x: -17, y: 5 };
        let chunk = map.chunk_of(tile).expect("chunk coordinate");
        let borrowed = map.get_mut(tile).expect("tile materializes chunk");
        drop(borrowed);

        assert!(
            !map.chunks
                .get(&chunk)
                .is_some_and(ChunkData::has_modifications)
        );
        assert!(map.unload_unmodified_chunk(chunk));
    }
}
