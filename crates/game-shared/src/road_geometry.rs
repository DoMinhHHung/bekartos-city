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

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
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
        points.push(root.start().to_road_point(0)?);
        let mut pending = vec![(root, 0_u8)];

        while let Some((curve, depth)) = pending.pop() {
            if curve.is_flat_enough(options)? {
                let endpoint = curve.end().to_road_point(curve.shift())?;
                if points.last().copied() != Some(endpoint) {
                    if points.len() >= options.max_polyline_points {
                        return Err(RoadGeometryError::SamplingLimitExceeded);
                    }
                    points.push(endpoint);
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

        RoadPolyline::new(points)
    }
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct RoadPolyline {
    points: Vec<RoadPoint>,
}

impl RoadPolyline {
    pub fn new(points: Vec<RoadPoint>) -> Result<Self, RoadGeometryError> {
        if points.len() < 2 || points.windows(2).any(|pair| pair[0] == pair[1]) {
            return Err(RoadGeometryError::InvalidPolyline);
        }
        Ok(Self { points })
    }

    pub fn points(&self) -> &[RoadPoint] {
        &self.points
    }

    pub fn into_points(self) -> Vec<RoadPoint> {
        self.points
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
    Line { points: [ScaledPoint; 2], shift: u8 },
    Quadratic { points: [ScaledPoint; 3], shift: u8 },
    Cubic { points: [ScaledPoint; 4], shift: u8 },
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
            },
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
            Self::Line { points, shift } => {
                let middle = points[0].add(points[1]);
                let next_shift = shift + 1;
                (
                    Self::Line {
                        points: [points[0].scaled(2), middle],
                        shift: next_shift,
                    },
                    Self::Line {
                        points: [middle, points[1].scaled(2)],
                        shift: next_shift,
                    },
                )
            }
            Self::Quadratic { points, shift } => {
                let [start, control, end] = *points;
                let middle = start.add(control.scaled(2)).add(end);
                let left_control = start.add(control).scaled(2);
                let right_control = control.add(end).scaled(2);
                let next_shift = shift + 2;
                (
                    Self::Quadratic {
                        points: [start.scaled(4), left_control, middle],
                        shift: next_shift,
                    },
                    Self::Quadratic {
                        points: [middle, right_control, end.scaled(4)],
                        shift: next_shift,
                    },
                )
            }
            Self::Cubic { points, shift } => {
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
                (
                    Self::Cubic {
                        points: [start.scaled(8), first, second, middle],
                        shift: next_shift,
                    },
                    Self::Cubic {
                        points: [middle, second_right, first_right, end.scaled(8)],
                        shift: next_shift,
                    },
                )
            }
        }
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
