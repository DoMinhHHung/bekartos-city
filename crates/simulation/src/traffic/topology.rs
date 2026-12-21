//! Adapter from authoritative road stores to a stable directed traffic graph.
use super::route::{
    RouteEdge, RouteEdgeId, RouteGraph, RouteGraphError, RouteLaneProfile, RouteNodeId,
    RoutingPolicy, VehicleAccessMask,
};
use game_shared::{
    MapResource, RoadConnectionMatrix, RoadGeometryNetwork, RoadGraph, RoadPoint, RoadPolyline,
    RoadProfileCatalog, RoadProfileId, RoadSegmentId, RoadTopologyEdge, RoadTopologyPlan,
    RoadTopologySegment, SpeedClass,
};
use std::collections::{BTreeMap, BTreeSet};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum TopologyAdapterError {
    InvalidTileSize,
    MissingSegment(u64),
    InvalidProfile(u16),
    InvalidLaneProfile(u16),
    InvalidSourceRange,
    LengthOverflow,
    StableIdCollision,
    DuplicateStableEdge,
    TooManyAccessPoints,
    TopologyBuild,
    RouteGraph(RouteGraphError),
}
impl From<RouteGraphError> for TopologyAdapterError {
    fn from(v: RouteGraphError) -> Self {
        Self::RouteGraph(v)
    }
}
fn hash_words(words: &[u64]) -> u64 {
    let mut h = 0xcbf29ce484222325u64;
    for w in words {
        for b in w.to_le_bytes() {
            h ^= u64::from(b);
            h = h.wrapping_mul(0x100000001b3);
        }
    }
    h.max(1)
}
fn node_id(p: RoadPoint) -> u64 {
    hash_words(&[p.x() as u64, p.y() as u64, 0x4e4f4445])
}

pub fn route_node_id_for_point(point: RoadPoint) -> RouteNodeId {
    RouteNodeId(node_id(point))
}

pub fn route_edge_id_for_source(
    segment_id: u64,
    source_start: u32,
    source_end: u32,
    reverse: bool,
) -> RouteEdgeId {
    RouteEdgeId(hash_words(&[
        segment_id,
        u64::from(source_start),
        u64::from(source_end),
        u64::from(reverse),
        0x45444745,
    ]))
}
fn topology_id(s: u64, a: u32, b: u32) -> u64 {
    hash_words(&[s, u64::from(a), u64::from(b), 0x544f504f])
}
fn isqrt(n: u128) -> u128 {
    if n < 2 {
        return n;
    }
    let mut x = n;
    let mut y = x.div_ceil(2);
    while y < x {
        x = y;
        y = (x + n / x) / 2;
    }
    x
}
fn chord(a: RoadPoint, b: RoadPoint) -> u128 {
    let dx = i128::from(b.x()) - i128::from(a.x());
    let dy = i128::from(b.y()) - i128::from(a.y());
    isqrt((dx * dx + dy * dy) as u128)
}
fn arc_length(line: &RoadPolyline, start: u32, end: u32) -> Result<u64, TopologyAdapterError> {
    if start >= end {
        return Err(TopologyAdapterError::InvalidSourceRange);
    }
    let pts = line.points();
    let params = line.source_parameters();
    if pts.len() != params.len() {
        return Err(TopologyAdapterError::InvalidSourceRange);
    }
    let mut total = 0u128;
    for i in 0..pts.len().saturating_sub(1) {
        let lo = start.max(params[i]);
        let hi = end.min(params[i + 1]);
        if lo >= hi {
            continue;
        }
        let span = u128::from(params[i + 1] - params[i]);
        let covered = u128::from(hi - lo);
        let len = chord(pts[i], pts[i + 1]);
        total = total.saturating_add(len.saturating_mul(covered).div_ceil(span));
    }
    u64::try_from(total).map_err(|_| TopologyAdapterError::LengthOverflow)
}
fn road_speed(s: SpeedClass) -> u32 {
    match s {
        SpeedClass::Walking => 2_000,
        SpeedClass::Low => 8_000,
        SpeedClass::Medium => 12_000,
        SpeedClass::High => 16_000,
        SpeedClass::Highway => 28_000,
    }
}
fn road_access(p: &game_shared::RoadProfile) -> VehicleAccessMask {
    let a = p.access;
    let mut m = 0;
    if a.allows_private_vehicles {
        m |= VehicleAccessMask::PRIVATE.0;
    }
    if a.allows_service {
        m |= VehicleAccessMask::SERVICE.0;
    }
    if a.allows_bus {
        m |= VehicleAccessMask::BUS.0;
    }
    if a.allows_delivery {
        m |= VehicleAccessMask::DELIVERY.0;
    }
    VehicleAccessMask(m)
}
pub fn authoritative_topology_plan(
    roads: &RoadGraph,
    geometry: &RoadGeometryNetwork,
) -> Result<RoadTopologyPlan, TopologyAdapterError> {
    topology_plan(roads, geometry)
}

