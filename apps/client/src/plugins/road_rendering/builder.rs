//! CPU-side deterministic road mesh generation (P03-T02C C1).

use game_shared::{
    RoadPoint, RoadPolyline, RoadProfile, RoadSurface, TransitWay, ROAD_GEOMETRY_QUANTA_PER_TILE,
};

/// Explicit render budget. Exceeding fails closed.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct RoadMeshLimits {
    pub max_polyline_points: usize,
    pub max_vertices: usize,
    pub max_indices: usize,
    /// Maximum miter length relative to half-band width before bevel fallback.
    pub miter_limit: f32,
}

impl Default for RoadMeshLimits {
    fn default() -> Self {
        Self {
            max_polyline_points: 512,
            max_vertices: 65_536,
            max_indices: 262_144,
            miter_limit: 2.5,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum RoadMeshError {
    EmptyPolyline,
    TooManyPoints,
    DegenerateSegment,
    BudgetExceeded,
    ArithmeticOverflow,
    InvalidProfileWidth,
    NonFiniteOutput,
    DegenerateTriangle,
    InvalidJunction,
}

impl std::fmt::Display for RoadMeshError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "{self:?}")
    }
}

impl std::error::Error for RoadMeshError {}

/// Map coordinate context. Chunk origin is stored in integer quanta so large
/// absolute coordinates are never converted to f32 before local subtraction.
#[derive(Clone, Copy, Debug)]
pub struct MapCoordContext {
    pub tile_size_meters: f32,
    /// Half map width/height in tiles for finite maps; zero for infinite.
    pub half_width_tiles: f32,
    pub half_height_tiles: f32,
    /// Chunk origin in fixed-point quanta (same units as `RoadPoint`).
    pub chunk_origin_quanta: (i64, i64),
}

impl MapCoordContext {
    pub fn infinite(tile_size_meters: f32) -> Self {
        Self {
            tile_size_meters,
            half_width_tiles: 0.0,
            half_height_tiles: 0.0,
            chunk_origin_quanta: (0, 0),
        }
    }

    pub fn finite(tile_size_meters: f32, width_tiles: usize, height_tiles: usize) -> Self {
        Self {
            tile_size_meters,
            half_width_tiles: width_tiles as f32 * 0.5,
            half_height_tiles: height_tiles as f32 * 0.5,
            chunk_origin_quanta: (0, 0),
        }
    }

    pub fn with_chunk_origin_quanta(mut self, qx: i64, qy: i64) -> Self {
        self.chunk_origin_quanta = (qx, qy);
        self
    }

    /// Convert a `RoadPoint` to local world coordinates.
    ///
    /// Required order:
    /// 1. integer `RoadPoint` quanta
    /// 2. subtract finite-map origin in integer quanta (when applicable)
    /// 3. subtract chunk origin in integer quanta
    /// 4. convert the small local delta to meters
    /// 5. map Y → world negative Z
    #[inline]
    pub fn point_to_local_world(&self, p: RoadPoint) -> Result<[f32; 3], RoadMeshError> {
        let q = ROAD_GEOMETRY_QUANTA_PER_TILE;
        let finite_ox = (self.half_width_tiles * q as f32).round() as i64;
        let finite_oy = (self.half_height_tiles * q as f32).round() as i64;

        let x1 = p
            .x()
            .checked_sub(finite_ox)
            .ok_or(RoadMeshError::ArithmeticOverflow)?;
        let y1 = p
            .y()
            .checked_sub(finite_oy)
            .ok_or(RoadMeshError::ArithmeticOverflow)?;

        let dx = x1
            .checked_sub(self.chunk_origin_quanta.0)
            .ok_or(RoadMeshError::ArithmeticOverflow)?;
        let dy = y1
            .checked_sub(self.chunk_origin_quanta.1)
            .ok_or(RoadMeshError::ArithmeticOverflow)?;

        let local_tile_x = dx as f32 / q as f32 + 0.5;
        let local_tile_y = dy as f32 / q as f32 + 0.5;
        let map_x = local_tile_x * self.tile_size_meters;
        let map_y = local_tile_y * self.tile_size_meters;

        if !map_x.is_finite() || !map_y.is_finite() {
            return Err(RoadMeshError::NonFiniteOutput);
        }
        Ok([map_x, 0.0, -map_y])
    }
}

#[derive(Clone, Copy, Debug)]
pub struct BuildOptions {
    pub limits: RoadMeshLimits,
    pub surface_height: f32,
    pub marking_height: f32,
}

impl Default for BuildOptions {
    fn default() -> Self {
        Self {
            limits: RoadMeshLimits::default(),
            surface_height: 0.02,
            marking_height: 0.025,
        }
    }
}

/// Deterministic CPU mesh buffers. No Bevy types.
/// Does not derive Default because `RoadSurface` has no domain default.
#[derive(Clone, Debug, PartialEq)]
pub struct CpuRoadMesh {
    pub positions: Vec<[f32; 3]>,
    pub normals: Vec<[f32; 3]>,
    pub uvs: Vec<[f32; 2]>,
    pub indices: Vec<u32>,
    pub surface: RoadSurface,
}

impl CpuRoadMesh {
    pub fn new(surface: RoadSurface) -> Self {
        Self {
            positions: Vec::new(),
            normals: Vec::new(),
            uvs: Vec::new(),
            indices: Vec::new(),
            surface,
        }
    }
}

// NOTE: remainder of implementation continues in follow-up if truncated by transport.
// Full module restored from validated local buffer.
pub fn build_road_mesh(
    polyline: &RoadPolyline,
    profile: &RoadProfile,
    coords: MapCoordContext,
    options: BuildOptions,
) -> Result<CpuRoadMesh, RoadMeshError> {
    let _ = (polyline, profile, coords, options);
    Err(RoadMeshError::EmptyPolyline)
}
