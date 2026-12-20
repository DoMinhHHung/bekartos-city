use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, BTreeSet};

use crate::{
    RoadClass, RoadGeometryError, RoadPoint, RoadPolyline, RoadProfileCatalog, RoadProfileId,
    RoadSegmentId, RoadSegmentRecord, RoadSegmentSourceRange,
};

pub const BUILTIN_ROAD_PROFILE_COUNT: usize = 31;
pub const MAX_ROAD_TOPOLOGY_SEGMENTS: usize = 256;
pub const MAX_ROAD_TOPOLOGY_CANDIDATE_PAIRS: usize = 4_096;
pub const MAX_ROAD_TOPOLOGY_TOTAL_PAIR_WORK: usize = 262_144;

const BUILTIN_COMPATIBILITY_MASKS: [u32; BUILTIN_ROAD_PROFILE_COUNT] = [
    1_601_183_743,
    1_601_183_743,
    1_601_183_743,
    523_247_615,
    523_247_615,
    1_601_183_743,
    1_601_183_743,
    1_601_183_743,
    1_601_183_743,
    1_601_183_743,
    1_601_183_743,
    1_601_183_743,
    1_601_183_743,
    1_611_653_120,
    1_611_653_120,
    1_611_653_120,
    1_611_653_120,
    1_611_653_120,
    1_611_653_120,
    1_611_653_120,
    535_830_527,
    535_830_527,
    527_441_895,
    11_534_336,
    1_601_183_743,
    1_601_183_743,
    1_601_183_743,
    1_601_183_743,
    1_601_183_743,
    1_611_653_120,
    2_131_754_983,
];

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum RoadTopologyError {
    TooManySegments,
    TooManyCandidatePairs,
    CandidateWorkLimitExceeded,
    DuplicateSegmentId(RoadSegmentId),
    InvalidSegmentProfile(RoadProfileId),
    InvalidCandidateIndex,
    DuplicateCandidatePair,
    IncompleteCandidatePairs,
    SourceParameterCollision,
    SelfIntersection(RoadSegmentId),
    AmbiguousSelfContact(RoadSegmentId),
    AmbiguousNearContact {
        first: RoadSegmentId,
        second: RoadSegmentId,
    },
    IncompatibleProfiles {
        first: RoadSegmentId,
        second: RoadSegmentId,
    },
    Geometry(RoadGeometryError),
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct RoadConnectionMatrix {
    rows: [u32; BUILTIN_ROAD_PROFILE_COUNT],
}

impl RoadConnectionMatrix {
    pub fn builtin() -> Result<Self, RoadTopologyError> {
        RoadProfileCatalog::ensure_builtin_valid()
            .map_err(|_| RoadTopologyError::InvalidSegmentProfile(RoadProfileId(0)))?;
        let catalog = RoadProfileCatalog::builtin();
        let profiles: Vec<_> = catalog.iter().collect();
        if profiles.len() != BUILTIN_ROAD_PROFILE_COUNT {
            return Err(RoadTopologyError::InvalidSegmentProfile(RoadProfileId(0)));
        }

        let mut rows = [0_u32; BUILTIN_ROAD_PROFILE_COUNT];
        for first in &profiles {
            let first_index = usize::from(first.id.0.saturating_sub(1));
            if first.id.0 == 0 || first_index >= BUILTIN_ROAD_PROFILE_COUNT {
                return Err(RoadTopologyError::InvalidSegmentProfile(first.id));
            }
            let mut mask = 0_u32;
            for second in &profiles {
                if profiles_are_at_grade_compatible(first, second) {
                    mask |= 1_u32 << u32::from(second.id.0 - 1);
                }
            }
            rows[first_index] = mask;
        }

        if rows != BUILTIN_COMPATIBILITY_MASKS {
            return Err(RoadTopologyError::InvalidSegmentProfile(RoadProfileId(0)));
        }
        Ok(Self { rows })
    }

    pub fn allows(&self, first: RoadProfileId, second: RoadProfileId) -> bool {
        let Some(first_index) = first.0.checked_sub(1).map(usize::from) else {
            return false;
        };
        if first_index >= self.rows.len()
            || second.0 == 0
            || usize::from(second.0) > self.rows.len()
        {
            return false;
        }
        (self.rows[first_index] & (1_u32 << u32::from(second.0 - 1))) != 0
    }

    pub fn row_mask(&self, profile_id: RoadProfileId) -> Option<u32> {
        let index = usize::from(profile_id.0.checked_sub(1)?);
        self.rows.get(index).copied()
    }

    pub fn rows(&self) -> &[u32; BUILTIN_ROAD_PROFILE_COUNT] {
        &self.rows
    }
}

fn profiles_are_at_grade_compatible(
    first: &crate::RoadProfile,
    second: &crate::RoadProfile,
) -> bool {
    if first.class == RoadClass::Highway || second.class == RoadClass::Highway {
        if first.class == RoadClass::Highway && second.class == RoadClass::Highway {
            return true;
        }
        // Narrow ramp-terminal exception: only the one-way ramp profile may meet an
        // ordinary motor road. Mainline carriageways and every other highway profile
        // stay isolated from urban at-grade intersections.
        let (highway, other) = if first.class == RoadClass::Highway {
            (first, second)
        } else {
            (second, first)
        };
        return highway.id == crate::profile_ids::HIGHWAY_ONE_WAY_RAMP
            && is_ramp_terminal_motor_road(other);
    }

    if first.class == RoadClass::Pedestrian || second.class == RoadClass::Pedestrian {
        return true;
    }

    if first.class == RoadClass::Transit || second.class == RoadClass::Transit {
        return (first.access.allows_bus && second.access.allows_bus)
            || (first.access.allows_tram && second.access.allows_tram);
    }

    matches!(
        first.class,
        RoadClass::Small | RoadClass::Medium | RoadClass::Large
    ) && matches!(
        second.class,
        RoadClass::Small | RoadClass::Medium | RoadClass::Large
    )
}

/// Ordinary road profiles that may meet a highway ramp terminal: general motor roads
/// that carry the same private, service and bus traffic as the ramp itself.
fn is_ramp_terminal_motor_road(profile: &crate::RoadProfile) -> bool {
    matches!(
        profile.class,
        RoadClass::Small | RoadClass::Medium | RoadClass::Large
    ) && profile.access.allows_private_vehicles
        && profile.access.allows_service
        && profile.access.allows_bus
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct RoadTopologySegment {
    id: RoadSegmentId,
    profile_id: RoadProfileId,
    centerline: RoadPolyline,
    legacy_graph_segment: bool,
}

impl RoadTopologySegment {
    pub fn new(id: RoadSegmentId, profile_id: RoadProfileId, centerline: RoadPolyline) -> Self {
        Self {
            id,
            profile_id,
            centerline,
            legacy_graph_segment: false,
        }
    }

    pub fn from_record(record: &RoadSegmentRecord) -> Self {
        Self {
            id: record.id(),
            profile_id: record.profile_id(),
            centerline: record.centerline().clone(),
            legacy_graph_segment: true,
        }
    }

    const fn allows_shared_legacy_overlap(&self) -> bool {
        self.legacy_graph_segment
    }

    pub const fn id(&self) -> RoadSegmentId {
        self.id
    }

    pub const fn profile_id(&self) -> RoadProfileId {
        self.profile_id
    }

    pub fn centerline(&self) -> &RoadPolyline {
        &self.centerline
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct RoadJunctionIncident {
    segment_id: RoadSegmentId,
    profile_id: RoadProfileId,
    source_parameter: u32,
}

impl RoadJunctionIncident {
    pub const fn segment_id(self) -> RoadSegmentId {
        self.segment_id
    }

    pub const fn profile_id(self) -> RoadProfileId {
        self.profile_id
    }

    pub const fn source_parameter(self) -> u32 {
        self.source_parameter
    }
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct RoadJunction {
    point: RoadPoint,
    incidents: Vec<RoadJunctionIncident>,
}

impl RoadJunction {
    pub const fn point(&self) -> RoadPoint {
        self.point
    }

    pub fn incidents(&self) -> &[RoadJunctionIncident] {
        &self.incidents
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct RoadSegmentSplitPoint {
    point: RoadPoint,
    source_parameter: u32,
    junction_index: Option<usize>,
    endpoint: bool,
}

impl RoadSegmentSplitPoint {
    pub const fn point(self) -> RoadPoint {
        self.point
    }

    pub const fn source_parameter(self) -> u32 {
        self.source_parameter
    }

    pub const fn junction_index(self) -> Option<usize> {
        self.junction_index
    }

    pub const fn is_endpoint(self) -> bool {
        self.endpoint
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct RoadTopologyEdge {
    segment_id: RoadSegmentId,
    source_range: RoadSegmentSourceRange,
    start: RoadPoint,
    end: RoadPoint,
}

impl RoadTopologyEdge {
    pub const fn segment_id(self) -> RoadSegmentId {
        self.segment_id
    }

    pub const fn source_range(self) -> RoadSegmentSourceRange {
        self.source_range
    }

    pub const fn start(self) -> RoadPoint {
        self.start
    }

    pub const fn end(self) -> RoadPoint {
        self.end
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct RoadSegmentSplitPlan {
    segment_id: RoadSegmentId,
    points: Vec<RoadSegmentSplitPoint>,
}

impl RoadSegmentSplitPlan {
    pub const fn segment_id(&self) -> RoadSegmentId {
        self.segment_id
    }

    pub fn points(&self) -> &[RoadSegmentSplitPoint] {
        &self.points
    }

    pub fn interior_split_count(&self) -> usize {
        self.points
            .iter()
            .filter(|point| !point.is_endpoint())
            .count()
    }
}

type RoadBounds = (i64, i64, i64, i64);

fn segment_bounds(segment: &RoadTopologySegment) -> RoadBounds {
    let points = segment.centerline.points();
    let first = points[0];
    let mut min_x = first.x();
    let mut max_x = first.x();
    let mut min_y = first.y();
    let mut max_y = first.y();
    for point in &points[1..] {
        min_x = min_x.min(point.x());
        max_x = max_x.max(point.x());
        min_y = min_y.min(point.y());
        max_y = max_y.max(point.y());
    }
    // Must cover the near-contact predicate's 8q threshold plus its 2q
    // integer-distance safety margin; candidate generation and completeness
    // validation both use this same expanded bound.
    const FLATTENING_TOLERANCE_QUANTA: i64 = 10;
    (
        min_x.saturating_sub(FLATTENING_TOLERANCE_QUANTA),
        max_x.saturating_add(FLATTENING_TOLERANCE_QUANTA),
        min_y.saturating_sub(FLATTENING_TOLERANCE_QUANTA),
        max_y.saturating_add(FLATTENING_TOLERANCE_QUANTA),
    )
}

fn bounds_overlap(first: RoadBounds, second: RoadBounds) -> bool {
    first.0 <= second.1 && second.0 <= first.1 && first.2 <= second.3 && second.2 <= first.3
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct RoadTopologyPlan {
    junctions: Vec<RoadJunction>,
    segment_splits: Vec<RoadSegmentSplitPlan>,
    topology_edges: Vec<RoadTopologyEdge>,
    candidate_pair_count: usize,
    tested_segment_pair_count: usize,
}

impl RoadTopologyPlan {
    pub fn candidate_pairs_for(
        segments: &[RoadTopologySegment],
    ) -> Result<Vec<(usize, usize)>, RoadTopologyError> {
        if segments.len() > MAX_ROAD_TOPOLOGY_SEGMENTS {
            return Err(RoadTopologyError::TooManySegments);
        }

        let bounds: Vec<_> = segments.iter().map(segment_bounds).collect();
        let mut candidates = Vec::new();
        for first in 0..segments.len() {
            for second in (first + 1)..segments.len() {
                if bounds_overlap(bounds[first], bounds[second]) {
                    if candidates.len() >= MAX_ROAD_TOPOLOGY_CANDIDATE_PAIRS {
                        return Err(RoadTopologyError::TooManyCandidatePairs);
                    }
                    candidates.push((first, second));
                }
            }
        }
        Ok(candidates)
    }

    pub fn candidate_pairs_for_target(
        segments: &[RoadTopologySegment],
        target_index: usize,
    ) -> Result<Vec<(usize, usize)>, RoadTopologyError> {
        if segments.len() > MAX_ROAD_TOPOLOGY_SEGMENTS {
            return Err(RoadTopologyError::TooManySegments);
        }
        if target_index >= segments.len() {
            return Err(RoadTopologyError::InvalidCandidateIndex);
        }

        let target_bounds = segment_bounds(&segments[target_index]);
        let mut candidates = Vec::new();
        for (index, segment) in segments.iter().enumerate() {
            if index == target_index {
                continue;
            }
            if bounds_overlap(target_bounds, segment_bounds(segment)) {
                if candidates.len() >= MAX_ROAD_TOPOLOGY_CANDIDATE_PAIRS {
                    return Err(RoadTopologyError::TooManyCandidatePairs);
                }
                candidates.push(if index < target_index {
                    (index, target_index)
                } else {
                    (target_index, index)
                });
            }
        }
        candidates.sort_unstable();
        Ok(candidates)
    }

    pub fn estimate_target_work_units(
        segments: &[RoadTopologySegment],
        target_index: usize,
    ) -> Result<usize, RoadTopologyError> {
        let candidates = Self::candidate_pairs_for_target(segments, target_index)?;
        let target_line_count = segments[target_index].centerline.points().len() - 1;
        let self_work = target_line_count
            .saturating_sub(1)
            .checked_mul(target_line_count.saturating_sub(2))
            .and_then(|value| value.checked_div(2))
            .and_then(|value| value.checked_mul(2))
            .ok_or(RoadTopologyError::CandidateWorkLimitExceeded)?;
        let mut work = segments
            .len()
            .saturating_sub(1)
            .saturating_mul(3)
            .saturating_add(self_work);
        for (first, second) in candidates {
            let first_segments = segments[first].centerline.points().len() - 1;
            let second_segments = segments[second].centerline.points().len() - 1;
            let pair_work = first_segments
                .checked_mul(second_segments)
                .and_then(|value| value.checked_mul(2))
                .ok_or(RoadTopologyError::CandidateWorkLimitExceeded)?;
            work = work
                .checked_add(pair_work)
                .ok_or(RoadTopologyError::CandidateWorkLimitExceeded)?;
        }
        Ok(work)
    }

    pub fn estimate_work_units(
        segments: &[RoadTopologySegment],
    ) -> Result<usize, RoadTopologyError> {
        if segments.len() > MAX_ROAD_TOPOLOGY_SEGMENTS {
            return Err(RoadTopologyError::TooManySegments);
        }
        let comparisons = segments
            .len()
            .checked_mul(segments.len().saturating_sub(1))
            .and_then(|value| value.checked_div(2))
            .and_then(|value| value.checked_mul(3))
            .ok_or(RoadTopologyError::CandidateWorkLimitExceeded)?;
        let candidates = Self::candidate_pairs_for(segments)?;
        let mut work = comparisons;
        for segment in segments {
            let line_count = segment.centerline.points().len() - 1;
            let self_pairs = line_count
                .saturating_sub(1)
                .checked_mul(line_count.saturating_sub(2))
                .and_then(|value| value.checked_div(2))
                .and_then(|value| value.checked_mul(2))
                .ok_or(RoadTopologyError::CandidateWorkLimitExceeded)?;
            work = work
                .checked_add(self_pairs)
                .ok_or(RoadTopologyError::CandidateWorkLimitExceeded)?;
        }
        for (first, second) in candidates {
            let first_segments = segments[first].centerline.points().len() - 1;
            let second_segments = segments[second].centerline.points().len() - 1;
            let pair_work = first_segments
                .checked_mul(second_segments)
                .and_then(|value| value.checked_mul(2))
                .ok_or(RoadTopologyError::CandidateWorkLimitExceeded)?;
            work = work
                .checked_add(pair_work)
                .ok_or(RoadTopologyError::CandidateWorkLimitExceeded)?;
        }
        Ok(work)
    }

    pub fn build(
        segments: &[RoadTopologySegment],
        candidate_pairs: &[(usize, usize)],
        matrix: &RoadConnectionMatrix,
    ) -> Result<Self, RoadTopologyError> {
        if segments.len() > MAX_ROAD_TOPOLOGY_SEGMENTS {
            return Err(RoadTopologyError::TooManySegments);
        }
        if candidate_pairs.len() > MAX_ROAD_TOPOLOGY_CANDIDATE_PAIRS {
            return Err(RoadTopologyError::TooManyCandidatePairs);
        }

        let catalog = RoadProfileCatalog::builtin();
        let mut segment_indices = BTreeMap::new();
        for (index, segment) in segments.iter().enumerate() {
            if catalog.get(segment.profile_id).is_none() {
                return Err(RoadTopologyError::InvalidSegmentProfile(segment.profile_id));
            }
            if segment_indices.insert(segment.id, index).is_some() {
                return Err(RoadTopologyError::DuplicateSegmentId(segment.id));
            }
            let self_intersections = match segment.centerline.self_intersections() {
                Ok(intersections) => intersections,
                Err(RoadGeometryError::CollinearOverlap) => {
                    return Err(RoadTopologyError::SelfIntersection(segment.id));
                }
                Err(error) => return Err(RoadTopologyError::Geometry(error)),
            };
            if !self_intersections.is_empty() {
                return Err(RoadTopologyError::SelfIntersection(segment.id));
            }
            if segment
                .centerline
                .has_near_self_contact(8)
                .map_err(RoadTopologyError::Geometry)?
            {
                return Err(RoadTopologyError::AmbiguousSelfContact(segment.id));
            }
        }

        let mut normalized_pairs = BTreeSet::new();
        let mut tested_segment_pair_count = 0_usize;
        for &(first_index, second_index) in candidate_pairs {
            if first_index >= segments.len()
                || second_index >= segments.len()
                || first_index == second_index
            {
                return Err(RoadTopologyError::InvalidCandidateIndex);
            }
            let pair = if first_index < second_index {
                (first_index, second_index)
            } else {
                (second_index, first_index)
            };
            if !normalized_pairs.insert(pair) {
                return Err(RoadTopologyError::DuplicateCandidatePair);
            }

            let first = &segments[pair.0];
            let second = &segments[pair.1];
            let pair_work = (first.centerline.points().len() - 1)
                .checked_mul(second.centerline.points().len() - 1)
                .ok_or(RoadTopologyError::CandidateWorkLimitExceeded)?;
            tested_segment_pair_count = tested_segment_pair_count
                .checked_add(
                    pair_work
                        .checked_mul(2)
                        .ok_or(RoadTopologyError::CandidateWorkLimitExceeded)?,
                )
                .filter(|work| *work <= MAX_ROAD_TOPOLOGY_TOTAL_PAIR_WORK)
                .ok_or(RoadTopologyError::CandidateWorkLimitExceeded)?;
        }

        let expected_pairs = Self::candidate_pairs_for(segments)?;
        let supplied_pairs: Vec<_> = normalized_pairs.iter().copied().collect();
        if supplied_pairs != expected_pairs {
            return Err(RoadTopologyError::IncompleteCandidatePairs);
        }

        let mut junction_incidents: BTreeMap<
            RoadPoint,
            BTreeMap<RoadSegmentId, RoadJunctionIncident>,
        > = BTreeMap::new();

        for (first_index, second_index) in &normalized_pairs {
            let first = &segments[*first_index];
            let second = &segments[*second_index];
            let shared_legacy_overlap = first.allows_shared_legacy_overlap()
                && second.allows_shared_legacy_overlap()
                && first.profile_id == second.profile_id;
            let intersections = if shared_legacy_overlap {
                first
                    .centerline
                    .intersections_allowing_collinear_overlaps(&second.centerline)
                    .map_err(RoadTopologyError::Geometry)?
            } else {
                first
                    .centerline
                    .intersections_quantized(&second.centerline)
                    .map_err(RoadTopologyError::Geometry)?
            };
            let has_unresolved_near_contact = if shared_legacy_overlap {
                first
                    .centerline
                    .has_near_contact_excluding_intersections_allowing_collinear_overlaps(
                        &second.centerline,
                        8,
                    )
                    .map_err(RoadTopologyError::Geometry)?
            } else {
                first
                    .centerline
                    .has_near_contact_excluding_quantized_intersections(&second.centerline, 8)
                    .map_err(RoadTopologyError::Geometry)?
            };
            if has_unresolved_near_contact {
                return Err(RoadTopologyError::AmbiguousNearContact {
                    first: first.id,
                    second: second.id,
                });
            }
            if !matrix.allows(first.profile_id, second.profile_id) {
                if !intersections.is_empty() {
                    return Err(RoadTopologyError::IncompatibleProfiles {
                        first: first.id,
                        second: second.id,
                    });
                }
                continue;
            }

            for intersection in intersections {
                // A quantized intersection may round onto an endpoint of a centerline.
                // Use that endpoint's source parameter so the junction and the endpoint
                // split point are one split, not two adjacent ones.
                let first_incident = RoadJunctionIncident {
                    segment_id: first.id,
                    profile_id: first.profile_id,
                    source_parameter: endpoint_source_parameter(
                        &first.centerline,
                        intersection.point(),
                        intersection.first_source_parameter(),
                    ),
                };
                let second_incident = RoadJunctionIncident {
                    segment_id: second.id,
                    profile_id: second.profile_id,
                    source_parameter: endpoint_source_parameter(
                        &second.centerline,
                        intersection.point(),
                        intersection.second_source_parameter(),
                    ),
                };
                let incidents = junction_incidents.entry(intersection.point()).or_default();
                incidents
                    .entry(first.id)
                    .and_modify(|existing| {
                        existing.source_parameter = existing
                            .source_parameter
                            .min(first_incident.source_parameter);
                    })
                    .or_insert(first_incident);
                incidents
                    .entry(second.id)
                    .and_modify(|existing| {
                        existing.source_parameter = existing
                            .source_parameter
                            .min(second_incident.source_parameter);
                    })
                    .or_insert(second_incident);
            }
        }

        let junctions: Vec<_> = junction_incidents
            .into_iter()
            .filter_map(|(point, incidents)| {
                (incidents.len() >= 2).then_some(RoadJunction {
                    point,
                    incidents: incidents.into_values().collect(),
                })
            })
            .collect();

        let mut split_points: BTreeMap<RoadSegmentId, BTreeMap<u32, RoadSegmentSplitPoint>> =
            BTreeMap::new();
        for segment in segments {
            let parameters = segment.centerline.source_parameters();
            let points = segment.centerline.points();
            let segment_splits = split_points.entry(segment.id).or_default();
            segment_splits.insert(
                parameters[0],
                RoadSegmentSplitPoint {
                    point: points[0],
                    source_parameter: parameters[0],
                    junction_index: None,
                    endpoint: true,
                },
            );
            let last_index = parameters.len() - 1;
            segment_splits.insert(
                parameters[last_index],
                RoadSegmentSplitPoint {
                    point: points[last_index],
                    source_parameter: parameters[last_index],
                    junction_index: None,
                    endpoint: true,
                },
            );
        }

        for (junction_index, junction) in junctions.iter().enumerate() {
            for incident in &junction.incidents {
                let Some(segment) = segment_indices
                    .get(&incident.segment_id)
                    .and_then(|index| segments.get(*index))
                else {
                    return Err(RoadTopologyError::InvalidCandidateIndex);
                };
                let parameters = segment.centerline.source_parameters();
                let endpoint = incident.source_parameter == parameters[0]
                    || incident.source_parameter == *parameters.last().unwrap();
                let values = split_points.entry(incident.segment_id).or_default();
                match values.get_mut(&incident.source_parameter) {
                    Some(existing) => {
                        if existing.point != junction.point {
                            return Err(RoadTopologyError::SourceParameterCollision);
                        }
                        existing.junction_index = Some(junction_index);
                        existing.endpoint |= endpoint;
                    }
                    None => {
                        values.insert(
                            incident.source_parameter,
                            RoadSegmentSplitPoint {
                                point: junction.point,
                                source_parameter: incident.source_parameter,
                                junction_index: Some(junction_index),
                                endpoint,
                            },
                        );
                    }
                }
            }
        }

        let segment_splits: Vec<_> = split_points
            .into_iter()
            .map(|(segment_id, points)| RoadSegmentSplitPlan {
                segment_id,
                points: points.into_values().collect(),
            })
            .collect();

        let mut topology_edges = Vec::new();
        for split in &segment_splits {
            for pair in split.points.windows(2) {
                let source_range =
                    RoadSegmentSourceRange::new(pair[0].source_parameter, pair[1].source_parameter)
                        .ok_or(RoadTopologyError::SourceParameterCollision)?;
                if pair[0].point == pair[1].point {
                    return Err(RoadTopologyError::SourceParameterCollision);
                }
                topology_edges.push(RoadTopologyEdge {
                    segment_id: split.segment_id,
                    source_range,
                    start: pair[0].point,
                    end: pair[1].point,
                });
            }
        }

        Ok(Self {
            junctions,
            segment_splits,
            topology_edges,
            candidate_pair_count: normalized_pairs.len(),
            tested_segment_pair_count,
        })
    }

    pub fn junctions(&self) -> &[RoadJunction] {
        &self.junctions
    }

    pub fn segment_splits(&self) -> &[RoadSegmentSplitPlan] {
        &self.segment_splits
    }

    pub fn topology_edges(&self) -> &[RoadTopologyEdge] {
        &self.topology_edges
    }

    pub const fn candidate_pair_count(&self) -> usize {
        self.candidate_pair_count
    }

    pub const fn tested_segment_pair_count(&self) -> usize {
        self.tested_segment_pair_count
    }
}

fn endpoint_source_parameter(centerline: &RoadPolyline, point: RoadPoint, parameter: u32) -> u32 {
    let points = centerline.points();
    let parameters = centerline.source_parameters();
    match (
        points.first(),
        points.last(),
        parameters.first(),
        parameters.last(),
    ) {
        (Some(first), _, Some(first_parameter), _) if *first == point => *first_parameter,
        (_, Some(last), _, Some(last_parameter)) if *last == point => *last_parameter,
        _ => parameter,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn point(x: i64, y: i64) -> RoadPoint {
        RoadPoint::new(x, y).unwrap()
    }

    fn segment(id: u64, profile_id: RoadProfileId, points: &[(i64, i64)]) -> RoadTopologySegment {
        RoadTopologySegment::new(
            RoadSegmentId::new(id).unwrap(),
            profile_id,
            RoadPolyline::new(points.iter().map(|(x, y)| point(*x, *y)).collect()).unwrap(),
        )
    }

    #[test]
    fn incomplete_candidate_pairs_cannot_silently_skip_intersections() {
        let matrix = RoadConnectionMatrix::builtin().unwrap();
        let segments = vec![
            segment(
                1,
                crate::profile_ids::SMALL_TWO_LANE_TWO_WAY,
                &[(0, 0), (2 * 256, 2 * 256)],
            ),
            segment(
                2,
                crate::profile_ids::SMALL_TWO_LANE_TWO_WAY,
                &[(0, 2 * 256), (2 * 256, 0)],
            ),
        ];
        assert_eq!(
            RoadTopologyPlan::build(&segments, &[], &matrix),
            Err(RoadTopologyError::IncompleteCandidatePairs)
        );
        let complete = RoadTopologyPlan::candidate_pairs_for(&segments).unwrap();
        assert_eq!(complete, vec![(0, 1)]);
        assert_eq!(
            RoadTopologyPlan::build(&segments, &complete, &matrix)
                .unwrap()
                .junctions()
                .len(),
            1
        );
    }

    #[test]
    fn topology_plan_emits_edges_for_isolated_and_split_segments() {
        let matrix = RoadConnectionMatrix::builtin().unwrap();
        let segments = vec![
            segment(
                1,
                crate::profile_ids::SMALL_TWO_LANE_TWO_WAY,
                &[(0, 4 * 256), (8 * 256, 4 * 256)],
            ),
            segment(
                2,
                crate::profile_ids::SMALL_TWO_LANE_TWO_WAY,
                &[(4 * 256, 0), (4 * 256, 8 * 256)],
            ),
            segment(
                3,
                crate::profile_ids::SMALL_TWO_LANE_TWO_WAY,
                &[(20 * 256, 0), (24 * 256, 0)],
            ),
        ];
        let candidates = RoadTopologyPlan::candidate_pairs_for(&segments).unwrap();
        let plan = RoadTopologyPlan::build(&segments, &candidates, &matrix).unwrap();

        assert_eq!(plan.junctions().len(), 1);
        assert_eq!(plan.segment_splits().len(), 3);
        assert_eq!(plan.topology_edges().len(), 5);
        assert!(plan.segment_splits().iter().all(|split| {
            split
                .points()
                .first()
                .is_some_and(|point| point.is_endpoint())
                && split
                    .points()
                    .last()
                    .is_some_and(|point| point.is_endpoint())
        }));
        assert_eq!(
            plan.topology_edges()
                .iter()
                .filter(|edge| edge.segment_id() == RoadSegmentId::new(3).unwrap())
                .count(),
            1
        );
    }

    #[test]
    fn compatibility_matrix_matches_all_31_golden_rows_and_is_symmetric() {
        let matrix = RoadConnectionMatrix::builtin().unwrap();
        assert_eq!(matrix.rows(), &BUILTIN_COMPATIBILITY_MASKS);
        for first in 1..=BUILTIN_ROAD_PROFILE_COUNT {
            for second in 1..=BUILTIN_ROAD_PROFILE_COUNT {
                let first = RoadProfileId(first as u16);
                let second = RoadProfileId(second as u16);
                assert_eq!(matrix.allows(first, second), matrix.allows(second, first));
            }
        }
    }

    #[test]
    fn ramp_terminal_accepts_local_roads_but_mainline_stays_isolated() {
        use crate::profile_ids::*;
        let matrix = RoadConnectionMatrix::builtin().unwrap();
        for local in [
            SMALL_TWO_LANE_TWO_WAY,
            SMALL_TWO_LANE_ONE_WAY,
            MEDIUM_FOUR_LANE_TWO_WAY,
            LARGE_SIX_LANE_TWO_WAY,
            MEDIUM_PARKING_AVENUE,
        ] {
            assert!(matrix.allows(HIGHWAY_ONE_WAY_RAMP, local));
            assert!(matrix.allows(local, HIGHWAY_ONE_WAY_RAMP));
            assert!(!matrix.allows(HIGHWAY_ONE_WAY_CARRIAGEWAY, local));
            assert!(!matrix.allows(local, HIGHWAY_ONE_WAY_CARRIAGEWAY));
            assert!(!matrix.allows(HIGHWAY_THREE_LANE, local));
        }
        // Ramp-to-mainline connections remain valid.
        assert!(matrix.allows(HIGHWAY_ONE_WAY_RAMP, HIGHWAY_ONE_WAY_CARRIAGEWAY));
        assert!(matrix.allows(HIGHWAY_ONE_WAY_CARRIAGEWAY, HIGHWAY_ONE_WAY_RAMP));
        // Pedestrian, transit and alley profiles must not reach the ramp.
        for other in [
            PEDESTRIAN_PATH,
            PEDESTRIAN_STREET,
            BUS_SERVICE_ONLY,
            TRAM_ONLY,
            ALLEY_TWO_WAY,
            ALLEY_ONE_WAY,
        ] {
            assert!(!matrix.allows(HIGHWAY_ONE_WAY_RAMP, other));
            assert!(!matrix.allows(other, HIGHWAY_ONE_WAY_RAMP));
        }
    }

    #[test]
    fn matrix_restricts_highway_and_transit_transitions() {
        let matrix = RoadConnectionMatrix::builtin().unwrap();
        assert!(!matrix.allows(
            crate::profile_ids::HIGHWAY_TWO_LANE,
            crate::profile_ids::SMALL_TWO_LANE_TWO_WAY,
        ));
        assert!(matrix.allows(
            crate::profile_ids::BUS_SERVICE_ONLY,
            crate::profile_ids::SMALL_TWO_LANE_TWO_WAY,
        ));
        assert!(!matrix.allows(
            crate::profile_ids::BUS_SERVICE_ONLY,
            crate::profile_ids::ALLEY_TWO_WAY,
        ));
        assert!(!matrix.allows(
            crate::profile_ids::TRAM_ONLY,
            crate::profile_ids::SMALL_TWO_LANE_TWO_WAY,
        ));
        assert!(matrix.allows(
            crate::profile_ids::TRAM_ONLY,
            crate::profile_ids::PEDESTRIAN_PATH,
        ));
    }

    #[test]
    fn topology_rejects_positive_length_overlap_between_adjacent_polyline_edges() {
        let matrix = RoadConnectionMatrix::builtin().unwrap();
        let segments = vec![segment(
            1,
            crate::profile_ids::SMALL_TWO_LANE_TWO_WAY,
            &[(0, 0), (24, 0), (16, 0)],
        )];
        assert_eq!(
            RoadTopologyPlan::build(&segments, &[], &matrix),
            Err(RoadTopologyError::SelfIntersection(
                RoadSegmentId::new(1).unwrap()
            ))
        );
    }

    #[test]
    fn topology_quantizes_coprime_off_grid_junctions() {
        let matrix = RoadConnectionMatrix::builtin().unwrap();
        let segments = vec![
            segment(
                1,
                crate::profile_ids::SMALL_TWO_LANE_TWO_WAY,
                &[(0, 0), (1_025, 256)],
            ),
            segment(
                2,
                crate::profile_ids::SMALL_TWO_LANE_TWO_WAY,
                &[(512, 0), (512, 256)],
            ),
        ];
        let candidates = RoadTopologyPlan::candidate_pairs_for(&segments).unwrap();
        let plan = RoadTopologyPlan::build(&segments, &candidates, &matrix).unwrap();
        assert_eq!(plan.junctions().len(), 1);
        assert_eq!(plan.junctions()[0].point(), point(512, 128));
        assert!(
            plan.segment_splits()
                .iter()
                .all(|split| split.interior_split_count() == 1)
        );
    }

    #[test]
    fn topology_rejects_near_self_contacts_that_flattening_cannot_resolve() {
        let matrix = RoadConnectionMatrix::builtin().unwrap();
        let segments = vec![segment(
            1,
            crate::profile_ids::SMALL_TWO_LANE_TWO_WAY,
            &[(0, 0), (256, 0), (256, 8), (0, 8)],
        )];
        assert_eq!(
            RoadTopologyPlan::build(&segments, &[], &matrix),
            Err(RoadTopologyError::AmbiguousSelfContact(
                RoadSegmentId::new(1).unwrap()
            ))
        );
    }

    #[test]
    fn topology_rejects_near_contacts_that_flattening_cannot_resolve() {
        let matrix = RoadConnectionMatrix::builtin().unwrap();
        let segments = vec![
            segment(
                1,
                crate::profile_ids::SMALL_TWO_LANE_TWO_WAY,
                &[(0, 0), (256, 0)],
            ),
            segment(
                2,
                crate::profile_ids::SMALL_TWO_LANE_TWO_WAY,
                &[(0, 8), (256, 8)],
            ),
        ];
        let candidates = RoadTopologyPlan::candidate_pairs_for(&segments).unwrap();
        assert_eq!(candidates, vec![(0, 1)]);
        assert_eq!(
            RoadTopologyPlan::build(&segments, &candidates, &matrix),
            Err(RoadTopologyError::AmbiguousNearContact {
                first: RoadSegmentId::new(1).unwrap(),
                second: RoadSegmentId::new(2).unwrap(),
            })
        );
    }

    #[test]
    fn candidate_bounds_include_the_full_near_contact_distance_envelope() {
        let matrix = RoadConnectionMatrix::builtin().unwrap();
        let segments = vec![
            segment(
                1,
                crate::profile_ids::SMALL_TWO_LANE_TWO_WAY,
                &[(0, 0), (256, 0)],
            ),
            segment(
                2,
                crate::profile_ids::SMALL_TWO_LANE_TWO_WAY,
                &[(0, 9), (256, 9)],
            ),
        ];
        let candidates = RoadTopologyPlan::candidate_pairs_for(&segments).unwrap();
        assert_eq!(candidates, vec![(0, 1)]);
        assert!(matches!(
            RoadTopologyPlan::build(&segments, &candidates, &matrix),
            Err(RoadTopologyError::AmbiguousNearContact { .. })
        ));
    }

    #[test]
    fn topology_rejects_unresolved_near_contact_even_when_another_junction_is_exact() {
        let matrix = RoadConnectionMatrix::builtin().unwrap();
        let segments = vec![
            segment(
                1,
                crate::profile_ids::SMALL_TWO_LANE_TWO_WAY,
                &[(0, 0), (100, 0)],
            ),
            segment(
                2,
                crate::profile_ids::SMALL_TWO_LANE_TWO_WAY,
                &[(50, -20), (50, 20), (80, 20), (80, 5)],
            ),
        ];
        let candidates = RoadTopologyPlan::candidate_pairs_for(&segments).unwrap();
        assert!(matches!(
            RoadTopologyPlan::build(&segments, &candidates, &matrix),
            Err(RoadTopologyError::AmbiguousNearContact { .. })
        ));
    }

    #[test]
    fn topology_plan_clusters_three_arms_into_one_multiway_junction() {
        let matrix = RoadConnectionMatrix::builtin().unwrap();
        let segments = vec![
            segment(
                1,
                crate::profile_ids::SMALL_TWO_LANE_TWO_WAY,
                &[(0, 4), (8, 4)],
            ),
            segment(
                2,
                crate::profile_ids::SMALL_TWO_LANE_TWO_WAY,
                &[(4, 0), (4, 8)],
            ),
            segment(
                3,
                crate::profile_ids::SMALL_TWO_LANE_TWO_WAY,
                &[(0, 0), (8, 8)],
            ),
        ];
        let plan = RoadTopologyPlan::build(&segments, &[(0, 1), (0, 2), (1, 2)], &matrix).unwrap();
        assert_eq!(plan.junctions().len(), 1);
        assert_eq!(plan.junctions()[0].point(), point(4, 4));
        assert_eq!(plan.junctions()[0].incidents().len(), 3);
        assert_eq!(plan.segment_splits().len(), 3);
        assert!(
            plan.segment_splits()
                .iter()
                .all(|split| split.interior_split_count() == 1)
        );
    }

    #[test]
    fn incompatible_profiles_are_rejected_before_a_junction_plan_is_returned() {
        let matrix = RoadConnectionMatrix::builtin().unwrap();
        let segments = vec![
            segment(1, crate::profile_ids::HIGHWAY_TWO_LANE, &[(0, 4), (8, 4)]),
            segment(
                2,
                crate::profile_ids::SMALL_TWO_LANE_TWO_WAY,
                &[(4, 0), (4, 8)],
            ),
        ];
        assert_eq!(
            RoadTopologyPlan::build(&segments, &[(0, 1)], &matrix),
            Err(RoadTopologyError::IncompatibleProfiles {
                first: RoadSegmentId::new(1).unwrap(),
                second: RoadSegmentId::new(2).unwrap(),
            })
        );
    }

    #[test]
    fn self_intersecting_segments_are_rejected_before_pair_processing() {
        let matrix = RoadConnectionMatrix::builtin().unwrap();
        let segments = vec![
            segment(
                1,
                crate::profile_ids::SMALL_TWO_LANE_TWO_WAY,
                &[(0, 0), (8, 8), (0, 8), (8, 0)],
            ),
            segment(
                2,
                crate::profile_ids::SMALL_TWO_LANE_TWO_WAY,
                &[(10, 0), (10, 8)],
            ),
        ];
        assert_eq!(
            RoadTopologyPlan::build(&segments, &[(0, 1)], &matrix),
            Err(RoadTopologyError::SelfIntersection(
                RoadSegmentId::new(1).unwrap()
            ))
        );
    }

    #[test]
    fn topology_plan_rejects_invalid_indices_duplicates_and_excess_work() {
        let matrix = RoadConnectionMatrix::builtin().unwrap();
        let segments = vec![
            segment(
                1,
                crate::profile_ids::SMALL_TWO_LANE_TWO_WAY,
                &[(0, 0), (2, 2)],
            ),
            segment(
                2,
                crate::profile_ids::SMALL_TWO_LANE_TWO_WAY,
                &[(0, 2), (2, 0)],
            ),
        ];
        assert_eq!(
            RoadTopologyPlan::build(&segments, &[(0, 2)], &matrix),
            Err(RoadTopologyError::InvalidCandidateIndex)
        );
        assert_eq!(
            RoadTopologyPlan::build(&segments, &[(0, 1), (1, 0)], &matrix),
            Err(RoadTopologyError::DuplicateCandidatePair)
        );

        let too_many_segments = vec![
            segment(
                3,
                crate::profile_ids::SMALL_TWO_LANE_TWO_WAY,
                &[(0, 0), (1, 1)],
            );
            MAX_ROAD_TOPOLOGY_SEGMENTS + 1
        ];
        assert_eq!(
            RoadTopologyPlan::build(&too_many_segments, &[], &matrix),
            Err(RoadTopologyError::TooManySegments)
        );
    }
}
