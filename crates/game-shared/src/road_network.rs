use std::collections::{BTreeMap, BTreeSet};

use bevy_ecs::prelude::Resource;
use serde::{Deserialize, Serialize};

use crate::{
    DEFAULT_ROAD_FLATNESS_TOLERANCE_QUANTA, DEFAULT_ROAD_MAX_CHORD_LENGTH_QUANTA, MapResource,
    RoadCurve, RoadFlattenOptions, RoadFootprint, RoadFootprintError, RoadGeometryError, RoadGraph,
    RoadPolyline, RoadProfileCatalog, RoadProfileId, RoadSegmentId, RoadTopologyError,
    RoadTopologyPlan, RoadTopologySegment, TileCoord, TileSizeMillimeters, ZoneKind,
};

pub const MAX_ROAD_GEOMETRY_NETWORK_SEGMENTS: usize = 256;
/// Fixed-tick scheduler charge for one geometry/topology command.
pub const MAX_CURVED_ROAD_COMMAND_WORK_UNITS: usize = 4_096;
/// Maximum staged work for one whole-network add/remove/refresh plan.
pub const MAX_ROAD_NETWORK_PLAN_WORK_UNITS: usize = 262_144;
/// Straight roads are sampled into chords no longer than eight tiles.
pub const STRAIGHT_ROAD_MAX_CHORD_LENGTH_QUANTA: u64 = 8 * 256;

const MAX_CURVED_ROAD_TOPOLOGY_WORK_UNITS: usize = 262_144;
const MAX_CURVED_ROAD_FOOTPRINT_CANDIDATES: usize = 4_096;
const MAX_CURVED_ROAD_INDEX_TILES: usize = 65_536;
const CURVED_ROAD_MAX_SUBDIVISION_DEPTH: u8 = 7;
const CURVED_ROAD_MAX_POLYLINE_POINTS: usize = (1 << CURVED_ROAD_MAX_SUBDIVISION_DEPTH) + 1;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum RoadGeometryNetworkError {
    TooManySegments,
    WorkLimitExceeded,
    DuplicateSegmentId,
    InvalidSegmentReservation,
    SegmentNotFound,
    StalePlan,
    TileSizeChanged,
    OutOfBounds,
    ZoneOccupiesRoad,
    CostOverflow,
    InvalidProfile(RoadProfileId),
    Geometry(RoadGeometryError),
    Footprint(RoadFootprintError),
    Topology(RoadTopologyError),
}

impl std::fmt::Display for RoadGeometryNetworkError {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(formatter, "{self:?}")
    }
}

impl std::error::Error for RoadGeometryNetworkError {}

impl From<RoadGeometryError> for RoadGeometryNetworkError {
    fn from(value: RoadGeometryError) -> Self {
        Self::Geometry(value)
    }
}

impl From<RoadFootprintError> for RoadGeometryNetworkError {
    fn from(value: RoadFootprintError) -> Self {
        Self::Footprint(value)
    }
}

