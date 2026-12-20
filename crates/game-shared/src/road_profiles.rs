//! Road profile catalog: stable IDs, domain types, validation, and built-in definitions.
//!
//! Graph, simulation, and client integration are intentionally out of scope.
//! Existing `RoadType` / `RoadGraph` behaviour is unchanged.

use std::collections::BTreeSet;
use std::sync::OnceLock;

use serde::{Deserialize, Serialize};

use crate::ZoneKind;

/// Practical maximum motor-vehicle lanes per direction.
pub const MAX_LANES_PER_DIRECTION: u8 = 8;
/// Practical maximum tram / light-rail tracks on a single alignment.
pub const MAX_TRAM_TRACKS: u8 = 4;

/// Preserved per-tile construction cost for legacy Local/Collector mappings.
pub const DEFAULT_LEGACY_ROAD_COST_PER_TILE_MINOR_UNITS: i64 = 15_000;

/// Stable road profile identity. Zero is reserved and invalid.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[serde(try_from = "u16")]
pub struct RoadProfileId(pub u16);

impl TryFrom<u16> for RoadProfileId {
    type Error = &'static str;

    fn try_from(value: u16) -> Result<Self, Self::Error> {
        let id = Self(value);
        if id.is_valid() {
            Ok(id)
        } else {
            Err("road profile ID zero is reserved")
        }
    }
}

impl RoadProfileId {
    pub const INVALID: Self = Self(0);

    pub const fn is_valid(self) -> bool {
        self.0 != 0
    }
}

impl Default for RoadProfileId {
    fn default() -> Self {
        Self::INVALID
    }
}

/// Built-in profile IDs. Values are explicit and never reused.
pub mod profile_ids {
    use super::RoadProfileId;

    pub const DIRT_LOCAL_TWO_WAY: RoadProfileId = RoadProfileId(1);
    pub const GRAVEL_LOCAL_TWO_WAY: RoadProfileId = RoadProfileId(2);
    pub const GRAVEL_ONE_WAY: RoadProfileId = RoadProfileId(3);
    pub const ALLEY_TWO_WAY: RoadProfileId = RoadProfileId(4);
    pub const ALLEY_ONE_WAY: RoadProfileId = RoadProfileId(5);
    pub const SMALL_TWO_LANE_TWO_WAY: RoadProfileId = RoadProfileId(6);
    pub const SMALL_TWO_LANE_ONE_WAY: RoadProfileId = RoadProfileId(7);
    pub const MEDIUM_FOUR_LANE_TWO_WAY: RoadProfileId = RoadProfileId(8);
    pub const MEDIUM_ASYMMETRIC_3_1: RoadProfileId = RoadProfileId(9);
    /// Medium asymmetric 3+2 (symmetric 2+2 is only ID 8).
    pub const MEDIUM_ASYMMETRIC_3_2: RoadProfileId = RoadProfileId(10);
    pub const LARGE_SIX_LANE_TWO_WAY: RoadProfileId = RoadProfileId(11);
    pub const LARGE_ASYMMETRIC_4_2: RoadProfileId = RoadProfileId(12);
    pub const LARGE_ASYMMETRIC_5_2: RoadProfileId = RoadProfileId(13);
    pub const HIGHWAY_TWO_LANE: RoadProfileId = RoadProfileId(14);
    pub const HIGHWAY_THREE_LANE: RoadProfileId = RoadProfileId(15);
    pub const HIGHWAY_FOUR_LANE: RoadProfileId = RoadProfileId(16);
    pub const HIGHWAY_SIX_LANE: RoadProfileId = RoadProfileId(17);
    pub const HIGHWAY_ASYMMETRIC_3_2: RoadProfileId = RoadProfileId(18);
    pub const HIGHWAY_ASYMMETRIC_4_2: RoadProfileId = RoadProfileId(19);
    pub const HIGHWAY_ASYMMETRIC_5_2: RoadProfileId = RoadProfileId(20);
    pub const PEDESTRIAN_PATH: RoadProfileId = RoadProfileId(21);
    pub const PEDESTRIAN_STREET: RoadProfileId = RoadProfileId(22);
    pub const BUS_SERVICE_ONLY: RoadProfileId = RoadProfileId(23);
    pub const TRAM_ONLY: RoadProfileId = RoadProfileId(24);
    pub const SMALL_PARKING_STREET: RoadProfileId = RoadProfileId(25);
    pub const SMALL_BIKE_LANE_STREET: RoadProfileId = RoadProfileId(26);
    pub const SMALL_TREE_VERGE_STREET: RoadProfileId = RoadProfileId(27);
    pub const SMALL_GRASS_VERGE_STREET: RoadProfileId = RoadProfileId(28);
    pub const MEDIUM_PARKING_AVENUE: RoadProfileId = RoadProfileId(29);
    pub const HIGHWAY_ONE_WAY_CARRIAGEWAY: RoadProfileId = RoadProfileId(30);
    pub const HIGHWAY_ONE_WAY_RAMP: RoadProfileId = RoadProfileId(31);
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum RoadClass {
    Small,
    Medium,
    Large,
    Highway,
    Pedestrian,
    Transit,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum RoadSurface {
    Dirt,
    Gravel,
    Asphalt,
    Concrete,
}

/// Motor-vehicle travel lane counts relative to segment orientation (start → end).
///
/// Does **not** represent tram tracks or pedestrian path width.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub struct LaneLayout {
    pub forward: u8,
    pub reverse: u8,
}

impl LaneLayout {
    pub const NON_MOTORIZED: Self = Self {
        forward: 0,
        reverse: 0,
    };

    pub const fn two_way(lanes_each: u8) -> Self {
        Self {
            forward: lanes_each,
            reverse: lanes_each,
        }
    }

    pub const fn one_way(lanes: u8) -> Self {
        Self {
            forward: lanes,
            reverse: 0,
        }
    }

    pub const fn asymmetric(forward: u8, reverse: u8) -> Self {
        Self { forward, reverse }
    }

    pub const fn total_motor_lanes(self) -> u16 {
        self.forward as u16 + self.reverse as u16
    }

    pub const fn is_one_way(self) -> bool {
        (self.forward > 0 && self.reverse == 0) || (self.reverse > 0 && self.forward == 0)
    }

    pub const fn is_two_way(self) -> bool {
        self.forward > 0 && self.reverse > 0
    }

    pub const fn is_symmetric(self) -> bool {
        self.forward > 0 && self.forward == self.reverse
    }

    pub const fn is_asymmetric(self) -> bool {
        self.forward > 0 && self.reverse > 0 && self.forward != self.reverse
    }

    pub const fn is_non_motorized(self) -> bool {
        self.forward == 0 && self.reverse == 0
    }
}

/// Transit / track way, separate from motor-vehicle lanes.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum TransitWay {
    #[default]
    None,
    TramTracks {
        track_count: u8,
    },
}

impl TransitWay {
    pub const fn none() -> Self {
        Self::None
    }

    pub const fn tram(track_count: u8) -> Self {
        Self::TramTracks { track_count }
    }

    pub const fn has_tram(self) -> bool {
        matches!(self, Self::TramTracks { .. })
    }

    pub const fn track_count(self) -> u8 {
        match self {
            Self::None => 0,
            Self::TramTracks { track_count } => track_count,
        }
    }
}

/// Explicit bus-lane allocation by direction (not inferred from a bare feature bit).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub struct BusLaneAllocation {
    pub forward: u8,
    pub reverse: u8,
}

impl BusLaneAllocation {
    pub const NONE: Self = Self {
        forward: 0,
        reverse: 0,
    };

    pub const fn total(self) -> u16 {
        self.forward as u16 + self.reverse as u16
    }

    pub const fn is_empty(self) -> bool {
        self.forward == 0 && self.reverse == 0
    }
}

/// Explicit zone eligibility for road-side frontage.
///
/// This is intentionally independent of transport access flags: pedestrian streets
/// may serve shops without allowing motor vehicles, while narrow alleys may remain
/// residential-only even when delivery/service vehicles are allowed.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub struct FrontageZones(u8);

impl FrontageZones {
    pub const NONE: Self = Self(0);
    pub const RESIDENTIAL: Self = Self(1 << 0);
    pub const COMMERCIAL: Self = Self(1 << 1);
    pub const INDUSTRIAL: Self = Self(1 << 2);
    pub const RESIDENTIAL_COMMERCIAL: Self = Self(Self::RESIDENTIAL.0 | Self::COMMERCIAL.0);
    pub const ALL: Self = Self(Self::RESIDENTIAL.0 | Self::COMMERCIAL.0 | Self::INDUSTRIAL.0);
    const KNOWN_BITS: u8 = Self::ALL.0;

    pub const fn union(self, other: Self) -> Self {
        Self(self.0 | other.0)
    }

    pub const fn allows(self, zone: ZoneKind) -> bool {
        let bit = match zone {
            ZoneKind::None => 0,
            ZoneKind::Residential => Self::RESIDENTIAL.0,
            ZoneKind::Commercial => Self::COMMERCIAL.0,
            ZoneKind::Industrial => Self::INDUSTRIAL.0,
        };
        self.0 & bit != 0
    }

    pub const fn is_empty(self) -> bool {
        self.0 == 0
    }

    pub const fn has_unknown_bits(self) -> bool {
        self.0 & !Self::KNOWN_BITS != 0
    }

    pub const fn bits(self) -> u8 {
        self.0
    }
}

/// Access and zoning policy. Frontage eligibility is explicit per zone and does not
/// have to mirror transport access: pedestrian retail streets can serve Commercial,
/// while Residential-only alleys remain restricted even when service access exists.
///
/// Pedestrian class policy: built-in pedestrian profiles forbid private vehicles,
/// service, and delivery. Restricted service exceptions are not permitted without
/// an explicit future policy change.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub struct RoadAccessPolicy {
    pub allows_private_vehicles: bool,
    pub allows_service: bool,
    pub allows_bus: bool,
    pub allows_delivery: bool,
    pub allows_bicycle: bool,
    pub allows_pedestrians: bool,
    pub allows_tram: bool,
    pub grants_zoning_frontage: bool,
    pub frontage_zones: FrontageZones,
}

impl RoadAccessPolicy {
    pub const fn full_access_with_frontage() -> Self {
        Self {
            allows_private_vehicles: true,
            allows_service: true,
            allows_bus: true,
            allows_delivery: true,
            allows_bicycle: true,
            allows_pedestrians: true,
            allows_tram: false,
            grants_zoning_frontage: true,
            frontage_zones: FrontageZones::ALL,
        }
    }

    pub const fn highway_no_frontage() -> Self {
        Self {
            allows_private_vehicles: true,
            allows_service: true,
            allows_bus: true,
            allows_delivery: false,
            allows_bicycle: false,
            allows_pedestrians: false,
            allows_tram: false,
            grants_zoning_frontage: false,
            frontage_zones: FrontageZones::NONE,
        }
    }

    pub const fn pedestrian_with_frontage() -> Self {
        Self {
            allows_private_vehicles: false,
            allows_service: false,
            allows_bus: false,
            allows_delivery: false,
            allows_bicycle: true,
            allows_pedestrians: true,
            allows_tram: false,
            grants_zoning_frontage: true,
            frontage_zones: FrontageZones::RESIDENTIAL,
        }
    }

    pub const fn pedestrian_street_with_frontage() -> Self {
        Self {
            allows_private_vehicles: false,
            allows_service: false,
            allows_bus: false,
            allows_delivery: false,
            allows_bicycle: true,
            allows_pedestrians: true,
            allows_tram: false,
            grants_zoning_frontage: true,
            frontage_zones: FrontageZones::RESIDENTIAL_COMMERCIAL,
        }
    }

    pub const fn bus_service_no_frontage() -> Self {
        Self {
            allows_private_vehicles: false,
            allows_service: true,
            allows_bus: true,
            allows_delivery: true,
            allows_bicycle: false,
            allows_pedestrians: true,
            allows_tram: false,
            grants_zoning_frontage: false,
            frontage_zones: FrontageZones::NONE,
        }
    }

    pub const fn tram_only_no_frontage() -> Self {
        Self {
            allows_private_vehicles: false,
            allows_service: false,
            allows_bus: false,
            allows_delivery: false,
            allows_bicycle: false,
            allows_pedestrians: true,
            allows_tram: true,
            grants_zoning_frontage: false,
            frontage_zones: FrontageZones::NONE,
        }
    }

    pub const fn alley_with_frontage() -> Self {
        Self {
            allows_private_vehicles: true,
            allows_service: true,
            allows_bus: false,
            allows_delivery: true,
            allows_bicycle: true,
            allows_pedestrians: true,
            allows_tram: false,
            grants_zoning_frontage: true,
            frontage_zones: FrontageZones::RESIDENTIAL,
        }
    }
}

