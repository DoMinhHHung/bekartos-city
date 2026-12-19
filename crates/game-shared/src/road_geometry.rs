use serde::{Deserialize, Deserializer, Serialize, de};

use crate::TileCoord;

pub const ROAD_GEOMETRY_QUANTA_PER_TILE: i64 = 256;
pub const DEFAULT_ROAD_FLATNESS_TOLERANCE_QUANTA: u32 = 4;
pub const DEFAULT_ROAD_MAX_CHORD_LENGTH_QUANTA: u64 = 64;
pub const DEFAULT_ROAD_MAX_SUBDIVISION_DEPTH: u8 = 16;
pub const DEFAULT_ROAD_MAX_POLYLINE_POINTS: usize = 4_096;

const MAX_FLATNESS_TOLERANCE_QUANTA: u32 = 1_000_000;
const MAX_CHORD_LENGTH_QUANTA: u64 = 1_000_000_000;
const MAX_SUBDIVISION_DEPTH: u8 = 16;
const MAX_POLYLINE_POINTS: usize = (1 << MAX_SUBDIVISION_DEPTH) + 1;
const MIN_TILE_COORD_QUANTA: i64 = i32::MIN as i64 * ROAD_GEOMETRY_QUANTA_PER_TILE;
const MAX_TILE_COORD_QUANTA: i64 = i32::MAX as i64 * ROAD_GEOMETRY_QUANTA_PER_TILE;

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize)]
pub struct RoadPoint {
    x: i64,
    y: i64,
}

#[derive(Deserialize)]
struct RoadPointRepr {
    x: i64,
    y: i64,
}

impl<'de> Deserialize<'de> for RoadPoint {
    fn deserialize<D>(deserializer: D) -> Result<Self, D::Error>
    where
        D: Deserializer<'de>,
    {
        let point = RoadPointRepr::deserialize(deserializer)?;
        Self::new(point.x, point.y).map_err(de::Error::custom)
    }
}

impl RoadPoint {
    pub fn new(x: i64, y: i64) -> Result<Self, RoadGeometryError> {
        if !(MIN_TILE_COORD_QUANTA..=MAX_TILE_COORD_QUANTA).contains(&x)
            || !(MIN_TILE_COORD_QUANTA..=MAX_TILE_COORD_QUANTA).contains(&y)
        {
            return Err(RoadGeometryError::CoordinateOutOfRange);
        }
        Ok(Self { x, y })
    }

    pub fn from_tile(tile: TileCoord) -> Self {
        Self {
            x: i64::from(tile.x) * ROAD_GEOMETRY_QUANTA_PER_TILE,
            y: i64::from(tile.y) * ROAD_GEOMETRY_QUANTA_PER_TILE,
        }
    }

    pub const fn x(self) -> i64 {
        self.x
    }

    pub const fn y(self) -> i64 {
        self.y
    }

    pub fn to_tile_coord(self) -> Result<TileCoord, RoadGeometryError> {
        if self.x.rem_euclid(ROAD_GEOMETRY_QUANTA_PER_TILE) != 0
            || self.y.rem_euclid(ROAD_GEOMETRY_QUANTA_PER_TILE) != 0
        {
            return Err(RoadGeometryError::NotTileAligned);
        }
        let x = i32::try_from(self.x / ROAD_GEOMETRY_QUANTA_PER_TILE)
            .map_err(|_| RoadGeometryError::CoordinateOutOfRange)?;
        let y = i32::try_from(self.y / ROAD_GEOMETRY_QUANTA_PER_TILE)
            .map_err(|_| RoadGeometryError::CoordinateOutOfRange)?;
        Ok(TileCoord { x, y })
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum RoadGeometryError {
    CoordinateOutOfRange,
    NotTileAligned,
    DegenerateCurve,
    InvalidPolyline,
    InvalidFlattenOptions,
    SamplingLimitExceeded,
    ArithmeticOverflow,
    IntersectionWorkLimitExceeded,
    CollinearOverlap,
    NonQuantizedIntersection,
}

impl std::fmt::Display for RoadGeometryError {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(formatter, "{self:?}")
    }
}

impl std::error::Error for RoadGeometryError {}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct RoadFlattenOptions {
    flatness_tolerance_quanta: u32,
    max_chord_length_quanta: u64,
    max_subdivision_depth: u8,
    max_polyline_points: usize,
}

impl Default for RoadFlattenOptions {
    fn default() -> Self {
        Self {
            flatness_tolerance_quanta: DEFAULT_ROAD_FLATNESS_TOLERANCE_QUANTA,
            max_chord_length_quanta: DEFAULT_ROAD_MAX_CHORD_LENGTH_QUANTA,
            max_subdivision_depth: DEFAULT_ROAD_MAX_SUBDIVISION_DEPTH,
            max_polyline_points: DEFAULT_ROAD_MAX_POLYLINE_POINTS,
        }
    }
}

impl RoadFlattenOptions {
    pub fn new(
        flatness_tolerance_quanta: u32,
        max_chord_length_quanta: u64,
        max_subdivision_depth: u8,
        max_polyline_points: usize,
    ) -> Result<Self, RoadGeometryError> {
        if flatness_tolerance_quanta == 0
            || flatness_tolerance_quanta > MAX_FLATNESS_TOLERANCE_QUANTA
            || max_chord_length_quanta == 0
            || max_chord_length_quanta > MAX_CHORD_LENGTH_QUANTA
            || max_subdivision_depth == 0
            || max_subdivision_depth > MAX_SUBDIVISION_DEPTH
            || !(2..=MAX_POLYLINE_POINTS).contains(&max_polyline_points)
        {
            return Err(RoadGeometryError::InvalidFlattenOptions);
        }
        Ok(Self {
            flatness_tolerance_quanta,
            max_chord_length_quanta,
            max_subdivision_depth,
            max_polyline_points,
        })
    }

    pub const fn flatness_tolerance_quanta(self) -> u32 {
        self.flatness_tolerance_quanta
    }

    pub const fn max_chord_length_quanta(self) -> u64 {
        self.max_chord_length_quanta
    }

    pub const fn max_subdivision_depth(self) -> u8 {
        self.max_subdivision_depth
    }

    pub const fn max_polyline_points(self) -> usize {
        self.max_polyline_points
    }

    fn is_valid(self) -> bool {
        self.flatness_tolerance_quanta > 0
            && self.flatness_tolerance_quanta <= MAX_FLATNESS_TOLERANCE_QUANTA
            && self.max_chord_length_quanta > 0
            && self.max_chord_length_quanta <= MAX_CHORD_LENGTH_QUANTA
            && self.max_subdivision_depth > 0
            && self.max_subdivision_depth <= MAX_SUBDIVISION_DEPTH
            && (2..=MAX_POLYLINE_POINTS).contains(&self.max_polyline_points)
    }
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
enum RoadCurveKind {
    Line {
        start: RoadPoint,
        end: RoadPoint,
    },
    Quadratic {
        start: RoadPoint,
        control: RoadPoint,
        end: RoadPoint,
    },
    Cubic {
        start: RoadPoint,
        control1: RoadPoint,
        control2: RoadPoint,
        end: RoadPoint,
    },
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct RoadCurve {
    kind: RoadCurveKind,
}

impl RoadCurve {
    pub const fn is_line(&self) -> bool {
        matches!(&self.kind, RoadCurveKind::Line { .. })
    }