impl From<RoadTopologyError> for RoadGeometryNetworkError {
    fn from(value: RoadTopologyError) -> Self {
        Self::Topology(value)
    }
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct RoadCurveSegmentRequested {
    pub curve: RoadCurve,
    pub profile_id: RoadProfileId,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct RoadCurveSegmentRemovalRequested {
    pub segment_id: RoadSegmentId,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct RoadGeometrySegmentRecord {
    id: RoadSegmentId,
    profile_id: RoadProfileId,
    curve: RoadCurve,
    centerline: RoadPolyline,
    footprint: RoadFootprint,
}

impl RoadGeometrySegmentRecord {
    pub const fn id(&self) -> RoadSegmentId {
        self.id
    }

    pub const fn profile_id(&self) -> RoadProfileId {
        self.profile_id
    }

    pub fn curve(&self) -> &RoadCurve {
        &self.curve
    }

    pub fn centerline(&self) -> &RoadPolyline {
        &self.centerline
    }

    pub fn footprint(&self) -> &RoadFootprint {
        &self.footprint
    }
}

#[derive(Resource, Clone, Debug, Default, PartialEq, Eq)]
pub struct RoadGeometryNetwork {
    segments: BTreeMap<RoadSegmentId, RoadGeometrySegmentRecord>,
    topology: Option<RoadTopologyPlan>,
    occupied_by_tile: BTreeMap<TileCoord, BTreeSet<RoadSegmentId>>,
    frontage_by_tile: BTreeMap<TileCoord, Vec<crate::RoadFootprintFrontage>>,
    tile_size_mm: Option<TileSizeMillimeters>,
    revision: u64,
    last_committed_segment_id: u64,
}

#[derive(Clone, Debug)]
pub struct RoadGeometryAddPlan {
    base_revision: u64,
    base_road_segments: Vec<RoadTopologySegment>,
    base_tile_size_mm: TileSizeMillimeters,
    map_read_set: Vec<(TileCoord, ZoneKind, bool)>,
    next: RoadGeometryNetwork,
    segment_id: RoadSegmentId,
    cost_minor_units: i64,
    work_units: usize,
    changed_tiles: Vec<TileCoord>,
}

impl RoadGeometryAddPlan {
    pub const fn segment_id(&self) -> RoadSegmentId {
        self.segment_id
    }

    pub const fn cost_minor_units(&self) -> i64 {
        self.cost_minor_units
    }

    pub const fn work_units(&self) -> usize {
        self.work_units
    }

    pub fn changed_tiles(&self) -> &[TileCoord] {
        &self.changed_tiles
    }
}

#[derive(Clone, Debug)]
pub struct RoadGeometryRemovePlan {
    base_revision: u64,
    base_road_segments: Vec<RoadTopologySegment>,
    next: RoadGeometryNetwork,
    segment_id: RoadSegmentId,
    work_units: usize,
    changed_tiles: Vec<TileCoord>,
}

impl RoadGeometryRemovePlan {
    pub const fn segment_id(&self) -> RoadSegmentId {
        self.segment_id
    }

    pub const fn work_units(&self) -> usize {
        self.work_units
    }

    pub fn changed_tiles(&self) -> &[TileCoord] {
        &self.changed_tiles
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct RoadGeometryChange {
    segment_id: RoadSegmentId,
    cost_minor_units: i64,
    work_units: usize,
    changed_tiles: Vec<TileCoord>,
}

impl RoadGeometryChange {
    pub const fn segment_id(&self) -> RoadSegmentId {
        self.segment_id
    }

    pub const fn cost_minor_units(&self) -> i64 {
        self.cost_minor_units
    }

    pub const fn work_units(&self) -> usize {
        self.work_units
    }

    pub fn changed_tiles(&self) -> &[TileCoord] {
        &self.changed_tiles
    }
}

impl RoadGeometryNetwork {
    pub fn segment_count(&self) -> usize {
        self.segments.len()
    }

    pub const fn revision(&self) -> u64 {
        self.revision
    }

    pub fn is_empty(&self) -> bool {
        self.segments.is_empty()
    }

    pub fn segment(&self, id: RoadSegmentId) -> Option<&RoadGeometrySegmentRecord> {
        self.segments.get(&id)
    }

    pub fn segments(&self) -> impl Iterator<Item = &RoadGeometrySegmentRecord> {
        self.segments.values()
    }

    pub fn topology(&self) -> Option<&RoadTopologyPlan> {
        self.topology.as_ref()
    }

    pub fn occupied_tiles(&self) -> impl Iterator<Item = (&TileCoord, &BTreeSet<RoadSegmentId>)> {
        self.occupied_by_tile.iter()
    }

    pub fn frontage_tiles(
        &self,
    ) -> impl Iterator<Item = (&TileCoord, &[crate::RoadFootprintFrontage])> {
        self.frontage_by_tile
            .iter()
            .map(|(tile, frontage)| (tile, frontage.as_slice()))
    }

    /// Lowest-ID geometry segment whose footprint occupies the requested tile.
    pub fn first_segment_at_tile(&self, position: TileCoord) -> Option<RoadSegmentId> {
        self.occupied_by_tile
            .get(&position)
            .and_then(|owners| owners.iter().next().copied())
    }

    pub fn has_road_tile(&self, position: TileCoord) -> bool {
        self.occupied_by_tile.contains_key(&position)
    }

    pub fn has_frontage_for(&self, position: TileCoord, zone: ZoneKind) -> bool {
        zone != ZoneKind::None
            && self
                .frontage_by_tile
                .get(&position)
                .is_some_and(|contacts| contacts.iter().any(|contact| contact.allows(zone)))
    }

    pub fn prepare_add(
        &self,
        map: &MapResource,
        roads: &RoadGraph,
        segment_id: RoadSegmentId,
        curve: RoadCurve,
        profile_id: RoadProfileId,
    ) -> Result<RoadGeometryAddPlan, RoadGeometryNetworkError> {
        if self.segments.contains_key(&segment_id) || roads.segment(segment_id).is_some() {
            return Err(RoadGeometryNetworkError::DuplicateSegmentId);
        }
        if !roads.is_latest_reserved_segment_id(segment_id)
            || segment_id.value() <= self.last_committed_segment_id
        {
            return Err(RoadGeometryNetworkError::InvalidSegmentReservation);
        }

        let resulting_count = roads
            .segment_count()
            .checked_add(self.segments.len())
            .and_then(|count| count.checked_add(1))
            .ok_or(RoadGeometryNetworkError::TooManySegments)?;
        if resulting_count > MAX_ROAD_GEOMETRY_NETWORK_SEGMENTS {
            return Err(RoadGeometryNetworkError::TooManySegments);
        }

        RoadProfileCatalog::ensure_builtin_valid()
            .map_err(|_| RoadGeometryNetworkError::InvalidProfile(profile_id))?;
        let profile = RoadProfileCatalog::builtin()
            .get(profile_id)
            .ok_or(RoadGeometryNetworkError::InvalidProfile(profile_id))?;
        let options = RoadFlattenOptions::new(
            DEFAULT_ROAD_FLATNESS_TOLERANCE_QUANTA,
            if curve.is_line() {
                STRAIGHT_ROAD_MAX_CHORD_LENGTH_QUANTA
            } else {
                DEFAULT_ROAD_MAX_CHORD_LENGTH_QUANTA
            },
            CURVED_ROAD_MAX_SUBDIVISION_DEPTH,
            CURVED_ROAD_MAX_POLYLINE_POINTS,
        )
        .map_err(RoadGeometryNetworkError::Geometry)?;
        let centerline = curve.flatten(options)?;
        let tile_size_mm = TileSizeMillimeters::from_meters_f32(map.tile_size_meters)?;
        if self
            .tile_size_mm
            .is_some_and(|existing| existing != tile_size_mm)
        {
            return Err(RoadGeometryNetworkError::TileSizeChanged);
        }

        let estimated_candidates =
            RoadFootprint::estimated_candidate_tiles(profile, &centerline, tile_size_mm)?;
        if estimated_candidates > MAX_CURVED_ROAD_FOOTPRINT_CANDIDATES {
            return Err(RoadGeometryNetworkError::WorkLimitExceeded);
        }
        let footprint = RoadFootprint::build(segment_id, profile, &centerline, tile_size_mm)?;
        let mut map_read_set = Vec::new();
        for tile in footprint.occupied_tiles() {
            if !map.is_in_bounds(*tile) {
                return Err(RoadGeometryNetworkError::OutOfBounds);
            }
            let data = map
                .tile(*tile)
                .ok_or(RoadGeometryNetworkError::OutOfBounds)?;
            if data.zone != ZoneKind::None {
                return Err(RoadGeometryNetworkError::ZoneOccupiesRoad);
            }
            map_read_set.push((*tile, data.zone, data.has_road));
        }
        if footprint.candidate_tiles_tested() > MAX_CURVED_ROAD_FOOTPRINT_CANDIDATES {
            return Err(RoadGeometryNetworkError::WorkLimitExceeded);
        }

        let record = RoadGeometrySegmentRecord {
            id: segment_id,
            profile_id,
            curve,
            centerline,
            footprint,
        };
        let mut next = self.clone();
        next.segments.insert(segment_id, record);
        next.tile_size_mm = Some(tile_size_mm);
        let topology_work = next.rebuild_topology(roads)?;
        next.rebuild_indexes(roads)?;
        let index_work = next.index_work_units()?;
        let sample_work = next.segments[&segment_id]
            .centerline
            .points()
            .len()
            .saturating_mul(2);
        let footprint_work = next.segments[&segment_id]
            .footprint
            .candidate_tiles_tested();
        let graph_copy_work = roads
            .node_count()
            .checked_add(roads.edge_count())
            .ok_or(RoadGeometryNetworkError::WorkLimitExceeded)?;
        let work_units = topology_work
            .checked_add(index_work)
            .and_then(|work| work.checked_add(sample_work))
            .and_then(|work| work.checked_add(footprint_work))
            .and_then(|work| work.checked_add(graph_copy_work))
            .and_then(|work| work.checked_add(next.segments.len()))
            .ok_or(RoadGeometryNetworkError::WorkLimitExceeded)?;
        if work_units > MAX_ROAD_NETWORK_PLAN_WORK_UNITS {
            return Err(RoadGeometryNetworkError::WorkLimitExceeded);
        }

        next.revision = self
            .revision
            .checked_add(1)
            .ok_or(RoadGeometryNetworkError::WorkLimitExceeded)?;
        let changed_tiles = changed_index_tiles(self, &next);
        if changed_tiles.len() > MAX_CURVED_ROAD_INDEX_TILES {
            return Err(RoadGeometryNetworkError::WorkLimitExceeded);
        }
        let length = next.segments[&segment_id].centerline.length_quanta_ceil()?;
        let tile_count = length
            .checked_add(255)
            .ok_or(RoadGeometryNetworkError::CostOverflow)?
            / 256
            + 1;
        let tile_count =
            i64::try_from(tile_count).map_err(|_| RoadGeometryNetworkError::CostOverflow)?;
        let cost_minor_units = profile
            .cost
            .cost_per_tile_minor_units
            .checked_mul(tile_count)
            .ok_or(RoadGeometryNetworkError::CostOverflow)?;

        Ok(RoadGeometryAddPlan {
            base_revision: self.revision,
            base_road_segments: graph_segment_snapshot(roads),
            base_tile_size_mm: tile_size_mm,
            map_read_set,
            next,
            segment_id,
            cost_minor_units,
            work_units,
            changed_tiles,
        })
    }

    pub fn commit_add(
        &mut self,
        map: &MapResource,
        roads: &RoadGraph,
        plan: RoadGeometryAddPlan,
    ) -> Result<RoadGeometryChange, RoadGeometryNetworkError> {
        let current_tile_size = TileSizeMillimeters::from_meters_f32(map.tile_size_meters)
            .map_err(RoadGeometryNetworkError::Footprint)?;
        let read_set_matches = plan.map_read_set.iter().all(|(position, zone, has_road)| {
            map.tile(*position)
                .is_some_and(|tile| tile.zone == *zone && tile.has_road == *has_road)
        });
        if self.revision != plan.base_revision
            || current_tile_size != plan.base_tile_size_mm
            || !roads.is_latest_reserved_segment_id(plan.segment_id)
            || graph_segment_snapshot(roads) != plan.base_road_segments
            || !read_set_matches
        {
            return Err(RoadGeometryNetworkError::StalePlan);
        }
        let mut next = plan.next;
        next.last_committed_segment_id = plan.segment_id.value();
        *self = next;
        Ok(RoadGeometryChange {
            segment_id: plan.segment_id,
            cost_minor_units: plan.cost_minor_units,
            work_units: plan.work_units,
            changed_tiles: plan.changed_tiles,
        })
    }

    pub fn prepare_remove(
        &self,
        roads: &RoadGraph,
        segment_id: RoadSegmentId,
    ) -> Result<RoadGeometryRemovePlan, RoadGeometryNetworkError> {
        if !self.segments.contains_key(&segment_id) {
            return Err(RoadGeometryNetworkError::SegmentNotFound);
        }
        let mut next = self.clone();
        next.segments.remove(&segment_id);
        let topology_work = if next.segments.is_empty() {
            next.topology = None;
            0
        } else {
            next.rebuild_topology(roads)?
        };
        next.rebuild_indexes(roads)?;
        let index_work = next.index_work_units()?;
        let graph_read_work = roads
            .node_count()
            .checked_add(roads.edge_count())
            .ok_or(RoadGeometryNetworkError::WorkLimitExceeded)?;
        let work_units = topology_work
            .checked_add(index_work)
            .and_then(|work| work.checked_add(graph_read_work))
            .and_then(|work| work.checked_add(self.segments.len()))
            .ok_or(RoadGeometryNetworkError::WorkLimitExceeded)?;
        if work_units > MAX_ROAD_NETWORK_PLAN_WORK_UNITS {
            return Err(RoadGeometryNetworkError::WorkLimitExceeded);
        }
        next.revision = self
            .revision
            .checked_add(1)
            .ok_or(RoadGeometryNetworkError::WorkLimitExceeded)?;
        let changed_tiles = changed_index_tiles(self, &next);
        if changed_tiles.len() > MAX_CURVED_ROAD_INDEX_TILES {
            return Err(RoadGeometryNetworkError::WorkLimitExceeded);
        }
        Ok(RoadGeometryRemovePlan {
            base_revision: self.revision,
            base_road_segments: graph_segment_snapshot(roads),
            next,
            segment_id,
            work_units,
            changed_tiles,
        })
    }

    pub fn commit_remove(
        &mut self,
        roads: &RoadGraph,
        plan: RoadGeometryRemovePlan,
    ) -> Result<RoadGeometryChange, RoadGeometryNetworkError> {
        if self.revision != plan.base_revision
            || graph_segment_snapshot(roads) != plan.base_road_segments
        {
            return Err(RoadGeometryNetworkError::StalePlan);
        }
        *self = plan.next;
        Ok(RoadGeometryChange {
            segment_id: plan.segment_id,
            cost_minor_units: 0,
            work_units: plan.work_units,
            changed_tiles: plan.changed_tiles,
        })
    }

    pub fn prepare_topology_refresh(
        &self,
        roads: &RoadGraph,
        base_work_units: usize,
    ) -> Result<Self, RoadGeometryNetworkError> {
        if self.segments.is_empty() {
            return Ok(self.clone());
        }
        let mut next = self.clone();
        let topology_work = next.rebuild_topology(roads)?;
        next.rebuild_indexes(roads)?;
        let index_work = next.index_work_units()?;
        let graph_read_work = roads
            .node_count()
            .checked_add(roads.edge_count())
            .ok_or(RoadGeometryNetworkError::WorkLimitExceeded)?;
        let total_work = topology_work
            .checked_add(index_work)
            .and_then(|work| work.checked_add(graph_read_work))
            .and_then(|work| work.checked_add(base_work_units))
            .and_then(|work| work.checked_add(self.segments.len()))
            .ok_or(RoadGeometryNetworkError::WorkLimitExceeded)?;
        if total_work > MAX_ROAD_NETWORK_PLAN_WORK_UNITS {
            return Err(RoadGeometryNetworkError::WorkLimitExceeded);
        }
        next.revision = self
            .revision
            .checked_add(1)
            .ok_or(RoadGeometryNetworkError::WorkLimitExceeded)?;
        Ok(next)
    }

    fn rebuild_topology(&mut self, roads: &RoadGraph) -> Result<usize, RoadGeometryNetworkError> {
        let mut segments: Vec<_> = roads
            .segments()
            .map(RoadTopologySegment::from_record)
            .collect();
        segments.extend(self.segments.values().map(|record| {
            RoadTopologySegment::new(record.id, record.profile_id, record.centerline.clone())
        }));
        segments.sort_by_key(RoadTopologySegment::id);
        if segments.len() > MAX_ROAD_GEOMETRY_NETWORK_SEGMENTS {
            return Err(RoadGeometryNetworkError::TooManySegments);
        }
        let candidates = RoadTopologyPlan::candidate_pairs_for(&segments)?;
        let work = RoadTopologyPlan::estimate_work_units(&segments)?;
        if work > MAX_CURVED_ROAD_TOPOLOGY_WORK_UNITS {
            return Err(RoadGeometryNetworkError::WorkLimitExceeded);
        }
        let matrix = crate::RoadConnectionMatrix::builtin()?;
        self.topology = Some(RoadTopologyPlan::build(&segments, &candidates, &matrix)?);
        Ok(work)
    }

    fn index_work_units(&self) -> Result<usize, RoadGeometryNetworkError> {
        let occupied = self
            .occupied_by_tile
            .values()
            .try_fold(self.occupied_by_tile.len(), |total, owners| {
                total.checked_add(owners.len())
            })
            .ok_or(RoadGeometryNetworkError::WorkLimitExceeded)?;
        self.frontage_by_tile
            .values()
            .try_fold(
                occupied
                    .checked_add(self.frontage_by_tile.len())
                    .ok_or(RoadGeometryNetworkError::WorkLimitExceeded)?,
                |total, contacts| total.checked_add(contacts.len()),
            )
            .ok_or(RoadGeometryNetworkError::WorkLimitExceeded)
    }

    fn rebuild_indexes(&mut self, roads: &RoadGraph) -> Result<(), RoadGeometryNetworkError> {
        let mut occupied: BTreeMap<TileCoord, BTreeSet<RoadSegmentId>> = BTreeMap::new();
        let mut frontage: BTreeMap<TileCoord, Vec<crate::RoadFootprintFrontage>> = BTreeMap::new();
        for record in self.segments.values() {
            for tile in record.footprint.occupied_tiles() {
                occupied.entry(*tile).or_default().insert(record.id);
            }
            for contact in record.footprint.frontage_candidates() {
                frontage
                    .entry(contact.position())
                    .or_default()
                    .push(*contact);
            }
        }
        frontage.retain(|tile, _| !occupied.contains_key(tile) && !roads.has_road_tile(*tile));
        let index_size = occupied
            .len()
            .checked_add(frontage.len())
            .ok_or(RoadGeometryNetworkError::WorkLimitExceeded)?;
        if index_size > MAX_CURVED_ROAD_INDEX_TILES {
            return Err(RoadGeometryNetworkError::WorkLimitExceeded);
        }
        self.occupied_by_tile = occupied;
        self.frontage_by_tile = frontage;
        Ok(())
    }
}

fn graph_segment_snapshot(roads: &RoadGraph) -> Vec<RoadTopologySegment> {
    roads
        .segments()
        .map(RoadTopologySegment::from_record)
        .collect()
}

fn changed_index_tiles(
    first: &RoadGeometryNetwork,
    second: &RoadGeometryNetwork,
) -> Vec<TileCoord> {
    let mut candidates = BTreeSet::new();
    candidates.extend(first.occupied_by_tile.keys().copied());
    candidates.extend(first.frontage_by_tile.keys().copied());
    candidates.extend(second.occupied_by_tile.keys().copied());
    candidates.extend(second.frontage_by_tile.keys().copied());

    candidates
        .into_iter()
        .filter(|tile| {
            first.occupied_by_tile.get(tile) != second.occupied_by_tile.get(tile)
                || first.frontage_by_tile.get(tile) != second.frontage_by_tile.get(tile)
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{AppConfig, RoadPoint, profile_ids};

    #[test]
    fn committed_curve_ids_cannot_be_reused_after_removal() {
        let map = MapResource::from_config(&AppConfig {
            map_width_tiles: 12,
            map_height_tiles: 12,
            infinite_world: false,
            ..AppConfig::default()
        });
        let mut roads = RoadGraph::default();
        let id = roads.reserve_segment_id().unwrap();
        let curve = RoadCurve::line(
            RoadPoint::from_tile(TileCoord { x: 2, y: 4 }),
            RoadPoint::from_tile(TileCoord { x: 8, y: 4 }),
        )
        .unwrap();
        let mut network = RoadGeometryNetwork::default();
        let add = network
            .prepare_add(
                &map,
                &roads,
                id,
                curve.clone(),
                profile_ids::SMALL_TWO_LANE_TWO_WAY,
            )
            .unwrap();
        network.commit_add(&map, &roads, add).unwrap();
        let remove = network.prepare_remove(&roads, id).unwrap();
        network.commit_remove(&roads, remove).unwrap();

        assert_eq!(
            network
                .prepare_add(&map, &roads, id, curve, profile_ids::SMALL_TWO_LANE_TWO_WAY)
                .unwrap_err(),
            RoadGeometryNetworkError::InvalidSegmentReservation
        );
    }

    #[test]
    fn detached_geometry_mutations_only_report_their_changed_index_tiles() {
        let map = MapResource::from_config(&AppConfig {
            map_width_tiles: 128,
            map_height_tiles: 128,
            infinite_world: false,
            ..AppConfig::default()
        });
        let point = |x: i32, y: i32| RoadPoint::from_tile(TileCoord { x, y });
        let mut roads = RoadGraph::default();
        let mut network = RoadGeometryNetwork::default();

        let first_id = roads.reserve_segment_id().unwrap();
        let first_curve = RoadCurve::line(point(10, 10), point(20, 10)).unwrap();
        let first_plan = network
            .prepare_add(
                &map,
                &roads,
                first_id,
                first_curve,
                profile_ids::SMALL_TWO_LANE_TWO_WAY,
            )
            .unwrap();
        network.commit_add(&map, &roads, first_plan).unwrap();
        let first_tiles: BTreeSet<_> = network
            .occupied_tiles()
            .map(|(tile, _)| *tile)
            .chain(network.frontage_tiles().map(|(tile, _)| *tile))
            .collect();

        let second_id = roads.reserve_segment_id().unwrap();
        let second_curve = RoadCurve::line(point(80, 80), point(90, 80)).unwrap();
        let second_plan = network
            .prepare_add(
                &map,
                &roads,
                second_id,
                second_curve,
                profile_ids::SMALL_TWO_LANE_TWO_WAY,
            )
            .unwrap();
        let add_change = network.commit_add(&map, &roads, second_plan).unwrap();

        assert!(!add_change.changed_tiles().is_empty());
        assert!(
            add_change
                .changed_tiles()
                .iter()
                .all(|tile| !first_tiles.contains(tile)),
            "adding a detached segment must not invalidate the first segment's index tiles"
        );

        let remove_plan = network.prepare_remove(&roads, second_id).unwrap();
        let remove_change = network.commit_remove(&roads, remove_plan).unwrap();
        assert!(!remove_change.changed_tiles().is_empty());
        assert!(
            remove_change
                .changed_tiles()
                .iter()
                .all(|tile| !first_tiles.contains(tile)),
            "removing a detached segment must not invalidate the first segment's index tiles"
        );
    }

    #[test]
    fn sixty_four_tile_straight_roads_fit_for_every_builtin_profile() {
        let map = MapResource::from_config(&AppConfig {
            map_width_tiles: 128,
            map_height_tiles: 128,
            infinite_world: false,
            ..AppConfig::default()
        });
        let curve = RoadCurve::line(
            RoadPoint::from_tile(TileCoord { x: 8, y: 64 }),
            RoadPoint::from_tile(TileCoord { x: 72, y: 64 }),
        )
        .unwrap();

        for profile in RoadProfileCatalog::builtin().iter() {
            let mut roads = RoadGraph::default();
            let id = roads.reserve_segment_id().unwrap();
            let mut network = RoadGeometryNetwork::default();
            let plan = network
                .prepare_add(&map, &roads, id, curve.clone(), profile.id)
                .unwrap_or_else(|error| {
                    panic!(
                        "64-tile road rejected for profile {:?}: {error:?}",
                        profile.id
                    )
                });
            assert!(plan.work_units() <= MAX_ROAD_NETWORK_PLAN_WORK_UNITS);
            network.commit_add(&map, &roads, plan).unwrap();
            let centerline = network.segment(id).unwrap().centerline();
            assert_eq!(centerline.points().len(), 9);
            assert!(centerline.points().windows(2).all(|pair| {
                let dx = i128::from(pair[1].x()) - i128::from(pair[0].x());
                let dy = i128::from(pair[1].y()) - i128::from(pair[0].y());
                dx * dx + dy * dy <= i128::from(STRAIGHT_ROAD_MAX_CHORD_LENGTH_QUANTA).pow(2)
            }));
        }
    }

    #[test]
    fn geometry_network_supports_more_than_one_hundred_straight_segments() {
        let map = MapResource::new(128, 128, 16.0);
        let mut roads = RoadGraph::default();
        let mut network = RoadGeometryNetwork::default();

        for index in 0..100_i32 {
            let x = 1 + (index % 10) * 12;
            let y = 1 + (index / 10) * 12;
            let start = RoadPoint::from_tile(TileCoord { x, y });
            let end = RoadPoint::from_tile(TileCoord { x: x + 8, y });
            let curve = RoadCurve::line(start, end).unwrap();
            let segment_id = roads.reserve_segment_id().unwrap();
            let plan = network
                .prepare_add(
                    &map,
                    &roads,
                    segment_id,
                    curve,
                    profile_ids::SMALL_TWO_LANE_TWO_WAY,
                )
                .expect("100 separated straight segments should fit the bounded work budget");
            network.commit_add(&map, &roads, plan).unwrap();
        }
        assert_eq!(network.segment_count(), 100);
    }

    #[test]
    fn long_straight_roads_and_many_segments_fit_the_plan_budget() {
        let map = MapResource::from_config(&AppConfig {
            map_width_tiles: 256,
            map_height_tiles: 256,
            infinite_world: false,
            ..AppConfig::default()
        });
        let mut roads = RoadGraph::default();
        let mut network = RoadGeometryNetwork::default();
        for row in 0..21_i32 {
            let (y, length) = if row == 0 {
                (20, 64)
            } else {
                (30 + (row - 1) * 5, 24)
            };
            let curve = RoadCurve::line(
                RoadPoint::from_tile(TileCoord { x: 10, y }),
                RoadPoint::from_tile(TileCoord { x: 10 + length, y }),
            )
            .unwrap();
            let id = roads.reserve_segment_id().unwrap();
            let plan = network
                .prepare_add(&map, &roads, id, curve, profile_ids::SMALL_TWO_LANE_TWO_WAY)
                .unwrap_or_else(|error| panic!("road {row} rejected: {error:?}"));
            assert!(plan.work_units() <= MAX_ROAD_NETWORK_PLAN_WORK_UNITS);
            network.commit_add(&map, &roads, plan).unwrap();
        }
        assert_eq!(network.segment_count(), 21);
    }

    #[test]
    fn crossing_and_t_junction_of_long_roads_are_accepted() {
        let map = MapResource::from_config(&AppConfig {
            map_width_tiles: 64,
            map_height_tiles: 64,
            infinite_world: false,
            ..AppConfig::default()
        });
        let mut roads = RoadGraph::default();
        let mut network = RoadGeometryNetwork::default();
        let point = |x: i32, y: i32| RoadPoint::from_tile(TileCoord { x, y });
        for (start, end) in [
            (point(10, 30), point(40, 30)),
            (point(25, 10), point(25, 50)),
            (point(40, 30), point(40, 55)),
        ] {
            let id = roads.reserve_segment_id().unwrap();
            let plan = network
                .prepare_add(
                    &map,
                    &roads,
                    id,
                    RoadCurve::line(start, end).unwrap(),
                    profile_ids::SMALL_TWO_LANE_TWO_WAY,
                )
                .expect("long crossing/T-junction roads should be accepted");
            network.commit_add(&map, &roads, plan).unwrap();
        }
    }

    #[test]
    fn curves_and_legacy_extensions_preserve_shared_legacy_edge_ownership() {
        let mut map = MapResource::from_config(&AppConfig {
            map_width_tiles: 16,
            map_height_tiles: 16,
            infinite_world: false,
            ..AppConfig::default()
        });
        let mut roads = RoadGraph::default();

        let first = roads
            .plan_segment(
                &map,
                TileCoord { x: 1, y: 2 },
                TileCoord { x: 5, y: 2 },
                crate::RoadType::Local,
            )
            .unwrap();
        roads.apply_segment(&mut map, first).unwrap();

        let overlapping = roads
            .plan_segment(
                &map,
                TileCoord { x: 3, y: 2 },
                TileCoord { x: 8, y: 2 },
                crate::RoadType::Local,
            )
            .unwrap();
        roads.apply_segment(&mut map, overlapping).unwrap();

        let id = roads.reserve_segment_id().unwrap();
        let curve = RoadCurve::line(
            RoadPoint::from_tile(TileCoord { x: 2, y: 6 }),
            RoadPoint::from_tile(TileCoord { x: 4, y: 6 }),
        )
        .unwrap();
        let mut network = RoadGeometryNetwork::default();
        let add = network
            .prepare_add(&map, &roads, id, curve, profile_ids::SMALL_TWO_LANE_TWO_WAY)
            .unwrap();
        network.commit_add(&map, &roads, add).unwrap();

        let extension = roads
            .plan_segment(
                &map,
                TileCoord { x: 8, y: 2 },
                TileCoord { x: 10, y: 2 },
                crate::RoadType::Local,
            )
            .unwrap();
        roads.apply_segment(&mut map, extension).unwrap();
        network.prepare_topology_refresh(&roads, 1).unwrap();
    }

    #[test]
    fn add_plan_rejects_map_changes_to_its_footprint_read_set() {
        let mut map = MapResource::from_config(&AppConfig {
            map_width_tiles: 12,
            map_height_tiles: 12,
            infinite_world: false,
            ..AppConfig::default()
        });
        let mut roads = RoadGraph::default();
        let segment_id = roads.reserve_segment_id().unwrap();
        let curve = RoadCurve::line(
            RoadPoint::from_tile(TileCoord { x: 2, y: 4 }),
            RoadPoint::from_tile(TileCoord { x: 8, y: 4 }),
        )
        .unwrap();
        let mut network = RoadGeometryNetwork::default();
        let plan = network
            .prepare_add(
                &map,
                &roads,
                segment_id,
                curve,
                profile_ids::SMALL_TWO_LANE_TWO_WAY,
            )
            .unwrap();
        let position = plan.map_read_set[0].0;
        {
            let mut tile = map.get_mut(position).unwrap();
            tile.zone = ZoneKind::Residential;
        }

        assert_eq!(
            network.commit_add(&map, &roads, plan),
            Err(RoadGeometryNetworkError::StalePlan)
        );
        assert!(network.is_empty());
    }

    #[test]
    fn add_plan_rejects_a_changed_shared_segment_allocator() {
        let map = MapResource::from_config(&AppConfig {
            map_width_tiles: 12,
            map_height_tiles: 12,
            infinite_world: false,
            ..AppConfig::default()
        });
        let mut roads = RoadGraph::default();
        let segment_id = roads.reserve_segment_id().unwrap();
        let curve = RoadCurve::line(
            RoadPoint::from_tile(TileCoord { x: 2, y: 4 }),
            RoadPoint::from_tile(TileCoord { x: 8, y: 4 }),
        )
        .unwrap();
        let mut network = RoadGeometryNetwork::default();
        let plan = network
            .prepare_add(
                &map,
                &roads,
                segment_id,
                curve,
                profile_ids::SMALL_TWO_LANE_TWO_WAY,
            )
            .unwrap();
        roads.reserve_segment_id().unwrap();

        assert_eq!(
            network.commit_add(&map, &roads, plan),
            Err(RoadGeometryNetworkError::StalePlan)
        );
        assert!(network.is_empty());
    }

    #[test]
    fn remove_plan_rejects_a_changed_legacy_graph_snapshot() {
        let mut map = MapResource::from_config(&AppConfig {
            map_width_tiles: 12,
            map_height_tiles: 12,
            infinite_world: false,
            ..AppConfig::default()
        });
        let mut roads = RoadGraph::default();
        let segment_id = roads.reserve_segment_id().unwrap();
        let curve = RoadCurve::line(
            RoadPoint::from_tile(TileCoord { x: 2, y: 4 }),
            RoadPoint::from_tile(TileCoord { x: 8, y: 4 }),
        )
        .unwrap();
        let mut network = RoadGeometryNetwork::default();
        let add = network
            .prepare_add(
                &map,
                &roads,
                segment_id,
                curve,
                profile_ids::SMALL_TWO_LANE_TWO_WAY,
            )
            .unwrap();
        network.commit_add(&map, &roads, add).unwrap();

        let remove = network.prepare_remove(&roads, segment_id).unwrap();
        let legacy = roads
            .plan_profile_segment(
                &map,
                TileCoord { x: 2, y: 2 },
                TileCoord { x: 8, y: 2 },
                profile_ids::SMALL_TWO_LANE_TWO_WAY,
            )
            .unwrap();
        roads.apply_segment_with_identity(&mut map, legacy).unwrap();

        assert_eq!(
            network.commit_remove(&roads, remove),
            Err(RoadGeometryNetworkError::StalePlan)
        );
        assert_eq!(network.segment_count(), 1);
    }

    #[test]
    fn curve_segment_identity_must_be_reserved_from_the_shared_allocator() {
        let map = MapResource::from_config(&AppConfig {
            map_width_tiles: 12,
            map_height_tiles: 12,
            infinite_world: false,
            ..AppConfig::default()
        });
        let mut roads = RoadGraph::default();
        let id = RoadSegmentId::new(1).unwrap();
        let curve = RoadCurve::line(
            RoadPoint::from_tile(TileCoord { x: 2, y: 4 }),
            RoadPoint::from_tile(TileCoord { x: 8, y: 4 }),
        )
        .unwrap();
        let result = RoadGeometryNetwork::default().prepare_add(
            &map,
            &roads,
            id,
            curve.clone(),
            profile_ids::SMALL_TWO_LANE_TWO_WAY,
        );
        assert_eq!(
            result.unwrap_err(),
            RoadGeometryNetworkError::InvalidSegmentReservation
        );

        let reserved = roads.reserve_segment_id().unwrap();
        assert_eq!(reserved, id);
        assert!(
            RoadGeometryNetwork::default()
                .prepare_add(
                    &map,
                    &roads,
                    reserved,
                    curve,
                    profile_ids::SMALL_TWO_LANE_TWO_WAY,
                )
                .is_ok()
        );
    }

    #[test]
    fn quantized_junction_rounding_onto_an_endpoint_is_accepted_in_both_orders() {
        let map = MapResource::from_config(&AppConfig {
            map_width_tiles: 64,
            map_height_tiles: 64,
            infinite_world: false,
            ..AppConfig::default()
        });
        let p = |x: i64, y: i64| RoadPoint::new(x, y).unwrap();
        let chord = (p(1024, 1024), p(1792, 1280));
        let branch = (p(1280, 512), p(1254, 1101));
        for order in [[chord, branch], [branch, chord]] {
            let mut roads = RoadGraph::default();
            let mut network = RoadGeometryNetwork::default();
            for (start, end) in order {
                let id = roads.reserve_segment_id().unwrap();
                let plan = network
                    .prepare_add(
                        &map,
                        &roads,
                        id,
                        RoadCurve::line(start, end).unwrap(),
                        profile_ids::SMALL_TWO_LANE_TWO_WAY,
                    )
                    .unwrap_or_else(|error| panic!("junction rejected: {error:?}"));
                network.commit_add(&map, &roads, plan).unwrap();
            }
            assert_eq!(network.segment_count(), 2);
        }
    }
}