fn topology_plan(
    roads: &RoadGraph,
    geometry: &RoadGeometryNetwork,
) -> Result<RoadTopologyPlan, TopologyAdapterError> {
    if let Some(plan) = geometry.topology() {
        return Ok(plan.clone());
    }
    let mut segments: Vec<_> = roads
        .segments()
        .map(RoadTopologySegment::from_record)
        .collect();
    segments.extend(
        geometry
            .segments()
            .map(|r| RoadTopologySegment::new(r.id(), r.profile_id(), r.centerline().clone())),
    );
    segments.sort_by_key(RoadTopologySegment::id);
    let candidates = RoadTopologyPlan::candidate_pairs_for(&segments)
        .map_err(|_| TopologyAdapterError::TopologyBuild)?;
    let matrix =
        RoadConnectionMatrix::builtin().map_err(|_| TopologyAdapterError::TopologyBuild)?;
    RoadTopologyPlan::build(&segments, &candidates, &matrix)
        .map_err(|_| TopologyAdapterError::TopologyBuild)
}
/// One building/service access point along an authoritative road segment.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct RoadAccessPoint {
    pub segment_id: RoadSegmentId,
    pub source_parameter: u32,
}

const MAX_ROAD_ACCESS_POINTS: usize = 256;

fn source_map<'a>(
    roads: &'a RoadGraph,
    geometry: &'a RoadGeometryNetwork,
) -> BTreeMap<RoadSegmentId, (RoadProfileId, &'a RoadPolyline)> {
    let mut sources = BTreeMap::new();
    for record in roads.segments() {
        sources.insert(record.id(), (record.profile_id(), record.centerline()));
    }
    for record in geometry.segments() {
        sources.insert(record.id(), (record.profile_id(), record.centerline()));
    }
    sources
}

/// Deterministically samples a quantized centerline at its source parameter.
pub fn point_at_source_parameter(
    line: &RoadPolyline,
    parameter: u32,
) -> Result<RoadPoint, TopologyAdapterError> {
    let points = line.points();
    let parameters = line.source_parameters();
    if points.len() < 2 || points.len() != parameters.len() {
        return Err(TopologyAdapterError::InvalidSourceRange);
    }
    if parameter <= parameters[0] {
        return Ok(points[0]);
    }
    if parameter >= *parameters.last().unwrap_or(&u32::MAX) {
        return Ok(*points.last().unwrap());
    }
    let upper = parameters.partition_point(|candidate| *candidate < parameter);
    let lower = upper.saturating_sub(1);
    let start_parameter = parameters[lower];
    let end_parameter = parameters[upper];
    if end_parameter <= start_parameter {
        return Err(TopologyAdapterError::InvalidSourceRange);
    }
    let start = points[lower];
    let end = points[upper];
    let offset = i128::from(parameter - start_parameter);
    let span = i128::from(end_parameter - start_parameter);
    let x = i64::try_from(
        i128::from(start.x()) + (i128::from(end.x()) - i128::from(start.x())) * offset / span,
    )
    .map_err(|_| TopologyAdapterError::LengthOverflow)?;
    let y = i64::try_from(
        i128::from(start.y()) + (i128::from(end.y()) - i128::from(start.y())) * offset / span,
    )
    .map_err(|_| TopologyAdapterError::LengthOverflow)?;
    RoadPoint::new(x, y).map_err(|_| TopologyAdapterError::InvalidSourceRange)
}

