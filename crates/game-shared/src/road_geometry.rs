use std::fmt;

use serde::{Deserialize, Serialize};

use crate::TileCoord;

pub const ROAD_GEOMETRY_QUANTA_PER_TILE: i64 = 256;
pub const ROAD_GEOMETRY_PARAMETER_ONE: u32 = 1 << 24;
pub const ROAD_GEOMETRY_MAX_COORDINATE_QUANTA: i64 =
    (i32::MAX as i64 + 1) * ROAD_GEOMETRY_QUANTA_PER_TILE
        - ROAD_GEOMETRY_QUANTA_PER_TILE / 2;
pub const MAX_CURVE_SUBDIVISION_DEPTH: u8 = 16;
pub const MAX_CURVE_SAMPLES: usize = 4_097;
pub const MAX_CURVE_FLATNESS_QUANTA: u32 = 256;
pub const MAX_CURVE_CHORD_QUANTA: u32 = 1 << 20;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
pub struct RoadPoint {
    pub x: i64,
    pub y: i64,
}

impl RoadPoint {
    pub const fn from_tile_center(tile: TileCoord) -> Self {
        Self {
            x: tile.x as i64 * ROAD_GEOMETRY_QUANTA_PER_TILE + ROAD_GEOMETRY_QUANTA_PER_TILE / 2,
            y: tile.y as i64 * ROAD_GEOMETRY_QUANTA_PER_TILE + ROAD_GEOMETRY_QUANTA_PER_TILE / 2,
        }
    }

    pub const fn is_within_supported_range(self) -> bool {
        self.x >= -ROAD_GEOMETRY_MAX_COORDINATE_QUANTA
            && self.x <= ROAD_GEOMETRY_MAX_COORDINATE_QUANTA
            && self.y >= -ROAD_GEOMETRY_MAX_COORDINATE_QUANTA
            && self.y <= ROAD_GEOMETRY_MAX_COORDINATE_QUANTA
    }