/// Composable road features as a bit set. Known bits only.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub struct RoadFeatureSet(pub u16);

impl RoadFeatureSet {
    pub const NONE: Self = Self(0);
    pub const SIDEWALK: Self = Self(1 << 0);
    pub const WIDE_SIDEWALK: Self = Self(1 << 1);
    pub const PARKING: Self = Self(1 << 2);
    pub const BIKE_LANE: Self = Self(1 << 3);
    pub const BUS_LANE: Self = Self(1 << 4);
    pub const TRAM_TRACKS: Self = Self(1 << 5);
    pub const MEDIAN: Self = Self(1 << 6);
    pub const GRASS_VERGE: Self = Self(1 << 7);
    pub const TREE_VERGE: Self = Self(1 << 8);
    pub const SOUND_BARRIER: Self = Self(1 << 9);

    pub const KNOWN_BITS: u16 = Self::SIDEWALK.0
        | Self::WIDE_SIDEWALK.0
        | Self::PARKING.0
        | Self::BIKE_LANE.0
        | Self::BUS_LANE.0
        | Self::TRAM_TRACKS.0
        | Self::MEDIAN.0
        | Self::GRASS_VERGE.0
        | Self::TREE_VERGE.0
        | Self::SOUND_BARRIER.0;

    pub const fn contains(self, other: Self) -> bool {
        self.0 & other.0 == other.0
    }

    pub const fn union(self, other: Self) -> Self {
        Self(self.0 | other.0)
    }

    pub const fn is_empty(self) -> bool {
        self.0 == 0
    }

    pub const fn has_unknown_bits(self) -> bool {
        self.0 & !Self::KNOWN_BITS != 0
    }
}

impl core::ops::BitOr for RoadFeatureSet {
    type Output = Self;

    #[inline]
    fn bitor(self, rhs: Self) -> Self {
        self.union(rhs)
    }
}

/// Cross-section components in integer millimeters.
///
/// Motor, pedestrian, tram, shoulders, and side elements are independent fields.
/// `total_width_mm` must equal the checked component sum.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub struct RoadCrossSectionMm {
    /// Width of a single motor-vehicle lane (mm). Zero when no motor lanes.
    pub motor_lane_width_mm: u32,
    /// Dedicated pedestrian path surface width (mm). Used by Pedestrian class.
    pub pedestrian_path_width_mm: u32,
    /// Width of a single tram track (mm). Zero when no tram tracks.
    pub tram_track_width_mm: u32,
    pub sidewalk_left_mm: u32,
    pub sidewalk_right_mm: u32,
    pub parking_left_mm: u32,
    pub parking_right_mm: u32,
    pub bike_left_mm: u32,
    pub bike_right_mm: u32,
    pub shoulder_left_mm: u32,
    pub shoulder_right_mm: u32,
    pub median_mm: u32,
    pub verge_left_mm: u32,
    pub verge_right_mm: u32,
    pub total_width_mm: u32,
}

impl RoadCrossSectionMm {
    pub fn motor_carriageway_width(self, lanes: LaneLayout) -> Option<u32> {
        let count = u32::from(lanes.total_motor_lanes());
        self.motor_lane_width_mm.checked_mul(count)
    }

    pub fn tram_way_width(self, transit: TransitWay) -> Option<u32> {
        let count = u32::from(transit.track_count());
        self.tram_track_width_mm.checked_mul(count)
    }

    pub fn component_sum(self, lanes: LaneLayout, transit: TransitWay) -> Option<u32> {
        let motor = self.motor_carriageway_width(lanes)?;
        let tram = self.tram_way_width(transit)?;
        let mut sum = 0u32;
        for part in [
            motor,
            tram,
            self.pedestrian_path_width_mm,
            self.sidewalk_left_mm,
            self.sidewalk_right_mm,
            self.parking_left_mm,
            self.parking_right_mm,
            self.bike_left_mm,
            self.bike_right_mm,
            self.shoulder_left_mm,
            self.shoulder_right_mm,
            self.median_mm,
            self.verge_left_mm,
            self.verge_right_mm,
        ] {
            sum = sum.checked_add(part)?;
        }
        Some(sum)
    }

    pub const fn sidewalk_any(self) -> bool {
        self.sidewalk_left_mm > 0 || self.sidewalk_right_mm > 0
    }

    pub const fn parking_any(self) -> bool {
        self.parking_left_mm > 0 || self.parking_right_mm > 0
    }

    pub const fn bike_any(self) -> bool {
        self.bike_left_mm > 0 || self.bike_right_mm > 0
    }

    pub const fn shoulder_any(self) -> bool {
        self.shoulder_left_mm > 0 || self.shoulder_right_mm > 0
    }

