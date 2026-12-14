use std::collections::{BTreeMap, BTreeSet, VecDeque};

use bevy_ecs::prelude::{Message, Resource};
use serde::{Deserialize, Serialize};

use crate::{
    BuildingId, BusLaneAllocation, LaneLayout, LotError, LotId, MapResource, RoadCrossSectionMm,
    RoadGeometryError, RoadPoint, RoadPolyline, RoadProfile, RoadProfileCatalog, RoadProfileError,
    RoadProfileId, TileChanged, TileCoord, ZoneDensity, ZoneKind,
};

/// Backward-compatible alias; new placement costs come from the selected profile.
pub const ROAD_COST_PER_TILE_MINOR_UNITS: i64 =
    crate::DEFAULT_LEGACY_ROAD_COST_PER_TILE_MINOR_UNITS;
pub const DEFAULT_CITY_BUDGET_MINOR_UNITS: i64 = 5_000_000;

#[derive(
    Clone, Copy, Debug, Default, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize,
)]
pub struct RoadNodeId(pub TileCoord);

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
pub struct RoadEdgeId {
    pub start: RoadNodeId,
    pub end: RoadNodeId,
}

impl RoadEdgeId {
    pub fn new(first: RoadNodeId, second: RoadNodeId) -> Self {
        if first <= second {
            Self {
                start: first,
                end: second,
            }
        } else {
            Self {
                start: second,
                end: first,
            }
        }
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub enum RoadType {
    #[default]
    Local,
    Collector,
}

/// Legacy road types are translated at the request boundary; graph state stores profile IDs.
impl RoadType {
    pub const fn profile_id(self) -> RoadProfileId {
        match self {
            Self::Local => crate::profile_ids::SMALL_TWO_LANE_TWO_WAY,
            Self::Collector => crate::profile_ids::MEDIUM_FOUR_LANE_TWO_WAY,
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct RoadNode {
    pub id: RoadNodeId,
    connected_edges: BTreeSet<RoadEdgeId>,
}

impl RoadNode {
    pub fn degree(&self) -> usize {
        self.connected_edges.len()
    }

    pub fn connected_edges(&self) -> impl Iterator<Item = &RoadEdgeId> {
        self.connected_edges.iter()
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct RoadEdge {
    pub id: RoadEdgeId,
    pub profile_id: RoadProfileId,
    pub profile_forward_from: RoadNodeId,
}

impl RoadEdge {
    fn profile_direction_from(&self, from: RoadNodeId) -> Option<bool> {
        if (from != self.id.start && from != self.id.end)
            || (self.profile_forward_from != self.id.start
                && self.profile_forward_from != self.id.end)
        {
            return None;
        }
        Some(from == self.profile_forward_from)
    }

    pub fn lane_layout_from(&self, from: RoadNodeId, profile: &RoadProfile) -> Option<LaneLayout> {
        if profile.id != self.profile_id {
            return None;
        }
        match self.profile_direction_from(from)? {
            true => Some(profile.lanes),
            false => Some(LaneLayout {
                forward: profile.lanes.reverse,
                reverse: profile.lanes.forward,
            }),
        }
    }

    pub fn bus_lane_allocation_from(
        &self,
        from: RoadNodeId,
        profile: &RoadProfile,
    ) -> Option<BusLaneAllocation> {
        if profile.id != self.profile_id {
            return None;
        }
        match self.profile_direction_from(from)? {
            true => Some(profile.bus_lanes),
            false => Some(BusLaneAllocation {
                forward: profile.bus_lanes.reverse,
                reverse: profile.bus_lanes.forward,
            }),
        }
    }

    pub fn cross_section_from(
        &self,
        from: RoadNodeId,
        profile: &RoadProfile,
    ) -> Option<RoadCrossSectionMm> {
        if profile.id != self.profile_id {
            return None;
        }
        let cross_section = profile.cross_section;
        match self.profile_direction_from(from)? {
            true => Some(cross_section),
            false => Some(RoadCrossSectionMm {
                motor_lane_width_mm: cross_section.motor_lane_width_mm,
                pedestrian_path_width_mm: cross_section.pedestrian_path_width_mm,
                tram_track_width_mm: cross_section.tram_track_width_mm,
                sidewalk_left_mm: cross_section.sidewalk_right_mm,
                sidewalk_right_mm: cross_section.sidewalk_left_mm,
                parking_left_mm: cross_section.parking_right_mm,
                parking_right_mm: cross_section.parking_left_mm,
                bike_left_mm: cross_section.bike_right_mm,
                bike_right_mm: cross_section.bike_left_mm,
                shoulder_left_mm: cross_section.shoulder_right_mm,
                shoulder_right_mm: cross_section.shoulder_left_mm,
                median_mm: cross_section.median_mm,
                verge_left_mm: cross_section.verge_right_mm,
                verge_right_mm: cross_section.verge_left_mm,
                total_width_mm: cross_section.total_width_mm,
            }),
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum RoadAxis {
    Horizontal,
    Vertical,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize)]
pub struct RoadSegmentId(u64);

impl<'de> Deserialize<'de> for RoadSegmentId {
    fn deserialize<D>(deserializer: D) -> Result<Self, D::Error>
    where
        D: serde::Deserializer<'de>,
    {
        let value = u64::deserialize(deserializer)?;
        Self::new(value).ok_or_else(|| serde::de::Error::custom("road segment ID must be non-zero"))
    }
}

impl RoadSegmentId {
    pub const fn new(value: u64) -> Option<Self> {
        if value == 0 { None } else { Some(Self(value)) }
    }

    pub const fn value(self) -> u64 {
        self.0
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
pub struct RoadSegmentSourceRange {
    start: u32,
    end: u32,
}

impl<'de> Deserialize<'de> for RoadSegmentSourceRange {
    fn deserialize<D>(deserializer: D) -> Result<Self, D::Error>
    where
        D: serde::Deserializer<'de>,
    {
        #[derive(Deserialize)]
        struct Repr {
            start: u32,
            end: u32,
        }
        let value = Repr::deserialize(deserializer)?;
        Self::new(value.start, value.end)
            .ok_or_else(|| serde::de::Error::custom("road source range must be increasing"))
    }
}

impl RoadSegmentSourceRange {
    pub const fn new(start: u32, end: u32) -> Option<Self> {
        if start < end {
            Some(Self { start, end })
        } else {
            None
        }
    }

    pub const fn start(self) -> u32 {
        self.start
    }

    pub const fn end(self) -> u32 {
        self.end
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct RoadSegmentPart {
    edge_id: RoadEdgeId,
    source_range: RoadSegmentSourceRange,
}

impl RoadSegmentPart {
    pub const fn edge_id(&self) -> RoadEdgeId {
        self.edge_id
    }

    pub const fn source_range(&self) -> RoadSegmentSourceRange {
        self.source_range
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct RoadSegmentRecord {
    id: RoadSegmentId,
    profile_id: RoadProfileId,
    centerline: RoadPolyline,
    parts: Vec<RoadSegmentPart>,
}

impl RoadSegmentRecord {
    pub const fn id(&self) -> RoadSegmentId {
        self.id
    }

    pub const fn profile_id(&self) -> RoadProfileId {
        self.profile_id
    }

    pub fn centerline(&self) -> &RoadPolyline {
        &self.centerline
    }

    pub fn parts(&self) -> &[RoadSegmentPart] {
        &self.parts
    }
}

#[derive(Resource, Clone, Debug, Default, PartialEq, Eq)]
pub struct RoadGraph {
    nodes: BTreeMap<RoadNodeId, RoadNode>,
    edges: BTreeMap<RoadEdgeId, RoadEdge>,
    segments: BTreeMap<RoadSegmentId, RoadSegmentRecord>,
    edge_owners: BTreeMap<RoadEdgeId, BTreeMap<RoadSegmentId, RoadSegmentSourceRange>>,
    next_segment_id: u64,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum RoadGraphError {
    ZeroLengthSegment,
    NonOrthogonalSegment,
    OutOfBounds,
    ZoneOccupiesRoad,
    RoadProfileConflict,
    RoadProfileDirectionConflict,
    UnknownRoadProfile(RoadProfileId),
    InvalidRoadProfile(RoadProfileError),
    AlreadyExists,
    SegmentNotFound,
    NodeNotFound,
    StalePlan,
    CostOverflow,
    SegmentIdExhausted,
    Geometry(RoadGeometryError),
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct RoadSegmentPlan {
    path: Vec<RoadNodeId>,
    nodes_to_add: Vec<RoadNodeId>,
    edges_to_add: Vec<(RoadEdgeId, RoadNodeId)>,
    profile_id: RoadProfileId,
    cost_minor_units: i64,
}

impl RoadSegmentPlan {
    pub fn cost_minor_units(&self) -> i64 {
        self.cost_minor_units
    }

    pub fn profile_id(&self) -> RoadProfileId {
        self.profile_id
    }

    pub fn tile_count(&self) -> usize {
        self.nodes_to_add.len()
    }

    pub fn edge_count(&self) -> usize {
        self.edges_to_add.len()
    }
}

impl RoadGraph {
    pub fn node_count(&self) -> usize {
        self.nodes.len()
    }

    pub fn edge_count(&self) -> usize {
        self.edges.len()
    }

    pub fn node(&self, id: RoadNodeId) -> Option<&RoadNode> {
        self.nodes.get(&id)
    }

    pub fn edges(&self) -> impl Iterator<Item = &RoadEdge> {
        self.edges.values()
    }

    pub fn edge(&self, id: RoadEdgeId) -> Option<&RoadEdge> {
        self.edges.get(&id)
    }

    pub fn segment(&self, id: RoadSegmentId) -> Option<&RoadSegmentRecord> {
        self.segments.get(&id)
    }

    pub fn segments(&self) -> impl Iterator<Item = &RoadSegmentRecord> {
        self.segments.values()
    }

    pub fn segment_count(&self) -> usize {
        self.segments.len()
    }

    pub fn reserve_segment_id(&mut self) -> Result<RoadSegmentId, RoadGraphError> {
        let next = self
            .next_segment_id
            .checked_add(1)
            .ok_or(RoadGraphError::SegmentIdExhausted)?;
        self.next_segment_id = next;
        RoadSegmentId::new(next).ok_or(RoadGraphError::SegmentIdExhausted)
    }

    pub const fn is_latest_reserved_segment_id(&self, id: RoadSegmentId) -> bool {
        self.next_segment_id == id.value()
    }

    pub fn edge_owners(
        &self,
        id: RoadEdgeId,
    ) -> impl Iterator<Item = (RoadSegmentId, RoadSegmentSourceRange)> + '_ {
        self.edge_owners
            .get(&id)
            .into_iter()
            .flat_map(|owners| owners.iter().map(|(id, range)| (*id, *range)))
    }

    pub fn has_road_tile(&self, position: TileCoord) -> bool {
        self.nodes.contains_key(&RoadNodeId(position))
    }

    /// Compatibility wrapper retaining the Residential frontage policy.
    #[deprecated(note = "use has_road_frontage_for with the requested zone")]
    pub fn has_road_frontage(&self, position: TileCoord) -> bool {
        self.has_road_frontage_for(position, ZoneKind::Residential)
    }

    /// Frontage is granted by a side-aligned road edge, not by a segment end cap.
    pub fn has_road_frontage_for(&self, position: TileCoord, zone: ZoneKind) -> bool {
        if zone == ZoneKind::None {
            return false;
        }
        let neighbors = [
            (
                position
                    .x
                    .checked_sub(1)
                    .map(|x| TileCoord { x, y: position.y }),
                RoadAxis::Vertical,
            ),
            (
                position
                    .x
                    .checked_add(1)
                    .map(|x| TileCoord { x, y: position.y }),
                RoadAxis::Vertical,
            ),
            (
                position
                    .y
                    .checked_sub(1)
                    .map(|y| TileCoord { x: position.x, y }),
                RoadAxis::Horizontal,
            ),
            (
                position
                    .y
                    .checked_add(1)
                    .map(|y| TileCoord { x: position.x, y }),
                RoadAxis::Horizontal,
            ),
        ];

        neighbors.into_iter().any(|(neighbor, frontage_axis)| {
            neighbor.is_some_and(|position| {
                self.node_grants_zoning_frontage(RoadNodeId(position), frontage_axis, zone)
            })
        })
    }

    fn node_grants_zoning_frontage(
        &self,
        node_id: RoadNodeId,
        frontage_axis: RoadAxis,
        zone: ZoneKind,
    ) -> bool {
        let catalog = RoadProfileCatalog::builtin();
        self.nodes.get(&node_id).is_some_and(|node| {
            node.connected_edges.iter().any(|edge_id| {
                let edge_axis = if edge_id.start.0.x == edge_id.end.0.x {
                    RoadAxis::Vertical
                } else {
                    RoadAxis::Horizontal
                };
                if edge_axis != frontage_axis {
                    return false;
                }
                self.edges
                    .get(edge_id)
                    .and_then(|edge| catalog.get(edge.profile_id))
                    .is_some_and(|profile| profile.access.frontage_zones.allows(zone))
            })
        })
    }

    /// Compatibility entry point for the original Local/Collector request contract.
    pub fn plan_segment(
        &self,
        map: &MapResource,
        start: TileCoord,
        end: TileCoord,
        road_type: RoadType,
    ) -> Result<RoadSegmentPlan, RoadGraphError> {
        self.plan_profile_segment(map, start, end, road_type.profile_id())
    }

    /// Plans a segment against the immutable built-in profile catalog.
    pub fn plan_profile_segment(
        &self,
        map: &MapResource,
        start: TileCoord,
        end: TileCoord,
        profile_id: RoadProfileId,
    ) -> Result<RoadSegmentPlan, RoadGraphError> {
        RoadProfileCatalog::ensure_builtin_valid().map_err(RoadGraphError::InvalidRoadProfile)?;
        let profile = RoadProfileCatalog::builtin()
            .get(profile_id)
            .ok_or(RoadGraphError::UnknownRoadProfile(profile_id))?;
        let path = segment_path(map, start, end)?;
        let mut nodes_to_add = Vec::new();
        for id in &path {
            let tile = map.tile(id.0).ok_or(RoadGraphError::OutOfBounds)?;
            if tile.zone != ZoneKind::None {
                return Err(RoadGraphError::ZoneOccupiesRoad);
            }
            if !self.nodes.contains_key(id) {
                nodes_to_add.push(*id);
            }
        }
        let cross_section = profile.cross_section;
        let directional_cross_section = cross_section.sidewalk_left_mm
            != cross_section.sidewalk_right_mm
            || cross_section.parking_left_mm != cross_section.parking_right_mm
            || cross_section.bike_left_mm != cross_section.bike_right_mm
            || cross_section.shoulder_left_mm != cross_section.shoulder_right_mm
            || cross_section.verge_left_mm != cross_section.verge_right_mm;
        let directional_profile = profile.lanes.forward != profile.lanes.reverse
            || profile.bus_lanes.forward != profile.bus_lanes.reverse
            || directional_cross_section;
        let mut edges_to_add = Vec::new();
        for pair in path.windows(2) {
            let edge_id = RoadEdgeId::new(pair[0], pair[1]);
            match self.edges.get(&edge_id) {
                Some(existing) if existing.profile_id != profile_id => {
                    return Err(RoadGraphError::RoadProfileConflict);
                }
                Some(existing)
                    if directional_profile && existing.profile_forward_from != pair[0] =>
                {
                    return Err(RoadGraphError::RoadProfileDirectionConflict);
                }
                Some(_) => {}
                None => {
                    let profile_forward_from = if directional_profile {
                        pair[0]
                    } else {
                        edge_id.start
                    };
                    edges_to_add.push((edge_id, profile_forward_from));
                }
            }
        }
        if nodes_to_add.is_empty() && edges_to_add.is_empty() {
            return Err(RoadGraphError::AlreadyExists);
        }
        let units = nodes_to_add.len().max(edges_to_add.len());
        let units = i64::try_from(units).map_err(|_| RoadGraphError::CostOverflow)?;
        let cost_minor_units = units
            .checked_mul(profile.cost.cost_per_tile_minor_units)
            .ok_or(RoadGraphError::CostOverflow)?;
        Ok(RoadSegmentPlan {
            path,
            nodes_to_add,
            edges_to_add,
            profile_id,
            cost_minor_units,
        })
    }

    pub fn apply_segment(
        &mut self,
        map: &mut MapResource,
        plan: RoadSegmentPlan,
    ) -> Result<Vec<TileChanged>, RoadGraphError> {
        self.apply_segment_with_identity(map, plan)
            .map(|(_, changes)| changes)
    }

    pub fn apply_segment_with_identity(
        &mut self,
        map: &mut MapResource,
        plan: RoadSegmentPlan,
    ) -> Result<(RoadSegmentId, Vec<TileChanged>), RoadGraphError> {
        let start = plan.path.first().ok_or(RoadGraphError::StalePlan)?.0;
        let end = plan.path.last().ok_or(RoadGraphError::StalePlan)?.0;
        let current_plan = self
            .plan_profile_segment(map, start, end, plan.profile_id)
            .map_err(|_| RoadGraphError::StalePlan)?;
        if current_plan != plan {
            return Err(RoadGraphError::StalePlan);
        }

        let next_segment_id = self
            .next_segment_id
            .checked_add(1)
            .ok_or(RoadGraphError::SegmentIdExhausted)?;
        let segment_id = RoadSegmentId(next_segment_id);
        let profile = RoadProfileCatalog::builtin()
            .get(plan.profile_id)
            .ok_or(RoadGraphError::UnknownRoadProfile(plan.profile_id))?;
        let cross_section = profile.cross_section;
        let directional_cross_section = cross_section.sidewalk_left_mm
            != cross_section.sidewalk_right_mm
            || cross_section.parking_left_mm != cross_section.parking_right_mm
            || cross_section.bike_left_mm != cross_section.bike_right_mm
            || cross_section.shoulder_left_mm != cross_section.shoulder_right_mm
            || cross_section.verge_left_mm != cross_section.verge_right_mm;
        let directional_profile = profile.lanes.forward != profile.lanes.reverse
            || profile.bus_lanes.forward != profile.bus_lanes.reverse
            || directional_cross_section;

        let mut segment_path = plan.path.clone();
        if !directional_profile
            && segment_path
                .first()
                .zip(segment_path.last())
                .is_some_and(|(first, last)| first > last)
        {
            segment_path.reverse();
        }

        let centerline = RoadPolyline::new(
            segment_path
                .iter()
                .map(|node| RoadPoint::from_tile(node.0))
                .collect(),
        )
        .map_err(RoadGraphError::Geometry)?;
        let edge_count = segment_path.len().saturating_sub(1);
        if edge_count == 0 {
            return Err(RoadGraphError::StalePlan);
        }
        let parts = segment_path
            .windows(2)
            .enumerate()
            .map(|(index, pair)| RoadSegmentPart {
                edge_id: RoadEdgeId::new(pair[0], pair[1]),
                source_range: source_range_for_edge(index, edge_count),
            })
            .collect::<Vec<_>>();
        let record = RoadSegmentRecord {
            id: segment_id,
            profile_id: plan.profile_id,
            centerline,
            parts,
        };

        let mut changes = Vec::new();
        for id in &plan.path {
            self.nodes.entry(*id).or_insert_with(|| RoadNode {
                id: *id,
                connected_edges: BTreeSet::new(),
            });
            let mut tile = map.get_mut(id.0).ok_or(RoadGraphError::OutOfBounds)?;
            let before = *tile;
            if !before.has_road {
                tile.has_road = true;
                changes.push(TileChanged {
                    position: id.0,
                    before,
                    after: *tile,
                });
            }
        }

        for (edge_id, profile_forward_from) in plan.edges_to_add {
            self.edges.insert(
                edge_id,
                RoadEdge {
                    id: edge_id,
                    profile_id: plan.profile_id,
                    profile_forward_from,
                },
            );
            if let Some(start) = self.nodes.get_mut(&edge_id.start) {
                start.connected_edges.insert(edge_id);
            }
            if let Some(end) = self.nodes.get_mut(&edge_id.end) {
                end.connected_edges.insert(edge_id);
            }
        }

        for part in &record.parts {
            self.edge_owners
                .entry(part.edge_id)
                .or_default()
                .insert(segment_id, part.source_range);
        }
        self.segments.insert(segment_id, record);
        self.next_segment_id = next_segment_id;
        Ok((segment_id, changes))
    }

    pub fn remove_segment(
        &mut self,
        map: &mut MapResource,
        start: TileCoord,
        end: TileCoord,
    ) -> Result<Vec<TileChanged>, RoadGraphError> {
        let exact_segment = self.segments.iter().find_map(|(id, segment)| {
            let points = segment.centerline.points();
            let first = points.first()?.to_tile_coord().ok()?;
            let last = points.last()?.to_tile_coord().ok()?;
            ((first == start && last == end) || (first == end && last == start)).then_some(*id)
        });

        if let Some(segment_id) = exact_segment {
            let record = self
                .segments
                .get(&segment_id)
                .ok_or(RoadGraphError::SegmentNotFound)?;
            for point in record.centerline.points() {
                let position = point
                    .to_tile_coord()
                    .map_err(|_| RoadGraphError::OutOfBounds)?;
                if !map.is_in_bounds(position) {
                    return Err(RoadGraphError::OutOfBounds);
                }
            }
            return self.remove_logical_segment(map, segment_id);
        }

        let path = segment_path(map, start, end)?;
        let edge_ids: Vec<_> = path
            .windows(2)
            .map(|pair| RoadEdgeId::new(pair[0], pair[1]))
            .collect();
        if edge_ids.iter().any(|edge_id| {
            !self.edges.contains_key(edge_id) || !self.edge_owners.contains_key(edge_id)
        }) {
            return Err(RoadGraphError::SegmentNotFound);
        }

        self.remove_topology_edges_and_rebuild(map, &edge_ids)
    }

    fn remove_logical_segment(
        &mut self,
        map: &mut MapResource,
        segment_id: RoadSegmentId,
    ) -> Result<Vec<TileChanged>, RoadGraphError> {
        let record = self
            .segments
            .remove(&segment_id)
            .ok_or(RoadGraphError::SegmentNotFound)?;
        let mut edges_to_remove = Vec::new();
        for part in record.parts {
            let remove_edge = if let Some(owners) = self.edge_owners.get_mut(&part.edge_id) {
                owners.remove(&segment_id);
                owners.is_empty()
            } else {
                false
            };
            if remove_edge {
                self.edge_owners.remove(&part.edge_id);
                edges_to_remove.push(part.edge_id);
            }
        }

        self.remove_unowned_topology_edges(map, &edges_to_remove)
    }

    fn remove_topology_edges_and_rebuild(
        &mut self,
        map: &mut MapResource,
        edge_ids: &[RoadEdgeId],
    ) -> Result<Vec<TileChanged>, RoadGraphError> {
        let selected_edges: BTreeSet<_> = edge_ids.iter().copied().collect();
        let mut affected_segments = BTreeSet::new();
        for edge_id in &selected_edges {
            let owners = self
                .edge_owners
                .get(edge_id)
                .ok_or(RoadGraphError::SegmentNotFound)?;
            affected_segments.extend(owners.keys().copied());
        }

        let mut remainder_records = Vec::new();
        let mut next_segment_id = self.next_segment_id;
        for segment_id in &affected_segments {
            let record = self
                .segments
                .get(segment_id)
                .ok_or(RoadGraphError::SegmentNotFound)?;
            let active_edges: BTreeSet<_> = record
                .parts
                .iter()
                .filter(|part| {
                    !selected_edges.contains(&part.edge_id)
                        && self
                            .edge_owners
                            .get(&part.edge_id)
                            .is_some_and(|owners| owners.contains_key(segment_id))
                })
                .map(|part| part.edge_id)
                .collect();

            let source_parameters = record.centerline.source_parameters();
            let mut runs: Vec<Vec<(RoadPoint, u32)>> = Vec::new();
            let mut current_run = Vec::new();
            for (index, pair) in record.centerline.points().windows(2).enumerate() {
                let start = pair[0];
                let end = pair[1];
                let start_tile = start.to_tile_coord().map_err(RoadGraphError::Geometry)?;
                let end_tile = end.to_tile_coord().map_err(RoadGraphError::Geometry)?;
                let edge_id = RoadEdgeId::new(RoadNodeId(start_tile), RoadNodeId(end_tile));
                if active_edges.contains(&edge_id) {
                    if current_run.is_empty() {
                        current_run.push((start, source_parameters[index]));
                    } else if current_run.last().is_some_and(|item| item.0 != start) {
                        if current_run.len() >= 2 {
                            runs.push(std::mem::take(&mut current_run));
                        } else {
                            current_run.clear();
                        }
                        current_run.push((start, source_parameters[index]));
                    }
                    current_run.push((end, source_parameters[index + 1]));
                } else if current_run.len() >= 2 {
                    runs.push(std::mem::take(&mut current_run));
                } else {
                    current_run.clear();
                }
            }
            if current_run.len() >= 2 {
                runs.push(current_run);
            }

            let extra_ids = runs.len().saturating_sub(1);
            let extra_ids =
                u64::try_from(extra_ids).map_err(|_| RoadGraphError::SegmentIdExhausted)?;
            let last_id = next_segment_id
                .checked_add(extra_ids)
                .ok_or(RoadGraphError::SegmentIdExhausted)?;

            let mut rebuilt = Vec::with_capacity(runs.len());
            for (run_index, run) in runs.into_iter().enumerate() {
                let id = if run_index == 0 {
                    *segment_id
                } else {
                    next_segment_id += 1;
                    RoadSegmentId(next_segment_id)
                };
                let centerline = RoadPolyline::with_source_parameters(
                    run.iter().map(|(point, _)| *point).collect(),
                    run.iter().map(|(_, parameter)| *parameter).collect(),
                )
                .map_err(RoadGraphError::Geometry)?;
                let parts = centerline
                    .points()
                    .windows(2)
                    .enumerate()
                    .map(|(index, pair)| {
                        let first = pair[0].to_tile_coord().map_err(RoadGraphError::Geometry)?;
                        let second = pair[1].to_tile_coord().map_err(RoadGraphError::Geometry)?;
                        Ok(RoadSegmentPart {
                            edge_id: RoadEdgeId::new(RoadNodeId(first), RoadNodeId(second)),
                            source_range: RoadSegmentSourceRange {
                                start: centerline.source_parameters()[index],
                                end: centerline.source_parameters()[index + 1],
                            },
                        })
                    })
                    .collect::<Result<Vec<_>, RoadGraphError>>()?;
                rebuilt.push(RoadSegmentRecord {
                    id,
                    profile_id: record.profile_id,
                    centerline,
                    parts,
                });
            }

            next_segment_id = next_segment_id.max(last_id);
            remainder_records.push((*segment_id, record.parts.clone(), rebuilt));
        }

        for edge_id in &selected_edges {
            self.edges.remove(edge_id);
            self.edge_owners.remove(edge_id);
        }

        for (old_segment_id, old_parts, rebuilt_records) in remainder_records {
            self.segments.remove(&old_segment_id);
            for part in old_parts {
                if let Some(owners) = self.edge_owners.get_mut(&part.edge_id) {
                    owners.remove(&old_segment_id);
                }
            }

            for record in rebuilt_records {
                for part in &record.parts {
                    self.edge_owners
                        .entry(part.edge_id)
                        .or_default()
                        .insert(record.id, part.source_range);
                }
                self.segments.insert(record.id, record);
            }
        }
        self.next_segment_id = next_segment_id;

        self.remove_unowned_topology_edges(map, &selected_edges.iter().copied().collect::<Vec<_>>())
    }

    fn remove_unowned_topology_edges(
        &mut self,
        map: &mut MapResource,
        edge_ids: &[RoadEdgeId],
    ) -> Result<Vec<TileChanged>, RoadGraphError> {
        let mut affected_nodes = BTreeSet::new();
        let mut edges_to_remove = Vec::new();
        for edge_id in edge_ids {
            if self
                .edge_owners
                .get(edge_id)
                .is_some_and(|owners| !owners.is_empty())
            {
                continue;
            }
            self.edge_owners.remove(edge_id);
            self.edges.remove(edge_id);
            affected_nodes.insert(edge_id.start);
            affected_nodes.insert(edge_id.end);
            if let Some(node) = self.nodes.get_mut(&edge_id.start) {
                node.connected_edges.remove(edge_id);
            }
            if let Some(node) = self.nodes.get_mut(&edge_id.end) {
                node.connected_edges.remove(edge_id);
            }
            edges_to_remove.push(*edge_id);
        }

        let orphaned_nodes: Vec<_> = affected_nodes
            .into_iter()
            .filter(|id| {
                self.nodes
                    .get(id)
                    .is_some_and(|node| node.connected_edges.is_empty())
            })
            .collect();

        let mut changes = Vec::new();
        for id in orphaned_nodes {
            self.nodes.remove(&id);
            if let Some(mut tile) = map.get_mut(id.0) {
                let before = *tile;
                if before.has_road {
                    tile.has_road = false;
                    changes.push(TileChanged {
                        position: id.0,
                        before,
                        after: *tile,
                    });
                }
            }
        }
        Ok(changes)
    }

    pub fn remove_road_tile(
        &mut self,
        map: &mut MapResource,
        position: TileCoord,
    ) -> Result<Vec<TileChanged>, RoadGraphError> {
        if !map.is_in_bounds(position) {
            return Err(RoadGraphError::OutOfBounds);
        }

        let id = RoadNodeId(position);
        let node = self.nodes.get(&id).ok_or(RoadGraphError::NodeNotFound)?;
        let incident_edges: Vec<_> = node.connected_edges.iter().copied().collect();
        for edge_id in &incident_edges {
            let neighbor = if edge_id.start == id {
                edge_id.end
            } else {
                edge_id.start
            };
            if !map.is_in_bounds(neighbor.0) {
                return Err(RoadGraphError::OutOfBounds);
            }
        }

        let mut changes = self.remove_topology_edges_and_rebuild(map, &incident_edges)?;
        if let Some(mut tile) = map.get_mut(position) {
            let before = *tile;
            if before.has_road {
                tile.has_road = false;
                changes.push(TileChanged {
                    position,
                    before,
                    after: *tile,
                });
            }
        }
        self.nodes.remove(&id);
        Ok(changes)
    }
    pub fn connected_component_count(&self) -> usize {
        let mut visited = BTreeSet::new();
        let mut component_count = 0;

        for start in self.nodes.keys().copied() {
            if !visited.insert(start) {
                continue;
            }

            component_count += 1;
            let mut queue = VecDeque::from([start]);

            while let Some(current) = queue.pop_front() {
                let Some(node) = self.nodes.get(&current) else {
                    continue;
                };

                for edge_id in &node.connected_edges {
                    let neighbor = if edge_id.start == current {
                        edge_id.end
                    } else {
                        edge_id.start
                    };

                    if visited.insert(neighbor) {
                        queue.push_back(neighbor);
                    }
                }
            }
        }

        component_count
    }

    pub fn is_valid_for_map(&self, map: &MapResource) -> bool {
        if RoadProfileCatalog::ensure_builtin_valid().is_err() {
            return false;
        }
        let catalog = RoadProfileCatalog::builtin();
        for (id, node) in &self.nodes {
            if node.id != *id
                || node.connected_edges.is_empty()
                || !map.get(id.0).is_some_and(|tile| tile.has_road)
            {
                return false;
            }
            if node.connected_edges.iter().any(|edge_id| {
                !self.edges.get(edge_id).is_some_and(|edge| {
                    edge.id == *edge_id && (edge_id.start == *id || edge_id.end == *id)
                })
            }) {
                return false;
            }
        }
        for (edge_id, edge) in &self.edges {
            if catalog.get(edge.profile_id).is_none()
                || edge.id != *edge_id
                || !self.nodes.contains_key(&edge_id.start)
                || !self.nodes.contains_key(&edge_id.end)
                || !is_adjacent(edge_id.start.0, edge_id.end.0)
                || (edge.profile_forward_from != edge_id.start
                    && edge.profile_forward_from != edge_id.end)
                || !self
                    .nodes
                    .get(&edge_id.start)
                    .is_some_and(|node| node.connected_edges.contains(edge_id))
                || !self
                    .nodes
                    .get(&edge_id.end)
                    .is_some_and(|node| node.connected_edges.contains(edge_id))
            {
                return false;
            }
        }
        if self.edge_owners.len() != self.edges.len() {
            return false;
        }
        for (edge_id, owners) in &self.edge_owners {
            if owners.is_empty() || !self.edges.contains_key(edge_id) {
                return false;
            }
            for (segment_id, source_range) in owners {
                if source_range.start >= source_range.end
                    || !self.segments.get(segment_id).is_some_and(|segment| {
                        segment.parts.iter().any(|part| {
                            part.edge_id == *edge_id && part.source_range == *source_range
                        })
                    })
                {
                    return false;
                }
            }
        }
        for (segment_id, segment) in &self.segments {
            if segment.id != *segment_id || segment.parts.is_empty() {
                return false;
            }
            if segment.parts.iter().any(|part| {
                !self
                    .edge_owners
                    .get(&part.edge_id)
                    .is_some_and(|owners| owners.get(segment_id) == Some(&part.source_range))
            }) {
                return false;
            }
        }
        for (position, tile) in map.iter_resident_tiles() {
            if tile.has_road != self.has_road_tile(position) {
                return false;
            }
        }
        true
    }
}

fn source_range_for_edge(index: usize, edge_count: usize) -> RoadSegmentSourceRange {
    let maximum = u128::from(u32::MAX);
    let denominator = edge_count as u128;
    let start = (index as u128 * maximum) / denominator;
    let end = if index + 1 == edge_count {
        maximum
    } else {
        ((index as u128 + 1) * maximum) / denominator
    };
    RoadSegmentSourceRange {
        start: start as u32,
        end: end as u32,
    }
}

fn segment_path(
    map: &MapResource,
    start: TileCoord,
    end: TileCoord,
) -> Result<Vec<RoadNodeId>, RoadGraphError> {
    if start == end {
        return Err(RoadGraphError::ZeroLengthSegment);
    }
    if start.x != end.x && start.y != end.y {
        return Err(RoadGraphError::NonOrthogonalSegment);
    }
    if !map.is_in_bounds(start) || !map.is_in_bounds(end) {
        return Err(RoadGraphError::OutOfBounds);
    }
    let dx = i64::from(end.x) - i64::from(start.x);
    let dy = i64::from(end.y) - i64::from(start.y);
    if dx.abs() + dy.abs() > 1024 {
        return Err(RoadGraphError::CostOverflow);
    }

    let step_x = dx.signum() as i32;
    let step_y = dy.signum() as i32;
    let mut current = start;
    let mut path = Vec::new();

    loop {
        if !map.is_in_bounds(current) {
            return Err(RoadGraphError::OutOfBounds);
        }
        path.push(RoadNodeId(current));
        if current == end {
            break;
        }
        current.x = current
            .x
            .checked_add(step_x)
            .ok_or(RoadGraphError::CostOverflow)?;
        current.y = current
            .y
            .checked_add(step_y)
            .ok_or(RoadGraphError::CostOverflow)?;
    }

    Ok(path)
}

fn is_adjacent(first: TileCoord, second: TileCoord) -> bool {
    first.x.abs_diff(second.x) + first.y.abs_diff(second.y) == 1
}

#[derive(Resource, Clone, Copy, Debug, PartialEq, Eq)]
pub struct CityBudget {
    pub available_minor_units: i64,
}

impl Default for CityBudget {
    fn default() -> Self {
        Self {
            available_minor_units: DEFAULT_CITY_BUDGET_MINOR_UNITS,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum BuildRejectionReason {
    InvalidRoadCommand,
    NoRoadAccess,
    OccupiedByRoad,
    InsufficientFunds,
    RoadGraph(RoadGraphError),
    RoadGeometry(crate::RoadGeometryNetworkError),
    CurvedRoadRequiresSegmentRemoval,
    Lot(LotError),
    InvalidLot,
    LotOccupied(BuildingId),
    BuildingNotFound(BuildingId),
    InvalidBuildingState,
    BuildingIdExhausted,
    ConfirmationRequired,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum BuildAction {
    PlaceRoadSegment {
        start: TileCoord,
        end: TileCoord,
        road_type: RoadType,
    },
    PlaceRoadProfileSegment {
        start: TileCoord,
        end: TileCoord,
        profile_id: RoadProfileId,
    },
    RemoveRoadSegment {
        start: TileCoord,
        end: TileCoord,
    },
    PlaceRoadCurve {
        segment_id: Option<RoadSegmentId>,
        profile_id: RoadProfileId,
        start: RoadPoint,
        end: RoadPoint,
    },
    RemoveRoadCurve {
        segment_id: RoadSegmentId,
    },
    PaintZone {
        position: TileCoord,
        kind: ZoneKind,
        density: ZoneDensity,
    },
    ClearTile {
        position: TileCoord,
    },
    CreateBuilding {
        lot: LotId,
    },
    DemolishBuilding {
        id: BuildingId,
    },
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum BuildOutcomeStatus {
    Accepted { cost_minor_units: i64 },
    Rejected(BuildRejectionReason),
    NoChange,
}

#[derive(Message, Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct BuildOutcome {
    pub action: BuildAction,
    pub status: BuildOutcomeStatus,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct RoadSegmentRequested {
    pub start: TileCoord,
    pub end: TileCoord,
    pub road_type: RoadType,
}

/// Canonical profile-based placement request. Legacy requests are translated into this form.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct RoadProfileSegmentRequested {
    pub start: TileCoord,
    pub end: TileCoord,
    pub profile_id: RoadProfileId,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct RoadSegmentRemovalRequested {
    pub start: TileCoord,
    pub end: TileCoord,
}

#[derive(Message, Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct RoadGraphChanged {
    pub position: TileCoord,
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{AppConfig, TileData};

    fn test_map() -> MapResource {
        MapResource::from_config(&AppConfig {
            infinite_world: false,
            map_width_tiles: 12,
            map_height_tiles: 12,
            ..AppConfig::default()
        })
    }

    #[test]
    fn exact_segment_removal_rejects_shrunk_map_before_mutating_graph() {
        let mut map = MapResource::new(8, 8, 16.0);
        let mut graph = RoadGraph::default();
        let plan = graph
            .plan_segment(
                &map,
                TileCoord { x: 2, y: 2 },
                TileCoord { x: 6, y: 2 },
                RoadType::Local,
            )
            .unwrap();
        graph.apply_segment(&mut map, plan).unwrap();
        let segment_id = graph.segments().next().unwrap().id();
        map.bounds = Some(crate::MapBounds {
            width_tiles: 6,
            height_tiles: 8,
        });

        assert_eq!(
            graph.remove_segment(&mut map, TileCoord { x: 2, y: 2 }, TileCoord { x: 6, y: 2 }),
            Err(RoadGraphError::OutOfBounds)
        );
        assert!(graph.segment(segment_id).is_some());
    }

    #[test]
    fn horizontal_segment_builds_stable_nodes_and_edges() {
        let mut map = test_map();
        let mut graph = RoadGraph::default();
        let plan = graph
            .plan_segment(
                &map,
                TileCoord { x: 2, y: 5 },
                TileCoord { x: 7, y: 5 },
                RoadType::Local,
            )
            .expect("aligned segment should validate");

        assert_eq!(plan.tile_count(), 6);
        assert_eq!(plan.edge_count(), 5);
        let changes = graph
            .apply_segment(&mut map, plan)
            .expect("validated road plan should apply");

        assert_eq!(changes.len(), 6);
        assert_eq!(graph.node_count(), 6);
        assert_eq!(graph.edge_count(), 5);
        assert!(graph.is_valid_for_map(&map));
        assert_eq!(
            graph
                .node(RoadNodeId(TileCoord { x: 4, y: 5 }))
                .map(RoadNode::degree),
            Some(2)
        );
    }

    #[test]
    fn invalid_segments_are_rejected_without_mutating_graph_or_map() {
        let map = test_map();
        let graph = RoadGraph::default();
        let before = map.clone();

        assert_eq!(
            graph.plan_segment(
                &map,
                TileCoord { x: 1, y: 1 },
                TileCoord { x: 1, y: 1 },
                RoadType::Local
            ),
            Err(RoadGraphError::ZeroLengthSegment)
        );
        assert_eq!(
            graph.plan_segment(
                &map,
                TileCoord { x: 1, y: 1 },
                TileCoord { x: 3, y: 4 },
                RoadType::Local
            ),
            Err(RoadGraphError::NonOrthogonalSegment)
        );
        assert_eq!(
            graph.plan_segment(
                &map,
                TileCoord { x: 1, y: 1 },
                TileCoord { x: 12, y: 1 },
                RoadType::Local
            ),
            Err(RoadGraphError::OutOfBounds)
        );
        assert_eq!(map, before);
        assert_eq!(graph.node_count(), 0);
        assert_eq!(graph.edge_count(), 0);
    }

    #[test]
    fn crossing_segments_merge_at_a_shared_intersection() {
        let mut map = test_map();
        let mut graph = RoadGraph::default();

        for (start, end) in [
            (TileCoord { x: 1, y: 5 }, TileCoord { x: 9, y: 5 }),
            (TileCoord { x: 5, y: 1 }, TileCoord { x: 5, y: 9 }),
        ] {
            let plan = graph
                .plan_segment(&map, start, end, RoadType::Local)
                .expect("road should validate");
            graph
                .apply_segment(&mut map, plan)
                .expect("validated road plan should apply");
        }

        assert_eq!(graph.node_count(), 17);
        assert_eq!(graph.edge_count(), 16);
        assert_eq!(
            graph
                .node(RoadNodeId(TileCoord { x: 5, y: 5 }))
                .map(RoadNode::degree),
            Some(4)
        );
        assert_eq!(graph.connected_component_count(), 1);
        assert!(graph.is_valid_for_map(&map));
    }

    #[test]
    fn duplicate_segments_are_rejected_and_partial_overlap_merges() {
        let mut map = test_map();
        let mut graph = RoadGraph::default();
        let first = graph
            .plan_segment(
                &map,
                TileCoord { x: 1, y: 2 },
                TileCoord { x: 5, y: 2 },
                RoadType::Local,
            )
            .expect("first segment should validate");
        graph
            .apply_segment(&mut map, first)
            .expect("validated road plan should apply");

        assert_eq!(
            graph.plan_segment(
                &map,
                TileCoord { x: 1, y: 2 },
                TileCoord { x: 5, y: 2 },
                RoadType::Local
            ),
            Err(RoadGraphError::AlreadyExists)
        );

        let extension = graph
            .plan_segment(
                &map,
                TileCoord { x: 3, y: 2 },
                TileCoord { x: 8, y: 2 },
                RoadType::Local,
            )
            .expect("extension should reuse the existing road");
        assert_eq!(extension.tile_count(), 3);
        assert_eq!(extension.edge_count(), 3);
        graph
            .apply_segment(&mut map, extension)
            .expect("validated road plan should apply");

        assert_eq!(graph.node_count(), 8);
        assert_eq!(graph.edge_count(), 7);
        assert!(graph.is_valid_for_map(&map));
    }

    #[test]
    fn partial_overlap_tracks_independent_segment_owners_and_removes_in_either_order() {
        for remove_first in [true, false] {
            let mut map = test_map();
            let mut graph = RoadGraph::default();
            let first = graph
                .plan_segment(
                    &map,
                    TileCoord { x: 1, y: 2 },
                    TileCoord { x: 5, y: 2 },
                    RoadType::Local,
                )
                .unwrap();
            let (first_id, _) = graph.apply_segment_with_identity(&mut map, first).unwrap();
            let extension = graph
                .plan_segment(
                    &map,
                    TileCoord { x: 3, y: 2 },
                    TileCoord { x: 8, y: 2 },
                    RoadType::Local,
                )
                .unwrap();
            let (second_id, _) = graph
                .apply_segment_with_identity(&mut map, extension)
                .unwrap();

            assert_eq!(first_id.value(), 1);
            assert_eq!(second_id.value(), 2);
            assert_eq!(graph.segment_count(), 2);
            assert_eq!(graph.edge_count(), 7);
            let shared_edge = RoadEdgeId::new(
                RoadNodeId(TileCoord { x: 3, y: 2 }),
                RoadNodeId(TileCoord { x: 4, y: 2 }),
            );
            assert_eq!(graph.edge_owners(shared_edge).count(), 2);
            assert!(graph.is_valid_for_map(&map));

            let (removed_id, retained_id, removed_start, removed_end, retained_start, retained_end) =
                if remove_first {
                    (
                        first_id,
                        second_id,
                        TileCoord { x: 1, y: 2 },
                        TileCoord { x: 5, y: 2 },
                        TileCoord { x: 3, y: 2 },
                        TileCoord { x: 8, y: 2 },
                    )
                } else {
                    (
                        second_id,
                        first_id,
                        TileCoord { x: 3, y: 2 },
                        TileCoord { x: 8, y: 2 },
                        TileCoord { x: 1, y: 2 },
                        TileCoord { x: 5, y: 2 },
                    )
                };
            graph
                .remove_segment(&mut map, removed_start, removed_end)
                .unwrap();
            assert!(graph.segment(removed_id).is_none());
            assert!(graph.segment(retained_id).is_some());
            assert_eq!(graph.segment_count(), 1);
            assert_eq!(graph.edge_count(), if remove_first { 5 } else { 4 });
            assert_eq!(graph.edge_owners(shared_edge).count(), 1);
            assert!(graph.is_valid_for_map(&map));

            graph
                .remove_segment(&mut map, retained_start, retained_end)
                .unwrap();
            assert_eq!(graph.segment_count(), 0);
            assert_eq!(graph.node_count(), 0);
            assert_eq!(graph.edge_count(), 0);
            assert!(graph.is_valid_for_map(&map));
        }
    }

    #[test]
    fn removing_a_subsegment_preserves_and_reidentifies_disconnected_remainders() {
        let mut map = test_map();
        let mut graph = RoadGraph::default();
        let plan = graph
            .plan_segment(
                &map,
                TileCoord { x: 1, y: 2 },
                TileCoord { x: 8, y: 2 },
                RoadType::Local,
            )
            .unwrap();
        let (original_id, _) = graph.apply_segment_with_identity(&mut map, plan).unwrap();

        graph
            .remove_segment(&mut map, TileCoord { x: 3, y: 2 }, TileCoord { x: 5, y: 2 })
            .unwrap();

        assert_eq!(graph.segment_count(), 2);
        let remaining: Vec<_> = graph.segments().collect();
        assert!(remaining.iter().any(|segment| segment.id() == original_id));
        assert!(remaining.iter().all(|segment| !segment.parts().is_empty()));
        assert!(graph.is_valid_for_map(&map));
        assert!(graph.has_road_tile(TileCoord { x: 3, y: 2 }));
        assert!(!graph.has_road_tile(TileCoord { x: 4, y: 2 }));
        assert!(graph.has_road_tile(TileCoord { x: 5, y: 2 }));
        assert!(graph.node(RoadNodeId(TileCoord { x: 3, y: 2 })).is_some());
        assert!(graph.node(RoadNodeId(TileCoord { x: 5, y: 2 })).is_some());
    }

    #[test]
    fn removing_a_segment_preserves_shared_intersection() {
        let mut map = test_map();
        let mut graph = RoadGraph::default();

        for (start, end) in [
            (TileCoord { x: 1, y: 5 }, TileCoord { x: 9, y: 5 }),
            (TileCoord { x: 5, y: 1 }, TileCoord { x: 5, y: 9 }),
        ] {
            let plan = graph
                .plan_segment(&map, start, end, RoadType::Local)
                .expect("road should validate");
            graph
                .apply_segment(&mut map, plan)
                .expect("validated road plan should apply");
        }

        let changes = graph
            .remove_segment(&mut map, TileCoord { x: 1, y: 5 }, TileCoord { x: 9, y: 5 })
            .expect("horizontal segment should be removable");

        assert_eq!(changes.len(), 8);
        assert_eq!(graph.node_count(), 9);
        assert_eq!(graph.edge_count(), 8);
        assert_eq!(
            graph
                .node(RoadNodeId(TileCoord { x: 5, y: 5 }))
                .map(RoadNode::degree),
            Some(2)
        );
        assert!(
            map.get(TileCoord { x: 5, y: 5 })
                .is_some_and(|tile| tile.has_road)
        );
        assert!(graph.is_valid_for_map(&map));
    }

    #[test]
    fn frontage_is_cardinal_and_zoned_tiles_cannot_become_roads() {
        let mut map = test_map();
        let mut graph = RoadGraph::default();
        let plan = graph
            .plan_segment(
                &map,
                TileCoord { x: 2, y: 2 },
                TileCoord { x: 5, y: 2 },
                RoadType::Local,
            )
            .expect("road should validate");
        graph
            .apply_segment(&mut map, plan)
            .expect("validated road plan should apply");

        assert!(graph.has_road_frontage_for(TileCoord { x: 3, y: 3 }, ZoneKind::Residential));
        assert!(!graph.has_road_frontage_for(TileCoord { x: 8, y: 8 }, ZoneKind::Residential));
        map.get_mut(TileCoord { x: 3, y: 3 })
            .expect("tile exists")
            .zone = ZoneKind::Residential;

        assert_eq!(
            graph.plan_segment(
                &map,
                TileCoord { x: 3, y: 3 },
                TileCoord { x: 3, y: 5 },
                RoadType::Local
            ),
            Err(RoadGraphError::ZoneOccupiesRoad)
        );
    }

    #[test]
    fn graph_consistency_detects_external_tile_mutation() {
        let mut map = test_map();
        let mut graph = RoadGraph::default();
        let plan = graph
            .plan_segment(
                &map,
                TileCoord { x: 1, y: 1 },
                TileCoord { x: 4, y: 1 },
                RoadType::Local,
            )
            .expect("road should validate");
        graph
            .apply_segment(&mut map, plan)
            .expect("validated road plan should apply");

        assert!(graph.is_valid_for_map(&map));
        *map.get_mut(TileCoord { x: 2, y: 1 }).expect("tile exists") = TileData::default();
        assert!(!graph.is_valid_for_map(&map));
    }
    #[test]
    fn removing_a_short_road_prunes_newly_isolated_neighbor_nodes() {
        let mut map = test_map();
        let mut graph = RoadGraph::default();
        let plan = graph
            .plan_segment(
                &map,
                TileCoord { x: 4, y: 4 },
                TileCoord { x: 5, y: 4 },
                RoadType::Local,
            )
            .expect("two-tile road should validate");
        graph
            .apply_segment(&mut map, plan)
            .expect("validated road plan should apply");

        let changes = graph
            .remove_road_tile(&mut map, TileCoord { x: 4, y: 4 })
            .expect("road tile should be removable");

        assert_eq!(changes.len(), 2);
        assert_eq!(graph.node_count(), 0);
        assert_eq!(graph.edge_count(), 0);
        assert!(
            !map.get(TileCoord { x: 4, y: 4 })
                .expect("tile exists")
                .has_road
        );
        assert!(
            !map.get(TileCoord { x: 5, y: 4 })
                .expect("tile exists")
                .has_road
        );
        assert!(graph.is_valid_for_map(&map));
    }

    fn assert_axis_aligned_segment_properties(
        base_map: &MapResource,
        start: TileCoord,
        end: TileCoord,
    ) {
        let mut map = base_map.clone();
        let mut graph = RoadGraph::default();
        let forward = graph
            .plan_segment(&map, start, end, RoadType::Local)
            .expect("axis-aligned segment should validate");
        let reverse = graph
            .plan_segment(&map, end, start, RoadType::Local)
            .expect("reversed segment should validate");

        let forward_edges: BTreeSet<_> = forward.edges_to_add.iter().copied().collect();
        let reverse_edges: BTreeSet<_> = reverse.edges_to_add.iter().copied().collect();
        assert_eq!(forward_edges, reverse_edges);
        assert_eq!(forward.cost_minor_units(), reverse.cost_minor_units());
        assert_eq!(forward.tile_count(), forward.edge_count() + 1);

        let expected_nodes = forward.tile_count();
        let expected_edges = forward.edge_count();
        let expected_cost = i64::try_from(expected_nodes).expect("test segment length fits")
            * ROAD_COST_PER_TILE_MINOR_UNITS;
        assert_eq!(forward.cost_minor_units(), expected_cost);

        graph
            .apply_segment(&mut map, forward)
            .expect("validated road plan should apply");
        assert_eq!(graph.node_count(), expected_nodes);
        assert_eq!(graph.edge_count(), expected_edges);
        assert_eq!(graph.connected_component_count(), 1);
        assert!(graph.is_valid_for_map(&map));

        for edge in graph.edges() {
            assert_eq!(
                edge.id.start.0.x.abs_diff(edge.id.end.0.x)
                    + edge.id.start.0.y.abs_diff(edge.id.end.0.y),
                1
            );
        }

        let changes = graph
            .remove_segment(&mut map, start, end)
            .expect("the complete segment should be removable");
        assert_eq!(changes.len(), expected_nodes);
        assert_eq!(graph.node_count(), 0);
        assert_eq!(graph.edge_count(), 0);
        assert_eq!(graph.connected_component_count(), 0);
        assert!(map.iter_resident_tiles().all(|(_, tile)| !tile.has_road));
        assert!(graph.is_valid_for_map(&map));
    }

    #[test]
    fn exhaustive_axis_aligned_segments_preserve_graph_properties() {
        let map = MapResource::new(8, 8, 16.0);

        for y in 0_i32..8 {
            for start_x in 0_i32..7 {
                for end_x in (start_x + 1)..8 {
                    assert_axis_aligned_segment_properties(
                        &map,
                        TileCoord { x: start_x, y },
                        TileCoord { x: end_x, y },
                    );
                }
            }
        }

        for x in 0_i32..8 {
            for start_y in 0_i32..7 {
                for end_y in (start_y + 1)..8 {
                    assert_axis_aligned_segment_properties(
                        &map,
                        TileCoord { x, y: start_y },
                        TileCoord { x, y: end_y },
                    );
                }
            }
        }
    }

    #[test]
    fn edge_identity_is_direction_independent_for_every_grid_adjacency() {
        for y in 0_i32..8 {
            for x in 0_i32..8 {
                let current = RoadNodeId(TileCoord { x, y });
                let neighbors = [
                    (x.checked_add(1).filter(|next| *next < 8))
                        .map(|next| RoadNodeId(TileCoord { x: next, y })),
                    (y.checked_add(1).filter(|next| *next < 8))
                        .map(|next| RoadNodeId(TileCoord { x, y: next })),
                ];

                for neighbor in neighbors.into_iter().flatten() {
                    assert_eq!(
                        RoadEdgeId::new(current, neighbor),
                        RoadEdgeId::new(neighbor, current)
                    );
                }
            }
        }
    }
}

#[cfg(test)]
mod segment_overflow_tests {
    use super::*;
    use crate::AppConfig;

    #[test]
    fn road_segment_crosses_chunk_boundary_without_duplicate_nodes_or_lost_edges() {
        let mut map = MapResource::from_config(&AppConfig::default());
        let mut graph = RoadGraph::default();
        let start = TileCoord { x: 14, y: -2 };
        let end = TileCoord { x: 18, y: -2 };

        assert_eq!(map.chunk_of(start), Some(crate::ChunkCoord { x: 0, y: -1 }));
        assert_eq!(map.chunk_of(end), Some(crate::ChunkCoord { x: 1, y: -1 }));

        let plan = graph
            .plan_segment(&map, start, end, RoadType::Local)
            .expect("the road path is valid across a chunk boundary");
        assert_eq!(plan.tile_count(), 5);
        assert_eq!(plan.edge_count(), 4);

        let changed = graph
            .apply_segment(&mut map, plan)
            .expect("validated road plan should apply");
        assert_eq!(changed.len(), 5);
        assert_eq!(graph.node_count(), 5);
        assert_eq!(graph.edge_count(), 4);
        assert!(graph.is_valid_for_map(&map));

        let removed = graph
            .remove_segment(&mut map, start, end)
            .expect("the cross-chunk road remains removable");
        assert_eq!(removed.len(), 5);
        assert_eq!(graph.node_count(), 0);
        assert_eq!(graph.edge_count(), 0);
        assert!(graph.is_valid_for_map(&map));
    }

    #[test]
    fn extreme_road_coordinates_are_rejected_without_overflow() {
        let map = MapResource::default();
        let result = segment_path(
            &map,
            TileCoord { x: i32::MIN, y: 0 },
            TileCoord { x: i32::MAX, y: 0 },
        );
        assert_eq!(result, Err(RoadGraphError::CostOverflow));
    }

    #[test]
    fn bounded_segment_at_negative_coordinate_extreme_remains_valid() {
        let map = MapResource::default();
        let start = TileCoord { x: i32::MIN, y: 4 };
        let end = TileCoord {
            x: i32::MIN + 1024,
            y: 4,
        };
        let path = segment_path(&map, start, end).unwrap();
        assert_eq!(path.len(), 1025);
        assert_eq!(path.first(), Some(&RoadNodeId(start)));
        assert_eq!(path.last(), Some(&RoadNodeId(end)));
    }
}

#[cfg(test)]
mod road_profile_integration_tests {
    use super::*;
    use crate::{AppConfig, profile_ids};

    fn test_map() -> MapResource {
        MapResource::from_config(&AppConfig {
            infinite_world: false,
            map_width_tiles: 12,
            map_height_tiles: 12,
            ..AppConfig::default()
        })
    }

    #[test]
    fn legacy_road_types_map_to_stable_profile_ids() {
        assert_eq!(
            RoadType::Local.profile_id(),
            profile_ids::SMALL_TWO_LANE_TWO_WAY
        );
        assert_eq!(
            RoadType::Collector.profile_id(),
            profile_ids::MEDIUM_FOUR_LANE_TWO_WAY
        );
        let map = test_map();
        let graph = RoadGraph::default();
        let plan = graph
            .plan_segment(
                &map,
                TileCoord { x: 1, y: 1 },
                TileCoord { x: 4, y: 1 },
                RoadType::Collector,
            )
            .expect("legacy Collector maps to a valid profile");
        assert_eq!(plan.profile_id(), profile_ids::MEDIUM_FOUR_LANE_TWO_WAY);
        assert_eq!(plan.cost_minor_units(), 4 * ROAD_COST_PER_TILE_MINOR_UNITS);
    }

    #[test]
    fn profile_cost_is_read_from_catalog_metadata() {
        let map = test_map();
        let graph = RoadGraph::default();
        let plan = graph
            .plan_profile_segment(
                &map,
                TileCoord { x: 1, y: 1 },
                TileCoord { x: 2, y: 1 },
                profile_ids::DIRT_LOCAL_TWO_WAY,
            )
            .expect("built-in dirt profile");
        assert_eq!(plan.cost_minor_units(), 2 * 5_000);
    }

    #[test]
    fn joining_existing_road_endpoints_charges_for_the_new_edge() {
        let mut map = test_map();
        let mut graph = RoadGraph::default();
        let profile = profile_ids::DIRT_LOCAL_TWO_WAY;
        let west = TileCoord { x: 2, y: 3 };
        let east = TileCoord { x: 3, y: 3 };
        for (start, end) in [
            (TileCoord { x: 1, y: 3 }, west),
            (east, TileCoord { x: 4, y: 3 }),
        ] {
            let plan = graph
                .plan_profile_segment(&map, start, end, profile)
                .unwrap();
            graph.apply_segment(&mut map, plan).unwrap();
        }
        assert_eq!(graph.connected_component_count(), 2);
        let before = map.clone();

        let plan = graph
            .plan_profile_segment(&map, west, east, profile)
            .unwrap();
        assert_eq!(plan.cost_minor_units(), 5_000);
        assert!(graph.apply_segment(&mut map, plan).unwrap().is_empty());
        assert_eq!(graph.connected_component_count(), 1);
        assert_eq!(graph.edge_count(), 3);
        assert_eq!(map, before);
        assert!(graph.is_valid_for_map(&map));
    }

    #[test]
    fn stale_profile_plan_cannot_build_through_a_newly_zoned_tile() {
        let mut map = test_map();
        let mut graph = RoadGraph::default();
        let start = TileCoord { x: 2, y: 3 };
        let middle = TileCoord { x: 3, y: 3 };
        let end = TileCoord { x: 4, y: 3 };
        let plan = graph
            .plan_profile_segment(&map, start, end, profile_ids::DIRT_LOCAL_TWO_WAY)
            .unwrap();
        map.get_mut(middle).expect("interior tile").zone = ZoneKind::Residential;
        let before = map.clone();

        assert_eq!(
            graph.apply_segment(&mut map, plan),
            Err(RoadGraphError::StalePlan)
        );
        assert_eq!(graph, RoadGraph::default());
        assert_eq!(map, before);
    }

    #[test]
    fn mixed_profiles_can_share_an_intersection() {
        let mut map = test_map();
        let mut graph = RoadGraph::default();
        let local = graph
            .plan_profile_segment(
                &map,
                TileCoord { x: 1, y: 5 },
                TileCoord { x: 9, y: 5 },
                profile_ids::SMALL_TWO_LANE_TWO_WAY,
            )
            .unwrap();
        graph
            .apply_segment(&mut map, local)
            .expect("validated road plan should apply");
        let highway = graph
            .plan_profile_segment(
                &map,
                TileCoord { x: 5, y: 1 },
                TileCoord { x: 5, y: 9 },
                profile_ids::HIGHWAY_TWO_LANE,
            )
            .unwrap();
        graph
            .apply_segment(&mut map, highway)
            .expect("validated road plan should apply");
        assert_eq!(graph.node_count(), 17);
        assert_eq!(graph.edge_count(), 16);
        assert_eq!(
            graph
                .node(RoadNodeId(TileCoord { x: 5, y: 5 }))
                .map(RoadNode::degree),
            Some(4)
        );
        assert!(graph.is_valid_for_map(&map));
        assert!(
            !graph.has_road_frontage_for(TileCoord { x: 6, y: 5 }, ZoneKind::Residential),
            "the vertical highway must not borrow the horizontal local road's frontage policy"
        );
        assert!(
            graph.has_road_frontage_for(TileCoord { x: 5, y: 6 }, ZoneKind::Residential),
            "the horizontal local road grants frontage on its north side"
        );
    }

    #[test]
    fn directional_profiles_preserve_requested_orientation() {
        let mut map = test_map();
        let mut graph = RoadGraph::default();

        for (profile_id, y) in [
            (profile_ids::GRAVEL_ONE_WAY, 3),
            (profile_ids::SMALL_PARKING_STREET, 5),
            (profile_ids::MEDIUM_ASYMMETRIC_3_1, 7),
        ] {
            let start = TileCoord { x: 9, y };
            let end = TileCoord { x: 3, y };
            let plan = graph
                .plan_profile_segment(&map, start, end, profile_id)
                .expect("directional profile should plan");
            graph
                .apply_segment(&mut map, plan)
                .expect("validated road plan should apply");

            let profile = RoadProfileCatalog::builtin().get(profile_id).unwrap();
            for edge in graph.edges().filter(|edge| edge.profile_id == profile_id) {
                assert_eq!(
                    edge.lane_layout_from(edge.profile_forward_from, profile),
                    Some(profile.lanes)
                );
                assert_eq!(
                    edge.bus_lane_allocation_from(edge.profile_forward_from, profile),
                    Some(profile.bus_lanes)
                );

                let reverse_from = if edge.profile_forward_from == edge.id.start {
                    edge.id.end
                } else {
                    edge.id.start
                };
                let reverse_layout = edge.lane_layout_from(reverse_from, profile).unwrap();
                assert_eq!(reverse_layout.forward, profile.lanes.reverse);
                assert_eq!(reverse_layout.reverse, profile.lanes.forward);

                let forward_cross_section = edge
                    .cross_section_from(edge.profile_forward_from, profile)
                    .unwrap();
                let reverse_cross_section = edge.cross_section_from(reverse_from, profile).unwrap();
                assert_eq!(
                    forward_cross_section.sidewalk_left_mm,
                    profile.cross_section.sidewalk_left_mm
                );
                assert_eq!(
                    reverse_cross_section.sidewalk_left_mm,
                    profile.cross_section.sidewalk_right_mm
                );
                assert_eq!(
                    reverse_cross_section.sidewalk_right_mm,
                    profile.cross_section.sidewalk_left_mm
                );
                assert_eq!(
                    reverse_cross_section.parking_left_mm,
                    profile.cross_section.parking_right_mm
                );
                assert_eq!(
                    reverse_cross_section.parking_right_mm,
                    profile.cross_section.parking_left_mm
                );
                assert_eq!(
                    reverse_cross_section.bike_left_mm,
                    profile.cross_section.bike_right_mm
                );
                assert_eq!(
                    reverse_cross_section.bike_right_mm,
                    profile.cross_section.bike_left_mm
                );
                assert_eq!(
                    reverse_cross_section.shoulder_left_mm,
                    profile.cross_section.shoulder_right_mm
                );
                assert_eq!(
                    reverse_cross_section.verge_left_mm,
                    profile.cross_section.verge_right_mm
                );
            }

            if profile_id == profile_ids::GRAVEL_ONE_WAY
                || profile_id == profile_ids::SMALL_PARKING_STREET
                || profile_id == profile_ids::MEDIUM_ASYMMETRIC_3_1
            {
                assert_eq!(
                    graph.plan_profile_segment(&map, end, start, profile_id),
                    Err(RoadGraphError::RoadProfileDirectionConflict)
                );
            }
        }

        assert!(graph.is_valid_for_map(&map));
    }

    #[test]
    fn frontage_is_granted_by_the_side_of_a_road_not_its_endpoints() {
        let mut map = test_map();
        let mut graph = RoadGraph::default();
        let plan = graph
            .plan_profile_segment(
                &map,
                TileCoord { x: 2, y: 4 },
                TileCoord { x: 6, y: 4 },
                profile_ids::SMALL_TWO_LANE_TWO_WAY,
            )
            .unwrap();
        graph
            .apply_segment(&mut map, plan)
            .expect("validated road plan should apply");
        for endpoint in [TileCoord { x: 1, y: 4 }, TileCoord { x: 7, y: 4 }] {
            assert!(
                !graph.has_road_frontage_for(endpoint, ZoneKind::Residential),
                "endpoint {endpoint:?}"
            );
        }
        for side in [TileCoord { x: 4, y: 3 }, TileCoord { x: 4, y: 5 }] {
            assert!(
                graph.has_road_frontage_for(side, ZoneKind::Residential),
                "side {side:?}"
            );
        }
    }

    #[test]
    fn frontage_works_on_both_axes_of_an_l_junction() {
        let mut map = test_map();
        let mut graph = RoadGraph::default();
        let horizontal = graph
            .plan_profile_segment(
                &map,
                TileCoord { x: 2, y: 4 },
                TileCoord { x: 4, y: 4 },
                profile_ids::SMALL_TWO_LANE_TWO_WAY,
            )
            .unwrap();
        graph
            .apply_segment(&mut map, horizontal)
            .expect("validated road plan should apply");
        let vertical = graph
            .plan_profile_segment(
                &map,
                TileCoord { x: 4, y: 2 },
                TileCoord { x: 4, y: 4 },
                profile_ids::SMALL_TWO_LANE_TWO_WAY,
            )
            .unwrap();
        graph
            .apply_segment(&mut map, vertical)
            .expect("validated road plan should apply");
        assert!(graph.has_road_frontage_for(TileCoord { x: 3, y: 3 }, ZoneKind::Residential));
        assert!(graph.has_road_frontage_for(TileCoord { x: 5, y: 3 }, ZoneKind::Residential));
    }

    #[test]
    fn pedestrian_path_frontage_is_residential_only() {
        let mut map = test_map();
        let mut graph = RoadGraph::default();
        let plan = graph
            .plan_profile_segment(
                &map,
                TileCoord { x: 2, y: 4 },
                TileCoord { x: 6, y: 4 },
                profile_ids::PEDESTRIAN_PATH,
            )
            .unwrap();
        graph
            .apply_segment(&mut map, plan)
            .expect("validated road plan should apply");
        let lot = TileCoord { x: 4, y: 3 };
        assert!(graph.has_road_frontage_for(lot, ZoneKind::Residential));
        assert!(!graph.has_road_frontage_for(lot, ZoneKind::Commercial));
        assert!(!graph.has_road_frontage_for(lot, ZoneKind::Industrial));
    }

    #[test]
    fn mixed_profile_intersection_only_grants_frontage_on_the_matching_road_axis() {
        let mut map = test_map();
        let mut graph = RoadGraph::default();
        let local = graph
            .plan_profile_segment(
                &map,
                TileCoord { x: 1, y: 5 },
                TileCoord { x: 9, y: 5 },
                profile_ids::SMALL_TWO_LANE_TWO_WAY,
            )
            .unwrap();
        graph
            .apply_segment(&mut map, local)
            .expect("validated road plan should apply");
        let highway = graph
            .plan_profile_segment(
                &map,
                TileCoord { x: 5, y: 1 },
                TileCoord { x: 5, y: 9 },
                profile_ids::HIGHWAY_TWO_LANE,
            )
            .unwrap();
        graph
            .apply_segment(&mut map, highway)
            .expect("validated road plan should apply");
        assert!(!graph.has_road_frontage_for(TileCoord { x: 6, y: 5 }, ZoneKind::Residential));
        assert!(graph.has_road_frontage_for(TileCoord { x: 5, y: 6 }, ZoneKind::Residential));
    }

    #[test]
    fn highway_edges_do_not_grant_zoning_frontage() {
        let mut map = test_map();
        let mut graph = RoadGraph::default();
        let plan = graph
            .plan_profile_segment(
                &map,
                TileCoord { x: 5, y: 1 },
                TileCoord { x: 5, y: 9 },
                profile_ids::HIGHWAY_TWO_LANE,
            )
            .unwrap();
        graph
            .apply_segment(&mut map, plan)
            .expect("validated road plan should apply");
        assert!(!graph.has_road_frontage_for(TileCoord { x: 6, y: 5 }, ZoneKind::Residential));
    }

    #[test]
    fn different_profile_cannot_replace_an_existing_edge_implicitly() {
        let mut map = test_map();
        let mut graph = RoadGraph::default();
        let start = TileCoord { x: 2, y: 2 };
        let end = TileCoord { x: 6, y: 2 };
        let first = graph
            .plan_profile_segment(&map, start, end, profile_ids::SMALL_TWO_LANE_TWO_WAY)
            .unwrap();
        graph
            .apply_segment(&mut map, first)
            .expect("validated road plan should apply");
        assert_eq!(
            graph.plan_profile_segment(&map, start, end, profile_ids::HIGHWAY_TWO_LANE),
            Err(RoadGraphError::RoadProfileConflict)
        );
        assert!(graph.is_valid_for_map(&map));
    }

    #[test]
    fn symmetric_profiles_have_canonical_orientation_independent_of_draw_direction() {
        let mut forward_map = test_map();
        let mut reverse_map = test_map();
        let mut forward_graph = RoadGraph::default();
        let mut reverse_graph = RoadGraph::default();
        let forward_plan = forward_graph
            .plan_profile_segment(
                &forward_map,
                TileCoord { x: 2, y: 3 },
                TileCoord { x: 7, y: 3 },
                profile_ids::SMALL_TWO_LANE_TWO_WAY,
            )
            .unwrap();
        let reverse_plan = reverse_graph
            .plan_profile_segment(
                &reverse_map,
                TileCoord { x: 7, y: 3 },
                TileCoord { x: 2, y: 3 },
                profile_ids::SMALL_TWO_LANE_TWO_WAY,
            )
            .unwrap();
        forward_graph
            .apply_segment(&mut forward_map, forward_plan)
            .expect("validated road plan should apply");
        reverse_graph
            .apply_segment(&mut reverse_map, reverse_plan)
            .expect("validated road plan should apply");
        assert_eq!(forward_graph, reverse_graph);
        assert_eq!(forward_map, reverse_map);
    }

    #[test]
    fn edge_direction_accessors_reject_non_endpoint_nodes() {
        let mut map = test_map();
        let mut graph = RoadGraph::default();
        let start = TileCoord { x: 2, y: 2 };
        let end = TileCoord { x: 4, y: 2 };
        let plan = graph
            .plan_profile_segment(&map, start, end, profile_ids::SMALL_TWO_LANE_TWO_WAY)
            .unwrap();
        graph
            .apply_segment(&mut map, plan)
            .expect("validated road plan should apply");
        let edge = graph
            .edge(RoadEdgeId::new(
                RoadNodeId(start),
                RoadNodeId(TileCoord { x: 3, y: 2 }),
            ))
            .unwrap();
        let profile = RoadProfileCatalog::builtin()
            .get(profile_ids::SMALL_TWO_LANE_TWO_WAY)
            .unwrap();
        let unrelated = RoadNodeId(TileCoord { x: 9, y: 9 });
        assert_eq!(edge.lane_layout_from(unrelated, profile), None);
        assert_eq!(edge.bus_lane_allocation_from(unrelated, profile), None);
        assert_eq!(edge.cross_section_from(unrelated, profile), None);
        let malformed = RoadEdge {
            id: edge.id,
            profile_id: edge.profile_id,
            profile_forward_from: unrelated,
        };
        assert_eq!(malformed.lane_layout_from(unrelated, profile), None);
        assert_eq!(malformed.bus_lane_allocation_from(unrelated, profile), None);
        assert_eq!(malformed.cross_section_from(unrelated, profile), None);
        assert_eq!(malformed.lane_layout_from(edge.id.start, profile), None);
        assert_eq!(
            malformed.bus_lane_allocation_from(edge.id.end, profile),
            None
        );
        assert_eq!(malformed.cross_section_from(edge.id.start, profile), None);
    }

    #[test]
    fn edge_direction_accessors_reject_an_unrelated_catalog_profile() {
        let start = RoadNodeId(TileCoord { x: 2, y: 2 });
        let end = RoadNodeId(TileCoord { x: 2, y: 3 });
        let edge = RoadEdge {
            id: RoadEdgeId::new(start, end),
            profile_id: profile_ids::SMALL_TWO_LANE_TWO_WAY,
            profile_forward_from: start,
        };
        let unrelated = RoadProfileCatalog::builtin()
            .get(profile_ids::MEDIUM_FOUR_LANE_TWO_WAY)
            .unwrap();
        for endpoint in [start, end] {
            assert_eq!(edge.lane_layout_from(endpoint, unrelated), None);
            assert_eq!(edge.bus_lane_allocation_from(endpoint, unrelated), None);
            assert_eq!(edge.cross_section_from(endpoint, unrelated), None);
        }
    }

    #[test]
    fn builtin_profile_frontage_zone_matrix_is_a_stable_golden_contract() {
        // Bit 0 = Residential, bit 1 = Commercial, bit 2 = Industrial.
        let expected = [
            0b111, 0b111, 0b111, 0b001, 0b001, 0b111, 0b111, 0b111, 0b111, 0b111, 0b111, 0b111,
            0b111, 0b000, 0b000, 0b000, 0b000, 0b000, 0b000, 0b000, 0b001, 0b011, 0b000, 0b000,
            0b111, 0b111, 0b111, 0b111, 0b111,
        ];

        for (index, expected_bits) in expected.into_iter().enumerate() {
            let id = RoadProfileId((index + 1) as u16);
            let profile = RoadProfileCatalog::builtin()
                .get(id)
                .expect("golden profile must exist");
            assert_eq!(
                profile.access.frontage_zones.bits(),
                expected_bits,
                "frontage-zone policy changed for profile {} ({})",
                id.0,
                profile.name
            );
            assert_eq!(
                profile.access.grants_zoning_frontage,
                expected_bits != 0,
                "legacy frontage flag must match explicit zones for {}",
                profile.name
            );
            if profile.access.frontage_zones.allows(ZoneKind::Industrial) {
                assert!(profile.access.allows_delivery && profile.access.allows_service);
            }
        }
    }

    #[test]
    fn pedestrian_street_grants_commercial_but_not_industrial_frontage() {
        let mut map = test_map();
        let mut graph = RoadGraph::default();
        let start = TileCoord { x: 2, y: 4 };
        let end = TileCoord { x: 6, y: 4 };
        let plan = graph
            .plan_profile_segment(&map, start, end, profile_ids::PEDESTRIAN_STREET)
            .expect("pedestrian street should plan");
        graph
            .apply_segment(&mut map, plan)
            .expect("pedestrian street should apply");

        let frontage = TileCoord { x: 4, y: 3 };
        assert!(graph.has_road_frontage_for(frontage, ZoneKind::Residential));
        assert!(graph.has_road_frontage_for(frontage, ZoneKind::Commercial));
        assert!(!graph.has_road_frontage_for(frontage, ZoneKind::Industrial));
    }

    #[test]
    fn stale_directional_plan_cannot_reverse_an_already_applied_edge() {
        let mut map = test_map();
        let mut graph = RoadGraph::default();
        let start = TileCoord { x: 2, y: 3 };
        let end = TileCoord { x: 7, y: 3 };
        let forward = graph
            .plan_profile_segment(&map, start, end, profile_ids::GRAVEL_ONE_WAY)
            .expect("forward plan should validate");
        let stale_reverse = graph
            .plan_profile_segment(&map, end, start, profile_ids::GRAVEL_ONE_WAY)
            .expect("reverse plan should validate against the empty graph");

        graph
            .apply_segment(&mut map, forward)
            .expect("first directional plan should apply");
        let committed_graph = graph.clone();
        let committed_map = map.clone();

        assert_eq!(
            graph.apply_segment(&mut map, stale_reverse),
            Err(RoadGraphError::StalePlan)
        );
        assert_eq!(graph, committed_graph);
        assert_eq!(map, committed_map);
        assert_eq!(
            graph
                .edge(RoadEdgeId::new(
                    RoadNodeId(start),
                    RoadNodeId(TileCoord {
                        x: start.x + 1,
                        y: start.y,
                    }),
                ))
                .map(|edge| edge.profile_forward_from),
            Some(RoadNodeId(start))
        );
    }

    /// Manual microbenchmark for the hot frontage path.
    ///
    /// Run with:
    /// cargo test -p game-shared benchmark_frontage_for_10000_lots_against_2000_edges -- --ignored --nocapture
    #[test]
    #[ignore = "manual frontage microbenchmark; reports elapsed time without a flaky threshold"]
    fn benchmark_frontage_for_10000_lots_against_2000_edges() {
        use std::time::Instant;

        let mut map = MapResource::from_config(&AppConfig {
            infinite_world: false,
            map_width_tiles: 1_024,
            map_height_tiles: 32,
            ..AppConfig::default()
        });
        let mut graph = RoadGraph::default();

        for y in [10, 20] {
            let plan = graph
                .plan_profile_segment(
                    &map,
                    TileCoord { x: 10, y },
                    TileCoord { x: 1_010, y },
                    profile_ids::SMALL_TWO_LANE_TWO_WAY,
                )
                .expect("benchmark road segment should plan");
            graph
                .apply_segment(&mut map, plan)
                .expect("validated road plan should apply");
        }
        assert_eq!(graph.edge_count(), 2_000);

        let lots: Vec<_> = (0..10_000)
            .map(|index| TileCoord {
                x: 10 + (index % 1_000),
                y: if index % 2 == 0 { 11 } else { 21 },
            })
            .collect();

        let started = Instant::now();
        let frontage_count = lots
            .iter()
            .filter(|position| graph.has_road_frontage_for(**position, ZoneKind::Residential))
            .count();
        let elapsed = started.elapsed();

        assert_eq!(frontage_count, 10_000);
        println!(
            "frontage benchmark: {frontage_count} lots / {} edges in {elapsed:?}",
            graph.edge_count()
        );
    }

    #[test]
    fn unknown_profile_is_rejected_before_graph_mutation() {
        let map = test_map();
        let graph = RoadGraph::default();
        let id = RoadProfileId(u16::MAX);
        assert_eq!(
            graph.plan_profile_segment(
                &map,
                TileCoord { x: 1, y: 1 },
                TileCoord { x: 4, y: 1 },
                id
            ),
            Err(RoadGraphError::UnknownRoadProfile(id))
        );
        assert_eq!(graph.node_count(), 0);
    }
}
