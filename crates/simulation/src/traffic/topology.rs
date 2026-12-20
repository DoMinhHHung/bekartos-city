//! Adapter from authoritative road stores to a stable directed traffic graph.
use super::route::{
    RouteEdge, RouteEdgeId, RouteGraph, RouteGraphError, RouteNodeId, RoutingPolicy,
    VehicleAccessMask,
};
use game_shared::{
    MapResource, RoadConnectionMatrix, RoadGeometryNetwork, RoadGraph, RoadPoint, RoadPolyline,
    RoadProfileCatalog, RoadProfileId, RoadSegmentId, RoadTopologyPlan, RoadTopologySegment,
    SpeedClass,
};
use std::collections::{BTreeMap, BTreeSet};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum TopologyAdapterError {
    InvalidTileSize,
    MissingSegment(u64),
    InvalidProfile(u16),
    InvalidSourceRange,
    LengthOverflow,
    StableIdCollision,
    DuplicateStableEdge,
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
fn edge_id(s: u64, a: u32, b: u32, r: bool) -> u64 {
    hash_words(&[s, u64::from(a), u64::from(b), u64::from(r), 0x45444745])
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
/// Builds centerline paths for every directed route edge. These paths are presentation
/// data derived from the same topology intervals as routing; they are never route authority.
pub fn build_route_render_paths(
    topology: &RoadTopologyPlan,
    roads: &RoadGraph,
    geometry: &RoadGeometryNetwork,
) -> Result<BTreeMap<RouteEdgeId, Vec<RoadPoint>>, TopologyAdapterError> {
    let mut sources: BTreeMap<RoadSegmentId, (RoadProfileId, &RoadPolyline)> = BTreeMap::new();
    for record in roads.segments() {
        sources.insert(record.id(), (record.profile_id(), record.centerline()));
    }
    for record in geometry.segments() {
        sources.insert(record.id(), (record.profile_id(), record.centerline()));
    }

    let catalog = RoadProfileCatalog::builtin();
    let mut paths = BTreeMap::new();
    for edge in topology.topology_edges() {
        let segment_id = edge.segment_id();
        let Some((profile_id, centerline)) = sources.get(&segment_id).copied() else {
            return Err(TopologyAdapterError::MissingSegment(segment_id.value()));
        };
        let Some(profile) = catalog.get(profile_id) else {
            return Err(TopologyAdapterError::InvalidProfile(profile_id.0));
        };
        let range = edge.source_range();
        if range.start() >= range.end() {
            return Err(TopologyAdapterError::InvalidSourceRange);
        }

        let points = centerline.points();
        let parameters = centerline.source_parameters();
        if points.len() != parameters.len() {
            return Err(TopologyAdapterError::InvalidSourceRange);
        }
        let first_interior = parameters.partition_point(|parameter| *parameter <= range.start());
        let end_interior = parameters.partition_point(|parameter| *parameter < range.end());
        let mut forward = Vec::with_capacity(end_interior.saturating_sub(first_interior) + 2);
        forward.push(edge.start());
        for point in points[first_interior..end_interior].iter().copied() {
            if forward.last().copied() != Some(point) {
                forward.push(point);
            }
        }
        if forward.last().copied() != Some(edge.end()) {
            forward.push(edge.end());
        }
        if forward.len() < 2 {
            return Err(TopologyAdapterError::InvalidSourceRange);
        }

        if profile.lanes.forward > 0 {
            let id =
                route_edge_id_for_source(segment_id.value(), range.start(), range.end(), false);
            if paths.insert(id, forward.clone()).is_some() {
                return Err(TopologyAdapterError::DuplicateStableEdge);
            }
        }
        if profile.lanes.reverse > 0 {
            let id = route_edge_id_for_source(segment_id.value(), range.start(), range.end(), true);
            let mut reverse = forward;
            reverse.reverse();
            if paths.insert(id, reverse).is_some() {
                return Err(TopologyAdapterError::DuplicateStableEdge);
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
    let mm = (f64::from(map.tile_size_meters) * 1_000.0).round();
    if !mm.is_finite() || mm < 1.0 || mm > u64::MAX as f64 {
        return Err(TopologyAdapterError::InvalidTileSize);
    }
    let tile_mm = mm as u64;
    let topo = topology_plan(roads, geometry)?;
    let mut source: BTreeMap<RoadSegmentId, (RoadProfileId, &RoadPolyline)> = BTreeMap::new();
    for r in roads.segments() {
        source.insert(r.id(), (r.profile_id(), r.centerline()));
    }
    for r in geometry.segments() {
        source.insert(r.id(), (r.profile_id(), r.centerline()));
    }
    let catalog = RoadProfileCatalog::builtin();
    let mut result = Vec::new();
    let mut used = BTreeSet::new();
    let mut point_ids: BTreeMap<u64, (i64, i64)> = BTreeMap::new();
    let mut revision = Vec::new();
    for edge in topo.topology_edges() {
        let sid = edge.segment_id();
        let Some((pid, line)) = source.get(&sid).copied() else {
            return Err(TopologyAdapterError::MissingSegment(sid.value()));
        };
        let Some(profile) = catalog.get(pid) else {
            return Err(TopologyAdapterError::InvalidProfile(pid.0));
        };
        let range = edge.source_range();
        let q = arc_length(line, range.start(), range.end())?;
        let length = u32::try_from((u128::from(q) * u128::from(tile_mm)).div_ceil(256).max(1))
            .map_err(|_| TopologyAdapterError::LengthOverflow)?;
        let from = node_id(edge.start());
        let to = node_id(edge.end());
        for (id, p) in [(from, edge.start()), (to, edge.end())] {
            match point_ids.insert(id, (p.x(), p.y())) {
                Some(old) if old != (p.x(), p.y()) => {
                    return Err(TopologyAdapterError::StableIdCollision);
                }
                _ => {}
            }
        }
        let topo_id = topology_id(sid.value(), range.start(), range.end());
        let mask = road_access(profile);
        let speed = road_speed(profile.speed);
        let make = |reverse: bool, a: u64, b: u64| RouteEdge {
            id: RouteEdgeId(edge_id(sid.value(), range.start(), range.end(), reverse)),
            segment_id: sid.value(),
            topology_edge_id: topo_id,
            reverse,
            source_start: range.start(),
            source_end: range.end(),
            from: RouteNodeId(a),
            to: RouteNodeId(b),
            length_mm: length,
            speed_mmps: speed,
            access: mask,
        };
        if profile.lanes.forward > 0 {
            let e = make(false, from, to);
            if !used.insert(e.id) {
                return Err(TopologyAdapterError::DuplicateStableEdge);
            }
            revision.extend([
                e.id.0,
                e.from.0,
                e.to.0,
                u64::from(e.length_mm),
                u64::from(e.speed_mmps),
                u64::from(e.access.0),
            ]);
            result.push(e);
        }
        if profile.lanes.reverse > 0 {
            let e = make(true, to, from);
            if !used.insert(e.id) {
                return Err(TopologyAdapterError::DuplicateStableEdge);
            }
            revision.extend([
                e.id.0,
                e.from.0,
                e.to.0,
                u64::from(e.length_mm),
                u64::from(e.speed_mmps),
                u64::from(e.access.0),
            ]);
            result.push(e);
        }
    }
    RouteGraph::new(hash_words(&revision), result, policy).map_err(Into::into)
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