    pub fn line(start: RoadPoint, end: RoadPoint) -> Result<Self, RoadGeometryError> {
        if start == end {
            return Err(RoadGeometryError::DegenerateCurve);
        }
        Ok(Self {
            kind: RoadCurveKind::Line { start, end },
        })
    }

    pub fn quadratic(
        start: RoadPoint,
        control: RoadPoint,
        end: RoadPoint,
    ) -> Result<Self, RoadGeometryError> {
        if start == control && control == end {
            return Err(RoadGeometryError::DegenerateCurve);
        }
        Ok(Self {
            kind: RoadCurveKind::Quadratic {
                start,
                control,
                end,
            },
        })
    }

    pub fn cubic(
        start: RoadPoint,
        control1: RoadPoint,
        control2: RoadPoint,
        end: RoadPoint,
    ) -> Result<Self, RoadGeometryError> {
        if start == control1 && control1 == control2 && control2 == end {
            return Err(RoadGeometryError::DegenerateCurve);
        }
        Ok(Self {
            kind: RoadCurveKind::Cubic {
                start,
                control1,
                control2,
                end,
            },
        })
    }

    pub fn start(&self) -> RoadPoint {
        match &self.kind {
            RoadCurveKind::Line { start, .. }
            | RoadCurveKind::Quadratic { start, .. }
            | RoadCurveKind::Cubic { start, .. } => *start,
        }
    }

    pub fn end(&self) -> RoadPoint {
        match &self.kind {
            RoadCurveKind::Line { end, .. }
            | RoadCurveKind::Quadratic { end, .. }
            | RoadCurveKind::Cubic { end, .. } => *end,
        }
    }