fn access_parameters_by_segment(
    access_points: &[RoadAccessPoint],
) -> Result<BTreeMap<RoadSegmentId, BTreeSet<u32>>, TopologyAdapterError> {
    if access_points.len() > MAX_ROAD_ACCESS_POINTS {
        return Err(TopologyAdapterError::TooManyAccessPoints);
    }
    let mut result: BTreeMap<RoadSegmentId, BTreeSet<u32>> = BTreeMap::new();
    for access in access_points {
        if access.source_parameter == 0 || access.source_parameter == u32::MAX {
            continue;
        }
        result
            .entry(access.segment_id)
            .or_default()
            .insert(access.source_parameter);
    }
    Ok(result)
}

fn split_source_boundaries(
    edge: RoadTopologyEdge,
    line: &RoadPolyline,
    access_parameters: &BTreeMap<RoadSegmentId, BTreeSet<u32>>,
) -> Result<Vec<(u32, RoadPoint)>, TopologyAdapterError> {
    let range = edge.source_range();
    if range.start() >= range.end() {
        return Err(TopologyAdapterError::InvalidSourceRange);
    }
    let mut parameters = BTreeSet::from([range.start(), range.end()]);
    if let Some(points) = access_parameters.get(&edge.segment_id()) {
        parameters.extend(
            points
                .range((
                    std::ops::Bound::Excluded(range.start()),
                    std::ops::Bound::Excluded(range.end()),
                ))
                .copied(),
        );
    }

    let mut boundaries = Vec::with_capacity(parameters.len());
    for parameter in parameters {
        let point = if parameter == range.start() {
            edge.start()
        } else if parameter == range.end() {
            edge.end()
        } else {
            point_at_source_parameter(line, parameter)?
        };
        if boundaries
            .last()
            .is_some_and(|(_, previous)| *previous == point)
        {
            continue;
        }
        boundaries.push((parameter, point));
    }
    if boundaries.len() < 2
        || boundaries.first().map(|entry| entry.1) != Some(edge.start())
        || boundaries.last().map(|entry| entry.1) != Some(edge.end())
    {
        return Err(TopologyAdapterError::InvalidSourceRange);
    }
    Ok(boundaries)
}

fn interval_points(
    line: &RoadPolyline,
    start: u32,
    end: u32,
    start_point: RoadPoint,
    end_point: RoadPoint,
) -> Result<Vec<RoadPoint>, TopologyAdapterError> {
    if start >= end {
        return Err(TopologyAdapterError::InvalidSourceRange);
    }
    let points = line.points();
    let parameters = line.source_parameters();
    if points.len() != parameters.len() {
        return Err(TopologyAdapterError::InvalidSourceRange);
    }
    let first_interior = parameters.partition_point(|parameter| *parameter <= start);
    let end_interior = parameters.partition_point(|parameter| *parameter < end);
    let mut result = Vec::with_capacity(end_interior.saturating_sub(first_interior) + 2);
    result.push(start_point);
    for point in points[first_interior..end_interior].iter().copied() {
        if result.last().copied() != Some(point) {
            result.push(point);
        }
    }
    if result.last().copied() != Some(end_point) {
        result.push(end_point);
    }
    if result.len() < 2 {
        return Err(TopologyAdapterError::InvalidSourceRange);
    }
    Ok(result)
}

/// Builds render centerlines for each directed route edge, split at building access points.
pub fn build_route_render_paths(
    topology: &RoadTopologyPlan,
    roads: &RoadGraph,
    geometry: &RoadGeometryNetwork,
) -> Result<BTreeMap<RouteEdgeId, Vec<RoadPoint>>, TopologyAdapterError> {
    build_route_render_paths_with_access_points(topology, roads, geometry, &[])
}

