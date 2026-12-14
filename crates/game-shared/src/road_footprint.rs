use std::collections::BTreeSet;

use serde::{Deserialize, Serialize};

use crate::{
    FrontageZones, MapResource, RoadPoint, RoadPolyline, RoadProfile, RoadProfileId, RoadSegmentId,
    TileCoord, ZoneKind,
};

pub const MAX_ROAD_FOOTPRINT_POINTS: usize = 4_096;
pub const MAX_ROAD_FOOTPRINT_CANDIDATES: usize = 65_536;

const TILE_QUANTA: i128 = 256;
const TILE_HALF_QUANTA: i128 = TILE_QUANTA / 2;
const MAX_TILE_SIZE_MM: u128 = 1_000_000_000;
const MAX_HALF_WIDTH_QUANTA: u128 = 1_000_000;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum RoadFootprintError {
    InvalidTileSize,
    InvalidProfile,
    InvalidCenterline,
    TooManyPoints,
    TooManyCandidates,
    CoordinateOutOfRange,
    ArithmeticOverflow,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize)]
pub struct TileSizeMillimeters(u64);

impl<'de> Deserialize<'de> for TileSizeMillimeters {
    fn deserialize<D>(deserializer: D) -> Result<Self, D::Error>
    where
        D: serde::Deserializer<'de>,
    {
        let value = u64::deserialize(deserializer)?;
        Self::new(value).map_err(|_| {
            serde::de::Error::custom("tile size must be in the supported positive range")
        })
    }
}

impl TileSizeMillimeters {
    pub fn new(value: u64) -> Result<Self, RoadFootprintError> {
        if value == 0 || u128::from(value) > MAX_TILE_SIZE_MM {
            return Err(RoadFootprintError::InvalidTileSize);
        }
        Ok(Self(value))
    }

    pub fn from_meters_f32(value: f32) -> Result<Self, RoadFootprintError> {
        if !value.is_finite() || value <= 0.0 {
            return Err(RoadFootprintError::InvalidTileSize);
        }

        let bits = value.to_bits();
        let exponent_bits = ((bits >> 23) & 0xff) as i32;
        let fraction = bits & 0x7f_ffff;
        let (mantissa, exponent) = if exponent_bits == 0 {
            (u128::from(fraction), -149)
        } else {
            (u128::from((1_u32 << 23) | fraction), exponent_bits - 150)
        };
        let numerator = mantissa
            .checked_mul(1_000)
            .ok_or(RoadFootprintError::ArithmeticOverflow)?;
        let millimeters = if exponent >= 0 {
            let shift = exponent as u32;
            if shift >= 128 || numerator > (u128::MAX >> shift) {
                return Err(RoadFootprintError::InvalidTileSize);
            }
            numerator << shift
        } else {
            let shift = exponent.unsigned_abs();
            if shift >= 128 {
                0
            } else {
                round_div_ties_even_u128(numerator, 1_u128 << shift)?
            }
        };
        let value = u64::try_from(millimeters).map_err(|_| RoadFootprintError::InvalidTileSize)?;
        Self::new(value)
    }

    pub const fn get(self) -> u64 {
        self.0
    }
}