    fn midpoint(self, other: Self) -> Self {
        Self {
            x: midpoint_round_ties_even(self.x, other.x),
            y: midpoint_round_ties_even(self.y, other.y),
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct CubicBezier {
    pub start: RoadPoint,
    pub control1: RoadPoint,
    pub control2: RoadPoint,
    pub end: RoadPoint,
}

impl CubicBezier {
    pub fn sample(self, options: CurveSamplingOptions) -> Result<SampledCurve, CurveSamplingError> {
        options.validate()?;
        for point in [self.start, self.control1, self.control2, self.end] {
            if !point.is_within_supported_range() {
                return Err(CurveSamplingError::CoordinateOutOfRange);
            }
        }

        let mut samples = Vec::with_capacity(options.max_samples.min(64));
        samples.push(CurveSample {
            parameter: 0,
            point: self.start,
        });

        let mut stack = Vec::with_capacity(usize::from(options.max_depth) + 1);
        stack.push(WorkItem {
            curve: self,
            parameter_start: 0,
            parameter_end: ROAD_GEOMETRY_PARAMETER_ONE,
            depth: 0,
        });

        while let Some(item) = stack.pop() {
            if is_flat_enough(item.curve, options)? {
                if samples.len() >= options.max_samples {
                    return Err(CurveSamplingError::SampleLimitExceeded);
                }
                samples.push(CurveSample {
                    parameter: item.parameter_end,
                    point: item.curve.end,
                });
                continue;
            }

            if item.depth >= options.max_depth {
                return Err(CurveSamplingError::SubdivisionLimitExceeded);
            }

            let parameter_mid =
                item.parameter_start + (item.parameter_end - item.parameter_start) / 2;
            let (left, right) = split_half(item.curve);
            let next_depth = item.depth + 1;

            stack.push(WorkItem {
                curve: right,
                parameter_start: parameter_mid,
                parameter_end: item.parameter_end,
                depth: next_depth,
            });
            stack.push(WorkItem {
                curve: left,
                parameter_start: item.parameter_start,
                parameter_end: parameter_mid,
                depth: next_depth,
            });
        }

        Ok(SampledCurve {
            samples,
            max_deviation_quanta: options.max_deviation_quanta + u32::from(options.max_depth),
        })
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct CurveSamplingOptions {
    pub max_deviation_quanta: u32,
    pub max_chord_length_quanta: u32,
    pub max_depth: u8,
    pub max_samples: usize,
}

impl CurveSamplingOptions {
    pub fn validate(self) -> Result<(), CurveSamplingError> {
        if self.max_deviation_quanta == 0
            || self.max_deviation_quanta > MAX_CURVE_FLATNESS_QUANTA
            || self.max_chord_length_quanta == 0
            || self.max_chord_length_quanta > MAX_CURVE_CHORD_QUANTA
            || self.max_depth == 0
            || self.max_depth > MAX_CURVE_SUBDIVISION_DEPTH
            || !(2..=MAX_CURVE_SAMPLES).contains(&self.max_samples)
        {
            return Err(CurveSamplingError::InvalidSamplingOptions);
        }
        Ok(())
    }
}

impl Default for CurveSamplingOptions {
    fn default() -> Self {
        Self {
            max_deviation_quanta: 4,
            max_chord_length_quanta: 64,
            max_depth: MAX_CURVE_SUBDIVISION_DEPTH,
            max_samples: MAX_CURVE_SAMPLES,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct CurveSample {
    pub parameter: u32,
    pub point: RoadPoint,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct SampledCurve {
    pub samples: Vec<CurveSample>,
    pub max_deviation_quanta: u32,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum CurveSamplingError {
    CoordinateOutOfRange,
    InvalidSamplingOptions,
    SubdivisionLimitExceeded,
    SampleLimitExceeded,
    ArithmeticOverflow,
}

impl fmt::Display for CurveSamplingError {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        let message = match self {
            Self::CoordinateOutOfRange => "curve coordinate is outside the supported range",
            Self::InvalidSamplingOptions => "curve sampling options are invalid",
            Self::SubdivisionLimitExceeded => {
                "curve could not meet the sampling bounds within the depth limit"
            }
            Self::SampleLimitExceeded => "curve requires more samples than the configured limit",
            Self::ArithmeticOverflow => "curve sampling arithmetic overflowed",
        };
        formatter.write_str(message)
    }
}

impl std::error::Error for CurveSamplingError {}

#[derive(Clone, Copy)]
struct WorkItem {
    curve: CubicBezier,
    parameter_start: u32,
    parameter_end: u32,
    depth: u8,
}

fn midpoint_round_ties_even(first: i64, second: i64) -> i64 {
    let sum = i128::from(first) + i128::from(second);
    let quotient = sum.div_euclid(2);
    let remainder = sum.rem_euclid(2);
    let rounded = if remainder == 0 || quotient.rem_euclid(2) == 0 {
        quotient
    } else {
        quotient + 1
    };
    rounded as i64
}

fn split_half(curve: CubicBezier) -> (CubicBezier, CubicBezier) {
    let p01 = curve.start.midpoint(curve.control1);
    let p12 = curve.control1.midpoint(curve.control2);
    let p23 = curve.control2.midpoint(curve.end);
    let p012 = p01.midpoint(p12);
    let p123 = p12.midpoint(p23);
    let middle = p012.midpoint(p123);

    (
        CubicBezier {
            start: curve.start,
            control1: p01,
            control2: p012,
            end: middle,
        },
        CubicBezier {
            start: middle,
            control1: p123,
            control2: p23,
            end: curve.end,
        },
    )
}

fn is_flat_enough(
    curve: CubicBezier,
    options: CurveSamplingOptions,
) -> Result<bool, CurveSamplingError> {
    let dx = i128::from(curve.end.x) - i128::from(curve.start.x);
    let dy = i128::from(curve.end.y) - i128::from(curve.start.y);
    let dx_abs = dx.abs();
    let dy_abs = dy.abs();
    let major_axis = dx_abs.max(dy_abs);

    let dx_squared = dx
        .checked_mul(dx)
        .ok_or(CurveSamplingError::ArithmeticOverflow)?;
    let dy_squared = dy
        .checked_mul(dy)
        .ok_or(CurveSamplingError::ArithmeticOverflow)?;
    let chord_squared = dx_squared
        .checked_add(dy_squared)
        .ok_or(CurveSamplingError::ArithmeticOverflow)?;
    let max_chord = i128::from(options.max_chord_length_quanta);
    if chord_squared > max_chord * max_chord {
        return Ok(false);
    }

    if chord_squared == 0 {
        let tolerance = i128::from(options.max_deviation_quanta);
        return Ok([curve.control1, curve.control2].into_iter().all(|point| {
            let offset_x = (i128::from(point.x) - i128::from(curve.start.x)).abs();
            let offset_y = (i128::from(point.y) - i128::from(curve.start.y)).abs();
            offset_x + offset_y <= tolerance
        }));
    }

    let tolerance = i128::from(options.max_deviation_quanta);
    let cross_limit = tolerance
        .checked_mul(major_axis)
        .ok_or(CurveSamplingError::ArithmeticOverflow)?;

    for point in [curve.control1, curve.control2] {
        let offset_x = i128::from(point.x) - i128::from(curve.start.x);
        let offset_y = i128::from(point.y) - i128::from(curve.start.y);

        let projection_x = offset_x
            .checked_mul(dx)
            .ok_or(CurveSamplingError::ArithmeticOverflow)?;
        let projection_y = offset_y
            .checked_mul(dy)
            .ok_or(CurveSamplingError::ArithmeticOverflow)?;
        let projection = projection_x
            .checked_add(projection_y)
            .ok_or(CurveSamplingError::ArithmeticOverflow)?;
        if projection < 0 || projection > chord_squared {
            return Ok(false);
        }

        let cross_x = dx
            .checked_mul(offset_y)
            .ok_or(CurveSamplingError::ArithmeticOverflow)?;
        let cross_y = dy
            .checked_mul(offset_x)
            .ok_or(CurveSamplingError::ArithmeticOverflow)?;
        let cross = cross_x
            .checked_sub(cross_y)
            .ok_or(CurveSamplingError::ArithmeticOverflow)?;
        if cross.abs() > cross_limit {
            return Ok(false);
        }
    }

    Ok(true)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn point(x: i64, y: i64) -> RoadPoint {
        RoadPoint { x, y }
    }

    fn curved_fixture() -> CubicBezier {
        CubicBezier {
            start: point(0, 0),
            control1: point(0, 256),
            control2: point(256, 256),
            end: point(256, 0),
        }
    }

    #[test]
    fn tile_centers_use_signed_fixed_point_coordinates() {
        assert_eq!(
            RoadPoint::from_tile_center(TileCoord { x: -1, y: 2 }),
            point(-128, 640)
        );
        assert_eq!(
            RoadPoint::from_tile_center(TileCoord {
                x: i32::MIN,
                y: i32::MAX
            }),
            point(
                i64::from(i32::MIN) * 256 + 128,
                i64::from(i32::MAX) * 256 + 128
            )
        );
    }


    #[test]
    fn supported_coordinate_range_matches_signed_tile_center_extremes() {
        let minimum = RoadPoint::from_tile_center(TileCoord {
            x: i32::MIN,
            y: i32::MIN,
        });
        let maximum = RoadPoint::from_tile_center(TileCoord {
            x: i32::MAX,
            y: i32::MAX,
        });
        let limit = ROAD_GEOMETRY_MAX_COORDINATE_QUANTA;

        assert_eq!(minimum.x, -limit);
        assert_eq!(minimum.y, -limit);
        assert_eq!(maximum.x, limit);
        assert_eq!(maximum.y, limit);
        assert!(minimum.is_within_supported_range());
        assert!(maximum.is_within_supported_range());
        assert!(!point(limit + 1, 0).is_within_supported_range());
        assert!(!point(-limit - 1, 0).is_within_supported_range());
    }

    #[test]
    fn straight_curve_with_short_chords_uses_only_endpoints() {
        let curve = CubicBezier {
            start: point(0, 0),
            control1: point(32, 0),
            control2: point(64, 0),
            end: point(96, 0),
        };
        let options = CurveSamplingOptions {
            max_chord_length_quanta: 128,
            ..CurveSamplingOptions::default()
        };

        let result = curve.sample(options).expect("straight curve");
        assert_eq!(result.samples.len(), 2);
        assert_eq!(result.samples[0].parameter, 0);
        assert_eq!(result.samples[1].parameter, ROAD_GEOMETRY_PARAMETER_ONE);
        assert_eq!(result.samples[0].point, curve.start);
        assert_eq!(result.samples[1].point, curve.end);
    }

    #[test]
    fn curved_geometry_is_subdivided_with_exact_endpoints_and_ordered_parameters() {
        let curve = curved_fixture();
        let first = curve
            .sample(CurveSamplingOptions::default())
            .expect("sample curve");
        let second = curve
            .sample(CurveSamplingOptions::default())
            .expect("repeat sample");

        assert_eq!(first, second);
        assert!(first.samples.len() > 2);
        assert_eq!(first.samples.first().expect("first").point, curve.start);
        assert_eq!(first.samples.last().expect("last").point, curve.end);
        assert_eq!(first.samples.first().expect("first").parameter, 0);
        assert_eq!(
            first.samples.last().expect("last").parameter,
            ROAD_GEOMETRY_PARAMETER_ONE
        );
        assert!(
            first
                .samples
                .windows(2)
                .all(|pair| pair[0].parameter < pair[1].parameter)
        );
        assert!(first.max_deviation_quanta >= CurveSamplingOptions::default().max_deviation_quanta);
    }

    #[test]
    fn chord_length_limit_forces_subdivision_even_for_a_straight_curve() {
        let curve = CubicBezier {
            start: point(0, 0),
            control1: point(64, 0),
            control2: point(128, 0),
            end: point(192, 0),
        };
        let options = CurveSamplingOptions {
            max_chord_length_quanta: 64,
            ..CurveSamplingOptions::default()
        };
        let result = curve.sample(options).expect("bounded straight curve");
        assert!(result.samples.len() >= 4);
        assert!(result.samples.windows(2).all(|pair| {
            let dx = i128::from(pair[1].point.x) - i128::from(pair[0].point.x);
            let dy = i128::from(pair[1].point.y) - i128::from(pair[0].point.y);
            dx * dx + dy * dy <= 64_i128 * 64_i128
        }));
    }

    #[test]
    fn closed_curve_with_nontrivial_handles_is_supported_by_the_geometry_kernel() {
        let curve = CubicBezier {
            start: point(0, 0),
            control1: point(0, 128),
            control2: point(128, 0),
            end: point(0, 0),
        };
        let result = curve
            .sample(CurveSamplingOptions::default())
            .expect("closed curve");
        assert!(result.samples.len() > 2);
        assert_eq!(result.samples.first().expect("first").point, curve.start);
        assert_eq!(result.samples.last().expect("last").point, curve.end);
    }

    #[test]
    fn invalid_sampling_options_are_rejected_before_work_begins() {
        for options in [
            CurveSamplingOptions {
                max_deviation_quanta: 0,
                ..CurveSamplingOptions::default()
            },
            CurveSamplingOptions {
                max_chord_length_quanta: 0,
                ..CurveSamplingOptions::default()
            },
            CurveSamplingOptions {
                max_depth: 0,
                ..CurveSamplingOptions::default()
            },
            CurveSamplingOptions {
                max_depth: MAX_CURVE_SUBDIVISION_DEPTH + 1,
                ..CurveSamplingOptions::default()
            },
            CurveSamplingOptions {
                max_samples: 1,
                ..CurveSamplingOptions::default()
            },
            CurveSamplingOptions {
                max_samples: MAX_CURVE_SAMPLES + 1,
                ..CurveSamplingOptions::default()
            },
        ] {
            assert_eq!(
                curved_fixture().sample(options),
                Err(CurveSamplingError::InvalidSamplingOptions)
            );
        }
    }

    #[test]
    fn sample_limit_fails_without_returning_a_partial_curve() {
        let options = CurveSamplingOptions {
            max_samples: 2,
            ..CurveSamplingOptions::default()
        };
        assert_eq!(
            curved_fixture().sample(options),
            Err(CurveSamplingError::SampleLimitExceeded)
        );
    }

    #[test]
    fn subdivision_limit_fails_instead_of_returning_an_under_sampled_curve() {
        let options = CurveSamplingOptions {
            max_depth: 1,
            max_deviation_quanta: 1,
            max_chord_length_quanta: 1,
            ..CurveSamplingOptions::default()
        };
        assert_eq!(
            curved_fixture().sample(options),
            Err(CurveSamplingError::SubdivisionLimitExceeded)
        );
    }

    #[test]
    fn unsupported_coordinates_are_rejected_before_arithmetic() {
        let curve = CubicBezier {
            end: point(ROAD_GEOMETRY_MAX_COORDINATE_QUANTA + 1, 0),
            ..curved_fixture()
        };
        assert_eq!(
            curve.sample(CurveSamplingOptions::default()),
            Err(CurveSamplingError::CoordinateOutOfRange)
        );
    }

    #[test]
    fn bounded_extreme_coordinates_do_not_overflow_intermediate_arithmetic() {
        let limit = ROAD_GEOMETRY_MAX_COORDINATE_QUANTA;
        let curve = CubicBezier {
            start: point(-limit, -limit),
            control1: point(-limit + 256, -limit + 1_024),
            control2: point(-limit + 768, -limit + 1_024),
            end: point(-limit + 1_024, -limit),
        };
        let options = CurveSamplingOptions {
            max_deviation_quanta: MAX_CURVE_FLATNESS_QUANTA,
            max_chord_length_quanta: MAX_CURVE_CHORD_QUANTA,
            ..CurveSamplingOptions::default()
        };
        let result = curve.sample(options).expect("bounded arithmetic");
        assert_eq!(result.samples.first().expect("first").point, curve.start);
        assert_eq!(result.samples.last().expect("last").point, curve.end);
    }

    #[test]
    fn midpoint_rounding_uses_ties_to_even_for_negative_and_positive_values() {
        assert_eq!(midpoint_round_ties_even(-1, 0), 0);
        assert_eq!(midpoint_round_ties_even(-2, -1), -2);
        assert_eq!(midpoint_round_ties_even(0, 1), 0);
        assert_eq!(midpoint_round_ties_even(1, 2), 2);
    }
}