pub fn build_route_render_paths_with_access_points(
    topology: &RoadTopologyPlan,
    roads: &RoadGraph,
    geometry: &RoadGeometryNetwork,
    access_points: &[RoadAccessPoint],
) -> Result<BTreeMap<RouteEdgeId, Vec<RoadPoint>>, TopologyAdapterError> {
    let sources = source_map(roads, geometry);
    let access_parameters = access_parameters_by_segment(access_points)?;
    let catalog = RoadProfileCatalog::builtin();
    let mut paths = BTreeMap::new();

    for edge in topology.topology_edges() {
        let segment_id = edge.segment_id();
        let Some((profile_id, line)) = sources.get(&segment_id).copied() else {
            return Err(TopologyAdapterError::MissingSegment(segment_id.value()));
        };
        let Some(profile) = catalog.get(profile_id) else {
            return Err(TopologyAdapterError::InvalidProfile(profile_id.0));
        };
        let boundaries = split_source_boundaries(*edge, line, &access_parameters)?;
        for pair in boundaries.windows(2) {
            let (start_parameter, start_point) = pair[0];
            let (end_parameter, end_point) = pair[1];
            let forward =
                interval_points(line, start_parameter, end_parameter, start_point, end_point)?;
            if profile.lanes.forward > 0 {
                let id = route_edge_id_for_source(
                    segment_id.value(),
                    start_parameter,
                    end_parameter,
                    false,
                );
                if paths.insert(id, forward.clone()).is_some() {
                    return Err(TopologyAdapterError::DuplicateStableEdge);
                }
            }
            if profile.lanes.reverse > 0 {
                let id = route_edge_id_for_source(
                    segment_id.value(),
                    start_parameter,
                    end_parameter,
                    true,
                );
                let mut reverse = forward;
                reverse.reverse();
                if paths.insert(id, reverse).is_some() {
                    return Err(TopologyAdapterError::DuplicateStableEdge);
                }
            }
        }
    }
    Ok(paths)
}

pub fn build_route_graph(
    map: &MapResource,
    roads: &RoadGraph,
    geometry: &RoadGeometryNetwork,
    policy: RoutingPolicy,
) -> Result<RouteGraph, TopologyAdapterError> {
    build_route_graph_with_access_points(map, roads, geometry, policy, &[])
}