    pub const fn verge_any(self) -> bool {
        self.verge_left_mm > 0 || self.verge_right_mm > 0
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum SpeedClass {
    Walking,
    Low,
    Medium,
    High,
    Highway,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum NoiseClass {
    Quiet,
    Moderate,
    Loud,
    VeryLoud,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum MaintenanceClass {
    Minimal,
    Low,
    Standard,
    High,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub struct RoadConstructionCost {
    pub cost_per_tile_minor_units: i64,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct RoadProfile {
    pub id: RoadProfileId,
    pub name: &'static str,
    pub class: RoadClass,
    pub surface: RoadSurface,
    pub lanes: LaneLayout,
    pub transit: TransitWay,
    pub bus_lanes: BusLaneAllocation,
    pub access: RoadAccessPolicy,
    pub features: RoadFeatureSet,
    pub cross_section: RoadCrossSectionMm,
    pub cost: RoadConstructionCost,
    pub speed: SpeedClass,
    pub noise: NoiseClass,
    pub maintenance: MaintenanceClass,
    pub quay_compatible: bool,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum RoadProfileError {
    InvalidId,
    DuplicateId(RoadProfileId),
    ZeroVehicleLanesOnMotorProfile,
    MotorLanesOnPedestrianClass,
    LaneCountExceedsMaximum,
    TramTrackCountExceedsMaximum,
    InvalidOneWayLayout,
    IncompatibleAccessPolicy,
    IncompatibleFeatures,
    UnknownFeatureBits,
    InvalidDimensions,
    DimensionFeatureMismatch,
    CrossSectionSumMismatch,
    CrossSectionOverflow,
    MotorLaneDimensionMismatch,
    TramTrackDimensionMismatch,
    PedestrianPathWidthInvalid,
    DimensionOutOfRange,
    InvalidCost,
    IncompatibleClassSurface,
    InvalidTransitConfiguration,
    InvalidBusLaneAllocation,
}

impl RoadProfile {
    pub fn validate(&self) -> Result<(), RoadProfileError> {
        if !self.id.is_valid() {
            return Err(RoadProfileError::InvalidId);
        }
        if self.features.has_unknown_bits() {
            return Err(RoadProfileError::UnknownFeatureBits);
        }

        let is_pedestrian = matches!(self.class, RoadClass::Pedestrian);
        let non_motorized = self.lanes.is_non_motorized();
        let motor_count = self.lanes.total_motor_lanes();

        if self.lanes.forward > MAX_LANES_PER_DIRECTION
            || self.lanes.reverse > MAX_LANES_PER_DIRECTION
        {
            return Err(RoadProfileError::LaneCountExceedsMaximum);
        }

        if is_pedestrian {
            if !non_motorized {
                return Err(RoadProfileError::MotorLanesOnPedestrianClass);
            }
            if !self.access.allows_pedestrians {
                return Err(RoadProfileError::IncompatibleAccessPolicy);
            }
            // Documented policy: no private, service, or delivery on pedestrian class.
            if self.access.allows_private_vehicles
                || self.access.allows_service
                || self.access.allows_delivery
                || self.access.allows_bus
                || self.access.allows_tram
            {
                return Err(RoadProfileError::IncompatibleAccessPolicy);
            }
            if self.cross_section.pedestrian_path_width_mm == 0
                && !self.cross_section.sidewalk_any()
            {
                return Err(RoadProfileError::PedestrianPathWidthInvalid);
            }
        } else if non_motorized {
            if !(matches!(self.class, RoadClass::Transit) && self.transit.has_tram()) {
                return Err(RoadProfileError::ZeroVehicleLanesOnMotorProfile);
            }
        } else if !(self.lanes.is_one_way() || self.lanes.is_two_way()) {
            return Err(RoadProfileError::InvalidOneWayLayout);
        }

        // Motor lane dimensions
        if motor_count > 0 {
            if self.cross_section.motor_lane_width_mm == 0 {
                return Err(RoadProfileError::MotorLaneDimensionMismatch);
            }
        } else if self.cross_section.motor_lane_width_mm > 0 {
            return Err(RoadProfileError::MotorLaneDimensionMismatch);
        }

        // Checked component sum. Done before the range checks so that absurd widths
        // report `CrossSectionOverflow` instead of being masked by `DimensionOutOfRange`.
        // The sum is compared with `total_width_mm` further below.
        let component_sum = self
            .cross_section
            .component_sum(self.lanes, self.transit)
            .ok_or(RoadProfileError::CrossSectionOverflow)?;

        // Physical dimension ranges (zero = absent, unless required above).
        let x = &self.cross_section;
        check_optional_range(
            x.motor_lane_width_mm,
            dimension_ranges::MOTOR_LANE_MIN_MM,
            dimension_ranges::MOTOR_LANE_MAX_MM,
        )?;
        if self.transit.has_tram() {
            // Missing width is a mismatch with the transit config, not an out-of-range value.
            if x.tram_track_width_mm == 0 {
                return Err(RoadProfileError::TramTrackDimensionMismatch);
            }
            check_optional_range(
                x.tram_track_width_mm,
                dimension_ranges::TRAM_TRACK_MIN_MM,
                dimension_ranges::TRAM_TRACK_MAX_MM,
            )?;
        }
        // pedestrian_path_width_mm is only meaningful on Pedestrian class.
        if !is_pedestrian && x.pedestrian_path_width_mm > 0 {
            return Err(RoadProfileError::PedestrianPathWidthInvalid);
        }
        if is_pedestrian {
            check_optional_range(
                x.pedestrian_path_width_mm,
                dimension_ranges::PEDESTRIAN_PATH_MIN_MM,
                dimension_ranges::PEDESTRIAN_PATH_MAX_MM,
            )?;
        }
        let optional_widths: [(u32, u32, u32); 11] = [
            (
                x.sidewalk_left_mm,
                dimension_ranges::SIDEWALK_MIN_MM,
                dimension_ranges::SIDEWALK_MAX_MM,
            ),
            (
                x.sidewalk_right_mm,
                dimension_ranges::SIDEWALK_MIN_MM,
                dimension_ranges::SIDEWALK_MAX_MM,
            ),
            (
                x.parking_left_mm,
                dimension_ranges::PARKING_MIN_MM,
                dimension_ranges::PARKING_MAX_MM,
            ),
            (
                x.parking_right_mm,
                dimension_ranges::PARKING_MIN_MM,
                dimension_ranges::PARKING_MAX_MM,
            ),
            (
                x.bike_left_mm,
                dimension_ranges::BIKE_MIN_MM,
                dimension_ranges::BIKE_MAX_MM,
            ),
            (
                x.bike_right_mm,
                dimension_ranges::BIKE_MIN_MM,
                dimension_ranges::BIKE_MAX_MM,
            ),
            (
                x.shoulder_left_mm,
                dimension_ranges::SHOULDER_MIN_MM,
                dimension_ranges::SHOULDER_MAX_MM,
            ),
            (
                x.shoulder_right_mm,
                dimension_ranges::SHOULDER_MIN_MM,
                dimension_ranges::SHOULDER_MAX_MM,
            ),
            (
                x.median_mm,
                dimension_ranges::MEDIAN_MIN_MM,
                dimension_ranges::MEDIAN_MAX_MM,
            ),
            (
                x.verge_left_mm,
                dimension_ranges::VERGE_MIN_MM,
                dimension_ranges::VERGE_MAX_MM,
            ),
            (
                x.verge_right_mm,
                dimension_ranges::VERGE_MIN_MM,
                dimension_ranges::VERGE_MAX_MM,
            ),
        ];
        for (width, min, max) in optional_widths {
            check_optional_range(width, min, max)?;
        }

        // Transit
        match self.transit {
            TransitWay::None => {
                if self.features.contains(RoadFeatureSet::TRAM_TRACKS) {
                    return Err(RoadProfileError::InvalidTransitConfiguration);
                }
                if self.access.allows_tram {
                    return Err(RoadProfileError::IncompatibleAccessPolicy);
                }
                if self.cross_section.tram_track_width_mm > 0 {
                    return Err(RoadProfileError::TramTrackDimensionMismatch);
                }
            }
            TransitWay::TramTracks { track_count } => {
                if track_count == 0 {
                    return Err(RoadProfileError::InvalidTransitConfiguration);
                }
                if track_count > MAX_TRAM_TRACKS {
                    return Err(RoadProfileError::TramTrackCountExceedsMaximum);
                }
                if !self.features.contains(RoadFeatureSet::TRAM_TRACKS) {
                    return Err(RoadProfileError::InvalidTransitConfiguration);
                }
                if !self.access.allows_tram {
                    return Err(RoadProfileError::IncompatibleAccessPolicy);
                }
                if self.cross_section.tram_track_width_mm == 0 {
                    return Err(RoadProfileError::TramTrackDimensionMismatch);
                }
            }
        }

        // Bus lane allocation
        if self.features.contains(RoadFeatureSet::BUS_LANE) {
            if self.bus_lanes.is_empty() {
                return Err(RoadProfileError::InvalidBusLaneAllocation);
            }
            if !self.access.allows_bus {
                return Err(RoadProfileError::IncompatibleFeatures);
            }
            if self.bus_lanes.forward > self.lanes.forward
                || self.bus_lanes.reverse > self.lanes.reverse
            {
                return Err(RoadProfileError::InvalidBusLaneAllocation);
            }
        } else if !self.bus_lanes.is_empty() {
            return Err(RoadProfileError::InvalidBusLaneAllocation);
        }

        if matches!(self.class, RoadClass::Highway) && self.access.grants_zoning_frontage {
            return Err(RoadProfileError::IncompatibleAccessPolicy);
        }
        if matches!(self.class, RoadClass::Transit) && self.access.allows_private_vehicles {
            return Err(RoadProfileError::IncompatibleAccessPolicy);
        }

        // Feature ↔ access
        if self.features.contains(RoadFeatureSet::SIDEWALK) && !self.access.allows_pedestrians {
            return Err(RoadProfileError::IncompatibleFeatures);
        }
        if self.features.contains(RoadFeatureSet::BIKE_LANE) && !self.access.allows_bicycle {
            return Err(RoadProfileError::IncompatibleFeatures);
        }
        if self.features.contains(RoadFeatureSet::PARKING)
            && !(self.access.allows_private_vehicles || self.access.allows_service)
        {
            return Err(RoadProfileError::IncompatibleFeatures);
        }
        if self.features.contains(RoadFeatureSet::WIDE_SIDEWALK)
            && !self.features.contains(RoadFeatureSet::SIDEWALK)
        {
            return Err(RoadProfileError::IncompatibleFeatures);
        }

        // Cross-section sum (overflow already ruled out by the early checked sum).
        if component_sum != self.cross_section.total_width_mm {
            return Err(RoadProfileError::CrossSectionSumMismatch);
        }
        if self.cross_section.total_width_mm == 0 {
            return Err(RoadProfileError::InvalidDimensions);
        }

        // Feature ↔ dimension
        if self.features.contains(RoadFeatureSet::SIDEWALK) && !self.cross_section.sidewalk_any() {
            return Err(RoadProfileError::DimensionFeatureMismatch);
        }
        if self.cross_section.sidewalk_any() && !self.features.contains(RoadFeatureSet::SIDEWALK) {
            return Err(RoadProfileError::DimensionFeatureMismatch);
        }
        if self.features.contains(RoadFeatureSet::WIDE_SIDEWALK) {
            let wide = self
                .cross_section
                .sidewalk_left_mm
                .max(self.cross_section.sidewalk_right_mm);
            if wide < SIDEWALK_WIDE_MM {
                return Err(RoadProfileError::DimensionFeatureMismatch);
            }
        }
        if self.features.contains(RoadFeatureSet::PARKING) && !self.cross_section.parking_any() {
            return Err(RoadProfileError::DimensionFeatureMismatch);
        }
        if self.cross_section.parking_any() && !self.features.contains(RoadFeatureSet::PARKING) {
            return Err(RoadProfileError::DimensionFeatureMismatch);
        }
        if self.features.contains(RoadFeatureSet::BIKE_LANE) && !self.cross_section.bike_any() {
            return Err(RoadProfileError::DimensionFeatureMismatch);
        }
        if self.cross_section.bike_any() && !self.features.contains(RoadFeatureSet::BIKE_LANE) {
            return Err(RoadProfileError::DimensionFeatureMismatch);
        }
        if self.features.contains(RoadFeatureSet::MEDIAN) && self.cross_section.median_mm == 0 {
            return Err(RoadProfileError::DimensionFeatureMismatch);
        }
        if self.cross_section.median_mm > 0 && !self.features.contains(RoadFeatureSet::MEDIAN) {
            return Err(RoadProfileError::DimensionFeatureMismatch);
        }
        if (self.features.contains(RoadFeatureSet::GRASS_VERGE)
            || self.features.contains(RoadFeatureSet::TREE_VERGE))
            && !self.cross_section.verge_any()
        {
            return Err(RoadProfileError::DimensionFeatureMismatch);
        }
        if self.cross_section.verge_any()
            && !(self.features.contains(RoadFeatureSet::GRASS_VERGE)
                || self.features.contains(RoadFeatureSet::TREE_VERGE))
        {
            return Err(RoadProfileError::DimensionFeatureMismatch);
        }

        if self.cost.cost_per_tile_minor_units <= 0 {
            return Err(RoadProfileError::InvalidCost);
        }
        if matches!(self.class, RoadClass::Highway)
            && matches!(self.surface, RoadSurface::Dirt | RoadSurface::Gravel)
        {
            return Err(RoadProfileError::IncompatibleClassSurface);
        }

        let frontage_zones = self.access.frontage_zones;
        if frontage_zones.has_unknown_bits()
            || self.access.grants_zoning_frontage != !frontage_zones.is_empty()
            || (frontage_zones.allows(ZoneKind::Industrial)
                && !(self.access.allows_delivery && self.access.allows_service))
        {
            return Err(RoadProfileError::IncompatibleAccessPolicy);
        }

        Ok(())
    }
}

/// Immutable view over a `'static` profile table.
///
/// The catalog is just a handle (a shared slice), so it is `Copy`. Lookups return
/// `&'static RoadProfile`: the data lives in static storage, not in the catalog
/// value, so results stay valid even if the catalog handle is a temporary, e.g.
/// `RoadProfileCatalog::builtin().get(id)`.
#[derive(Clone, Copy, Debug)]
pub struct RoadProfileCatalog {
    profiles: &'static [RoadProfile],
}

impl RoadProfileCatalog {
    pub const fn builtin() -> Self {
        Self {
            profiles: BUILTIN_PROFILES,
        }
    }

    pub const fn len(&self) -> usize {
        self.profiles.len()
    }

    pub const fn is_empty(&self) -> bool {
        self.profiles.is_empty()
    }

    pub fn get(&self, id: RoadProfileId) -> Option<&'static RoadProfile> {
        self.profiles
            .binary_search_by_key(&id, |profile| profile.id)
            .ok()
            .map(|index| &self.profiles[index])
    }

    /// Validates the immutable built-in table once per process.
    pub fn ensure_builtin_valid() -> Result<(), RoadProfileError> {
        static VALIDATION: OnceLock<Result<(), RoadProfileError>> = OnceLock::new();
        *VALIDATION.get_or_init(|| Self::builtin().validate_all())
    }

    pub fn iter(&self) -> std::slice::Iter<'static, RoadProfile> {
        self.profiles.iter()
    }

    pub fn validate_all(&self) -> Result<(), RoadProfileError> {
        Self::validate_profiles(self.profiles)
    }

    pub fn validate_profiles(profiles: &[RoadProfile]) -> Result<(), RoadProfileError> {
        let mut seen = BTreeSet::new();
        for profile in profiles {
            profile.validate()?;
            if !seen.insert(profile.id) {
                return Err(RoadProfileError::DuplicateId(profile.id));
            }
        }
        Ok(())
    }
}

/// Default / reference component widths used by built-in profiles (mm).
const LANE_W: u32 = 3_500;
const SIDEWALK_STD_MM: u32 = 1_500;
const SIDEWALK_WIDE_MM: u32 = 2_500;
const MEDIAN_STD_MM: u32 = 2_000;
const MEDIAN_WIDE_MM: u32 = 3_000;
const SHOULDER_MM: u32 = 2_000;
const TRAM_TRACK_W: u32 = 2_900;
/// No built-in profile has a bike lane yet; only the tests use this reference width.
#[cfg(test)]
const BIKE_LANE_MM: u32 = 1_500;

/// Supported physical dimension ranges (mm). Zero means “absent” except where noted.
pub mod dimension_ranges {
    /// Motor lane width when motor lanes > 0.
    pub const MOTOR_LANE_MIN_MM: u32 = 2_500;
    pub const MOTOR_LANE_MAX_MM: u32 = 4_500;
    /// Single tram track width when tracks > 0.
    pub const TRAM_TRACK_MIN_MM: u32 = 2_000;
    pub const TRAM_TRACK_MAX_MM: u32 = 4_000;
    /// Dedicated pedestrian path surface (Pedestrian class).
    pub const PEDESTRIAN_PATH_MIN_MM: u32 = 1_000;
    pub const PEDESTRIAN_PATH_MAX_MM: u32 = 12_000;
    /// Per-side sidewalk width when SIDEWALK feature is set.
    pub const SIDEWALK_MIN_MM: u32 = 1_000;
    pub const SIDEWALK_MAX_MM: u32 = 4_000;
    pub const PARKING_MIN_MM: u32 = 1_800;
    pub const PARKING_MAX_MM: u32 = 3_000;
    pub const BIKE_MIN_MM: u32 = 1_000;
    pub const BIKE_MAX_MM: u32 = 2_500;
    pub const SHOULDER_MIN_MM: u32 = 500;
    pub const SHOULDER_MAX_MM: u32 = 4_000;
    pub const MEDIAN_MIN_MM: u32 = 500;
    pub const MEDIAN_MAX_MM: u32 = 6_000;
    pub const VERGE_MIN_MM: u32 = 500;
    pub const VERGE_MAX_MM: u32 = 6_000;
}

/// Zero means "absent" and is accepted here; callers that *require* a component reject
/// zero beforehand. Any non-zero width must lie in `min..=max`.
fn check_optional_range(width: u32, min: u32, max: u32) -> Result<(), RoadProfileError> {
    if width != 0 && !(min..=max).contains(&width) {
        Err(RoadProfileError::DimensionOutOfRange)
    } else {
        Ok(())
    }
}

const fn checked_mul_u32(a: u32, b: u32) -> u32 {
    match a.checked_mul(b) {
        Some(v) => v,
        None => panic!("cross-section multiplication overflow"),
    }
}

const fn checked_add_u32(a: u32, b: u32) -> u32 {
    match a.checked_add(b) {
        Some(v) => v,
        None => panic!("cross-section addition overflow"),
    }
}

/// Build a cross-section; total is the checked component sum (same formula as `component_sum`).
///
/// Positional arguments keep the built-in table compact and const-evaluable.
#[allow(clippy::too_many_arguments)]
const fn cs(
    motor_lane_w: u32,
    motor_lane_count: u16,
    ped_path: u32,
    tram_track_w: u32,
    tram_tracks: u8,
    sw_l: u32,
    sw_r: u32,
    park_l: u32,
    park_r: u32,
    bike_l: u32,
    bike_r: u32,
    sh_l: u32,
    sh_r: u32,
    median: u32,
    verge_l: u32,
    verge_r: u32,
) -> RoadCrossSectionMm {
    let motor = checked_mul_u32(motor_lane_w, motor_lane_count as u32);
    let tram = checked_mul_u32(tram_track_w, tram_tracks as u32);
    let mut total = 0u32;
    let parts = [
        motor, tram, ped_path, sw_l, sw_r, park_l, park_r, bike_l, bike_r, sh_l, sh_r, median,
        verge_l, verge_r,
    ];
    let mut i = 0;
    while i < parts.len() {
        total = checked_add_u32(total, parts[i]);
        i += 1;
    }
    RoadCrossSectionMm {
        motor_lane_width_mm: motor_lane_w,
        pedestrian_path_width_mm: ped_path,
        tram_track_width_mm: tram_track_w,
        sidewalk_left_mm: sw_l,
        sidewalk_right_mm: sw_r,
        parking_left_mm: park_l,
        parking_right_mm: park_r,
        bike_left_mm: bike_l,
        bike_right_mm: bike_r,
        shoulder_left_mm: sh_l,
        shoulder_right_mm: sh_r,
        median_mm: median,
        verge_left_mm: verge_l,
        verge_right_mm: verge_r,
        total_width_mm: total,
    }
}

static BUILTIN_PROFILES: &[RoadProfile] = &[
    RoadProfile {
        id: profile_ids::DIRT_LOCAL_TWO_WAY,
        name: "Dirt Local Two-Way",
        class: RoadClass::Small,
        surface: RoadSurface::Dirt,
        lanes: LaneLayout::two_way(1),
        transit: TransitWay::None,
        bus_lanes: BusLaneAllocation::NONE,
        access: RoadAccessPolicy::full_access_with_frontage(),
        features: RoadFeatureSet::NONE,
        cross_section: cs(LANE_W, 2, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0),
        cost: RoadConstructionCost {
            cost_per_tile_minor_units: 5_000,
        },
        speed: SpeedClass::Low,
        noise: NoiseClass::Quiet,
        maintenance: MaintenanceClass::Minimal,
        quay_compatible: false,
    },
    RoadProfile {
        id: profile_ids::GRAVEL_LOCAL_TWO_WAY,
        name: "Gravel Local Two-Way",
        class: RoadClass::Small,
        surface: RoadSurface::Gravel,
        lanes: LaneLayout::two_way(1),
        transit: TransitWay::None,
        bus_lanes: BusLaneAllocation::NONE,
        access: RoadAccessPolicy::full_access_with_frontage(),
        features: RoadFeatureSet::NONE,
        cross_section: cs(LANE_W, 2, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0),
        cost: RoadConstructionCost {
            cost_per_tile_minor_units: 8_000,
        },
        speed: SpeedClass::Low,
        noise: NoiseClass::Quiet,
        maintenance: MaintenanceClass::Low,
        quay_compatible: false,
    },
    RoadProfile {
        id: profile_ids::GRAVEL_ONE_WAY,
        name: "Gravel One-Way",
        class: RoadClass::Small,
        surface: RoadSurface::Gravel,
        lanes: LaneLayout::one_way(1),
        transit: TransitWay::None,
        bus_lanes: BusLaneAllocation::NONE,
        access: RoadAccessPolicy::full_access_with_frontage(),
        features: RoadFeatureSet::NONE,
        cross_section: cs(LANE_W, 1, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0),
        cost: RoadConstructionCost {
            cost_per_tile_minor_units: 6_000,
        },
        speed: SpeedClass::Low,
        noise: NoiseClass::Quiet,
        maintenance: MaintenanceClass::Low,
        quay_compatible: false,
    },
    RoadProfile {
        id: profile_ids::ALLEY_TWO_WAY,
        name: "Alley Two-Way",
        class: RoadClass::Small,
        surface: RoadSurface::Asphalt,
        lanes: LaneLayout::two_way(1),
        transit: TransitWay::None,
        bus_lanes: BusLaneAllocation::NONE,
        access: RoadAccessPolicy::alley_with_frontage(),
        features: RoadFeatureSet::NONE,
        cross_section: cs(3_000, 2, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0),
        cost: RoadConstructionCost {
            cost_per_tile_minor_units: 10_000,
        },
        speed: SpeedClass::Low,
        noise: NoiseClass::Quiet,
        maintenance: MaintenanceClass::Low,
        quay_compatible: false,
    },
    RoadProfile {
        id: profile_ids::ALLEY_ONE_WAY,
        name: "One-Way Alley",
        class: RoadClass::Small,
        surface: RoadSurface::Asphalt,
        lanes: LaneLayout::one_way(1),
        transit: TransitWay::None,
        bus_lanes: BusLaneAllocation::NONE,
        access: RoadAccessPolicy::alley_with_frontage(),
        features: RoadFeatureSet::NONE,
        cross_section: cs(4_000, 1, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0),
        cost: RoadConstructionCost {
            cost_per_tile_minor_units: 8_000,
        },
        speed: SpeedClass::Low,
        noise: NoiseClass::Quiet,
        maintenance: MaintenanceClass::Low,
        quay_compatible: false,
    },
    RoadProfile {
        id: profile_ids::SMALL_TWO_LANE_TWO_WAY,
        name: "Small Two-Lane Two-Way",
        class: RoadClass::Small,
        surface: RoadSurface::Asphalt,
        lanes: LaneLayout::two_way(1),
        transit: TransitWay::None,
        bus_lanes: BusLaneAllocation::NONE,
        access: RoadAccessPolicy::full_access_with_frontage(),
        features: RoadFeatureSet::SIDEWALK,
        cross_section: cs(
            LANE_W,
            2,
            0,
            0,
            0,
            SIDEWALK_STD_MM,
            SIDEWALK_STD_MM,
            0,
            0,
            0,
            0,
            0,
            0,
            0,
            0,
            0,
        ),
        cost: RoadConstructionCost {
            cost_per_tile_minor_units: DEFAULT_LEGACY_ROAD_COST_PER_TILE_MINOR_UNITS,
        },
        speed: SpeedClass::Low,
        noise: NoiseClass::Moderate,
        maintenance: MaintenanceClass::Standard,
        quay_compatible: true,
    },
    RoadProfile {
        id: profile_ids::SMALL_TWO_LANE_ONE_WAY,
        name: "Small Two-Lane One-Way",
        class: RoadClass::Small,
        surface: RoadSurface::Asphalt,
        lanes: LaneLayout::one_way(2),
        transit: TransitWay::None,
        bus_lanes: BusLaneAllocation::NONE,
        access: RoadAccessPolicy::full_access_with_frontage(),
        features: RoadFeatureSet::SIDEWALK,
        cross_section: cs(
            LANE_W,
            2,
            0,
            0,
            0,
            SIDEWALK_STD_MM,
            SIDEWALK_STD_MM,
            0,
            0,
            0,
            0,
            0,
            0,
            0,
            0,
            0,
        ),
        cost: RoadConstructionCost {
            cost_per_tile_minor_units: DEFAULT_LEGACY_ROAD_COST_PER_TILE_MINOR_UNITS,
        },
        speed: SpeedClass::Low,
        noise: NoiseClass::Moderate,
        maintenance: MaintenanceClass::Standard,
        quay_compatible: true,
    },
    RoadProfile {
        id: profile_ids::MEDIUM_FOUR_LANE_TWO_WAY,
        name: "Medium Four-Lane Two-Way",
        class: RoadClass::Medium,
        surface: RoadSurface::Asphalt,
        lanes: LaneLayout::two_way(2),
        transit: TransitWay::None,
        bus_lanes: BusLaneAllocation::NONE,
        access: RoadAccessPolicy::full_access_with_frontage(),
        features: RoadFeatureSet::SIDEWALK.union(RoadFeatureSet::MEDIAN),
        cross_section: cs(
            LANE_W,
            4,
            0,
            0,
            0,
            SIDEWALK_STD_MM,
            SIDEWALK_STD_MM,
            0,
            0,
            0,
            0,
            0,
            0,
            MEDIAN_STD_MM,
            0,
            0,
        ),
        cost: RoadConstructionCost {
            cost_per_tile_minor_units: DEFAULT_LEGACY_ROAD_COST_PER_TILE_MINOR_UNITS,
        },
        speed: SpeedClass::Medium,
        noise: NoiseClass::Moderate,
        maintenance: MaintenanceClass::Standard,
        quay_compatible: true,
    },
    RoadProfile {
        id: profile_ids::MEDIUM_ASYMMETRIC_3_1,
        name: "Medium Asymmetric 3+1",
        class: RoadClass::Medium,
        surface: RoadSurface::Asphalt,
        lanes: LaneLayout::asymmetric(3, 1),
        transit: TransitWay::None,
        bus_lanes: BusLaneAllocation::NONE,
        access: RoadAccessPolicy::full_access_with_frontage(),
        features: RoadFeatureSet::SIDEWALK.union(RoadFeatureSet::MEDIAN),
        cross_section: cs(
            LANE_W,
            4,
            0,
            0,
            0,
            SIDEWALK_STD_MM,
            SIDEWALK_STD_MM,
            0,
            0,
            0,
            0,
            0,
            0,
            MEDIAN_STD_MM,
            0,
            0,
        ),
        cost: RoadConstructionCost {
            cost_per_tile_minor_units: DEFAULT_LEGACY_ROAD_COST_PER_TILE_MINOR_UNITS,
        },
        speed: SpeedClass::Medium,
        noise: NoiseClass::Moderate,
        maintenance: MaintenanceClass::Standard,
        quay_compatible: true,
    },
    RoadProfile {
        id: profile_ids::MEDIUM_ASYMMETRIC_3_2,
        name: "Medium Asymmetric 3+2",
        class: RoadClass::Medium,
        surface: RoadSurface::Asphalt,
        lanes: LaneLayout::asymmetric(3, 2),
        transit: TransitWay::None,
        bus_lanes: BusLaneAllocation::NONE,
        access: RoadAccessPolicy::full_access_with_frontage(),
        features: RoadFeatureSet::SIDEWALK.union(RoadFeatureSet::MEDIAN),
        cross_section: cs(
            LANE_W,
            5,
            0,
            0,
            0,
            SIDEWALK_STD_MM,
            SIDEWALK_STD_MM,
            0,
            0,
            0,
            0,
            0,
            0,
            MEDIAN_STD_MM,
            0,
            0,
        ),
        cost: RoadConstructionCost {
            cost_per_tile_minor_units: DEFAULT_LEGACY_ROAD_COST_PER_TILE_MINOR_UNITS,
        },
        speed: SpeedClass::Medium,
        noise: NoiseClass::Moderate,
        maintenance: MaintenanceClass::Standard,
        quay_compatible: true,
    },
    RoadProfile {
        id: profile_ids::LARGE_SIX_LANE_TWO_WAY,
        name: "Large Six-Lane Two-Way",
        class: RoadClass::Large,
        surface: RoadSurface::Asphalt,
        lanes: LaneLayout::two_way(3),
        transit: TransitWay::None,
        bus_lanes: BusLaneAllocation::NONE,
        access: RoadAccessPolicy::full_access_with_frontage(),
        features: RoadFeatureSet::SIDEWALK
            .union(RoadFeatureSet::WIDE_SIDEWALK)
            .union(RoadFeatureSet::MEDIAN),
        cross_section: cs(
            LANE_W,
            6,
            0,
            0,
            0,
            SIDEWALK_WIDE_MM,
            SIDEWALK_WIDE_MM,
            0,
            0,
            0,
            0,
            0,
            0,
            MEDIAN_WIDE_MM,
            0,
            0,
        ),
        cost: RoadConstructionCost {
            cost_per_tile_minor_units: 45_000,
        },
        speed: SpeedClass::High,
        noise: NoiseClass::Loud,
        maintenance: MaintenanceClass::High,
        quay_compatible: false,
    },
    RoadProfile {
        id: profile_ids::LARGE_ASYMMETRIC_4_2,
        name: "Large Asymmetric 4+2",
        class: RoadClass::Large,
        surface: RoadSurface::Asphalt,
        lanes: LaneLayout::asymmetric(4, 2),
        transit: TransitWay::None,
        bus_lanes: BusLaneAllocation::NONE,
        access: RoadAccessPolicy::full_access_with_frontage(),
        features: RoadFeatureSet::SIDEWALK
            .union(RoadFeatureSet::WIDE_SIDEWALK)
            .union(RoadFeatureSet::MEDIAN),
        cross_section: cs(
            LANE_W,
            6,
            0,
            0,
            0,
            SIDEWALK_WIDE_MM,
            SIDEWALK_WIDE_MM,
            0,
            0,
            0,
            0,
            0,
            0,
            MEDIAN_WIDE_MM,
            0,
            0,
        ),
        cost: RoadConstructionCost {
            cost_per_tile_minor_units: 45_000,
        },
        speed: SpeedClass::High,
        noise: NoiseClass::Loud,
        maintenance: MaintenanceClass::High,
        quay_compatible: false,
    },
    RoadProfile {
        id: profile_ids::LARGE_ASYMMETRIC_5_2,
        name: "Large Asymmetric 5+2",
        class: RoadClass::Large,
        surface: RoadSurface::Asphalt,
        lanes: LaneLayout::asymmetric(5, 2),
        transit: TransitWay::None,
        bus_lanes: BusLaneAllocation::NONE,
        access: RoadAccessPolicy::full_access_with_frontage(),
        features: RoadFeatureSet::SIDEWALK
            .union(RoadFeatureSet::WIDE_SIDEWALK)
            .union(RoadFeatureSet::MEDIAN),
        cross_section: cs(
            LANE_W,
            7,
            0,
            0,
            0,
            SIDEWALK_WIDE_MM,
            SIDEWALK_WIDE_MM,
            0,
            0,
            0,
            0,
            0,
            0,
            MEDIAN_WIDE_MM,
            0,
            0,
        ),
        cost: RoadConstructionCost {
            cost_per_tile_minor_units: 52_000,
        },
        speed: SpeedClass::High,
        noise: NoiseClass::Loud,
        maintenance: MaintenanceClass::High,
        quay_compatible: false,
    },
    RoadProfile {
        id: profile_ids::HIGHWAY_TWO_LANE,
        name: "Highway Two-Lane",
        class: RoadClass::Highway,
        surface: RoadSurface::Concrete,
        lanes: LaneLayout::two_way(1),
        transit: TransitWay::None,
        bus_lanes: BusLaneAllocation::NONE,
        access: RoadAccessPolicy::highway_no_frontage(),
        features: RoadFeatureSet::SOUND_BARRIER,
        cross_section: cs(
            LANE_W,
            2,
            0,
            0,
            0,
            0,
            0,
            0,
            0,
            0,
            0,
            SHOULDER_MM,
            SHOULDER_MM,
            0,
            0,
            0,
        ),
        cost: RoadConstructionCost {
            cost_per_tile_minor_units: 60_000,
        },
        speed: SpeedClass::Highway,
        noise: NoiseClass::VeryLoud,
        maintenance: MaintenanceClass::High,
        quay_compatible: false,
    },
    RoadProfile {
        id: profile_ids::HIGHWAY_THREE_LANE,
        name: "Highway Three-Lane",
        class: RoadClass::Highway,
        surface: RoadSurface::Concrete,
        lanes: LaneLayout::asymmetric(2, 1),
        transit: TransitWay::None,
        bus_lanes: BusLaneAllocation::NONE,
        access: RoadAccessPolicy::highway_no_frontage(),
        features: RoadFeatureSet::SOUND_BARRIER.union(RoadFeatureSet::MEDIAN),
        cross_section: cs(
            LANE_W,
            3,
            0,
            0,
            0,
            0,
            0,
            0,
            0,
            0,
            0,
            SHOULDER_MM,
            SHOULDER_MM,
            MEDIAN_STD_MM,
            0,
            0,
        ),
        cost: RoadConstructionCost {
            cost_per_tile_minor_units: 75_000,
        },
        speed: SpeedClass::Highway,
        noise: NoiseClass::VeryLoud,
        maintenance: MaintenanceClass::High,
        quay_compatible: false,
    },
    RoadProfile {
        id: profile_ids::HIGHWAY_FOUR_LANE,
        name: "Highway Four-Lane",
        class: RoadClass::Highway,
        surface: RoadSurface::Concrete,
        lanes: LaneLayout::two_way(2),
        transit: TransitWay::None,
        bus_lanes: BusLaneAllocation::NONE,
        access: RoadAccessPolicy::highway_no_frontage(),
        features: RoadFeatureSet::SOUND_BARRIER.union(RoadFeatureSet::MEDIAN),
        cross_section: cs(
            LANE_W,
            4,
            0,
            0,
            0,
            0,
            0,
            0,
            0,
            0,
            0,
            SHOULDER_MM,
            SHOULDER_MM,
            MEDIAN_STD_MM,
            0,
            0,
        ),
        cost: RoadConstructionCost {
            cost_per_tile_minor_units: 90_000,
        },
        speed: SpeedClass::Highway,
        noise: NoiseClass::VeryLoud,
        maintenance: MaintenanceClass::High,
        quay_compatible: false,
    },
    RoadProfile {
        id: profile_ids::HIGHWAY_SIX_LANE,
        name: "Highway Six-Lane",
        class: RoadClass::Highway,
        surface: RoadSurface::Concrete,
        lanes: LaneLayout::two_way(3),
        transit: TransitWay::None,
        bus_lanes: BusLaneAllocation::NONE,
        access: RoadAccessPolicy::highway_no_frontage(),
        features: RoadFeatureSet::SOUND_BARRIER.union(RoadFeatureSet::MEDIAN),
        cross_section: cs(
            LANE_W,
            6,
            0,
            0,
            0,
            0,
            0,
            0,
            0,
            0,
            0,
            SHOULDER_MM,
            SHOULDER_MM,
            MEDIAN_WIDE_MM,
            0,
            0,
        ),
        cost: RoadConstructionCost {
            cost_per_tile_minor_units: 120_000,
        },
        speed: SpeedClass::Highway,
        noise: NoiseClass::VeryLoud,
        maintenance: MaintenanceClass::High,
        quay_compatible: false,
    },
    RoadProfile {
        id: profile_ids::HIGHWAY_ASYMMETRIC_3_2,
        name: "Highway Asymmetric 3+2",
        class: RoadClass::Highway,
        surface: RoadSurface::Concrete,
        lanes: LaneLayout::asymmetric(3, 2),
        transit: TransitWay::None,
        bus_lanes: BusLaneAllocation::NONE,
        access: RoadAccessPolicy::highway_no_frontage(),
        features: RoadFeatureSet::SOUND_BARRIER.union(RoadFeatureSet::MEDIAN),
        cross_section: cs(
            LANE_W,
            5,
            0,
            0,
            0,
            0,
            0,
            0,
            0,
            0,
            0,
            SHOULDER_MM,
            SHOULDER_MM,
            MEDIAN_STD_MM,
            0,
            0,
        ),
        cost: RoadConstructionCost {
            cost_per_tile_minor_units: 105_000,
        },
        speed: SpeedClass::Highway,
        noise: NoiseClass::VeryLoud,
        maintenance: MaintenanceClass::High,
        quay_compatible: false,
    },
    RoadProfile {
        id: profile_ids::HIGHWAY_ASYMMETRIC_4_2,
        name: "Highway Asymmetric 4+2",
        class: RoadClass::Highway,
        surface: RoadSurface::Concrete,
        lanes: LaneLayout::asymmetric(4, 2),
        transit: TransitWay::None,
        bus_lanes: BusLaneAllocation::NONE,
        access: RoadAccessPolicy::highway_no_frontage(),
        features: RoadFeatureSet::SOUND_BARRIER.union(RoadFeatureSet::MEDIAN),
        cross_section: cs(
            LANE_W,
            6,
            0,
            0,
            0,
            0,
            0,
            0,
            0,
            0,
            0,
            SHOULDER_MM,
            SHOULDER_MM,
            MEDIAN_WIDE_MM,
            0,
            0,
        ),
        cost: RoadConstructionCost {
            cost_per_tile_minor_units: 120_000,
        },
        speed: SpeedClass::Highway,
        noise: NoiseClass::VeryLoud,
        maintenance: MaintenanceClass::High,
        quay_compatible: false,
    },
    RoadProfile {
        id: profile_ids::HIGHWAY_ASYMMETRIC_5_2,
        name: "Highway Asymmetric 5+2",
        class: RoadClass::Highway,
        surface: RoadSurface::Concrete,
        lanes: LaneLayout::asymmetric(5, 2),
        transit: TransitWay::None,
        bus_lanes: BusLaneAllocation::NONE,
        access: RoadAccessPolicy::highway_no_frontage(),
        features: RoadFeatureSet::SOUND_BARRIER.union(RoadFeatureSet::MEDIAN),
        cross_section: cs(
            LANE_W,
            7,
            0,
            0,
            0,
            0,
            0,
            0,
            0,
            0,
            0,
            SHOULDER_MM,
            SHOULDER_MM,
            MEDIAN_WIDE_MM,
            0,
            0,
        ),
        cost: RoadConstructionCost {
            cost_per_tile_minor_units: 135_000,
        },
        speed: SpeedClass::Highway,
        noise: NoiseClass::VeryLoud,
        maintenance: MaintenanceClass::High,
        quay_compatible: false,
    },
    RoadProfile {
        id: profile_ids::PEDESTRIAN_PATH,
        name: "Pedestrian Path",
        class: RoadClass::Pedestrian,
        surface: RoadSurface::Dirt,
        lanes: LaneLayout::NON_MOTORIZED,
        transit: TransitWay::None,
        bus_lanes: BusLaneAllocation::NONE,
        access: RoadAccessPolicy::pedestrian_with_frontage(),
        features: RoadFeatureSet::NONE,
        cross_section: cs(0, 0, 2_000, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0),
        cost: RoadConstructionCost {
            cost_per_tile_minor_units: 2_000,
        },
        speed: SpeedClass::Walking,
        noise: NoiseClass::Quiet,
        maintenance: MaintenanceClass::Minimal,
        quay_compatible: true,
    },
    RoadProfile {
        id: profile_ids::PEDESTRIAN_STREET,
        name: "Pedestrian Street",
        class: RoadClass::Pedestrian,
        surface: RoadSurface::Concrete,
        lanes: LaneLayout::NON_MOTORIZED,
        transit: TransitWay::None,
        bus_lanes: BusLaneAllocation::NONE,
        access: RoadAccessPolicy::pedestrian_street_with_frontage(),
        features: RoadFeatureSet::SIDEWALK.union(RoadFeatureSet::WIDE_SIDEWALK),
        cross_section: cs(
            0,
            0,
            0,
            0,
            0,
            SIDEWALK_WIDE_MM,
            SIDEWALK_WIDE_MM,
            0,
            0,
            0,
            0,
            0,
            0,
            0,
            0,
            0,
        ),
        cost: RoadConstructionCost {
            cost_per_tile_minor_units: 12_000,
        },
        speed: SpeedClass::Walking,
        noise: NoiseClass::Quiet,
        maintenance: MaintenanceClass::Low,
        quay_compatible: true,
    },
    RoadProfile {
        id: profile_ids::BUS_SERVICE_ONLY,
        name: "Bus/Service-Only",
        class: RoadClass::Transit,
        surface: RoadSurface::Asphalt,
        lanes: LaneLayout::two_way(1),
        transit: TransitWay::None,
        bus_lanes: BusLaneAllocation {
            forward: 1,
            reverse: 1,
        },
        access: RoadAccessPolicy::bus_service_no_frontage(),
        features: RoadFeatureSet::SIDEWALK.union(RoadFeatureSet::BUS_LANE),
        cross_section: cs(
            LANE_W,
            2,
            0,
            0,
            0,
            SIDEWALK_STD_MM,
            SIDEWALK_STD_MM,
            0,
            0,
            0,
            0,
            0,
            0,
            0,
            0,
            0,
        ),
        cost: RoadConstructionCost {
            cost_per_tile_minor_units: 22_000,
        },
        speed: SpeedClass::Medium,
        noise: NoiseClass::Moderate,
        maintenance: MaintenanceClass::Standard,
        quay_compatible: false,
    },
    RoadProfile {
        id: profile_ids::TRAM_ONLY,
        name: "Tram-Only Alignment",
        class: RoadClass::Transit,
        surface: RoadSurface::Concrete,
        lanes: LaneLayout::NON_MOTORIZED,
        transit: TransitWay::tram(2),
        bus_lanes: BusLaneAllocation::NONE,
        access: RoadAccessPolicy::tram_only_no_frontage(),
        features: RoadFeatureSet::TRAM_TRACKS.union(RoadFeatureSet::SIDEWALK),
        cross_section: cs(
            0,
            0,
            0,
            TRAM_TRACK_W,
            2,
            SIDEWALK_STD_MM,
            SIDEWALK_STD_MM,
            0,
            0,
            0,
            0,
            0,
            0,
            0,
            0,
            0,
        ),
        cost: RoadConstructionCost {
            cost_per_tile_minor_units: 35_000,
        },
        speed: SpeedClass::Medium,
        noise: NoiseClass::Moderate,
        maintenance: MaintenanceClass::High,
        quay_compatible: false,
    },
    RoadProfile {
        id: profile_ids::SMALL_PARKING_STREET,
        name: "Small Parking Street",
        class: RoadClass::Small,
        surface: RoadSurface::Asphalt,
        lanes: LaneLayout::two_way(1),
        transit: TransitWay::None,
        bus_lanes: BusLaneAllocation::NONE,
        access: RoadAccessPolicy::full_access_with_frontage(),
        features: RoadFeatureSet::SIDEWALK.union(RoadFeatureSet::PARKING),
        cross_section: cs(
            LANE_W,
            2,
            0,
            0,
            0,
            SIDEWALK_STD_MM,
            SIDEWALK_STD_MM,
            dimension_ranges::PARKING_MIN_MM,
            0,
            0,
            0,
            0,
            0,
            0,
            0,
            0,
        ),
        cost: RoadConstructionCost {
            cost_per_tile_minor_units: 20_000,
        },
        speed: SpeedClass::Low,
        noise: NoiseClass::Moderate,
        maintenance: MaintenanceClass::Standard,
        quay_compatible: true,
    },
    RoadProfile {
        id: profile_ids::SMALL_BIKE_LANE_STREET,
        name: "Small Bike-Lane Street",
        class: RoadClass::Small,
        surface: RoadSurface::Asphalt,
        lanes: LaneLayout::two_way(1),
        transit: TransitWay::None,
        bus_lanes: BusLaneAllocation::NONE,
        access: RoadAccessPolicy::full_access_with_frontage(),
        features: RoadFeatureSet::SIDEWALK.union(RoadFeatureSet::BIKE_LANE),
        cross_section: cs(
            LANE_W,
            2,
            0,
            0,
            0,
            SIDEWALK_STD_MM,
            SIDEWALK_STD_MM,
            0,
            0,
            1_500,
            1_500,
            0,
            0,
            0,
            0,
            0,
        ),
        cost: RoadConstructionCost {
            cost_per_tile_minor_units: 22_000,
        },
        speed: SpeedClass::Low,
        noise: NoiseClass::Moderate,
        maintenance: MaintenanceClass::Standard,
        quay_compatible: true,
    },
    RoadProfile {
        id: profile_ids::SMALL_TREE_VERGE_STREET,
        name: "Small Tree-Verge Street",
        class: RoadClass::Small,
        surface: RoadSurface::Asphalt,
        lanes: LaneLayout::two_way(1),
        transit: TransitWay::None,
        bus_lanes: BusLaneAllocation::NONE,
        access: RoadAccessPolicy::full_access_with_frontage(),
        features: RoadFeatureSet::SIDEWALK.union(RoadFeatureSet::TREE_VERGE),
        cross_section: cs(
            LANE_W,
            2,
            0,
            0,
            0,
            SIDEWALK_STD_MM,
            SIDEWALK_STD_MM,
            0,
            0,
            0,
            0,
            0,
            0,
            0,
            dimension_ranges::VERGE_MIN_MM,
            dimension_ranges::VERGE_MIN_MM,
        ),
        cost: RoadConstructionCost {
            cost_per_tile_minor_units: 22_000,
        },
        speed: SpeedClass::Low,
        noise: NoiseClass::Quiet,
        maintenance: MaintenanceClass::Standard,
        quay_compatible: true,
    },
    RoadProfile {
        id: profile_ids::SMALL_GRASS_VERGE_STREET,
        name: "Small Grass-Verge Street",
        class: RoadClass::Small,
        surface: RoadSurface::Asphalt,
        lanes: LaneLayout::two_way(1),
        transit: TransitWay::None,
        bus_lanes: BusLaneAllocation::NONE,
        access: RoadAccessPolicy::full_access_with_frontage(),
        features: RoadFeatureSet::SIDEWALK.union(RoadFeatureSet::GRASS_VERGE),
        cross_section: cs(
            LANE_W,
            2,
            0,
            0,
            0,
            SIDEWALK_STD_MM,
            SIDEWALK_STD_MM,
            0,
            0,
            0,
            0,
            0,
            0,
            0,
            dimension_ranges::VERGE_MIN_MM,
            dimension_ranges::VERGE_MIN_MM,
        ),
        cost: RoadConstructionCost {
            cost_per_tile_minor_units: 20_000,
        },
        speed: SpeedClass::Low,
        noise: NoiseClass::Quiet,
        maintenance: MaintenanceClass::Low,
        quay_compatible: true,
    },
    RoadProfile {
        id: profile_ids::MEDIUM_PARKING_AVENUE,
        name: "Medium Parking Avenue",
        class: RoadClass::Medium,
        surface: RoadSurface::Asphalt,
        lanes: LaneLayout::two_way(2),
        transit: TransitWay::None,
        bus_lanes: BusLaneAllocation::NONE,
        access: RoadAccessPolicy::full_access_with_frontage(),
        features: RoadFeatureSet::SIDEWALK
            .union(RoadFeatureSet::PARKING)
            .union(RoadFeatureSet::MEDIAN),
        cross_section: cs(
            LANE_W,
            4,
            0,
            0,
            0,
            SIDEWALK_STD_MM,
            SIDEWALK_STD_MM,
            dimension_ranges::PARKING_MIN_MM,
            dimension_ranges::PARKING_MIN_MM,
            0,
            0,
            0,
            0,
            MEDIAN_STD_MM,
            0,
            0,
        ),
        cost: RoadConstructionCost {
            cost_per_tile_minor_units: 32_000,
        },
        speed: SpeedClass::Medium,
        noise: NoiseClass::Moderate,
        maintenance: MaintenanceClass::Standard,
        quay_compatible: false,
    },
    RoadProfile {
        id: profile_ids::HIGHWAY_ONE_WAY_CARRIAGEWAY,
        name: "Highway One-Way Three-Lane",
        class: RoadClass::Highway,
        surface: RoadSurface::Concrete,
        lanes: LaneLayout::one_way(3),
        transit: TransitWay::None,
        bus_lanes: BusLaneAllocation::NONE,
        access: RoadAccessPolicy::highway_no_frontage(),
        features: RoadFeatureSet::SOUND_BARRIER,
        cross_section: cs(
            LANE_W,
            3,
            0,
            0,
            0,
            0,
            0,
            0,
            0,
            0,
            0,
            SHOULDER_MM,
            SHOULDER_MM,
            0,
            0,
            0,
        ),
        cost: RoadConstructionCost {
            cost_per_tile_minor_units: 75_000,
        },
        speed: SpeedClass::Highway,
        noise: NoiseClass::VeryLoud,
        maintenance: MaintenanceClass::High,
        quay_compatible: false,
    },
    RoadProfile {
        id: profile_ids::HIGHWAY_ONE_WAY_RAMP,
        name: "Highway One-Way Ramp",
        class: RoadClass::Highway,
        surface: RoadSurface::Concrete,
        lanes: LaneLayout::one_way(1),
        transit: TransitWay::None,
        bus_lanes: BusLaneAllocation::NONE,
        access: RoadAccessPolicy::highway_no_frontage(),
        features: RoadFeatureSet::SOUND_BARRIER,
        cross_section: cs(
            LANE_W,
            1,
            0,
            0,
            0,
            0,
            0,
            0,
            0,
            0,
            0,
            SHOULDER_MM,
            SHOULDER_MM,
            0,
            0,
            0,
        ),
        cost: RoadConstructionCost {
            cost_per_tile_minor_units: 45_000,
        },
        speed: SpeedClass::Highway,
        noise: NoiseClass::VeryLoud,
        maintenance: MaintenanceClass::High,
        quay_compatible: false,
    },
];

#[cfg(test)]
mod profile_catalog_tests {
    use super::profile_ids::*;
    use super::*;

    #[test]
    fn catalog_contains_all_31_builtin_profiles() {
        assert_eq!(RoadProfileCatalog::builtin().len(), 31);
    }

    #[test]
    fn builtin_profiles_are_sorted_by_id() {
        let ids: Vec<_> = RoadProfileCatalog::builtin()
            .iter()
            .map(|profile| profile.id)
            .collect();
        assert!(ids.windows(2).all(|pair| pair[0] < pair[1]));
    }

    #[test]
    fn road_profile_id_try_from_rejects_reserved_zero() {
        assert_eq!(
            RoadProfileId::try_from(0),
            Err("road profile ID zero is reserved")
        );
        assert_eq!(RoadProfileId::try_from(1), Ok(RoadProfileId(1)));
    }

    #[test]
    fn profile_id_deserialization_rejects_zero_and_preserves_stable_nonzero_ids() {
        use serde::de::value::{Error, U16Deserializer};

        assert!(RoadProfileId::deserialize(U16Deserializer::<Error>::new(0)).is_err());
        assert_eq!(
            RoadProfileId::deserialize(U16Deserializer::<Error>::new(25)).unwrap(),
            profile_ids::SMALL_PARKING_STREET
        );
        assert_eq!(
            RoadProfileId::deserialize(U16Deserializer::<Error>::new(u16::MAX)).unwrap(),
            RoadProfileId(u16::MAX)
        );
    }

    #[test]
    fn every_builtin_id_is_unique_and_non_zero() {
        let catalog = RoadProfileCatalog::builtin();
        let mut seen = BTreeSet::new();
        for profile in catalog.iter() {
            assert!(profile.id.is_valid());
            assert!(seen.insert(profile.id));
        }
        assert_eq!(seen.len(), catalog.len());
    }

    #[test]
    fn every_builtin_profile_passes_validation() {
        RoadProfileCatalog::builtin()
            .validate_all()
            .expect("built-in catalog must validate");
        RoadProfileCatalog::ensure_builtin_valid().expect("cached validation must pass");
    }

    #[test]
    fn every_profile_cross_section_is_internally_consistent() {
        for p in RoadProfileCatalog::builtin().iter() {
            let sum = p
                .cross_section
                .component_sum(p.lanes, p.transit)
                .expect("sum");
            assert_eq!(sum, p.cross_section.total_width_mm, "{}", p.name);
        }
    }

    #[test]
    fn feature_flags_match_dimensions() {
        for p in RoadProfileCatalog::builtin().iter() {
            if p.features.contains(RoadFeatureSet::SIDEWALK) {
                assert!(p.cross_section.sidewalk_any(), "{}", p.name);
            }
            if p.features.contains(RoadFeatureSet::PARKING) {
                assert!(p.cross_section.parking_any(), "{}", p.name);
            }
            if p.features.contains(RoadFeatureSet::BIKE_LANE) {
                assert!(p.cross_section.bike_any(), "{}", p.name);
            }
            if p.features.contains(RoadFeatureSet::MEDIAN) {
                assert!(p.cross_section.median_mm > 0, "{}", p.name);
            }
        }
    }

    #[test]
    fn lookup_by_id_returns_expected_profile() {
        let catalog = RoadProfileCatalog::builtin();
        let small = catalog.get(SMALL_TWO_LANE_TWO_WAY).unwrap();
        assert_eq!(small.lanes, LaneLayout::two_way(1));
        assert!(small.access.grants_zoning_frontage);
        let hwy = catalog.get(HIGHWAY_FOUR_LANE).unwrap();
        assert!(!hwy.access.grants_zoning_frontage);
    }

    #[test]
    fn lookup_result_outlives_temporary_catalog() {
        // Profiles live in static storage, so a lookup must not borrow the catalog handle.
        let tram: &'static RoadProfile = RoadProfileCatalog::builtin().get(TRAM_ONLY).unwrap();
        let first: &'static RoadProfile = RoadProfileCatalog::builtin().iter().next().unwrap();
        assert_eq!(tram.id, TRAM_ONLY);
        assert_eq!(first.id, DIRT_LOCAL_TWO_WAY);
        assert!(
            RoadProfileCatalog::builtin()
                .get(RoadProfileId::INVALID)
                .is_none()
        );
    }

    #[test]
    fn catalog_iteration_is_deterministic() {
        let a: Vec<_> = RoadProfileCatalog::builtin().iter().map(|p| p.id).collect();
        let b: Vec<_> = RoadProfileCatalog::builtin().iter().map(|p| p.id).collect();
        assert_eq!(a, b);
        let mut sorted = a.clone();
        sorted.sort();
        assert_eq!(a, sorted);
    }

    #[test]
    fn one_way_and_asymmetric_layouts_are_represented() {
        let c = RoadProfileCatalog::builtin();
        let ow = c.get(GRAVEL_ONE_WAY).unwrap();
        assert!(ow.lanes.is_one_way());
        let a = c.get(MEDIUM_ASYMMETRIC_3_1).unwrap();
        assert!(a.lanes.is_asymmetric());
        assert_eq!((a.lanes.forward, a.lanes.reverse), (3, 1));
        let b = c.get(MEDIUM_ASYMMETRIC_3_2).unwrap();
        assert!(b.lanes.is_asymmetric());
        assert_eq!((b.lanes.forward, b.lanes.reverse), (3, 2));
    }

    #[test]
    fn medium_id10_is_asymmetric_not_duplicate_two_two() {
        let c = RoadProfileCatalog::builtin();
        let p = c.get(MEDIUM_ASYMMETRIC_3_2).unwrap();
        assert!(p.lanes.is_asymmetric());
        let sym = c.get(MEDIUM_FOUR_LANE_TWO_WAY).unwrap();
        assert!(sym.lanes.is_symmetric());
        assert_ne!(p.lanes, sym.lanes);
    }

    #[test]
    fn invalid_lane_configurations_are_rejected() {
        let mut p = *RoadProfileCatalog::builtin()
            .get(SMALL_TWO_LANE_TWO_WAY)
            .unwrap();
        p.lanes = LaneLayout::NON_MOTORIZED;
        assert_eq!(
            p.validate(),
            Err(RoadProfileError::ZeroVehicleLanesOnMotorProfile)
        );
        let mut ped = *RoadProfileCatalog::builtin().get(PEDESTRIAN_PATH).unwrap();
        ped.lanes = LaneLayout::two_way(1);
        ped.cross_section.motor_lane_width_mm = LANE_W;
        assert_eq!(
            ped.validate(),
            Err(RoadProfileError::MotorLanesOnPedestrianClass)
        );
    }

    #[test]
    fn invalid_lane_bounds_are_rejected() {
        let mut p = *RoadProfileCatalog::builtin()
            .get(SMALL_TWO_LANE_TWO_WAY)
            .unwrap();
        p.lanes = LaneLayout {
            forward: MAX_LANES_PER_DIRECTION + 1,
            reverse: 1,
        };
        assert_eq!(p.validate(), Err(RoadProfileError::LaneCountExceedsMaximum));
    }

    #[test]
    fn motor_lane_count_dimension_mismatch_is_rejected() {
        let mut p = *RoadProfileCatalog::builtin()
            .get(SMALL_TWO_LANE_TWO_WAY)
            .unwrap();
        // Increase lane count without updating total width computation path:
        // component_sum uses new count so total mismatch OR we zero motor width.
        p.lanes = LaneLayout::two_way(2); // was 1+1=2 lanes, now 2+2=4
        // total still computed for 2 lanes in stored total_width_mm
        assert_eq!(p.validate(), Err(RoadProfileError::CrossSectionSumMismatch));

        p = *RoadProfileCatalog::builtin()
            .get(SMALL_TWO_LANE_TWO_WAY)
            .unwrap();
        p.cross_section.motor_lane_width_mm = 0;
        assert_eq!(
            p.validate(),
            Err(RoadProfileError::MotorLaneDimensionMismatch)
        );
    }

    #[test]
    fn tram_track_count_dimension_mismatch_is_rejected() {
        let mut p = *RoadProfileCatalog::builtin().get(TRAM_ONLY).unwrap();
        p.transit = TransitWay::tram(3); // was 2
        assert_eq!(p.validate(), Err(RoadProfileError::CrossSectionSumMismatch));

        p = *RoadProfileCatalog::builtin().get(TRAM_ONLY).unwrap();
        p.cross_section.tram_track_width_mm = 0;
        assert_eq!(
            p.validate(),
            Err(RoadProfileError::TramTrackDimensionMismatch)
        );

        p = *RoadProfileCatalog::builtin().get(TRAM_ONLY).unwrap();
        p.transit = TransitWay::tram(MAX_TRAM_TRACKS + 1);
        // May fail track max before sum
        assert_eq!(
            p.validate(),
            Err(RoadProfileError::TramTrackCountExceedsMaximum)
        );
    }

    #[test]
    fn highway_shoulders_are_separate_from_motor_carriageway() {
        let hwy = RoadProfileCatalog::builtin()
            .get(HIGHWAY_FOUR_LANE)
            .unwrap();
        assert!(hwy.cross_section.shoulder_any());
        let motor = hwy
            .cross_section
            .motor_carriageway_width(hwy.lanes)
            .unwrap();
        assert_eq!(motor, LANE_W * 4);
        assert_eq!(hwy.cross_section.shoulder_left_mm, SHOULDER_MM);
        assert_eq!(hwy.cross_section.shoulder_right_mm, SHOULDER_MM);
        // Shoulders are not folded into motor_lane_width_mm
        assert_eq!(hwy.cross_section.motor_lane_width_mm, LANE_W);
    }

    #[test]
    fn pedestrian_path_width_validation() {
        let mut p = *RoadProfileCatalog::builtin().get(PEDESTRIAN_PATH).unwrap();
        p.cross_section.pedestrian_path_width_mm = 0;
        p.cross_section.total_width_mm = 0;
        assert_eq!(
            p.validate(),
            Err(RoadProfileError::PedestrianPathWidthInvalid)
        );
    }

    #[test]
    fn sidewalk_without_pedestrian_access_is_rejected() {
        let mut p = *RoadProfileCatalog::builtin()
            .get(SMALL_TWO_LANE_TWO_WAY)
            .unwrap();
        p.access.allows_pedestrians = false;
        assert_eq!(p.validate(), Err(RoadProfileError::IncompatibleFeatures));
    }

    #[test]
    fn parking_without_eligible_access_is_rejected() {
        let mut p = *RoadProfileCatalog::builtin()
            .get(SMALL_TWO_LANE_TWO_WAY)
            .unwrap();
        p.features = p.features.union(RoadFeatureSet::PARKING);
        p.cross_section.parking_left_mm = 2_000;
        p.cross_section.total_width_mm = p.cross_section.component_sum(p.lanes, p.transit).unwrap();
        p.access.allows_private_vehicles = false;
        p.access.allows_service = false;
        assert_eq!(p.validate(), Err(RoadProfileError::IncompatibleFeatures));
    }

    #[test]
    fn pedestrian_service_and_delivery_are_forbidden() {
        let path = RoadProfileCatalog::builtin().get(PEDESTRIAN_PATH).unwrap();
        assert!(!path.access.allows_service);
        assert!(!path.access.allows_delivery);
        assert!(!path.access.allows_private_vehicles);

        let mut p = *path;
        p.access.allows_service = true;
        assert_eq!(
            p.validate(),
            Err(RoadProfileError::IncompatibleAccessPolicy)
        );
        p.access.allows_service = false;
        p.access.allows_delivery = true;
        assert_eq!(
            p.validate(),
            Err(RoadProfileError::IncompatibleAccessPolicy)
        );
    }

    #[test]
    fn bus_lane_allocation_and_direction_validation() {
        let bus = RoadProfileCatalog::builtin().get(BUS_SERVICE_ONLY).unwrap();
        assert!(!bus.bus_lanes.is_empty());
        assert_eq!(bus.bus_lanes.forward, 1);
        assert_eq!(bus.bus_lanes.reverse, 1);

        let mut p = *bus;
        p.bus_lanes = BusLaneAllocation::NONE;
        assert_eq!(
            p.validate(),
            Err(RoadProfileError::InvalidBusLaneAllocation)
        );

        p = *bus;
        p.bus_lanes = BusLaneAllocation {
            forward: 2,
            reverse: 0,
        };
        assert_eq!(
            p.validate(),
            Err(RoadProfileError::InvalidBusLaneAllocation)
        );
    }

    #[test]
    fn transit_feature_configuration_mismatch_is_rejected() {
        let mut p = *RoadProfileCatalog::builtin().get(TRAM_ONLY).unwrap();
        p.features = RoadFeatureSet::SIDEWALK; // drop TRAM_TRACKS
        assert_eq!(
            p.validate(),
            Err(RoadProfileError::InvalidTransitConfiguration)
        );

        p = *RoadProfileCatalog::builtin()
            .get(SMALL_TWO_LANE_TWO_WAY)
            .unwrap();
        p.features = p.features.union(RoadFeatureSet::TRAM_TRACKS);
        assert_eq!(
            p.validate(),
            Err(RoadProfileError::InvalidTransitConfiguration)
        );
    }

    #[test]
    fn checked_arithmetic_overflow_is_rejected() {
        let mut p = *RoadProfileCatalog::builtin()
            .get(SMALL_TWO_LANE_TWO_WAY)
            .unwrap();
        p.cross_section.motor_lane_width_mm = u32::MAX;
        p.lanes = LaneLayout::two_way(2);
        assert_eq!(p.validate(), Err(RoadProfileError::CrossSectionOverflow));
    }

    #[test]
    fn invalid_access_and_feature_combinations_are_rejected() {
        let mut hwy = *RoadProfileCatalog::builtin().get(HIGHWAY_TWO_LANE).unwrap();
        hwy.access.grants_zoning_frontage = true;
        assert_eq!(
            hwy.validate(),
            Err(RoadProfileError::IncompatibleAccessPolicy)
        );

        let mut tram = *RoadProfileCatalog::builtin().get(TRAM_ONLY).unwrap();
        tram.access.allows_tram = false;
        assert_eq!(
            tram.validate(),
            Err(RoadProfileError::IncompatibleAccessPolicy)
        );

        let mut bus = *RoadProfileCatalog::builtin().get(BUS_SERVICE_ONLY).unwrap();
        bus.access.allows_bus = false;
        assert_eq!(bus.validate(), Err(RoadProfileError::IncompatibleFeatures));
    }

    #[test]
    fn bike_lane_requires_bicycle_access() {
        let mut p = *RoadProfileCatalog::builtin()
            .get(SMALL_TWO_LANE_TWO_WAY)
            .unwrap();
        p.features = p.features.union(RoadFeatureSet::BIKE_LANE);
        p.cross_section.bike_left_mm = BIKE_LANE_MM;
        p.cross_section.total_width_mm = p.cross_section.component_sum(p.lanes, p.transit).unwrap();
        p.access.allows_bicycle = false;
        assert_eq!(p.validate(), Err(RoadProfileError::IncompatibleFeatures));
    }

    #[test]
    fn invalid_dimensions_and_costs_are_rejected() {
        let mut p = *RoadProfileCatalog::builtin()
            .get(SMALL_TWO_LANE_TWO_WAY)
            .unwrap();
        p.cross_section.total_width_mm = 0;
        assert_eq!(p.validate(), Err(RoadProfileError::CrossSectionSumMismatch));

        p = *RoadProfileCatalog::builtin()
            .get(SMALL_TWO_LANE_TWO_WAY)
            .unwrap();
        p.cost.cost_per_tile_minor_units = 0;
        assert_eq!(p.validate(), Err(RoadProfileError::InvalidCost));
    }

    #[test]
    fn sidewalk_feature_requires_sidewalk_width() {
        let mut p = *RoadProfileCatalog::builtin()
            .get(SMALL_TWO_LANE_TWO_WAY)
            .unwrap();
        p.cross_section.sidewalk_left_mm = 0;
        p.cross_section.sidewalk_right_mm = 0;
        p.cross_section.total_width_mm = p.cross_section.component_sum(p.lanes, p.transit).unwrap();
        assert_eq!(
            p.validate(),
            Err(RoadProfileError::DimensionFeatureMismatch)
        );
    }

    #[test]
    fn invalid_or_duplicate_ids_are_rejected() {
        let mut p = *RoadProfileCatalog::builtin()
            .get(SMALL_TWO_LANE_TWO_WAY)
            .unwrap();
        p.id = RoadProfileId::INVALID;
        assert_eq!(p.validate(), Err(RoadProfileError::InvalidId));

        let a = *RoadProfileCatalog::builtin()
            .get(DIRT_LOCAL_TWO_WAY)
            .unwrap();
        let mut b = a;
        b.name = "Duplicate";
        assert_eq!(
            RoadProfileCatalog::validate_profiles(&[a, b]),
            Err(RoadProfileError::DuplicateId(DIRT_LOCAL_TWO_WAY))
        );
    }

    #[test]
    fn unknown_feature_bits_are_rejected() {
        let mut p = *RoadProfileCatalog::builtin()
            .get(SMALL_TWO_LANE_TWO_WAY)
            .unwrap();
        p.features = RoadFeatureSet(1 << 15);
        assert_eq!(p.validate(), Err(RoadProfileError::UnknownFeatureBits));
    }

    #[test]
    fn incompatible_class_surface_is_rejected() {
        let mut hwy = *RoadProfileCatalog::builtin().get(HIGHWAY_TWO_LANE).unwrap();
        hwy.surface = RoadSurface::Dirt;
        assert_eq!(
            hwy.validate(),
            Err(RoadProfileError::IncompatibleClassSurface)
        );
    }

    #[test]
    fn legacy_local_and_collector_mapped_costs_remain_15000() {
        let local = RoadProfileCatalog::builtin()
            .get(SMALL_TWO_LANE_TWO_WAY)
            .unwrap();
        assert_eq!(local.cost.cost_per_tile_minor_units, 15_000);
        let collector = RoadProfileCatalog::builtin()
            .get(MEDIUM_FOUR_LANE_TWO_WAY)
            .unwrap();
        assert_eq!(collector.cost.cost_per_tile_minor_units, 15_000);
    }

    #[test]
    fn tram_tracks_are_not_counted_as_motor_vehicle_lanes() {
        let tram = RoadProfileCatalog::builtin().get(TRAM_ONLY).unwrap();
        assert!(tram.lanes.is_non_motorized());
        assert_eq!(tram.lanes.total_motor_lanes(), 0);
        assert_eq!(tram.cross_section.motor_lane_width_mm, 0);
        assert!(tram.transit.has_tram());
        assert_eq!(tram.transit.track_count(), 2);
        assert!(tram.features.contains(RoadFeatureSet::TRAM_TRACKS));
    }

    #[test]
    fn pedestrian_profiles_use_non_motorized_layout() {
        let path = RoadProfileCatalog::builtin().get(PEDESTRIAN_PATH).unwrap();
        assert_eq!(path.lanes, LaneLayout::NON_MOTORIZED);
        assert!(!path.access.allows_private_vehicles);
        assert!(!path.access.allows_service);
        assert!(!path.access.allows_delivery);
        let street = RoadProfileCatalog::builtin()
            .get(PEDESTRIAN_STREET)
            .unwrap();
        assert_eq!(street.lanes, LaneLayout::NON_MOTORIZED);
    }

    /// Helper: set total_width_mm from checked component sum.
    fn recompute_total(p: &mut RoadProfile) {
        p.cross_section.total_width_mm = p
            .cross_section
            .component_sum(p.lanes, p.transit)
            .expect("component sum must not overflow in tests");
    }

    fn assert_range_ok(
        mut p: RoadProfile,
        set: impl Fn(&mut RoadProfile, u32),
        min: u32,
        max: u32,
    ) {
        set(&mut p, min);
        recompute_total(&mut p);
        assert!(p.validate().is_ok(), "min {min} should be accepted");
        set(&mut p, max);
        recompute_total(&mut p);
        assert!(p.validate().is_ok(), "max {max} should be accepted");
        set(&mut p, min - 1);
        recompute_total(&mut p);
        assert_eq!(
            p.validate(),
            Err(RoadProfileError::DimensionOutOfRange),
            "below min should reject"
        );
        set(&mut p, max + 1);
        recompute_total(&mut p);
        assert_eq!(
            p.validate(),
            Err(RoadProfileError::DimensionOutOfRange),
            "above max should reject"
        );
    }

    #[test]
    fn motor_lane_width_range_boundaries() {
        let p = *RoadProfileCatalog::builtin()
            .get(SMALL_TWO_LANE_TWO_WAY)
            .unwrap();
        assert_range_ok(
            p,
            |pr, w| pr.cross_section.motor_lane_width_mm = w,
            dimension_ranges::MOTOR_LANE_MIN_MM,
            dimension_ranges::MOTOR_LANE_MAX_MM,
        );
    }

    #[test]
    fn tram_track_width_range_boundaries() {
        let p = *RoadProfileCatalog::builtin().get(TRAM_ONLY).unwrap();
        assert_range_ok(
            p,
            |pr, w| pr.cross_section.tram_track_width_mm = w,
            dimension_ranges::TRAM_TRACK_MIN_MM,
            dimension_ranges::TRAM_TRACK_MAX_MM,
        );
    }

    #[test]
    fn pedestrian_path_width_range_boundaries() {
        let p = *RoadProfileCatalog::builtin().get(PEDESTRIAN_PATH).unwrap();
        assert_range_ok(
            p,
            |pr, w| pr.cross_section.pedestrian_path_width_mm = w,
            dimension_ranges::PEDESTRIAN_PATH_MIN_MM,
            dimension_ranges::PEDESTRIAN_PATH_MAX_MM,
        );
    }

    #[test]
    fn sidewalk_width_range_boundaries() {
        let p = *RoadProfileCatalog::builtin()
            .get(SMALL_TWO_LANE_TWO_WAY)
            .unwrap();
        assert_range_ok(
            p,
            |pr, w| {
                pr.cross_section.sidewalk_left_mm = w;
                pr.cross_section.sidewalk_right_mm = w;
            },
            dimension_ranges::SIDEWALK_MIN_MM,
            dimension_ranges::SIDEWALK_MAX_MM,
        );
    }

    #[test]
    fn parking_width_range_boundaries() {
        let mut p = *RoadProfileCatalog::builtin()
            .get(SMALL_TWO_LANE_TWO_WAY)
            .unwrap();
        // Enable parking feature + eligible access so only dimension is tested.
        p.features = p.features.union(RoadFeatureSet::PARKING);
        p.access.allows_private_vehicles = true;
        assert_range_ok(
            p,
            |pr, w| {
                pr.cross_section.parking_left_mm = w;
                pr.cross_section.parking_right_mm = 0;
            },
            dimension_ranges::PARKING_MIN_MM,
            dimension_ranges::PARKING_MAX_MM,
        );
    }

    #[test]
    fn bicycle_lane_width_range_boundaries() {
        let mut p = *RoadProfileCatalog::builtin()
            .get(SMALL_TWO_LANE_TWO_WAY)
            .unwrap();
        p.features = p.features.union(RoadFeatureSet::BIKE_LANE);
        p.access.allows_bicycle = true;
        assert_range_ok(
            p,
            |pr, w| {
                pr.cross_section.bike_left_mm = w;
                pr.cross_section.bike_right_mm = 0;
            },
            dimension_ranges::BIKE_MIN_MM,
            dimension_ranges::BIKE_MAX_MM,
        );
    }

    #[test]
    fn shoulder_width_range_boundaries() {
        let p = *RoadProfileCatalog::builtin().get(HIGHWAY_TWO_LANE).unwrap();
        assert_range_ok(
            p,
            |pr, w| {
                pr.cross_section.shoulder_left_mm = w;
                pr.cross_section.shoulder_right_mm = w;
            },
            dimension_ranges::SHOULDER_MIN_MM,
            dimension_ranges::SHOULDER_MAX_MM,
        );
    }

    #[test]
    fn median_width_range_boundaries() {
        let p = *RoadProfileCatalog::builtin()
            .get(MEDIUM_FOUR_LANE_TWO_WAY)
            .unwrap();
        assert_range_ok(
            p,
            |pr, w| pr.cross_section.median_mm = w,
            dimension_ranges::MEDIAN_MIN_MM,
            dimension_ranges::MEDIAN_MAX_MM,
        );
    }

    #[test]
    fn verge_width_range_boundaries() {
        let mut p = *RoadProfileCatalog::builtin()
            .get(SMALL_TWO_LANE_TWO_WAY)
            .unwrap();
        // Verge feature required for non-zero verge dimensions.
        p.features = p.features.union(RoadFeatureSet::GRASS_VERGE);
        assert_range_ok(
            p,
            |pr, w| {
                pr.cross_section.verge_left_mm = w;
                pr.cross_section.verge_right_mm = 0;
            },
            dimension_ranges::VERGE_MIN_MM,
            dimension_ranges::VERGE_MAX_MM,
        );
    }

    #[test]
    fn pedestrian_path_width_not_allowed_on_motor_profiles() {
        let mut p = *RoadProfileCatalog::builtin()
            .get(SMALL_TWO_LANE_TWO_WAY)
            .unwrap();
        p.cross_section.pedestrian_path_width_mm = 2_000;
        recompute_total(&mut p);
        assert_eq!(
            p.validate(),
            Err(RoadProfileError::PedestrianPathWidthInvalid)
        );
    }

    #[test]
    fn optional_road_features_have_builtin_profiles() {
        let catalog = RoadProfileCatalog::builtin();
        assert!(
            catalog
                .get(SMALL_PARKING_STREET)
                .unwrap()
                .features
                .contains(RoadFeatureSet::PARKING)
        );
        assert!(
            catalog
                .get(MEDIUM_PARKING_AVENUE)
                .unwrap()
                .features
                .contains(RoadFeatureSet::PARKING)
        );
        assert!(
            catalog
                .get(SMALL_BIKE_LANE_STREET)
                .unwrap()
                .features
                .contains(RoadFeatureSet::BIKE_LANE)
        );
        assert!(
            catalog
                .get(SMALL_TREE_VERGE_STREET)
                .unwrap()
                .features
                .contains(RoadFeatureSet::TREE_VERGE)
        );
        assert!(
            catalog
                .get(SMALL_GRASS_VERGE_STREET)
                .unwrap()
                .features
                .contains(RoadFeatureSet::GRASS_VERGE)
        );
    }

    #[test]
    fn builtin_profile_ids_and_names_are_a_stable_golden_contract() {
        let expected: [(u16, &str); 31] = [
            (1, "Dirt Local Two-Way"),
            (2, "Gravel Local Two-Way"),
            (3, "Gravel One-Way"),
            (4, "Alley Two-Way"),
            (5, "One-Way Alley"),
            (6, "Small Two-Lane Two-Way"),
            (7, "Small Two-Lane One-Way"),
            (8, "Medium Four-Lane Two-Way"),
            (9, "Medium Asymmetric 3+1"),
            (10, "Medium Asymmetric 3+2"),
            (11, "Large Six-Lane Two-Way"),
            (12, "Large Asymmetric 4+2"),
            (13, "Large Asymmetric 5+2"),
            (14, "Highway Two-Lane"),
            (15, "Highway Three-Lane"),
            (16, "Highway Four-Lane"),
            (17, "Highway Six-Lane"),
            (18, "Highway Asymmetric 3+2"),
            (19, "Highway Asymmetric 4+2"),
            (20, "Highway Asymmetric 5+2"),
            (21, "Pedestrian Path"),
            (22, "Pedestrian Street"),
            (23, "Bus/Service-Only"),
            (24, "Tram-Only Alignment"),
            (25, "Small Parking Street"),
            (26, "Small Bike-Lane Street"),
            (27, "Small Tree-Verge Street"),
            (28, "Small Grass-Verge Street"),
            (29, "Medium Parking Avenue"),
            (30, "Highway One-Way Three-Lane"),
            (31, "Highway One-Way Ramp"),
        ];
        let actual: Vec<_> = RoadProfileCatalog::builtin()
            .iter()
            .map(|profile| (profile.id.0, profile.name))
            .collect();
        assert_eq!(actual, expected);
    }

    #[test]
    fn named_constants_match_table() {
        assert_eq!(DIRT_LOCAL_TWO_WAY.0, 1);
        assert_eq!(GRAVEL_LOCAL_TWO_WAY.0, 2);
        assert_eq!(GRAVEL_ONE_WAY.0, 3);
        assert_eq!(ALLEY_TWO_WAY.0, 4);
        assert_eq!(ALLEY_ONE_WAY.0, 5);
        assert_eq!(SMALL_TWO_LANE_TWO_WAY.0, 6);
        assert_eq!(SMALL_TWO_LANE_ONE_WAY.0, 7);
        assert_eq!(MEDIUM_FOUR_LANE_TWO_WAY.0, 8);
        assert_eq!(MEDIUM_ASYMMETRIC_3_1.0, 9);
        assert_eq!(MEDIUM_ASYMMETRIC_3_2.0, 10);
        assert_eq!(LARGE_SIX_LANE_TWO_WAY.0, 11);
        assert_eq!(LARGE_ASYMMETRIC_4_2.0, 12);
        assert_eq!(LARGE_ASYMMETRIC_5_2.0, 13);
        assert_eq!(HIGHWAY_TWO_LANE.0, 14);
        assert_eq!(HIGHWAY_THREE_LANE.0, 15);
        assert_eq!(HIGHWAY_FOUR_LANE.0, 16);
        assert_eq!(HIGHWAY_SIX_LANE.0, 17);
        assert_eq!(HIGHWAY_ASYMMETRIC_3_2.0, 18);
        assert_eq!(HIGHWAY_ASYMMETRIC_4_2.0, 19);
        assert_eq!(HIGHWAY_ASYMMETRIC_5_2.0, 20);
        assert_eq!(PEDESTRIAN_PATH.0, 21);
        assert_eq!(PEDESTRIAN_STREET.0, 22);
        assert_eq!(BUS_SERVICE_ONLY.0, 23);
        assert_eq!(TRAM_ONLY.0, 24);
        assert_eq!(SMALL_PARKING_STREET.0, 25);
        assert_eq!(SMALL_BIKE_LANE_STREET.0, 26);
        assert_eq!(SMALL_TREE_VERGE_STREET.0, 27);
        assert_eq!(SMALL_GRASS_VERGE_STREET.0, 28);
        assert_eq!(MEDIUM_PARKING_AVENUE.0, 29);
        assert_eq!(HIGHWAY_ONE_WAY_CARRIAGEWAY.0, 30);
        assert_eq!(HIGHWAY_ONE_WAY_RAMP.0, 31);
    }

    #[test]
    fn seeded_highway_profiles_are_one_way_and_have_no_frontage() {
        let catalog = RoadProfileCatalog::builtin();
        let carriageway = catalog.get(HIGHWAY_ONE_WAY_CARRIAGEWAY).unwrap();
        let ramp = catalog.get(HIGHWAY_ONE_WAY_RAMP).unwrap();
        assert_eq!(carriageway.class, RoadClass::Highway);
        assert_eq!(carriageway.lanes, LaneLayout::one_way(3));
        assert_eq!(ramp.lanes, LaneLayout::one_way(1));
        assert!(!carriageway.access.grants_zoning_frontage);
        assert!(!ramp.access.grants_zoning_frontage);
        assert!(carriageway.cross_section.shoulder_any());
        assert!(ramp.cross_section.shoulder_any());
    }
}