    pub fn flatten(&self, options: RoadFlattenOptions) -> Result<RoadPolyline, RoadGeometryError> {
        if !options.is_valid() {
            return Err(RoadGeometryError::InvalidFlattenOptions);
        }
        let root = WorkingCurve::from(self);
        if root.is_degenerate() {
            return Err(RoadGeometryError::DegenerateCurve);
        }

        let mut points = Vec::with_capacity(options.max_polyline_points.min(64));
        let mut source_parameters = Vec::with_capacity(options.max_polyline_points.min(64));
        points.push(root.start().to_road_point(0)?);
        source_parameters.push(0);
        let mut pending = vec![(root, 0_u8)];

        while let Some((curve, depth)) = pending.pop() {
            if curve.is_flat_enough(options)? {
                let endpoint = curve.end().to_road_point(curve.shift())?;
                let source_parameter = curve.source_end();
                if points.last().copied() != Some(endpoint) {
                    if points.len() >= options.max_polyline_points {
                        return Err(RoadGeometryError::SamplingLimitExceeded);
                    }
                    points.push(endpoint);
                    source_parameters.push(source_parameter);
                } else if source_parameter == u32::MAX {
                    // Preserve the exact curve endpoint parameter when the final
                    // quantized point collapses onto an earlier emitted point.
                    if let Some(last_parameter) = source_parameters.last_mut() {
                        *last_parameter = source_parameter;
                    }
                } else if points.len() > 1 {
                    // Never overwrite the initial t=0 parameter when the first
                    // flattened leaf quantizes back onto the curve's start point.
                    if let Some(last_parameter) = source_parameters.last_mut() {
                        *last_parameter = source_parameter;
                    }
                }
                continue;
            }

            if depth >= options.max_subdivision_depth {
                return Err(RoadGeometryError::SamplingLimitExceeded);
            }
            let (left, right) = curve.split_half();
            pending.push((right, depth + 1));
            pending.push((left, depth + 1));
        }

        RoadPolyline::with_source_parameters(points, source_parameters)
    }
}

pub const MAX_ROAD_INTERSECTION_TEST_PAIRS: usize = 65_536;

#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct RoadPolyline {
    points: Vec<RoadPoint>,
    source_parameters: Vec<u32>,
}

#[derive(Deserialize)]
struct RoadPolylineRepr {
    points: Vec<RoadPoint>,
    source_parameters: Vec<u32>,
}

impl<'de> Deserialize<'de> for RoadPolyline {
    fn deserialize<D>(deserializer: D) -> Result<Self, D::Error>
    where
        D: Deserializer<'de>,
    {
        let value = RoadPolylineRepr::deserialize(deserializer)?;
        Self::with_source_parameters(value.points, value.source_parameters)
            .map_err(de::Error::custom)
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct RoadPolylineIntersection {
    point: RoadPoint,
    first_segment_index: usize,
    second_segment_index: usize,
    first_source_parameter: u32,
    second_source_parameter: u32,
}

impl RoadPolylineIntersection {
    pub const fn point(self) -> RoadPoint {
        self.point
    }

    pub const fn first_segment_index(self) -> usize {
        self.first_segment_index
    }

    pub const fn second_segment_index(self) -> usize {
        self.second_segment_index
    }

    pub const fn first_source_parameter(self) -> u32 {
        self.first_source_parameter
    }

    pub const fn second_source_parameter(self) -> u32 {
        self.second_source_parameter
    }
}

impl RoadPolyline {
    pub fn new(points: Vec<RoadPoint>) -> Result<Self, RoadGeometryError> {
        if points.len() < 2 || points.windows(2).any(|pair| pair[0] == pair[1]) {
            return Err(RoadGeometryError::InvalidPolyline);
        }
        let denominator = (points.len() - 1) as u128;
        let maximum = u128::from(u32::MAX);
        let source_parameters = (0..points.len())
            .map(|index| ((index as u128 * maximum) / denominator) as u32)
            .collect();
        Self::with_source_parameters(points, source_parameters)
    }

    pub fn with_source_parameters(
        points: Vec<RoadPoint>,
        source_parameters: Vec<u32>,
    ) -> Result<Self, RoadGeometryError> {
        if points.len() < 2
            || points.len() != source_parameters.len()
            || points.windows(2).any(|pair| pair[0] == pair[1])
            || source_parameters.windows(2).any(|pair| pair[0] >= pair[1])
        {
            return Err(RoadGeometryError::InvalidPolyline);
        }
        Ok(Self {
            points,
            source_parameters,
        })
    }

    pub fn points(&self) -> &[RoadPoint] {
        &self.points
    }

    pub fn source_parameters(&self) -> &[u32] {
        &self.source_parameters
    }

    pub fn length_quanta_ceil(&self) -> Result<u64, RoadGeometryError> {
        let mut total = 0_u128;
        for pair in self.points.windows(2) {
            let dx = i128::from(pair[1].x) - i128::from(pair[0].x);
            let dy = i128::from(pair[1].y) - i128::from(pair[0].y);
            let squared = dx
                .checked_mul(dx)
                .and_then(|x| dy.checked_mul(dy).and_then(|y| x.checked_add(y)))
                .ok_or(RoadGeometryError::ArithmeticOverflow)?;
            let squared =
                u128::try_from(squared).map_err(|_| RoadGeometryError::ArithmeticOverflow)?;
            let floor = integer_sqrt(squared);
            let length = if floor.checked_mul(floor) == Some(squared) {
                floor
            } else {
                floor
                    .checked_add(1)
                    .ok_or(RoadGeometryError::ArithmeticOverflow)?
            };
            total = total
                .checked_add(length)
                .ok_or(RoadGeometryError::ArithmeticOverflow)?;
        }
        u64::try_from(total).map_err(|_| RoadGeometryError::ArithmeticOverflow)
    }

    pub fn into_points(self) -> Vec<RoadPoint> {
        self.points
    }

    pub fn intersections(
        &self,
        other: &Self,
    ) -> Result<Vec<RoadPolylineIntersection>, RoadGeometryError> {
        self.intersections_with_quantization(other, false)
    }

    /// Returns continuous line crossings rounded to the nearest geometry quantum.
    /// Exact source parameters are retained so both incident segments split at the
    /// same quantized junction location.
    pub fn intersections_quantized(
        &self,
        other: &Self,
    ) -> Result<Vec<RoadPolylineIntersection>, RoadGeometryError> {
        self.intersections_with_quantization(other, true)
    }

    fn intersections_with_quantization(
        &self,
        other: &Self,
        allow_quantized_intersections: bool,
    ) -> Result<Vec<RoadPolylineIntersection>, RoadGeometryError> {
        let first_count = self.points.len() - 1;
        let second_count = other.points.len() - 1;
        let pair_count = first_count
            .checked_mul(second_count)
            .ok_or(RoadGeometryError::IntersectionWorkLimitExceeded)?;
        if pair_count > MAX_ROAD_INTERSECTION_TEST_PAIRS {
            return Err(RoadGeometryError::IntersectionWorkLimitExceeded);
        }
        let mut intersections = std::collections::BTreeMap::new();
        for first_index in 0..first_count {
            for second_index in 0..second_count {
                if let Some((point, first_t, second_t)) =
                    intersect_line_segments_with_quantization(
                        self.points[first_index],
                        self.points[first_index + 1],
                        other.points[second_index],
                        other.points[second_index + 1],
                        allow_quantized_intersections,
                    )?
                {
                    let first_source_parameter = interpolate_source_parameter(
                        self.source_parameters[first_index],
                        self.source_parameters[first_index + 1],
                        first_t.numerator,
                        first_t.denominator,
                    )?;
                    let second_source_parameter = interpolate_source_parameter(
                        other.source_parameters[second_index],
                        other.source_parameters[second_index + 1],
                        second_t.numerator,
                        second_t.denominator,
                    )?;
                    intersections
                        .entry(point)
                        .or_insert(RoadPolylineIntersection {
                            point,
                            first_segment_index: first_index,
                            second_segment_index: second_index,
                            first_source_parameter,
                            second_source_parameter,
                        });
                }
            }
        }
        Ok(intersections.into_values().collect())
    }

    pub fn has_near_contact(
        &self,
        other: &Self,
        maximum_distance_quanta: u32,
    ) -> Result<bool, RoadGeometryError> {
        let first_count = self.points.len() - 1;
        let second_count = other.points.len() - 1;
        let pair_count = first_count
            .checked_mul(second_count)
            .ok_or(RoadGeometryError::IntersectionWorkLimitExceeded)?;
        if pair_count > MAX_ROAD_INTERSECTION_TEST_PAIRS {
            return Err(RoadGeometryError::IntersectionWorkLimitExceeded);
        }
        let tolerance = i128::from(maximum_distance_quanta)
            .checked_add(2)
            .ok_or(RoadGeometryError::ArithmeticOverflow)?;

        for first_index in 0..first_count {
            let first_start = ScaledPoint::from_road_point(self.points[first_index]);
            let first_end = ScaledPoint::from_road_point(self.points[first_index + 1]);
            for second_index in 0..second_count {
                let second_start = ScaledPoint::from_road_point(other.points[second_index]);
                let second_end = ScaledPoint::from_road_point(other.points[second_index + 1]);
                if point_within_segment_distance(first_start, second_start, second_end, tolerance)?
                    || point_within_segment_distance(
                        first_end,
                        second_start,
                        second_end,
                        tolerance,
                    )?
                    || point_within_segment_distance(
                        second_start,
                        first_start,
                        first_end,
                        tolerance,
                    )?
                    || point_within_segment_distance(second_end, first_start, first_end, tolerance)?
                {
                    return Ok(true);
                }
            }
        }
        Ok(false)
    }

    pub fn intersections_allowing_collinear_overlaps(
        &self,
        other: &Self,
    ) -> Result<Vec<RoadPolylineIntersection>, RoadGeometryError> {
        let first_count = self.points.len() - 1;
        let second_count = other.points.len() - 1;
        let pair_count = first_count
            .checked_mul(second_count)
            .ok_or(RoadGeometryError::IntersectionWorkLimitExceeded)?;
        if pair_count > MAX_ROAD_INTERSECTION_TEST_PAIRS {
            return Err(RoadGeometryError::IntersectionWorkLimitExceeded);
        }

        let mut intersections = std::collections::BTreeMap::new();
        for first_index in 0..first_count {
            for second_index in 0..second_count {
                let intersection = match intersect_line_segments(
                    self.points[first_index],
                    self.points[first_index + 1],
                    other.points[second_index],
                    other.points[second_index + 1],
                ) {
                    Ok(value) => value,
                    Err(RoadGeometryError::CollinearOverlap) => continue,
                    Err(error) => return Err(error),
                };
                if let Some((point, first_t, second_t)) = intersection {
                    let first_source_parameter = interpolate_source_parameter(
                        self.source_parameters[first_index],
                        self.source_parameters[first_index + 1],
                        first_t.numerator,
                        first_t.denominator,
                    )?;
                    let second_source_parameter = interpolate_source_parameter(
                        other.source_parameters[second_index],
                        other.source_parameters[second_index + 1],
                        second_t.numerator,
                        second_t.denominator,
                    )?;
                    intersections
                        .entry(point)
                        .or_insert(RoadPolylineIntersection {
                            point,
                            first_segment_index: first_index,
                            second_segment_index: second_index,
                            first_source_parameter,
                            second_source_parameter,
                        });
                }
            }
        }
        Ok(intersections.into_values().collect())
    }

    pub fn has_near_contact_excluding_intersections(
        &self,
        other: &Self,
        maximum_distance_quanta: u32,
    ) -> Result<bool, RoadGeometryError> {
        self.has_near_contact_excluding_intersections_impl(other, maximum_distance_quanta, false)
    }

    pub fn has_near_contact_excluding_quantized_intersections(
        &self,
        other: &Self,
        maximum_distance_quanta: u32,
    ) -> Result<bool, RoadGeometryError> {
        self.has_near_contact_excluding_intersections_impl(other, maximum_distance_quanta, true)
    }

    fn has_near_contact_excluding_intersections_impl(
        &self,
        other: &Self,
        maximum_distance_quanta: u32,
        allow_quantized_intersections: bool,
    ) -> Result<bool, RoadGeometryError> {
        let first_count = self.points.len() - 1;
        let second_count = other.points.len() - 1;
        let pair_count = first_count
            .checked_mul(second_count)
            .ok_or(RoadGeometryError::IntersectionWorkLimitExceeded)?;
        if pair_count > MAX_ROAD_INTERSECTION_TEST_PAIRS {
            return Err(RoadGeometryError::IntersectionWorkLimitExceeded);
        }
        let tolerance = i128::from(maximum_distance_quanta)
            .checked_add(2)
            .ok_or(RoadGeometryError::ArithmeticOverflow)?;
        for first_index in 0..first_count {
            let first_start = self.points[first_index];
            let first_end = self.points[first_index + 1];
            for second_index in 0..second_count {
                let second_start = other.points[second_index];
                let second_end = other.points[second_index + 1];
                if intersect_line_segments_with_quantization(
                    first_start,
                    first_end,
                    second_start,
                    second_end,
                    allow_quantized_intersections,
                )?
                .is_some()
                {
                    continue;
                }
                let first_start = ScaledPoint::from_road_point(first_start);
                let first_end = ScaledPoint::from_road_point(first_end);
                let second_start = ScaledPoint::from_road_point(second_start);
                let second_end = ScaledPoint::from_road_point(second_end);
                if point_within_segment_distance(first_start, second_start, second_end, tolerance)?
                    || point_within_segment_distance(
                        first_end,
                        second_start,
                        second_end,
                        tolerance,
                    )?
                    || point_within_segment_distance(
                        second_start,
                        first_start,
                        first_end,
                        tolerance,
                    )?
                    || point_within_segment_distance(second_end, first_start, first_end, tolerance)?
                {
                    return Ok(true);
                }
            }
        }
        Ok(false)
    }

    pub fn has_near_contact_excluding_intersections_allowing_collinear_overlaps(
        &self,
        other: &Self,
        maximum_distance_quanta: u32,
    ) -> Result<bool, RoadGeometryError> {
        let first_count = self.points.len() - 1;
        let second_count = other.points.len() - 1;
        let pair_count = first_count
            .checked_mul(second_count)
            .ok_or(RoadGeometryError::IntersectionWorkLimitExceeded)?;
        if pair_count > MAX_ROAD_INTERSECTION_TEST_PAIRS {
            return Err(RoadGeometryError::IntersectionWorkLimitExceeded);
        }
        let tolerance = i128::from(maximum_distance_quanta)
            .checked_add(2)
            .ok_or(RoadGeometryError::ArithmeticOverflow)?;
        for first_index in 0..first_count {
            let first_start_point = self.points[first_index];
            let first_end_point = self.points[first_index + 1];
            for second_index in 0..second_count {
                let second_start_point = other.points[second_index];
                let second_end_point = other.points[second_index + 1];
                match intersect_line_segments(
                    first_start_point,
                    first_end_point,
                    second_start_point,
                    second_end_point,
                ) {
                    Ok(Some(_)) | Err(RoadGeometryError::CollinearOverlap) => continue,
                    Ok(None) => {}
                    Err(error) => return Err(error),
                }
                let first_start = ScaledPoint::from_road_point(first_start_point);
                let first_end = ScaledPoint::from_road_point(first_end_point);
                let second_start = ScaledPoint::from_road_point(second_start_point);
                let second_end = ScaledPoint::from_road_point(second_end_point);
                if point_within_segment_distance(first_start, second_start, second_end, tolerance)?
                    || point_within_segment_distance(
                        first_end,
                        second_start,
                        second_end,
                        tolerance,
                    )?
                    || point_within_segment_distance(
                        second_start,
                        first_start,
                        first_end,
                        tolerance,
                    )?
                    || point_within_segment_distance(second_end, first_start, first_end, tolerance)?
                {
                    return Ok(true);
                }
            }
        }
        Ok(false)
    }

    pub fn has_near_self_contact(
        &self,
        maximum_distance_quanta: u32,
    ) -> Result<bool, RoadGeometryError> {
        let count = self.points.len() - 1;
        let is_closed = self.points.first() == self.points.last();
        let pair_count = count
            .saturating_sub(1)
            .checked_mul(count.saturating_sub(2))
            .and_then(|value| value.checked_div(2))
            .ok_or(RoadGeometryError::IntersectionWorkLimitExceeded)?;
        if pair_count > MAX_ROAD_INTERSECTION_TEST_PAIRS {
            return Err(RoadGeometryError::IntersectionWorkLimitExceeded);
        }
        let tolerance = i128::from(maximum_distance_quanta)
            .checked_add(2)
            .ok_or(RoadGeometryError::ArithmeticOverflow)?;
        for first_index in 0..count {
            let first_start = ScaledPoint::from_road_point(self.points[first_index]);
            let first_end = ScaledPoint::from_road_point(self.points[first_index + 1]);
            for second_index in (first_index + 2)..count {
                if is_closed && first_index == 0 && second_index + 1 == count {
                    continue;
                }
                let second_start = ScaledPoint::from_road_point(self.points[second_index]);
                let second_end = ScaledPoint::from_road_point(self.points[second_index + 1]);
                if point_within_segment_distance(first_start, second_start, second_end, tolerance)?
                    || point_within_segment_distance(
                        first_end,
                        second_start,
                        second_end,
                        tolerance,
                    )?
                    || point_within_segment_distance(
                        second_start,
                        first_start,
                        first_end,
                        tolerance,
                    )?
                    || point_within_segment_distance(second_end, first_start, first_end, tolerance)?
                {
                    return Ok(true);
                }
            }
        }
        Ok(false)
    }

    pub fn self_intersections(&self) -> Result<Vec<RoadPoint>, RoadGeometryError> {
        let count = self.points.len() - 1;
        let pair_count = count
            .checked_mul(count.saturating_sub(1))
            .and_then(|value| value.checked_div(2))
            .ok_or(RoadGeometryError::IntersectionWorkLimitExceeded)?;
        if pair_count > MAX_ROAD_INTERSECTION_TEST_PAIRS {
            return Err(RoadGeometryError::IntersectionWorkLimitExceeded);
        }

        let mut intersections = std::collections::BTreeSet::new();
        let is_closed = self.points.first() == self.points.last();
        for first_index in 0..count {
            for second_index in (first_index + 1)..count {
                let closes_loop = is_closed && first_index == 0 && second_index + 1 == count;
                let adjacent = second_index == first_index + 1 || closes_loop;
                if let Some((point, _, _)) = intersect_line_segments(
                    self.points[first_index],
                    self.points[first_index + 1],
                    self.points[second_index],
                    self.points[second_index + 1],
                )? {
                    let expected_shared_endpoint = if closes_loop {
                        self.points.first().copied()
                    } else if second_index == first_index + 1 {
                        Some(self.points[second_index])
                    } else {
                        None
                    };
                    if adjacent && expected_shared_endpoint == Some(point) {
                        continue;
                    }
                    intersections.insert(point);
                }
            }
        }
        Ok(intersections.into_iter().collect())
    }
}

#[derive(Clone, Copy)]
struct ScaledPoint {
    x: i128,
    y: i128,
}

impl ScaledPoint {
    fn from_road_point(point: RoadPoint) -> Self {
        Self {
            x: i128::from(point.x),
            y: i128::from(point.y),
        }
    }

    fn scaled(self, factor: i128) -> Self {
        Self {
            x: self.x * factor,
            y: self.y * factor,
        }
    }

    fn add(self, other: Self) -> Self {
        Self {
            x: self.x + other.x,
            y: self.y + other.y,
        }
    }

    fn to_road_point(self, shift: u8) -> Result<RoadPoint, RoadGeometryError> {
        let denominator = 1_i128 << shift;
        let x = round_div_ties_even(self.x, denominator);
        let y = round_div_ties_even(self.y, denominator);
        RoadPoint::new(
            i64::try_from(x).map_err(|_| RoadGeometryError::CoordinateOutOfRange)?,
            i64::try_from(y).map_err(|_| RoadGeometryError::CoordinateOutOfRange)?,
        )
    }
}

#[derive(Clone)]
enum WorkingCurve {
    Line {
        points: [ScaledPoint; 2],
        shift: u8,
        source_start: u32,
        source_end: u32,
    },
    Quadratic {
        points: [ScaledPoint; 3],
        shift: u8,
        source_start: u32,
        source_end: u32,
    },
    Cubic {
        points: [ScaledPoint; 4],
        shift: u8,
        source_start: u32,
        source_end: u32,
    },
}

impl WorkingCurve {
    fn from(curve: &RoadCurve) -> Self {
        match &curve.kind {
            RoadCurveKind::Line { start, end } => Self::Line {
                points: [
                    ScaledPoint::from_road_point(*start),
                    ScaledPoint::from_road_point(*end),
                ],
                shift: 0,
                source_start: 0,
                source_end: u32::MAX,
            },
            RoadCurveKind::Quadratic {
                start,
                control,
                end,
            } => Self::Quadratic {
                points: [
                    ScaledPoint::from_road_point(*start),
                    ScaledPoint::from_road_point(*control),
                    ScaledPoint::from_road_point(*end),
                ],
                shift: 0,
                source_start: 0,
                source_end: u32::MAX,
            },
            RoadCurveKind::Cubic {
                start,
                control1,
                control2,
                end,
            } => Self::Cubic {
                points: [
                    ScaledPoint::from_road_point(*start),
                    ScaledPoint::from_road_point(*control1),
                    ScaledPoint::from_road_point(*control2),
                    ScaledPoint::from_road_point(*end),
                ],
                shift: 0,
                source_start: 0,
                source_end: u32::MAX,
            },
        }
    }

    fn source_end(&self) -> u32 {
        match self {
            Self::Line { source_end, .. }
            | Self::Quadratic { source_end, .. }
            | Self::Cubic { source_end, .. } => *source_end,
        }
    }

    fn shift(&self) -> u8 {
        match self {
            Self::Line { shift, .. }
            | Self::Quadratic { shift, .. }
            | Self::Cubic { shift, .. } => *shift,
        }
    }

    fn start(&self) -> ScaledPoint {
        match self {
            Self::Line { points, .. } => points[0],
            Self::Quadratic { points, .. } => points[0],
            Self::Cubic { points, .. } => points[0],
        }
    }

    fn end(&self) -> ScaledPoint {
        match self {
            Self::Line { points, .. } => points[1],
            Self::Quadratic { points, .. } => points[2],
            Self::Cubic { points, .. } => points[3],
        }
    }

    fn control_points(&self) -> &[ScaledPoint] {
        match self {
            Self::Line { .. } => &[],
            Self::Quadratic { points, .. } => &points[1..2],
            Self::Cubic { points, .. } => &points[1..3],
        }
    }

    fn is_degenerate(&self) -> bool {
        match self {
            Self::Line { points, .. } => points[0].x == points[1].x && points[0].y == points[1].y,
            Self::Quadratic { points, .. } => points
                .iter()
                .all(|point| point.x == points[0].x && point.y == points[0].y),
            Self::Cubic { points, .. } => points
                .iter()
                .all(|point| point.x == points[0].x && point.y == points[0].y),
        }
    }

    fn is_flat_enough(&self, options: RoadFlattenOptions) -> Result<bool, RoadGeometryError> {
        let shift = self.shift();
        let start = self.start().to_road_point(shift)?;
        let end = self.end().to_road_point(shift)?;
        let dx = i128::from(end.x) - i128::from(start.x);
        let dy = i128::from(end.y) - i128::from(start.y);
        let max_chord = i128::from(options.max_chord_length_quanta);
        if dx * dx + dy * dy > max_chord * max_chord {
            return Ok(false);
        }

        let scale = 1_i128 << shift;
        let scaled_start = ScaledPoint {
            x: i128::from(start.x) * scale,
            y: i128::from(start.y) * scale,
        };
        let scaled_end = ScaledPoint {
            x: i128::from(end.x) * scale,
            y: i128::from(end.y) * scale,
        };
        let tolerance = i128::from(options.flatness_tolerance_quanta) * scale;
        for control in self.control_points() {
            if !point_within_segment_distance(*control, scaled_start, scaled_end, tolerance)? {
                return Ok(false);
            }
        }
        Ok(true)
    }

    fn split_half(&self) -> (Self, Self) {
        match self {
            Self::Line {
                points,
                shift,
                source_start,
                source_end,
            } => {
                let middle = points[0].add(points[1]);
                let next_shift = shift + 1;
                let source_middle = source_start + (source_end - source_start) / 2;
                (
                    Self::Line {
                        points: [points[0].scaled(2), middle],
                        shift: next_shift,
                        source_start: *source_start,
                        source_end: source_middle,
                    },
                    Self::Line {
                        points: [middle, points[1].scaled(2)],
                        shift: next_shift,
                        source_start: source_middle,
                        source_end: *source_end,
                    },
                )
            }
            Self::Quadratic {
                points,
                shift,
                source_start,
                source_end,
            } => {
                let [start, control, end] = *points;
                let middle = start.add(control.scaled(2)).add(end);
                let left_control = start.add(control).scaled(2);
                let right_control = control.add(end).scaled(2);
                let next_shift = shift + 2;
                let source_middle = source_start + (source_end - source_start) / 2;
                (
                    Self::Quadratic {
                        points: [start.scaled(4), left_control, middle],
                        shift: next_shift,
                        source_start: *source_start,
                        source_end: source_middle,
                    },
                    Self::Quadratic {
                        points: [middle, right_control, end.scaled(4)],
                        shift: next_shift,
                        source_start: source_middle,
                        source_end: *source_end,
                    },
                )
            }
            Self::Cubic {
                points,
                shift,
                source_start,
                source_end,
            } => {
                let [start, control1, control2, end] = *points;
                let first = start.add(control1).scaled(4);
                let second = start.add(control1.scaled(2)).add(control2).scaled(2);
                let middle = start
                    .add(control1.scaled(3))
                    .add(control2.scaled(3))
                    .add(end);
                let second_right = control1.add(control2.scaled(2)).add(end).scaled(2);
                let first_right = control2.add(end).scaled(4);
                let next_shift = shift + 3;
                let source_middle = source_start + (source_end - source_start) / 2;
                (
                    Self::Cubic {
                        points: [start.scaled(8), first, second, middle],
                        shift: next_shift,
                        source_start: *source_start,
                        source_end: source_middle,
                    },
                    Self::Cubic {
                        points: [middle, second_right, first_right, end.scaled(8)],
                        shift: next_shift,
                        source_start: source_middle,
                        source_end: *source_end,
                    },
                )
            }
        }
    }
}

#[derive(Clone, Copy)]
struct SegmentParameter {
    numerator: i128,
    denominator: i128,
}

fn cross(first: (i128, i128), second: (i128, i128)) -> i128 {
    first.0 * second.1 - first.1 * second.0
}

fn subtract_points(first: RoadPoint, second: RoadPoint) -> (i128, i128) {
    (
        i128::from(first.x) - i128::from(second.x),
        i128::from(first.y) - i128::from(second.y),
    )
}

fn point_on_segment(point: RoadPoint, start: RoadPoint, end: RoadPoint) -> bool {
    let direction = subtract_points(end, start);
    let offset = subtract_points(point, start);
    let projection = offset.0 * direction.0 + offset.1 * direction.1;
    cross(direction, offset) == 0
        && projection >= 0
        && projection <= direction.0 * direction.0 + direction.1 * direction.1
}

fn parameter_for_point(point: RoadPoint, start: RoadPoint, end: RoadPoint) -> SegmentParameter {
    let delta = subtract_points(end, start);
    let offset = subtract_points(point, start);
    let (mut numerator, mut denominator) = if delta.0.abs() >= delta.1.abs() {
        (offset.0, delta.0)
    } else {
        (offset.1, delta.1)
    };
    if denominator < 0 {
        numerator = -numerator;
        denominator = -denominator;
    }
    SegmentParameter {
        numerator,
        denominator,
    }
}

fn interpolate_source_parameter(
    start: u32,
    end: u32,
    numerator: i128,
    denominator: i128,
) -> Result<u32, RoadGeometryError> {
    if denominator <= 0 || numerator < 0 || numerator > denominator {
        return Err(RoadGeometryError::ArithmeticOverflow);
    }
    let delta = i128::from(end) - i128::from(start);
    let scaled = delta
        .checked_mul(numerator)
        .and_then(|value| value.checked_add(i128::from(start) * denominator))
        .ok_or(RoadGeometryError::ArithmeticOverflow)?;
    u32::try_from(round_div_ties_even(scaled, denominator))
        .map_err(|_| RoadGeometryError::ArithmeticOverflow)
}

fn intersect_line_segments(
    first_start: RoadPoint,
    first_end: RoadPoint,
    second_start: RoadPoint,
    second_end: RoadPoint,
) -> Result<Option<(RoadPoint, SegmentParameter, SegmentParameter)>, RoadGeometryError> {
    intersect_line_segments_with_quantization(first_start, first_end, second_start, second_end, false)
}

fn intersect_line_segments_with_quantization(
    first_start: RoadPoint,
    first_end: RoadPoint,
    second_start: RoadPoint,
    second_end: RoadPoint,
    allow_quantized_intersections: bool,
) -> Result<Option<(RoadPoint, SegmentParameter, SegmentParameter)>, RoadGeometryError> {
    let first_direction = subtract_points(first_end, first_start);
    let second_direction = subtract_points(second_end, second_start);
    let offset = subtract_points(second_start, first_start);
    let denominator = cross(first_direction, second_direction);
    let first_numerator = cross(offset, second_direction);
    let second_numerator = cross(offset, first_direction);

    if denominator == 0 {
        if cross(offset, first_direction) != 0 {
            return Ok(None);
        }
        let mut candidates = Vec::new();
        for candidate in [first_start, first_end, second_start, second_end] {
            if point_on_segment(candidate, first_start, first_end)
                && point_on_segment(candidate, second_start, second_end)
                && !candidates.contains(&candidate)
            {
                candidates.push(candidate);
            }
        }
        match candidates.as_slice() {
            [] => Ok(None),
            [point] => Ok(Some((
                *point,
                parameter_for_point(*point, first_start, first_end),
                parameter_for_point(*point, second_start, second_end),
            ))),
            _ => Err(RoadGeometryError::CollinearOverlap),
        }
    } else {
        let (denominator, first_numerator, second_numerator) = if denominator < 0 {
            (-denominator, -first_numerator, -second_numerator)
        } else {
            (denominator, first_numerator, second_numerator)
        };
        if first_numerator < 0
            || first_numerator > denominator
            || second_numerator < 0
            || second_numerator > denominator
        {
            return Ok(None);
        }
        let x_numerator = i128::from(first_start.x)
            .checked_mul(denominator)
            .and_then(|value| value.checked_add(first_direction.0 * first_numerator))
            .ok_or(RoadGeometryError::ArithmeticOverflow)?;
        let y_numerator = i128::from(first_start.y)
            .checked_mul(denominator)
            .and_then(|value| value.checked_add(first_direction.1 * first_numerator))
            .ok_or(RoadGeometryError::ArithmeticOverflow)?;
        if !allow_quantized_intersections
            && (x_numerator.rem_euclid(denominator) != 0
                || y_numerator.rem_euclid(denominator) != 0)
        {
            return Err(RoadGeometryError::NonQuantizedIntersection);
        }
        let point = RoadPoint::new(
            i64::try_from(round_div_ties_even(x_numerator, denominator))
                .map_err(|_| RoadGeometryError::CoordinateOutOfRange)?,
            i64::try_from(round_div_ties_even(y_numerator, denominator))
                .map_err(|_| RoadGeometryError::CoordinateOutOfRange)?,
        )?;
        Ok(Some((
            point,
            SegmentParameter {
                numerator: first_numerator,
                denominator,
            },
            SegmentParameter {
                numerator: second_numerator,
                denominator,
            },
        )))
    }
}

fn point_within_segment_distance(
    point: ScaledPoint,
    start: ScaledPoint,
    end: ScaledPoint,
    tolerance: i128,
) -> Result<bool, RoadGeometryError> {
    let dx = end
        .x
        .checked_sub(start.x)
        .ok_or(RoadGeometryError::ArithmeticOverflow)?;
    let dy = end
        .y
        .checked_sub(start.y)
        .ok_or(RoadGeometryError::ArithmeticOverflow)?;
    let px = point
        .x
        .checked_sub(start.x)
        .ok_or(RoadGeometryError::ArithmeticOverflow)?;
    let py = point
        .y
        .checked_sub(start.y)
        .ok_or(RoadGeometryError::ArithmeticOverflow)?;
    let length_squared = squared_distance(dx, dy)?;
    let tolerance_squared = tolerance
        .checked_mul(tolerance)
        .ok_or(RoadGeometryError::ArithmeticOverflow)?;

    if length_squared == 0 {
        return Ok(squared_distance(px, py)? <= tolerance_squared);
    }

    let projection = px
        .checked_mul(dx)
        .and_then(|x| py.checked_mul(dy).and_then(|y| x.checked_add(y)))
        .ok_or(RoadGeometryError::ArithmeticOverflow)?;
    if projection <= 0 {
        return Ok(squared_distance(px, py)? <= tolerance_squared);
    }
    if projection >= length_squared {
        let ex = point
            .x
            .checked_sub(end.x)
            .ok_or(RoadGeometryError::ArithmeticOverflow)?;
        let ey = point
            .y
            .checked_sub(end.y)
            .ok_or(RoadGeometryError::ArithmeticOverflow)?;
        return Ok(squared_distance(ex, ey)? <= tolerance_squared);
    }

    let cross = dx
        .checked_mul(py)
        .and_then(|x| dy.checked_mul(px).and_then(|y| x.checked_sub(y)))
        .and_then(i128::checked_abs)
        .ok_or(RoadGeometryError::ArithmeticOverflow)?;
    let length_floor = i128::try_from(integer_sqrt(length_squared as u128))
        .map_err(|_| RoadGeometryError::ArithmeticOverflow)?;
    let maximum_cross = tolerance
        .checked_mul(length_floor)
        .ok_or(RoadGeometryError::ArithmeticOverflow)?;
    Ok(cross <= maximum_cross)
}

fn squared_distance(x: i128, y: i128) -> Result<i128, RoadGeometryError> {
    x.checked_mul(x)
        .and_then(|xx| y.checked_mul(y).and_then(|yy| xx.checked_add(yy)))
        .ok_or(RoadGeometryError::ArithmeticOverflow)
}

fn integer_sqrt(value: u128) -> u128 {
    if value < 2 {
        return value;
    }
    let mut estimate = value;
    let mut next = (estimate + value / estimate) / 2;
    while next < estimate {
        estimate = next;
        next = (estimate + value / estimate) / 2;
    }
    estimate
}

fn round_div_ties_even(numerator: i128, denominator: i128) -> i128 {
    let quotient = numerator / denominator;
    let remainder = numerator % denominator;
    let twice_remainder = remainder.abs() * 2;
    match twice_remainder.cmp(&denominator) {
        std::cmp::Ordering::Less => quotient,
        std::cmp::Ordering::Greater => quotient + remainder.signum(),
        std::cmp::Ordering::Equal if quotient % 2 == 0 => quotient,
        std::cmp::Ordering::Equal => quotient + remainder.signum(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn point(x: i64, y: i64) -> RoadPoint {
        RoadPoint::new(x, y).expect("test point must be in range")
    }

    #[test]
    fn flattening_preserves_zero_source_parameter_when_first_leaf_quantizes_to_start() {
        let curve = RoadCurve::quadratic(point(0, 0), point(-16, 0), point(96, 0)).unwrap();
        let flattened = curve.flatten(RoadFlattenOptions::default()).unwrap();
        assert_eq!(flattened.points().first(), Some(&point(0, 0)));
        assert_eq!(flattened.source_parameters().first(), Some(&0));
        assert_eq!(flattened.source_parameters().last(), Some(&u32::MAX));
    }

    #[test]
    fn self_intersections_reject_positive_length_overlap_between_adjacent_edges() {
        let polyline = RoadPolyline::new(vec![point(0, 0), point(24, 0), point(16, 0)]).unwrap();
        assert_eq!(
            polyline.self_intersections(),
            Err(RoadGeometryError::CollinearOverlap)
        );
    }

    #[test]
    fn tile_coordinates_round_trip_including_signed_extremes() {
        for tile in [
            TileCoord { x: 0, y: 0 },
            TileCoord { x: -1, y: 1 },
            TileCoord {
                x: i32::MIN,
                y: i32::MAX,
            },
        ] {
            assert_eq!(RoadPoint::from_tile(tile).to_tile_coord(), Ok(tile));
        }
    }

    #[test]
    fn point_constructor_rejects_coordinates_outside_tile_domain() {
        assert_eq!(
            RoadPoint::new(MAX_TILE_COORD_QUANTA + 1, 0),
            Err(RoadGeometryError::CoordinateOutOfRange)
        );
        assert_eq!(
            RoadPoint::new(0, MIN_TILE_COORD_QUANTA - 1),
            Err(RoadGeometryError::CoordinateOutOfRange)
        );
    }

    #[test]
    fn non_tile_aligned_points_cannot_be_converted_to_tiles() {
        assert_eq!(
            point(1, 0).to_tile_coord(),
            Err(RoadGeometryError::NotTileAligned)
        );
    }

    #[test]
    fn straight_lines_are_split_to_the_configured_chord_limit() {
        let curve = RoadCurve::line(point(0, 0), point(256, 0)).unwrap();
        let polyline = curve.flatten(RoadFlattenOptions::default()).unwrap();
        assert_eq!(polyline.points().first(), Some(&point(0, 0)));
        assert_eq!(polyline.points().last(), Some(&point(256, 0)));
        assert_eq!(polyline.points().len(), 5);
        assert!(polyline.points().windows(2).all(|pair| {
            let dx = i128::from(pair[1].x) - i128::from(pair[0].x);
            let dy = i128::from(pair[1].y) - i128::from(pair[0].y);
            dx * dx + dy * dy <= 64_i128 * 64_i128
        }));
    }

    #[test]
    fn near_contact_detects_distinct_polyline_segments_within_the_error_envelope() {
        let first = RoadPolyline::new(vec![point(0, 0), point(256, 0)]).unwrap();
        let second = RoadPolyline::new(vec![point(0, 8), point(256, 8)]).unwrap();
        assert!(first.has_near_contact(&second, 8).unwrap());

        let distant = RoadPolyline::new(vec![point(0, 32), point(256, 32)]).unwrap();
        assert!(!first.has_near_contact(&distant, 8).unwrap());
    }

    #[test]
    fn quadratic_flattening_is_deterministic_and_keeps_endpoints() {
        let curve = RoadCurve::quadratic(point(0, 0), point(128, 256), point(256, 0)).unwrap();
        let first = curve.flatten(RoadFlattenOptions::default()).unwrap();
        let second = curve.flatten(RoadFlattenOptions::default()).unwrap();
        assert_eq!(first, second);
        assert_eq!(first.points().first(), Some(&curve.start()));
        assert_eq!(first.points().last(), Some(&curve.end()));
        assert!(first.points().len() > 2);
    }

    #[test]
    fn cubic_flattening_is_deterministic_and_reverses_exactly() {
        let curve =
            RoadCurve::cubic(point(0, 0), point(64, 256), point(192, -256), point(256, 0)).unwrap();
        let forward = curve.flatten(RoadFlattenOptions::default()).unwrap();
        let reverse =
            RoadCurve::cubic(curve.end(), point(192, -256), point(64, 256), curve.start())
                .unwrap()
                .flatten(RoadFlattenOptions::default())
                .unwrap();
        let mut expected = forward.points().to_vec();
        expected.reverse();
        assert_eq!(reverse.points(), expected);
    }

    #[test]
    fn curves_that_exceed_the_point_budget_are_rejected() {
        let options = RoadFlattenOptions::new(1, 1, 16, 2).unwrap();
        let curve = RoadCurve::quadratic(point(0, 0), point(128, 256), point(256, 0)).unwrap();
        assert_eq!(
            curve.flatten(options),
            Err(RoadGeometryError::SamplingLimitExceeded)
        );
    }

    #[test]
    fn invalid_flatten_options_are_rejected() {
        assert_eq!(
            RoadFlattenOptions::new(0, 64, 16, 100),
            Err(RoadGeometryError::InvalidFlattenOptions)
        );
        assert_eq!(
            RoadFlattenOptions::new(4, 64, 17, 100),
            Err(RoadGeometryError::InvalidFlattenOptions)
        );
    }

    #[test]
    fn geometric_predicate_reports_arithmetic_overflow_instead_of_wrapping() {
        let start = ScaledPoint { x: 0, y: 0 };
        let end = ScaledPoint {
            x: i128::MAX / 2,
            y: 0,
        };
        let point = ScaledPoint {
            x: 0,
            y: i128::MAX / 2,
        };
        assert_eq!(
            point_within_segment_distance(point, start, end, 4),
            Err(RoadGeometryError::ArithmeticOverflow)
        );
    }

    #[test]
    fn curve_flattening_preserves_monotonic_source_parameters() {
        let curve =
            RoadCurve::cubic(point(0, 0), point(64, 256), point(192, -256), point(256, 0)).unwrap();
        let flattened = curve.flatten(RoadFlattenOptions::default()).unwrap();
        let parameters = flattened.source_parameters();
        assert_eq!(parameters.first(), Some(&0));
        assert_eq!(parameters.last(), Some(&u32::MAX));
        assert!(parameters.windows(2).all(|pair| pair[0] < pair[1]));
        assert_eq!(parameters.len(), flattened.points().len());
    }

    #[test]
    fn polylines_report_exact_integer_crossings_and_source_parameters() {
        let first = RoadPolyline::new(vec![point(0, 0), point(8, 8)]).unwrap();
        let second = RoadPolyline::new(vec![point(0, 8), point(8, 0)]).unwrap();
        let intersections = first.intersections(&second).unwrap();
        assert_eq!(intersections.len(), 1);
        assert_eq!(intersections[0].point(), point(4, 4));
        assert_eq!(intersections[0].first_source_parameter(), u32::MAX / 2 + 1);
        assert_eq!(intersections[0].second_source_parameter(), u32::MAX / 2 + 1);
    }

    #[test]
    fn polylines_report_endpoint_contacts_and_reject_collinear_overlap() {
        let first = RoadPolyline::new(vec![point(0, 0), point(8, 0)]).unwrap();
        let touching = RoadPolyline::new(vec![point(8, 0), point(8, 8)]).unwrap();
        let overlap = RoadPolyline::new(vec![point(4, 0), point(12, 0)]).unwrap();
        assert_eq!(
            first.intersections(&touching).unwrap()[0].point(),
            point(8, 0)
        );
        assert_eq!(
            first.intersections(&overlap),
            Err(RoadGeometryError::CollinearOverlap)
        );
    }

    #[test]
    fn polylines_reject_intersections_between_quantization_units() {
        let first = RoadPolyline::new(vec![point(0, 0), point(3, 1)]).unwrap();
        let second = RoadPolyline::new(vec![point(0, 1), point(3, 0)]).unwrap();
        assert_eq!(
            first.intersections(&second),
            Err(RoadGeometryError::NonQuantizedIntersection)
        );
    }

    #[test]
    fn quantized_intersections_accept_coprime_off_grid_crossings() {
        let first = RoadPolyline::new(vec![point(0, 0), point(1_025, 256)]).unwrap();
        let second = RoadPolyline::new(vec![point(512, 0), point(512, 256)]).unwrap();
        assert_eq!(
            first.intersections(&second),
            Err(RoadGeometryError::NonQuantizedIntersection)
        );
        let quantized = first.intersections_quantized(&second).unwrap();
        assert_eq!(quantized.len(), 1);
        assert_eq!(quantized[0].point(), point(512, 128));
    }

    #[test]
    fn polyline_self_intersections_ignore_adjacent_shared_endpoints() {
        let open = RoadPolyline::new(vec![point(0, 0), point(4, 0), point(4, 4)]).unwrap();
        assert!(open.self_intersections().unwrap().is_empty());
        let crossing =
            RoadPolyline::new(vec![point(0, 0), point(4, 4), point(0, 4), point(4, 0)]).unwrap();
        assert_eq!(crossing.self_intersections().unwrap(), vec![point(2, 2)]);
    }

    #[test]
    fn malformed_serde_polyline_cannot_bypass_constructor_invariants() {
        let mismatched = serde_json::json!({
            "points": [{"x": 0, "y": 0}, {"x": 256, "y": 0}],
            "source_parameters": [0]
        });
        assert!(serde_json::from_value::<RoadPolyline>(mismatched).is_err());

        let non_monotonic = serde_json::json!({
            "points": [{"x": 0, "y": 0}, {"x": 256, "y": 0}, {"x": 512, "y": 0}],
            "source_parameters": [0, 7, 7]
        });
        assert!(serde_json::from_value::<RoadPolyline>(non_monotonic).is_err());
    }

    #[test]
    fn near_self_contact_detects_non_adjacent_segments_within_error_envelope() {
        let near_hairpin =
            RoadPolyline::new(vec![point(0, 0), point(256, 0), point(256, 8), point(0, 8)])
                .unwrap();
        assert!(near_hairpin.has_near_self_contact(8).unwrap());

        let open_path = RoadPolyline::new(vec![
            point(0, 0),
            point(256, 0),
            point(256, 32),
            point(0, 32),
        ])
        .unwrap();
        assert!(!open_path.has_near_self_contact(8).unwrap());
    }

    #[test]
    fn closed_polylines_ignore_only_their_expected_closing_vertex_contact() {
        let closed = RoadPolyline::new(vec![
            point(0, 0),
            point(256, 0),
            point(256, 256),
            point(0, 256),
            point(0, 0),
        ])
        .unwrap();
        assert!(closed.self_intersections().unwrap().is_empty());
    }

    #[test]
    fn degenerate_curves_and_invalid_polylines_are_rejected() {
        assert_eq!(
            RoadCurve::line(point(4, 4), point(4, 4)),
            Err(RoadGeometryError::DegenerateCurve)
        );
        assert_eq!(
            RoadPolyline::new(vec![point(0, 0), point(0, 0)]),
            Err(RoadGeometryError::InvalidPolyline)
        );
    }
}