/// Builds routing edges with deterministic virtual nodes at valid frontage access parameters.
/// Each access node splits only its owning segment interval; unrelated segments remain separate.
pub fn build_route_graph_with_access_points(
    map: &MapResource,
    roads: &RoadGraph,
    geometry: &RoadGeometryNetwork,
    policy: RoutingPolicy,
    access_points: &[RoadAccessPoint],
) -> Result<RouteGraph, TopologyAdapterError> {
    let mm = (f64::from(map.tile_size_meters) * 1_000.0).round();
    if !mm.is_finite() || mm < 1.0 || mm > u64::MAX as f64 {
        return Err(TopologyAdapterError::InvalidTileSize);
    }
    let tile_mm = mm as u64;
    let topology = topology_plan(roads, geometry)?;
    let sources = source_map(roads, geometry);
    let access_parameters = access_parameters_by_segment(access_points)?;
    let catalog = RoadProfileCatalog::builtin();
    let mut result = Vec::new();
    let mut lane_profiles = BTreeMap::new();
    let mut used = BTreeSet::new();
    let mut point_ids: BTreeMap<u64, (i64, i64)> = BTreeMap::new();
    let mut revision = Vec::new();

    for edge in topology.topology_edges() {
        let segment_id = edge.segment_id();
        let Some((profile_id, line)) = sources.get(&segment_id).copied() else {
            return Err(TopologyAdapterError::MissingSegment(segment_id.value()));
        };
        let Some(profile) = catalog.get(profile_id) else {
            return Err(TopologyAdapterError::InvalidProfile(profile_id.0));
        };
        let boundaries = split_source_boundaries(*edge, line, &access_parameters)?;
        for pair in boundaries.windows(2) {
            let (source_start, start_point) = pair[0];
            let (source_end, end_point) = pair[1];
            let length_quanta = arc_length(line, source_start, source_end)?;
            let length_mm = u32::try_from(
                (u128::from(length_quanta) * u128::from(tile_mm))
                    .div_ceil(256)
                    .max(1),
            )
            .map_err(|_| TopologyAdapterError::LengthOverflow)?;
            let from = node_id(start_point);
            let to = node_id(end_point);
            for (id, point) in [(from, start_point), (to, end_point)] {
                match point_ids.insert(id, (point.x(), point.y())) {
                    Some(old) if old != (point.x(), point.y()) => {
                        return Err(TopologyAdapterError::StableIdCollision);
                    }
                    _ => {}
                }
            }
            let topo_id = topology_id(segment_id.value(), source_start, source_end);
            let access = road_access(profile);
            let speed = road_speed(profile.speed);
            let make = |reverse: bool, from: u64, to: u64| RouteEdge {
                id: route_edge_id_for_source(segment_id.value(), source_start, source_end, reverse),
                segment_id: segment_id.value(),
                topology_edge_id: topo_id,
                reverse,
                source_start,
                source_end,
                from: RouteNodeId(from),
                to: RouteNodeId(to),
                length_mm,
                speed_mmps: speed,
                access,
            };
            if profile.lanes.forward > 0 {
                let lane_profile = RouteLaneProfile::new(
                    profile.lanes.forward,
                    profile.lanes.reverse,
                    profile.cross_section.motor_lane_width_mm,
                )
                .ok_or(TopologyAdapterError::InvalidLaneProfile(profile_id.0))?;
                let edge = make(false, from, to);
                if !used.insert(edge.id) {
                    return Err(TopologyAdapterError::DuplicateStableEdge);
                }
                revision.extend([
                    edge.id.0,
                    edge.from.0,
                    edge.to.0,
                    u64::from(edge.length_mm),
                    u64::from(edge.speed_mmps),
                    u64::from(edge.access.0),
                    u64::from(lane_profile.lane_count),
                    u64::from(lane_profile.opposing_lane_count),
                    u64::from(lane_profile.lane_width_mm),
                ]);
                lane_profiles.insert(edge.id, lane_profile);
                result.push(edge);
            }
            if profile.lanes.reverse > 0 {
                let lane_profile = RouteLaneProfile::new(
                    profile.lanes.reverse,
                    profile.lanes.forward,
                    profile.cross_section.motor_lane_width_mm,
                )
                .ok_or(TopologyAdapterError::InvalidLaneProfile(profile_id.0))?;
                let edge = make(true, to, from);
                if !used.insert(edge.id) {
                    return Err(TopologyAdapterError::DuplicateStableEdge);
                }
                revision.extend([
                    edge.id.0,
                    edge.from.0,
                    edge.to.0,
                    u64::from(edge.length_mm),
                    u64::from(edge.speed_mmps),
                    u64::from(edge.access.0),
                    u64::from(lane_profile.lane_count),
                    u64::from(lane_profile.opposing_lane_count),
                    u64::from(lane_profile.lane_width_mm),
                ]);
                lane_profiles.insert(edge.id, lane_profile);
                result.push(edge);
            }
        }
    }
    RouteGraph::new_with_lane_profiles(hash_words(&revision), result, policy, lane_profiles)
        .map_err(Into::into)
}

#[cfg(test)]
mod tests {
    use super::*;
    use game_shared::{AppConfig, TileCoord, profile_ids};
    #[test]
    fn legacy_graph_without_geometry_topology_is_supported() {
        let map = MapResource::from_config(&AppConfig {
            map_width_tiles: 24,
            map_height_tiles: 24,
            infinite_world: false,
            ..AppConfig::default()
        });
        let mut roads = RoadGraph::default();
        let plan = roads
            .plan_profile_segment(
                &map,
                TileCoord { x: 4, y: 8 },
                TileCoord { x: 12, y: 8 },
                profile_ids::SMALL_TWO_LANE_TWO_WAY,
            )
            .unwrap();
        let mut staged = map.clone();
        roads.apply_segment(&mut staged, plan).unwrap();
        let graph = build_route_graph(
            &staged,
            &roads,
            &RoadGeometryNetwork::default(),
            RoutingPolicy::default(),
        )
        .unwrap();
        assert!(!graph.edges().is_empty());
    }
    #[test]
    fn render_paths_match_directed_route_edges_and_reverse_lane_orientation() {
        let map = MapResource::from_config(&AppConfig {
            map_width_tiles: 24,
            map_height_tiles: 24,
            infinite_world: false,
            ..AppConfig::default()
        });
        let mut roads = RoadGraph::default();
        let plan = roads
            .plan_profile_segment(
                &map,
                TileCoord { x: 4, y: 8 },
                TileCoord { x: 12, y: 8 },
                profile_ids::SMALL_TWO_LANE_TWO_WAY,
            )
            .unwrap();
        let mut staged = map.clone();
        roads.apply_segment(&mut staged, plan).unwrap();
        let geometry = RoadGeometryNetwork::default();
        let topology = authoritative_topology_plan(&roads, &geometry).unwrap();
        let graph =
            build_route_graph(&staged, &roads, &geometry, RoutingPolicy::default()).unwrap();
        let paths = build_route_render_paths(&topology, &roads, &geometry).unwrap();

        assert_eq!(paths.len(), graph.edges().len());
        for route_edge in graph.edges() {
            let path = paths
                .get(&route_edge.id)
                .expect("every route edge has a render path");
            assert!(path.len() >= 2);
            assert_eq!(
                route_edge.from,
                route_node_id_for_point(*path.first().unwrap())
            );
            assert_eq!(
                route_edge.to,
                route_node_id_for_point(*path.last().unwrap())
            );
        }
    }