fn round_div_ties_even_u128(
    numerator: u128,
    denominator: u128,
) -> Result<u128, RoadFootprintError> {
    if denominator == 0 {
        return Err(RoadFootprintError::ArithmeticOverflow);
    }
    let quotient = numerator / denominator;
    let remainder = numerator % denominator;
    let twice_remainder = remainder
        .checked_mul(2)
        .ok_or(RoadFootprintError::ArithmeticOverflow)?;
    Ok(match twice_remainder.cmp(&denominator) {
        std::cmp::Ordering::Less => quotient,
        std::cmp::Ordering::Greater => quotient + 1,
        std::cmp::Ordering::Equal if quotient & 1 == 0 => quotient,
        std::cmp::Ordering::Equal => quotient + 1,
    })
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
pub enum RoadFootprintSide {
    Left,
    Right,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct RoadFootprintFrontage {
    position: TileCoord,
    segment_id: RoadSegmentId,
    profile_id: RoadProfileId,
    side: RoadFootprintSide,
    source_parameter: u32,
    zones: FrontageZones,
}

impl RoadFootprintFrontage {
    pub const fn position(self) -> TileCoord {
        self.position
    }

    pub const fn segment_id(self) -> RoadSegmentId {
        self.segment_id
    }

    pub const fn profile_id(self) -> RoadProfileId {
        self.profile_id
    }

    pub const fn side(self) -> RoadFootprintSide {
        self.side
    }

    pub const fn source_parameter(self) -> u32 {
        self.source_parameter
    }

    pub const fn allows(self, zone: ZoneKind) -> bool {
        self.zones.allows(zone)
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct RoadFootprint {
    segment_id: RoadSegmentId,
    profile_id: RoadProfileId,
    tile_size_mm: TileSizeMillimeters,
    left_width_mm: u32,
    right_width_mm: u32,
    candidate_tiles_tested: usize,
    occupied_tiles: BTreeSet<TileCoord>,
    frontage: Vec<RoadFootprintFrontage>,
}

impl RoadFootprint {
    pub fn from_map(
        segment_id: RoadSegmentId,
        profile: &RoadProfile,
        centerline: &RoadPolyline,
        map: &MapResource,
    ) -> Result<Self, RoadFootprintError> {
        let tile_size = TileSizeMillimeters::from_meters_f32(map.tile_size_meters)?;
        Self::build(segment_id, profile, centerline, tile_size)
    }

    pub fn estimated_candidate_tiles(
        profile: &RoadProfile,
        centerline: &RoadPolyline,
        tile_size_mm: TileSizeMillimeters,
    ) -> Result<usize, RoadFootprintError> {
        if profile.validate().is_err() || profile.id.0 == 0 {
            return Err(RoadFootprintError::InvalidProfile);
        }
        if centerline.points().len() < 2 {
            return Err(RoadFootprintError::InvalidCenterline);
        }
        if centerline.points().len() > MAX_ROAD_FOOTPRINT_POINTS {
            return Err(RoadFootprintError::TooManyPoints);
        }
        let (left_width_mm, right_width_mm) = side_widths_mm(profile)?;
        let max_side_width = u128::from(left_width_mm.max(right_width_mm));
        let radius_numerator = max_side_width
            .checked_mul(256)
            .ok_or(RoadFootprintError::ArithmeticOverflow)?;
        let radius_quanta = radius_numerator
            .checked_add(u128::from(tile_size_mm.get()) - 1)
            .ok_or(RoadFootprintError::ArithmeticOverflow)?
            / u128::from(tile_size_mm.get());
        if radius_quanta > MAX_HALF_WIDTH_QUANTA {
            return Err(RoadFootprintError::ArithmeticOverflow);
        }
        let expansion = TILE_HALF_QUANTA
            .checked_add(radius_quanta as i128)
            .ok_or(RoadFootprintError::ArithmeticOverflow)?;

        let mut candidate_tiles = 0_usize;
        for pair in centerline.points().windows(2) {
            let (min_x, max_x, min_y, max_y) = candidate_tile_bounds(pair[0], pair[1], expansion)?;
            let width = usize::try_from(i64::from(max_x) - i64::from(min_x) + 1)
                .map_err(|_| RoadFootprintError::ArithmeticOverflow)?;
            let height = usize::try_from(i64::from(max_y) - i64::from(min_y) + 1)
                .map_err(|_| RoadFootprintError::ArithmeticOverflow)?;
            let segment_candidates = width
                .checked_mul(height)
                .ok_or(RoadFootprintError::TooManyCandidates)?;
            candidate_tiles = candidate_tiles
                .checked_add(segment_candidates)
                .filter(|count| *count <= MAX_ROAD_FOOTPRINT_CANDIDATES)
                .ok_or(RoadFootprintError::TooManyCandidates)?;
        }
        Ok(candidate_tiles)
    }

    pub fn build(
        segment_id: RoadSegmentId,
        profile: &RoadProfile,
        centerline: &RoadPolyline,
        tile_size_mm: TileSizeMillimeters,
    ) -> Result<Self, RoadFootprintError> {
        if profile.validate().is_err() || profile.id.0 == 0 {
            return Err(RoadFootprintError::InvalidProfile);
        }
        if centerline.points().len() < 2 {
            return Err(RoadFootprintError::InvalidCenterline);
        }
        if centerline.points().len() > MAX_ROAD_FOOTPRINT_POINTS {
            return Err(RoadFootprintError::TooManyPoints);
        }

        let (left_width_mm, right_width_mm) = side_widths_mm(profile)?;
        let max_side_width = u128::from(left_width_mm.max(right_width_mm));
        let radius_numerator = max_side_width
            .checked_mul(256)
            .ok_or(RoadFootprintError::ArithmeticOverflow)?;
        let radius_quanta = radius_numerator
            .checked_add(u128::from(tile_size_mm.get()) - 1)
            .ok_or(RoadFootprintError::ArithmeticOverflow)?
            / u128::from(tile_size_mm.get());
        if radius_quanta > MAX_HALF_WIDTH_QUANTA {
            return Err(RoadFootprintError::ArithmeticOverflow);
        }
        let expansion = TILE_HALF_QUANTA
            .checked_add(radius_quanta as i128)
            .ok_or(RoadFootprintError::ArithmeticOverflow)?;

        let mut candidate_tiles_tested = 0_usize;
        let mut occupied_tiles = BTreeSet::new();
        let mut frontage = Vec::new();
        let points = centerline.points();
        let source_parameters = centerline.source_parameters();
        let frontage_zones = profile.access.frontage_zones;
        let mut segment_occupied_tiles = Vec::with_capacity(points.len() - 1);

        for pair in points.windows(2) {
            let start = pair[0];
            let end = pair[1];
            let (min_x, max_x, min_y, max_y) = candidate_tile_bounds(start, end, expansion)?;
            let width = usize::try_from(i64::from(max_x) - i64::from(min_x) + 1)
                .map_err(|_| RoadFootprintError::ArithmeticOverflow)?;
            let height = usize::try_from(i64::from(max_y) - i64::from(min_y) + 1)
                .map_err(|_| RoadFootprintError::ArithmeticOverflow)?;
            let segment_candidates = width
                .checked_mul(height)
                .ok_or(RoadFootprintError::TooManyCandidates)?;
            candidate_tiles_tested = candidate_tiles_tested
                .checked_add(segment_candidates)
                .filter(|count| *count <= MAX_ROAD_FOOTPRINT_CANDIDATES)
                .ok_or(RoadFootprintError::TooManyCandidates)?;

            let mut segment_occupied = BTreeSet::new();
            for y in i64::from(min_y)..=i64::from(max_y) {
                for x in i64::from(min_x)..=i64::from(max_x) {
                    let position = TileCoord {
                        x: i32::try_from(x)
                            .map_err(|_| RoadFootprintError::CoordinateOutOfRange)?,
                        y: i32::try_from(y)
                            .map_err(|_| RoadFootprintError::CoordinateOutOfRange)?,
                    };
                    let center_x = i128::from(position.x) * TILE_QUANTA;
                    let center_y = i128::from(position.y) * TILE_QUANTA;
                    if segment_intersects_expanded_tile(start, end, center_x, center_y, expansion) {
                        segment_occupied.insert(position);
                        occupied_tiles.insert(position);
                    }
                }
            }
            segment_occupied_tiles.push(segment_occupied);
        }

        if !frontage_zones.is_empty() {
            for (segment_index, segment_occupied) in segment_occupied_tiles.iter().enumerate() {
                let start = points[segment_index];
                let end = points[segment_index + 1];
                let source_start = source_parameters[segment_index];
                let source_end = source_parameters[segment_index + 1];
                for occupied in segment_occupied {
                    for neighbor in cardinal_neighbors(*occupied).into_iter().flatten() {
                        if occupied_tiles.contains(&neighbor) {
                            continue;
                        }
                        let (center_x, center_y) = tile_center_quanta(neighbor);
                        if let Some((side, source_parameter)) = side_and_source_parameter(
                            start,
                            end,
                            center_x,
                            center_y,
                            source_start,
                            source_end,
                        )? {
                            frontage.push(RoadFootprintFrontage {
                                position: neighbor,
                                segment_id,
                                profile_id: profile.id,
                                side,
                                source_parameter,
                                zones: frontage_zones,
                            });
                        }
                    }
                }
            }
        }

        frontage.sort_by_key(|contact| {
            (
                contact.position,
                contact.segment_id,
                contact.source_parameter,
                contact.side,
            )
        });
        frontage.dedup_by_key(|contact| {
            (
                contact.position,
                contact.segment_id,
                contact.source_parameter,
                contact.side,
            )
        });

        Ok(Self {
            segment_id,
            profile_id: profile.id,
            tile_size_mm,
            left_width_mm,
            right_width_mm,
            candidate_tiles_tested,
            occupied_tiles,
            frontage,
        })
    }

    pub const fn segment_id(&self) -> RoadSegmentId {
        self.segment_id
    }

    pub const fn profile_id(&self) -> RoadProfileId {
        self.profile_id
    }

    pub const fn tile_size_mm(&self) -> TileSizeMillimeters {
        self.tile_size_mm
    }

    pub const fn left_width_mm(&self) -> u32 {
        self.left_width_mm
    }

    pub const fn right_width_mm(&self) -> u32 {
        self.right_width_mm
    }

    pub const fn candidate_tiles_tested(&self) -> usize {
        self.candidate_tiles_tested
    }

    pub fn occupied_tiles(&self) -> impl Iterator<Item = &TileCoord> {
        self.occupied_tiles.iter()
    }

    pub fn is_occupied(&self, position: TileCoord) -> bool {
        self.occupied_tiles.contains(&position)
    }

    pub fn frontage_candidates(&self) -> &[RoadFootprintFrontage] {
        &self.frontage
    }

    pub fn frontage_for_zone(
        &self,
        zone: ZoneKind,
    ) -> impl Iterator<Item = &RoadFootprintFrontage> {
        self.frontage
            .iter()
            .filter(move |contact| contact.allows(zone))
    }
}

fn side_widths_mm(profile: &RoadProfile) -> Result<(u32, u32), RoadFootprintError> {
    let cross_section = profile.cross_section;
    let motor = cross_section
        .motor_carriageway_width(profile.lanes)
        .ok_or(RoadFootprintError::InvalidProfile)?;
    let tram = cross_section
        .tram_way_width(profile.transit)
        .ok_or(RoadFootprintError::InvalidProfile)?;
    let shared = motor
        .checked_add(tram)
        .and_then(|value| value.checked_add(cross_section.pedestrian_path_width_mm))
        .and_then(|value| value.checked_add(cross_section.median_mm))
        .ok_or(RoadFootprintError::ArithmeticOverflow)?;
    let shared_left = shared / 2;
    let shared_right = shared - shared_left;

    let left = [
        shared_left,
        cross_section.sidewalk_left_mm,
        cross_section.parking_left_mm,
        cross_section.bike_left_mm,
        cross_section.shoulder_left_mm,
        cross_section.verge_left_mm,
    ]
    .into_iter()
    .try_fold(0_u32, u32::checked_add)
    .ok_or(RoadFootprintError::ArithmeticOverflow)?;
    let right = [
        shared_right,
        cross_section.sidewalk_right_mm,
        cross_section.parking_right_mm,
        cross_section.bike_right_mm,
        cross_section.shoulder_right_mm,
        cross_section.verge_right_mm,
    ]
    .into_iter()
    .try_fold(0_u32, u32::checked_add)
    .ok_or(RoadFootprintError::ArithmeticOverflow)?;
    // A valid asymmetric profile may intentionally omit one roadside component.
    // The conservative envelope uses max(left, right), while these exact side widths
    // remain available to frontage and profile consumers.
    Ok((left, right))
}

fn candidate_tile_bounds(
    start: RoadPoint,
    end: RoadPoint,
    expansion: i128,
) -> Result<(i32, i32, i32, i32), RoadFootprintError> {
    let min_x = i128::from(start.x().min(end.x()))
        .checked_sub(expansion)
        .ok_or(RoadFootprintError::ArithmeticOverflow)?;
    let max_x = i128::from(start.x().max(end.x()))
        .checked_add(expansion)
        .ok_or(RoadFootprintError::ArithmeticOverflow)?;
    let min_y = i128::from(start.y().min(end.y()))
        .checked_sub(expansion)
        .ok_or(RoadFootprintError::ArithmeticOverflow)?;
    let max_y = i128::from(start.y().max(end.y()))
        .checked_add(expansion)
        .ok_or(RoadFootprintError::ArithmeticOverflow)?;

    let min_tile_x = ceil_div_euclid(min_x, TILE_QUANTA).max(i128::from(i32::MIN));
    let max_tile_x = max_x.div_euclid(TILE_QUANTA).min(i128::from(i32::MAX));
    let min_tile_y = ceil_div_euclid(min_y, TILE_QUANTA).max(i128::from(i32::MIN));
    let max_tile_y = max_y.div_euclid(TILE_QUANTA).min(i128::from(i32::MAX));

    if min_tile_x > max_tile_x || min_tile_y > max_tile_y {
        return Err(RoadFootprintError::CoordinateOutOfRange);
    }
    Ok((
        i32::try_from(min_tile_x).map_err(|_| RoadFootprintError::CoordinateOutOfRange)?,
        i32::try_from(max_tile_x).map_err(|_| RoadFootprintError::CoordinateOutOfRange)?,
        i32::try_from(min_tile_y).map_err(|_| RoadFootprintError::CoordinateOutOfRange)?,
        i32::try_from(max_tile_y).map_err(|_| RoadFootprintError::CoordinateOutOfRange)?,
    ))
}

fn ceil_div_euclid(numerator: i128, denominator: i128) -> i128 {
    let quotient = numerator.div_euclid(denominator);
    if numerator.rem_euclid(denominator) == 0 {
        quotient
    } else {
        quotient + 1
    }
}

fn segment_intersects_expanded_tile(
    start: RoadPoint,
    end: RoadPoint,
    center_x: i128,
    center_y: i128,
    expansion: i128,
) -> bool {
    let min_x = center_x - expansion;
    let max_x = center_x + expansion;
    let min_y = center_y - expansion;
    let max_y = center_y + expansion;
    if point_in_rect(
        i128::from(start.x()),
        i128::from(start.y()),
        min_x,
        max_x,
        min_y,
        max_y,
    ) || point_in_rect(
        i128::from(end.x()),
        i128::from(end.y()),
        min_x,
        max_x,
        min_y,
        max_y,
    ) {
        return true;
    }

    let corners = [
        (min_x, min_y),
        (max_x, min_y),
        (max_x, max_y),
        (min_x, max_y),
    ];
    let first = (i128::from(start.x()), i128::from(start.y()));
    let second = (i128::from(end.x()), i128::from(end.y()));
    (0..4).any(|index| {
        segments_intersect_i128(first, second, corners[index], corners[(index + 1) % 4])
    })
}

fn point_in_rect(x: i128, y: i128, min_x: i128, max_x: i128, min_y: i128, max_y: i128) -> bool {
    (min_x..=max_x).contains(&x) && (min_y..=max_y).contains(&y)
}

fn orient_i128(first: (i128, i128), second: (i128, i128), third: (i128, i128)) -> i128 {
    (second.0 - first.0) * (third.1 - first.1) - (second.1 - first.1) * (third.0 - first.0)
}

fn on_segment_i128(point: (i128, i128), start: (i128, i128), end: (i128, i128)) -> bool {
    orient_i128(start, end, point) == 0
        && (start.0.min(end.0)..=start.0.max(end.0)).contains(&point.0)
        && (start.1.min(end.1)..=start.1.max(end.1)).contains(&point.1)
}

fn segments_intersect_i128(
    a: (i128, i128),
    b: (i128, i128),
    c: (i128, i128),
    d: (i128, i128),
) -> bool {
    let o1 = orient_i128(a, b, c);
    let o2 = orient_i128(a, b, d);
    let o3 = orient_i128(c, d, a);
    let o4 = orient_i128(c, d, b);
    (o1 == 0 && on_segment_i128(c, a, b))
        || (o2 == 0 && on_segment_i128(d, a, b))
        || (o3 == 0 && on_segment_i128(a, c, d))
        || (o4 == 0 && on_segment_i128(b, c, d))
        || ((o1 < 0) != (o2 < 0) && (o3 < 0) != (o4 < 0))
}

fn cardinal_neighbors(position: TileCoord) -> [Option<TileCoord>; 4] {
    [
        position
            .x
            .checked_sub(1)
            .map(|x| TileCoord { x, y: position.y }),
        position
            .x
            .checked_add(1)
            .map(|x| TileCoord { x, y: position.y }),
        position
            .y
            .checked_sub(1)
            .map(|y| TileCoord { x: position.x, y }),
        position
            .y
            .checked_add(1)
            .map(|y| TileCoord { x: position.x, y }),
    ]
}

fn tile_center_quanta(position: TileCoord) -> (i128, i128) {
    (
        i128::from(position.x) * TILE_QUANTA,
        i128::from(position.y) * TILE_QUANTA,
    )
}

fn side_and_source_parameter(
    start: RoadPoint,
    end: RoadPoint,
    point_x: i128,
    point_y: i128,
    source_start: u32,
    source_end: u32,
) -> Result<Option<(RoadFootprintSide, u32)>, RoadFootprintError> {
    let dx = i128::from(end.x()) - i128::from(start.x());
    let dy = i128::from(end.y()) - i128::from(start.y());
    let px = point_x - i128::from(start.x());
    let py = point_y - i128::from(start.y());
    let length_squared = dx
        .checked_mul(dx)
        .and_then(|value| {
            dy.checked_mul(dy)
                .and_then(|other| value.checked_add(other))
        })
        .ok_or(RoadFootprintError::ArithmeticOverflow)?;
    if length_squared == 0 {
        return Err(RoadFootprintError::InvalidCenterline);
    }

    let projection = px
        .checked_mul(dx)
        .and_then(|value| {
            py.checked_mul(dy)
                .and_then(|other| value.checked_add(other))
        })
        .ok_or(RoadFootprintError::ArithmeticOverflow)?;
    if projection < 0 || projection > length_squared {
        return Ok(None);
    }

    let cross = dx
        .checked_mul(py)
        .and_then(|value| {
            dy.checked_mul(px)
                .and_then(|other| value.checked_sub(other))
        })
        .ok_or(RoadFootprintError::ArithmeticOverflow)?;
    if cross == 0 {
        return Ok(None);
    }

    let parameter_delta = i128::from(source_end) - i128::from(source_start);
    let scaled = parameter_delta
        .checked_mul(projection)
        .and_then(|value| value.checked_add(i128::from(source_start) * length_squared))
        .ok_or(RoadFootprintError::ArithmeticOverflow)?;
    let source_parameter = u32::try_from(round_div_ties_even_i128(scaled, length_squared)?)
        .map_err(|_| RoadFootprintError::ArithmeticOverflow)?;
    let side = if cross > 0 {
        RoadFootprintSide::Left
    } else {
        RoadFootprintSide::Right
    };
    Ok(Some((side, source_parameter)))
}

fn round_div_ties_even_i128(
    numerator: i128,
    denominator: i128,
) -> Result<i128, RoadFootprintError> {
    if denominator <= 0 {
        return Err(RoadFootprintError::ArithmeticOverflow);
    }
    let quotient = numerator / denominator;
    let remainder = numerator % denominator;
    let twice_remainder = remainder
        .checked_abs()
        .and_then(|value| value.checked_mul(2))
        .ok_or(RoadFootprintError::ArithmeticOverflow)?;
    Ok(match twice_remainder.cmp(&denominator) {
        std::cmp::Ordering::Less => quotient,
        std::cmp::Ordering::Greater => quotient + remainder.signum(),
        std::cmp::Ordering::Equal if quotient % 2 == 0 => quotient,
        std::cmp::Ordering::Equal => quotient + remainder.signum(),
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::RoadProfileCatalog;

    fn point(x: i64, y: i64) -> RoadPoint {
        RoadPoint::new(x, y).unwrap()
    }

    fn profile(id: RoadProfileId) -> &'static RoadProfile {
        RoadProfileCatalog::builtin().get(id).unwrap()
    }

    #[test]
    fn estimated_footprint_work_matches_the_built_candidate_counter() {
        let centerline = RoadPolyline::new(vec![point(0, 0), point(4 * 256, 0)]).unwrap();
        let profile = profile(crate::profile_ids::SMALL_TWO_LANE_TWO_WAY);
        let tile_size = TileSizeMillimeters::new(16_000).unwrap();
        let estimated =
            RoadFootprint::estimated_candidate_tiles(profile, &centerline, tile_size).unwrap();
        let built = RoadFootprint::build(
            RoadSegmentId::new(1).unwrap(),
            profile,
            &centerline,
            tile_size,
        )
        .unwrap();
        assert_eq!(estimated, built.candidate_tiles_tested());
    }

    #[test]
    fn malformed_serde_tile_sizes_cannot_bypass_validation() {
        assert!(serde_json::from_str::<TileSizeMillimeters>("0").is_err());
        assert!(serde_json::from_str::<TileSizeMillimeters>("1000000001").is_err());
        assert_eq!(
            serde_json::from_str::<TileSizeMillimeters>("16000")
                .unwrap()
                .get(),
            16_000
        );
    }

    #[test]
    fn tile_size_conversion_is_deterministic_and_rejects_invalid_values() {
        assert_eq!(
            TileSizeMillimeters::from_meters_f32(16.0).unwrap().get(),
            16_000
        );
        assert_eq!(
            TileSizeMillimeters::from_meters_f32(0.1).unwrap().get(),
            100
        );
        assert_eq!(
            TileSizeMillimeters::from_meters_f32(0.0),
            Err(RoadFootprintError::InvalidTileSize)
        );
        assert_eq!(
            TileSizeMillimeters::from_meters_f32(f32::NAN),
            Err(RoadFootprintError::InvalidTileSize)
        );
    }

    #[test]
    fn asymmetric_profile_with_zero_width_side_has_consistent_footprint_estimate() {
        let mut one_sided = *profile(crate::profile_ids::PEDESTRIAN_STREET);
        one_sided.cross_section.sidewalk_right_mm = 0;
        one_sided.cross_section.total_width_mm = one_sided
            .cross_section
            .component_sum(one_sided.lanes, one_sided.transit)
            .unwrap();
        assert!(one_sided.validate().is_ok());

        let centerline = RoadPolyline::new(vec![point(0, 0), point(4 * 256, 0)]).unwrap();
        let tile_size = TileSizeMillimeters::new(16_000).unwrap();
        let estimated =
            RoadFootprint::estimated_candidate_tiles(&one_sided, &centerline, tile_size).unwrap();
        let built = RoadFootprint::build(
            RoadSegmentId::new(1).unwrap(),
            &one_sided,
            &centerline,
            tile_size,
        )
        .unwrap();

        assert_eq!(built.right_width_mm(), 0);
        assert!(built.left_width_mm() > 0);
        assert_eq!(estimated, built.candidate_tiles_tested());
    }

    #[test]
    fn straight_local_footprint_has_side_frontage_but_not_endcap_frontage() {
        let centerline = RoadPolyline::new(vec![point(0, 0), point(4 * 256, 0)]).unwrap();
        let footprint = RoadFootprint::build(
            RoadSegmentId::new(1).unwrap(),
            profile(crate::profile_ids::SMALL_TWO_LANE_TWO_WAY),
            &centerline,
            TileSizeMillimeters::new(16_000).unwrap(),
        )
        .unwrap();

        assert!(footprint.is_occupied(TileCoord { x: 2, y: 0 }));
        assert!(!footprint.is_occupied(TileCoord { x: 2, y: 1 }));
        assert!(
            footprint
                .frontage_for_zone(ZoneKind::Residential)
                .any(|item| {
                    item.position() == TileCoord { x: 2, y: 1 }
                        && item.side() == RoadFootprintSide::Left
                })
        );
        assert!(
            !footprint
                .frontage_for_zone(ZoneKind::Residential)
                .any(|item| {
                    item.position() == TileCoord { x: 5, y: 0 }
                        || item.position() == TileCoord { x: -1, y: 0 }
                })
        );
    }

    #[test]
    fn footprint_frontage_never_targets_tiles_occupied_by_another_segment_arm() {
        let centerline = RoadPolyline::new(vec![
            point(0, 0),
            point(2 * 256, 0),
            point(2 * 256, 2 * 256),
        ])
        .unwrap();
        let footprint = RoadFootprint::build(
            RoadSegmentId::new(1).unwrap(),
            profile(crate::profile_ids::SMALL_TWO_LANE_TWO_WAY),
            &centerline,
            TileSizeMillimeters::new(16_000).unwrap(),
        )
        .unwrap();

        let junction_arm_tile = TileCoord { x: 2, y: 1 };
        assert!(footprint.is_occupied(junction_arm_tile));
        assert!(
            !footprint
                .frontage_for_zone(ZoneKind::Residential)
                .any(|contact| contact.position() == junction_arm_tile)
        );
    }

    #[test]
    fn wider_profiles_occupy_at_least_as_many_tiles_as_small_local_roads() {
        let centerline = RoadPolyline::new(vec![point(0, 0), point(8 * 256, 0)]).unwrap();
        let small = RoadFootprint::build(
            RoadSegmentId::new(1).unwrap(),
            profile(crate::profile_ids::SMALL_TWO_LANE_TWO_WAY),
            &centerline,
            TileSizeMillimeters::new(16_000).unwrap(),
        )
        .unwrap();
        let large = RoadFootprint::build(
            RoadSegmentId::new(2).unwrap(),
            profile(crate::profile_ids::LARGE_SIX_LANE_TWO_WAY),
            &centerline,
            TileSizeMillimeters::new(16_000).unwrap(),
        )
        .unwrap();
        assert!(large.occupied_tiles.len() >= small.occupied_tiles.len());
    }

    #[test]
    fn profiles_without_frontage_never_produce_frontage_candidates() {
        let centerline = RoadPolyline::new(vec![point(0, 0), point(4 * 256, 0)]).unwrap();
        let footprint = RoadFootprint::build(
            RoadSegmentId::new(1).unwrap(),
            profile(crate::profile_ids::HIGHWAY_TWO_LANE),
            &centerline,
            TileSizeMillimeters::new(16_000).unwrap(),
        )
        .unwrap();
        assert!(
            footprint
                .frontage_for_zone(ZoneKind::Residential)
                .next()
                .is_none()
        );
    }

    #[test]
    fn footprint_handles_negative_coordinates_and_chunk_boundaries() {
        let centerline = RoadPolyline::new(vec![
            point(-17 * 256, -16 * 256),
            point(17 * 256, -16 * 256),
        ])
        .unwrap();
        let footprint = RoadFootprint::build(
            RoadSegmentId::new(1).unwrap(),
            profile(crate::profile_ids::SMALL_TWO_LANE_TWO_WAY),
            &centerline,
            TileSizeMillimeters::new(16_000).unwrap(),
        )
        .unwrap();
        assert!(footprint.is_occupied(TileCoord { x: -16, y: -16 }));
        assert!(footprint.is_occupied(TileCoord { x: 16, y: -16 }));
        assert!(
            footprint
                .frontage_for_zone(ZoneKind::Residential)
                .any(|item| item.position() == TileCoord { x: 0, y: -15 })
        );
    }

    #[test]
    fn footprint_work_is_bounded_before_candidate_enumeration() {
        let centerline = RoadPolyline::new(vec![point(0, 0), point(100_000 * 256, 0)]).unwrap();
        assert_eq!(
            RoadFootprint::build(
                RoadSegmentId::new(1).unwrap(),
                profile(crate::profile_ids::SMALL_TWO_LANE_TWO_WAY),
                &centerline,
                TileSizeMillimeters::new(16_000).unwrap(),
            ),
            Err(RoadFootprintError::TooManyCandidates)
        );
    }
}