    #[test]
    fn asymmetric_profiles_preserve_forward_and_reverse_lane_counts() {
        let map = MapResource::from_config(&AppConfig {
            map_width_tiles: 24,
            map_height_tiles: 24,
            infinite_world: false,
            ..AppConfig::default()
        });
        let mut roads = RoadGraph::default();
        let profile_id = profile_ids::MEDIUM_ASYMMETRIC_3_1;
        let plan = roads
            .plan_profile_segment(
                &map,
                TileCoord { x: 4, y: 8 },
                TileCoord { x: 12, y: 8 },
                profile_id,
            )
            .unwrap();
        let mut staged = map.clone();
        roads.apply_segment(&mut staged, plan).unwrap();
        let graph = build_route_graph(
            &staged,
            &roads,
            &RoadGeometryNetwork::default(),
            RoutingPolicy::default(),
        )
        .unwrap();
        let forward = graph.edges().iter().find(|edge| !edge.reverse).unwrap();
        let reverse = graph.edges().iter().find(|edge| edge.reverse).unwrap();
        let forward_lanes = graph.lane_profile(forward.id).unwrap();
        let reverse_lanes = graph.lane_profile(reverse.id).unwrap();
        let profile = RoadProfileCatalog::builtin().get(profile_id).unwrap();

        assert_eq!(forward_lanes.lane_count, profile.lanes.forward);
        assert_eq!(forward_lanes.opposing_lane_count, profile.lanes.reverse);
        assert_eq!(reverse_lanes.lane_count, profile.lanes.reverse);
        assert_eq!(reverse_lanes.opposing_lane_count, profile.lanes.forward);
        assert_eq!(
            forward_lanes.lane_width_mm,
            profile.cross_section.motor_lane_width_mm
        );
        assert_eq!(
            reverse_lanes.lane_width_mm,
            profile.cross_section.motor_lane_width_mm
        );
    }

    #[test]
    fn repeated_snapshots_have_stable_ids() {
        let map = MapResource::from_config(&AppConfig {
            map_width_tiles: 24,
            map_height_tiles: 24,
            infinite_world: false,
            ..AppConfig::default()
        });
        let mut roads = RoadGraph::default();
        let plan = roads
            .plan_profile_segment(
                &map,
                TileCoord { x: 4, y: 8 },
                TileCoord { x: 12, y: 8 },
                profile_ids::SMALL_TWO_LANE_TWO_WAY,
            )
            .unwrap();
        let mut staged = map.clone();
        roads.apply_segment(&mut staged, plan).unwrap();
        let a = build_route_graph(
            &staged,
            &roads,
            &RoadGeometryNetwork::default(),
            RoutingPolicy::default(),
        )
        .unwrap();
        let b = build_route_graph(
            &staged,
            &roads,
            &RoadGeometryNetwork::default(),
            RoutingPolicy::default(),
        )
        .unwrap();
        assert_eq!(a.edges(), b.edges());
    }
}
