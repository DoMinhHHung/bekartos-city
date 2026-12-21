//! Fixed-tick integration between authoritative road topology and the traffic core.
use std::collections::{BTreeMap, BTreeSet};

use bevy_ecs::prelude::{MessageReader, Res, ResMut, Resource};
use game_shared::{
    AppConfig, BuildingId, BuildingKind, BuildingSnapshot, ConstructionState, MapResource,
    RoadClass, RoadFootprintFrontage, RoadGeometryNetwork, RoadGraph, RoadGraphChanged, RoadNodeId,
    RoadPoint, RoadProfileCatalog, RoadSegmentId, RoadTopologyEdge, RoadTopologyPlan, TileCoord,
    TimeResource, ZoneKind,
};

use crate::{HighwayGatewayFlow, SimulationFixedSet, StarterScenario};

use super::traffic::demand::{demand_cadence_at, weighted_index};
use super::traffic::route::RouteLaneProfile;
use super::traffic::{
    ArmId, EdgeEndControl, IncidentEdge, JunctionControl, JunctionRoadKind, RoadAccessPoint,
    RouteEdgeId, SignalAspect, SignalController, SignalError, SignalTiming, TickRate, TrafficSim,
    VehicleClass, YieldState, authoritative_topology_plan, build_phases,
    build_route_graph_with_access_points, build_route_render_paths_with_access_points,
    classify_junction, detect_arms, merge_gap_clear, point_at_source_parameter,
    route_edge_id_for_source, route_node_id_for_point,
};

const SIGNAL_GREEN_MILLIS: u32 = 8_000;
const SIGNAL_AMBER_MILLIS: u32 = 3_000;
const SIGNAL_ALL_RED_MILLIS: u32 = 1_000;
const RAMP_MINIMUM_GAP_SECONDS: u64 = 3;

const MAX_ACTIVITY_BUILDINGS_SCANNED: usize = 1_024;
const MAX_ACTIVITY_ANCHORS: usize = 256;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum ActivityRole {
    Home,
    Workplace,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct ActivityAnchor {
    building_id: BuildingId,
    node: super::traffic::RouteNodeId,
    role: ActivityRole,
    weight: u16,
}

#[derive(Clone, Debug, Default)]
struct ActivityInputs {
    access_points: Vec<RoadAccessPoint>,
    anchors: Vec<ActivityAnchor>,
}

#[derive(Clone, Debug)]
struct JunctionRuntime {
    point: RoadPoint,
    control: JunctionControl,
    signal_arms: Vec<(ArmId, (i64, i64))>,
    incoming: Vec<(RouteEdgeId, ArmId, JunctionRoadKind)>,
    priority_edges: Vec<RouteEdgeId>,
    yielding_edges: Vec<RouteEdgeId>,
    signal: Option<SignalController>,
}

#[derive(Clone, Debug, Default)]
struct TrafficControlNetwork {
    junctions: Vec<JunctionRuntime>,
}

impl TrafficControlNetwork {
    fn build(
        topology: &RoadTopologyPlan,
        graph: &super::traffic::RouteGraph,
        tick_hz: u32,
    ) -> Result<Self, SignalError> {
        let catalog = RoadProfileCatalog::builtin();
        let mut edges_by_segment: BTreeMap<_, Vec<RoadTopologyEdge>> = BTreeMap::new();
        for edge in topology.topology_edges() {
            edges_by_segment
                .entry(edge.segment_id())
                .or_default()
                .push(*edge);
        }
        let mut route_edges_by_segment: BTreeMap<u64, Vec<_>> = BTreeMap::new();
        for edge in graph.edges() {
            route_edges_by_segment
                .entry(edge.segment_id)
                .or_default()
                .push(edge);
        }

        let mut junctions = Vec::with_capacity(topology.junctions().len());
        for junction in topology.junctions() {
            let point = junction.point();
            let mut incidents = Vec::new();
            let mut pending_incoming = Vec::new();
            let mut pending_approach = Vec::new();

            for incident in junction.incidents() {
                let Some(profile) = catalog.get(incident.profile_id()) else {
                    continue;
                };
                let kind = if profile.class != RoadClass::Highway {
                    JunctionRoadKind::Urban
                } else if incident.profile_id() == game_shared::profile_ids::HIGHWAY_ONE_WAY_RAMP {
                    JunctionRoadKind::HighwayRamp
                } else {
                    JunctionRoadKind::HighwayMainline
                };

                let Some(segment_edges) = edges_by_segment.get(&incident.segment_id()) else {
                    continue;
                };
                for edge in segment_edges.iter().filter(|edge| {
                    edge.source_range().start() == incident.source_parameter()
                        || edge.source_range().end() == incident.source_parameter()
                }) {
                    let at_start = edge.start() == point;
                    let at_end = edge.end() == point;
                    if !at_start && !at_end {
                        continue;
                    }
                    let other = if at_start { edge.end() } else { edge.start() };
                    let outward = (other.x() - point.x(), other.y() - point.y());
                    let inbound = if at_start {
                        profile.lanes.reverse > 0
                    } else {
                        profile.lanes.forward > 0
                    };
                    let outbound = if at_start {
                        profile.lanes.forward > 0
                    } else {
                        profile.lanes.reverse > 0
                    };
                    let range = edge.source_range();
                    let edge_key = route_edge_id_for_source(
                        edge.segment_id().value(),
                        range.start(),
                        range.end(),
                        false,
                    )
                    .0;
                    incidents.push(IncidentEdge {
                        edge_key,
                        owner: edge.segment_id().value(),
                        outward,
                        inbound,
                        outbound,
                        kind,
                    });

                    if inbound {
                        let reverse = at_start;
                        let junction_node = route_node_id_for_point(point);
                        if let Some(route_edges) =
                            route_edges_by_segment.get(&edge.segment_id().value())
                        {
                            for route_edge in route_edges.iter().copied().filter(|candidate| {
                                candidate.reverse == reverse
                                    && candidate.source_start >= range.start()
                                    && candidate.source_end <= range.end()
                            }) {
                                pending_approach.push((route_edge.id, kind));
                                if route_edge.to == junction_node {
                                    pending_incoming.push((edge_key, route_edge.id, kind));
                                }
                            }
                        }
                    }
                }
            }

            let arms = detect_arms(&incidents)?;
            let mut arm_by_edge = BTreeMap::new();
            for arm in &arms {
                for edge_key in &arm.edge_keys {
                    arm_by_edge.insert(*edge_key, arm.id);
                }
            }

            let mut incoming = Vec::with_capacity(pending_incoming.len());
            for (edge_key, route_edge, kind) in pending_incoming {
                if let Some(arm) = arm_by_edge.get(&edge_key).copied() {
                    incoming.push((route_edge, arm, kind));
                }
            }
            incoming.sort_by_key(|(edge, arm, _)| (*edge, *arm));

            let control = classify_junction(&arms);
            let signal = if control == JunctionControl::Signalized {
                let phases = build_phases(&arms)?;
                let timing = SignalTiming::from_millis(
                    SIGNAL_GREEN_MILLIS,
                    SIGNAL_AMBER_MILLIS,
                    SIGNAL_ALL_RED_MILLIS,
                    tick_hz,
                );
                let offset = route_node_id_for_point(point).0 as u32;
                SignalController::new(phases, timing, offset).ok()
            } else {
                None
            };

            let signal_arms = arms
                .iter()
                .filter(|arm| arm.has_inbound)
                .map(|arm| (arm.id, arm.outward))
                .collect();

            let mut priority_edges = Vec::new();
            let mut yielding_edges = Vec::new();
            match control {
                JunctionControl::HighwayPriority => {
                    for (edge, kind) in &pending_approach {
                        if *kind == JunctionRoadKind::HighwayMainline {
                            priority_edges.push(*edge);
                        }
                    }
                    for (edge, _, kind) in &incoming {
                        if *kind == JunctionRoadKind::HighwayRamp {
                            yielding_edges.push(*edge);
                        }
                    }
                }
                JunctionControl::RampTerminalYield => {
                    for (edge, kind) in &pending_approach {
                        if *kind == JunctionRoadKind::Urban {
                            priority_edges.push(*edge);
                        }
                    }
                    for (edge, _, kind) in &incoming {
                        if *kind == JunctionRoadKind::HighwayRamp {
                            yielding_edges.push(*edge);
                        }
                    }
                }
                _ => {}
            }
            priority_edges.sort();
            priority_edges.dedup();
            yielding_edges.sort();
            yielding_edges.dedup();

            junctions.push(JunctionRuntime {
                point,
                control,
                signal_arms,
                incoming,
                priority_edges,
                yielding_edges,
                signal,
            });
        }

        Ok(Self { junctions })
    }

    fn signal_snapshots(&self, tick: u64) -> Vec<TrafficJunctionSignalSnapshot> {
        self.junctions
            .iter()
            .filter(|junction| junction.control == JunctionControl::Signalized)
            .map(|junction| TrafficJunctionSignalSnapshot {
                point: junction.point,
                arms: junction
                    .signal_arms
                    .iter()
                    .map(|(id, outward)| TrafficSignalArmSnapshot {
                        id: *id,
                        outward: *outward,
                        aspect: junction
                            .signal
                            .as_ref()
                            .map_or(SignalAspect::Red, |signal| signal.aspect(*id, tick)),
                    })
                    .collect(),
            })
            .collect()
    }

    fn edge_controls(
        &self,
        simulation: &TrafficSim,
        tick_hz: u32,
    ) -> BTreeMap<RouteEdgeId, EdgeEndControl> {
        let mut controls = BTreeMap::new();
        let minimum_gap_ticks = RAMP_MINIMUM_GAP_SECONDS.saturating_mul(u64::from(tick_hz));

        for junction in &self.junctions {
            match junction.control {
                JunctionControl::Signalized => {
                    for (edge, arm, _) in &junction.incoming {
                        let aspect = junction
                            .signal
                            .as_ref()
                            .map_or(SignalAspect::Red, |signal| {
                                signal.aspect(*arm, simulation.tick())
                            });
                        controls.insert(*edge, EdgeEndControl::Signal(aspect));
                    }
                }
                JunctionControl::HighwayPriority | JunctionControl::RampTerminalYield => {
                    let nearest_eta =
                        nearest_priority_eta(simulation, &junction.priority_edges, tick_hz);
                    let blocked = junction.priority_edges.is_empty()
                        || !merge_gap_clear(nearest_eta, minimum_gap_ticks);
                    let state = if blocked {
                        YieldState::Blocked
                    } else {
                        YieldState::Clear
                    };
                    for edge in &junction.yielding_edges {
                        controls.insert(*edge, EdgeEndControl::Yield(state));
                    }
                }
                JunctionControl::Uncontrolled => {}
            }
        }

        controls
    }

    #[cfg(test)]
    fn signalized_count(&self) -> usize {
        self.junctions
            .iter()
            .filter(|junction| junction.control == JunctionControl::Signalized)
            .count()
    }

    #[cfg(test)]
    fn priority_count(&self) -> usize {
        self.junctions
            .iter()
            .filter(|junction| junction.control == JunctionControl::HighwayPriority)
            .count()
    }
}

fn profile_can_serve_activity(
    profile_id: game_shared::RoadProfileId,
    zone: ZoneKind,
    catalog: &RoadProfileCatalog,
) -> bool {
    catalog.get(profile_id).is_some_and(|profile| {
        profile.access.allows_private_vehicles && profile.access.frontage_zones.allows(zone)
    })
}

fn legacy_frontage_candidates(
    lot: TileCoord,
    zone: ZoneKind,
    roads: &RoadGraph,
    catalog: &RoadProfileCatalog,
) -> Vec<RoadAccessPoint> {
    let neighbors = [
        (
            lot.x.checked_sub(1).map(|x| TileCoord { x, y: lot.y }),
            true,
        ),
        (
            lot.x.checked_add(1).map(|x| TileCoord { x, y: lot.y }),
            true,
        ),
        (
            lot.y.checked_sub(1).map(|y| TileCoord { x: lot.x, y }),
            false,
        ),
        (
            lot.y.checked_add(1).map(|y| TileCoord { x: lot.x, y }),
            false,
        ),
    ];
    let mut candidates = BTreeSet::new();

    for (neighbor, expects_vertical) in neighbors {
        let Some(neighbor) = neighbor else {
            continue;
        };
        let Some(node) = roads.node(RoadNodeId(neighbor)) else {
            continue;
        };
        for edge_id in node.connected_edges() {
            let vertical = edge_id.start.0.x == edge_id.end.0.x;
            if vertical != expects_vertical {
                continue;
            }
            for (segment_id, source_range) in roads.edge_owners(*edge_id) {
                let Some(segment) = roads.segment(segment_id) else {
                    continue;
                };
                if !profile_can_serve_activity(segment.profile_id(), zone, catalog) {
                    continue;
                }
                let midpoint = u64::from(source_range.start())
                    + (u64::from(source_range.end()) - u64::from(source_range.start())) / 2;
                let Ok(source_parameter) = u32::try_from(midpoint) else {
                    continue;
                };
                if source_parameter == 0 || source_parameter == u32::MAX {
                    continue;
                }
                candidates.insert(RoadAccessPoint {
                    segment_id,
                    source_parameter,
                });
            }
        }
    }

    candidates.into_iter().collect()
}

fn geometry_frontage_index(
    geometry: &RoadGeometryNetwork,
) -> BTreeMap<TileCoord, Vec<RoadFootprintFrontage>> {
    geometry
        .frontage_tiles()
        .map(|(position, contacts)| (*position, contacts.to_vec()))
        .collect()
}

fn geometry_frontage_candidates(
    lot: TileCoord,
    zone: ZoneKind,
    frontage_index: &BTreeMap<TileCoord, Vec<RoadFootprintFrontage>>,
    catalog: &RoadProfileCatalog,
) -> Vec<RoadAccessPoint> {
    let mut candidates = BTreeSet::new();
    if let Some(frontage_contacts) = frontage_index.get(&lot) {
        for contact in frontage_contacts {
            if !contact.allows(zone)
                || !profile_can_serve_activity(contact.profile_id(), zone, catalog)
                || contact.source_parameter() == 0
                || contact.source_parameter() == u32::MAX
            {
                continue;
            }
            candidates.insert(RoadAccessPoint {
                segment_id: contact.segment_id(),
                source_parameter: contact.source_parameter(),
            });
        }
    }
    candidates.into_iter().collect()
}

fn segment_centerline<'a>(
    segment_id: RoadSegmentId,
    roads: &'a RoadGraph,
    geometry: &'a RoadGeometryNetwork,
) -> Option<&'a game_shared::RoadPolyline> {
    geometry
        .segment(segment_id)
        .map(|segment| segment.centerline())
        .or_else(|| {
            roads
                .segment(segment_id)
                .map(|segment| segment.centerline())
        })
}

fn collect_activity_inputs(
    buildings: &BuildingSnapshot,
    roads: &RoadGraph,
    geometry: &RoadGeometryNetwork,
) -> ActivityInputs {
    let catalog = RoadProfileCatalog::builtin();
    let frontage_index = geometry_frontage_index(geometry);
    let mut inputs = ActivityInputs::default();

    for record in buildings.iter().take(MAX_ACTIVITY_BUILDINGS_SCANNED) {
        if record.state.construction != ConstructionState::Complete
            || inputs.anchors.len() >= MAX_ACTIVITY_ANCHORS
        {
            continue;
        }
        let role = match record.state.kind {
            BuildingKind::Residential if record.state.residents > 0 => ActivityRole::Home,
            BuildingKind::Commercial | BuildingKind::Industrial if record.state.jobs > 0 => {
                ActivityRole::Workplace
            }
            _ => continue,
        };
        let Some(zone) = record.state.kind.required_zone() else {
            continue;
        };

        let lot = record.lot.tile();
        let mut candidates = geometry_frontage_candidates(lot, zone, &frontage_index, &catalog);
        candidates.extend(legacy_frontage_candidates(lot, zone, roads, &catalog));
        candidates.sort();
        candidates.dedup();

        for candidate in candidates {
            let Some(centerline) = segment_centerline(candidate.segment_id, roads, geometry) else {
                continue;
            };
            let Ok(point) = point_at_source_parameter(centerline, candidate.source_parameter)
            else {
                continue;
            };
            inputs.access_points.push(candidate);
            let population = match role {
                ActivityRole::Home => record.state.residents,
                ActivityRole::Workplace => record.state.jobs,
            };
            inputs.anchors.push(ActivityAnchor {
                building_id: record.id,
                node: route_node_id_for_point(point),
                role,
                weight: u16::try_from(population.clamp(1, 100)).unwrap_or(100),
            });
            break;
        }
    }

    inputs.access_points.sort();
    inputs.access_points.dedup();
    inputs.anchors.sort_by_key(|anchor| anchor.building_id);
    inputs
}

fn retain_connected_activity_anchors(
    anchors: Vec<ActivityAnchor>,
    graph: &super::traffic::RouteGraph,
) -> Vec<ActivityAnchor> {
    anchors
        .into_iter()
        .filter(|anchor| graph.has_node(anchor.node))
        .collect()
}

fn spawn_activity_trip(
    simulation: &mut TrafficSim,
    anchors: &[ActivityAnchor],
    scenario: Option<&StarterScenario>,
    sequence: &mut u64,
    tick_hz: u32,
    game_seconds: f64,
) {
    let cadence = demand_cadence_at(game_seconds);
    let interval = cadence
        .activity_interval_seconds
        .saturating_mul(u64::from(tick_hz));
    if interval == 0 || !simulation.tick().is_multiple_of(interval) {
        return;
    }

    let homes: Vec<_> = anchors
        .iter()
        .filter(|anchor| anchor.role == ActivityRole::Home)
        .collect();
    let workplaces: Vec<_> = anchors
        .iter()
        .filter(|anchor| anchor.role == ActivityRole::Workplace)
        .collect();
    let leaving: Vec<_> = scenario
        .into_iter()
        .flat_map(|scenario| scenario.gateways.iter())
        .filter(|gateway| gateway.flow == HighwayGatewayFlow::LeavingMap)
        .map(|gateway| route_node_id_for_point(gateway.point))
        .collect();
    let entering: Vec<_> = scenario
        .into_iter()
        .flat_map(|scenario| scenario.gateways.iter())
        .filter(|gateway| gateway.flow == HighwayGatewayFlow::EnteringMap)
        .map(|gateway| route_node_id_for_point(gateway.point))
        .collect();

    let current = *sequence;
    let home_weights: Vec<_> = homes.iter().map(|anchor| anchor.weight).collect();
    let workplace_weights: Vec<_> = workplaces.iter().map(|anchor| anchor.weight).collect();
    let home_node = weighted_index(&home_weights, current)
        .and_then(|index| homes.get(index).map(|anchor| anchor.node));
    let workplace_ticket = current
        .wrapping_mul(0x9e3779b97f4a7c15)
        .wrapping_add(0xd1b54a32d192ed03);
    let workplace_node = weighted_index(&workplace_weights, workplace_ticket)
        .and_then(|index| workplaces.get(index).map(|anchor| anchor.node));
    let trip = match (home_node, workplace_node) {
        (Some(home), Some(workplace)) => match cadence.commute_direction {
            super::traffic::demand::CommuteDirection::HomeToWork => (home, workplace),
            super::traffic::demand::CommuteDirection::WorkToHome => (workplace, home),
            super::traffic::demand::CommuteDirection::Balanced => {
                if current.is_multiple_of(2) {
                    (home, workplace)
                } else {
                    (workplace, home)
                }
            }
        },
        (Some(home), None) if !leaving.is_empty() => {
            let target = leaving[usize::try_from(current % leaving.len() as u64).unwrap_or(0)];
            (home, target)
        }
        (None, Some(workplace)) if !entering.is_empty() => {
            let source = entering[usize::try_from(current % entering.len() as u64).unwrap_or(0)];
            (source, workplace)
        }
        _ => return,
    };

    *sequence = (*sequence).saturating_add(1);
    if trip.0 != trip.1 {
        // A disconnected or access-restricted destination creates no vehicle.
        let _ = simulation.spawn(VehicleClass::PrivateCar, trip.0, trip.1);
    }
}

fn nearest_priority_eta(
    simulation: &TrafficSim,
    priority_edges: &[RouteEdgeId],
    tick_hz: u32,
) -> Option<u64> {
    let mut nearest = None;
    for edge_id in priority_edges {
        let Some(edge) = simulation.graph().edge(*edge_id) else {
            continue;
        };
        let edge_length_um = i64::from(edge.length_mm).saturating_mul(1_000);
        for vehicle in simulation
            .vehicles()
            .filter(|vehicle| vehicle.current_edge() == Some(*edge_id))
        {
            let remaining_um = edge_length_um.saturating_sub(vehicle.position_um).max(0);
            let eta = if vehicle.speed_mmps == 0 {
                (remaining_um <= 10_000_000).then_some(0)
            } else {
                let numerator = u128::try_from(remaining_um)
                    .unwrap_or(0)
                    .saturating_mul(u128::from(tick_hz));
                let denominator = u128::from(vehicle.speed_mmps).saturating_mul(1_000);
                Some(u64::try_from(numerator.div_ceil(denominator)).unwrap_or(u64::MAX))
            };
            if let Some(eta) = eta {
                nearest = Some(nearest.map_or(eta, |current: u64| current.min(eta)));
            }
        }
    }
    nearest
}

/// One inbound approach signal aspect at a fixed simulation tick.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct TrafficSignalArmSnapshot {
    pub id: ArmId,
    pub outward: (i64, i64),
    pub aspect: SignalAspect,
}

/// Presentation snapshot for an authoritative signalized junction.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct TrafficJunctionSignalSnapshot {
    pub point: RoadPoint,
    pub arms: Vec<TrafficSignalArmSnapshot>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
struct TrafficRenderPath {
    points: Vec<RoadPoint>,
    cumulative_quanta: Vec<u64>,
    total_quanta: u64,
}

impl TrafficRenderPath {
    fn new(points: Vec<RoadPoint>) -> Option<Self> {
        if points.len() < 2 {
            return None;
        }
        let mut cumulative_quanta = Vec::with_capacity(points.len());
        cumulative_quanta.push(0_u64);
        let mut total = 0_u64;
        for pair in points.windows(2) {
            let dx = i128::from(pair[1].x()) - i128::from(pair[0].x());
            let dy = i128::from(pair[1].y()) - i128::from(pair[0].y());
            let squared = u128::try_from(dx * dx + dy * dy).ok()?;
            let floor = integer_sqrt(squared);
            let length = if floor * floor == squared {
                floor
            } else {
                floor.checked_add(1)?
            };
            if length == 0 {
                return None;
            }
            total = total.checked_add(u64::try_from(length).ok()?)?;
            cumulative_quanta.push(total);
        }
        (total > 0).then_some(Self {
            points,
            cumulative_quanta,
            total_quanta: total,
        })
    }

    fn sample(
        &self,
        position_um: i64,
        vehicle_length_mm: u32,
        edge_length_mm: u32,
    ) -> Option<(RoadPoint, (i64, i64))> {
        let edge_length_um = u128::from(edge_length_mm).checked_mul(1_000)?;
        if edge_length_um == 0 {
            return None;
        }
        let center_um = position_um
            .saturating_sub(i64::from(vehicle_length_mm).saturating_mul(500))
            .max(0) as u128;
        let center_um = center_um.min(edge_length_um);
        let distance = u128::from(self.total_quanta)
            .checked_mul(center_um)?
            .div_ceil(edge_length_um)
            .min(u128::from(self.total_quanta));
        let distance = u64::try_from(distance).ok()?;

        let index = self
            .cumulative_quanta
            .partition_point(|value| *value <= distance)
            .saturating_sub(1)
            .min(self.points.len() - 2);
        let start_distance = self.cumulative_quanta[index];
        let end_distance = self.cumulative_quanta[index + 1];
        let span = i128::from(end_distance - start_distance);
        if span <= 0 {
            return None;
        }
        let local = i128::from(distance.saturating_sub(start_distance));
        let start = self.points[index];
        let end = self.points[index + 1];
        let dx = end.x().checked_sub(start.x())?;
        let dy = end.y().checked_sub(start.y())?;
        let x = i64::try_from(i128::from(start.x()) + i128::from(dx) * local / span).ok()?;
        let y = i64::try_from(i128::from(start.y()) + i128::from(dy) * local / span).ok()?;
        let point = RoadPoint::new(x, y).ok()?;
        Some((point, (dx, dy)))
    }
}

fn integer_sqrt(value: u128) -> u128 {
    if value < 2 {
        return value;
    }
    let mut x = value;
    let mut y = x.div_ceil(2);
    while y < x {
        x = y;
        y = (x + value / x) / 2;
    }
    x
}

fn rounded_division(numerator: i128, denominator: i128) -> Option<i128> {
    if denominator <= 0 {
        return None;
    }
    let magnitude = numerator.checked_abs()?;
    let rounded = magnitude.checked_add(denominator / 2)?.checked_div(denominator)?;
    if numerator < 0 {
        rounded.checked_neg()
    } else {
        Some(rounded)
    }
}

fn offset_road_point_for_lane(
    point: RoadPoint,
    tangent: (i64, i64),
    profile: RouteLaneProfile,
    lane_index: u8,
    tile_size_meters: f32,
) -> Option<RoadPoint> {
    let lateral_offset_mm = profile.lateral_offset_mm(lane_index)?;
    if lateral_offset_mm == 0 {
        return Some(point);
    }
    let tile_size_mm = (f64::from(tile_size_meters) * 1_000.0).round();
    if !tile_size_mm.is_finite() || tile_size_mm < 1.0 || tile_size_mm > i128::MAX as f64 {
        return None;
    }
    let tile_size_mm = tile_size_mm as i128;
    let offset_quanta = rounded_division(
        i128::from(lateral_offset_mm).checked_mul(256)?,
        tile_size_mm,
    )?;
    let dx = i128::from(tangent.0);
    let dy = i128::from(tangent.1);
    let squared = dx.checked_mul(dx)?.checked_add(dy.checked_mul(dy)?)?;
    let tangent_length = integer_sqrt(u128::try_from(squared).ok()?);
    if tangent_length == 0 {
        return None;
    }
    let tangent_length = i128::try_from(tangent_length).ok()?;
    let offset_x = rounded_division(dy.checked_mul(offset_quanta)?, tangent_length)?;
    let offset_y = rounded_division(dx.checked_neg()?.checked_mul(offset_quanta)?, tangent_length)?;
    let x = i64::try_from(i128::from(point.x()).checked_add(offset_x)?).ok()?;
    let y = i64::try_from(i128::from(point.y()).checked_add(offset_y)?).ok()?;
    RoadPoint::new(x, y).ok()
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct TrafficVehicleRenderSnapshot {
    pub id: super::traffic::VehicleId,
    pub class: VehicleClass,
    pub position: RoadPoint,
    pub direction: (i64, i64),
    pub lane_index: u8,
    pub speed_mmps: u32,
}

fn build_vehicle_render_snapshots(
    simulation: &TrafficSim,
    render_paths: &BTreeMap<RouteEdgeId, TrafficRenderPath>,
    tile_size_meters: f32,
) -> Vec<TrafficVehicleRenderSnapshot> {
    simulation
        .vehicles()
        .filter_map(|vehicle| {
            let edge_id = vehicle.current_edge()?;
            let edge = simulation.graph().edge(edge_id)?;
            let path = render_paths.get(&edge_id)?;
            let (centerline_position, direction) = path.sample(
                vehicle.position_um,
                vehicle.class.length_mm(),
                edge.length_mm,
            )?;
            let lane_profile = simulation.graph().lane_profile(edge_id)?;
            let position = offset_road_point_for_lane(
                centerline_position,
                direction,
                *lane_profile,
                vehicle.lane_index,
                tile_size_meters,
            )?;
            Some(TrafficVehicleRenderSnapshot {
                id: vehicle.id,
                class: vehicle.class,
                position,
                direction,
                lane_index: vehicle.lane_index,
                speed_mmps: vehicle.speed_mmps,
            })
        })
        .collect()
}

/// Simulation-owned runtime state. Client entities are never authoritative.
#[derive(Resource, Debug, Default)]
pub struct TrafficRuntime {
    simulation: Option<TrafficSim>,
    controls: TrafficControlNetwork,
    signal_snapshots: Vec<TrafficJunctionSignalSnapshot>,
    render_paths: BTreeMap<RouteEdgeId, TrafficRenderPath>,
    vehicle_snapshots: Vec<TrafficVehicleRenderSnapshot>,
    previous_vehicle_snapshots: Vec<TrafficVehicleRenderSnapshot>,
    building_snapshot_revision: Option<u64>,
    activity_anchors: Vec<ActivityAnchor>,
    activity_spawn_sequence: u64,
    gateway_spawn_sequence: u64,
    last_error: Option<String>,
}

impl TrafficRuntime {
    pub fn simulation(&self) -> Option<&TrafficSim> {
        self.simulation.as_ref()
    }

    pub fn last_error(&self) -> Option<&str> {
        self.last_error.as_deref()
    }

    /// Signal states used by the authoritative traffic step at its current tick.
    pub fn signal_snapshots(&self) -> &[TrafficJunctionSignalSnapshot] {
        &self.signal_snapshots
    }

    /// Presentation-only vehicle poses sampled from authoritative fixed-tick state.
    pub fn vehicle_snapshots(&self) -> &[TrafficVehicleRenderSnapshot] {
        &self.vehicle_snapshots
    }

    /// Previous fixed-tick vehicle poses for presentation interpolation.
    pub fn previous_vehicle_snapshots(&self) -> &[TrafficVehicleRenderSnapshot] {
        &self.previous_vehicle_snapshots
    }

    /// Number of completed, occupied buildings attached to a valid private-vehicle road frontage.
    pub fn activity_anchor_count(&self) -> usize {
        self.activity_anchors.len()
    }
}

pub(crate) fn install_traffic_runtime(app: &mut bevy_app::App) {
    use bevy_ecs::schedule::IntoScheduleConfigs;

    app.init_resource::<TrafficRuntime>().add_systems(
        bevy_app::FixedUpdate,
        advance_traffic
            .after(SimulationFixedSet::ApplyCommands)
            .after(super::publish_building_snapshot)
            .before(SimulationFixedSet::AdvanceClock),
    );
}

#[allow(clippy::too_many_arguments)]
fn advance_traffic(
    mut road_changes: MessageReader<RoadGraphChanged>,
    map: Res<MapResource>,
    roads: Res<RoadGraph>,
    geometry: Res<RoadGeometryNetwork>,
    config: Res<AppConfig>,
    game_time: Res<TimeResource>,
    scenario: Option<Res<StarterScenario>>,
    buildings: Res<BuildingSnapshot>,
    mut runtime: ResMut<TrafficRuntime>,
) {
    let topology_changed = road_changes.read().count() != 0;
    let tick_hz = config
        .effective_simulation_tick_hz()
        .round()
        .clamp(1.0, 1_000.0) as u32;

    let tile_size_meters = map.tile_size_meters;
    let building_snapshot_changed = runtime.building_snapshot_revision != Some(buildings.revision);
    if runtime.simulation.is_none() || topology_changed || building_snapshot_changed {
        let activity_inputs = collect_activity_inputs(&buildings, &roads, &geometry);
        let graph = match build_route_graph_with_access_points(
            &map,
            &roads,
            &geometry,
            Default::default(),
            &activity_inputs.access_points,
        ) {
            Ok(graph) => graph,
            Err(error) => {
                runtime.last_error = Some(format!("route graph rebuild failed: {error:?}"));
                return;
            }
        };
        let topology = match authoritative_topology_plan(&roads, &geometry) {
            Ok(topology) => topology,
            Err(error) => {
                runtime.last_error = Some(format!("traffic topology rebuild failed: {error:?}"));
                return;
            }
        };
        let render_points = match build_route_render_paths_with_access_points(
            &topology,
            &roads,
            &geometry,
            &activity_inputs.access_points,
        ) {
            Ok(paths) => paths,
            Err(error) => {
                runtime.last_error = Some(format!("vehicle render path build failed: {error:?}"));
                return;
            }
        };
        if render_points.len() != graph.edges().len() {
            runtime.last_error = Some(format!(
                "vehicle render path count mismatch: {} paths for {} route edges",
                render_points.len(),
                graph.edges().len()
            ));
            return;
        }
        let render_paths: Option<BTreeMap<_, _>> = render_points
            .into_iter()
            .map(|(id, points)| TrafficRenderPath::new(points).map(|path| (id, path)))
            .collect();
        let Some(render_paths) = render_paths else {
            runtime.last_error = Some("invalid or degenerate vehicle render path".to_owned());
            return;
        };
        let control_network = match TrafficControlNetwork::build(&topology, &graph, tick_hz) {
            Ok(network) => network,
            Err(error) => {
                runtime.last_error = Some(format!("junction control rebuild failed: {error:?}"));
                return;
            }
        };

        if let Some(simulation) = runtime.simulation.as_mut() {
            simulation.replace_graph(graph);
        } else if let Some(rate) = TickRate::new(tick_hz) {
            runtime.simulation = Some(TrafficSim::new(graph, rate));
        } else {
            runtime.last_error = Some("invalid traffic tick rate".to_owned());
            return;
        }
        runtime.controls = control_network;
        runtime.render_paths = render_paths;
        if let Some(simulation) = runtime.simulation.as_ref() {
            runtime.activity_anchors =
                retain_connected_activity_anchors(activity_inputs.anchors, simulation.graph());
        } else {
            runtime.activity_anchors.clear();
        }
        runtime.building_snapshot_revision = Some(buildings.revision);
        let signal_tick = runtime.simulation.as_ref().map_or(0, TrafficSim::tick);
        runtime.signal_snapshots = runtime.controls.signal_snapshots(signal_tick);
        runtime.vehicle_snapshots = runtime
            .simulation
            .as_ref()
            .map(|simulation| {
                build_vehicle_render_snapshots(simulation, &runtime.render_paths, tile_size_meters)
            })
            .unwrap_or_default();
        runtime.previous_vehicle_snapshots = runtime.vehicle_snapshots.clone();
        runtime.last_error = None;
    }

    if game_time.paused || !config.has_valid_simulation_tick_hz() {
        runtime.previous_vehicle_snapshots = runtime.vehicle_snapshots.clone();
        return;
    }

    let runtime = &mut *runtime;
    let (
        simulation_slot,
        control_network,
        gateway_spawn_sequence,
        activity_spawn_sequence,
        activity_anchors,
        signal_snapshots,
        render_paths,
        vehicle_snapshots,
        previous_vehicle_snapshots,
    ) = (
        &mut runtime.simulation,
        &runtime.controls,
        &mut runtime.gateway_spawn_sequence,
        &mut runtime.activity_spawn_sequence,
        &runtime.activity_anchors,
        &mut runtime.signal_snapshots,
        &runtime.render_paths,
        &mut runtime.vehicle_snapshots,
        &mut runtime.previous_vehicle_snapshots,
    );
    let Some(simulation) = simulation_slot.as_mut() else {
        return;
    };
    *previous_vehicle_snapshots = vehicle_snapshots.clone();
    let game_seconds = game_time.game_seconds;
    let controls = control_network.edge_controls(simulation, tick_hz);
    simulation.step(&|edge| controls.get(&edge).copied().unwrap_or(EdgeEndControl::Free));
    *signal_snapshots = control_network.signal_snapshots(simulation.tick());

    if let Some(scenario) = scenario.as_deref() {
        spawn_gateway_trip(
            simulation,
            scenario,
            gateway_spawn_sequence,
            tick_hz,
            game_seconds,
        );
    }
    spawn_activity_trip(
        simulation,
        activity_anchors,
        scenario.as_deref(),
        activity_spawn_sequence,
        tick_hz,
        game_seconds,
    );
    *vehicle_snapshots = build_vehicle_render_snapshots(simulation, render_paths, tile_size_meters);
}

fn spawn_gateway_trip(
    simulation: &mut TrafficSim,
    scenario: &StarterScenario,
    sequence: &mut u64,
    tick_hz: u32,
    game_seconds: f64,
) {
    let cadence = demand_cadence_at(game_seconds);
    let interval = cadence
        .gateway_interval_seconds
        .saturating_mul(u64::from(tick_hz));
    if interval == 0 || !simulation.tick().is_multiple_of(interval) {
        return;
    }

    let entering: Vec<_> = scenario
        .gateways
        .iter()
        .filter(|gateway| gateway.flow == HighwayGatewayFlow::EnteringMap)
        .collect();
    let leaving: Vec<_> = scenario
        .gateways
        .iter()
        .filter(|gateway| gateway.flow == HighwayGatewayFlow::LeavingMap)
        .collect();
    if entering.is_empty() || leaving.is_empty() {
        return;
    }

    let current = *sequence;
    *sequence = (*sequence).saturating_add(1);
    let classes = [
        VehicleClass::PrivateCar,
        VehicleClass::PrivateCar,
        VehicleClass::Service,
        VehicleClass::Bus,
    ];
    let class_count = u64::try_from(classes.len()).unwrap_or(1);
    let source_count = u64::try_from(entering.len()).unwrap_or(1);
    let target_count = u64::try_from(leaving.len()).unwrap_or(1);
    let class_index = usize::try_from(current % class_count).unwrap_or(0);
    let source_offset = usize::try_from(current % source_count).unwrap_or(0);
    let target_offset = usize::try_from((current / source_count) % target_count).unwrap_or(0);
    let class = classes[class_index];
    let attempts = entering.len().saturating_mul(leaving.len());

    for attempt in 0..attempts {
        let source = entering[(source_offset + attempt) % entering.len()];
        let target = leaving[(target_offset + attempt / entering.len()) % leaving.len()];
        let from = route_node_id_for_point(source.point);
        let to = route_node_id_for_point(target.point);
        if from != to && simulation.spawn(class, from, to).is_ok() {
            break;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use bevy_app::App;
    use bevy_time::TimePlugin;
    use game_shared::AppConfig;

    use crate::{SimulationPlugin, StarterScenarioPlugin};

    fn test_road_map(segments: &[(TileCoord, TileCoord)]) -> (MapResource, RoadGraph) {
        let mut map = MapResource::from_config(&AppConfig {
            map_width_tiles: 24,
            map_height_tiles: 24,
            infinite_world: false,
            ..AppConfig::default()
        });
        let mut roads = RoadGraph::default();
        for (start, end) in segments {
            let plan = roads
                .plan_profile_segment(
                    &map,
                    *start,
                    *end,
                    game_shared::profile_ids::SMALL_TWO_LANE_TWO_WAY,
                )
                .unwrap();
            roads.apply_segment(&mut map, plan).unwrap();
        }
        (map, roads)
    }

    fn test_building_record(
        id: u64,
        lot: TileCoord,
        kind: BuildingKind,
        residents: u32,
        jobs: u32,
        construction: ConstructionState,
    ) -> game_shared::BuildingRecord {
        game_shared::BuildingRecord {
            id: BuildingId::new(id).unwrap(),
            lot: game_shared::LotId::from_tile(lot),
            state: game_shared::BuildingState {
                kind,
                level: game_shared::BuildingLevel::MIN,
                capacity: 24,
                residents,
                jobs,
                construction,
            },
            removal_policy: game_shared::RemovalPolicy::default(),
        }
    }

    #[test]
    fn only_complete_occupied_buildings_with_road_frontage_create_activity_anchors() {
        let (map, roads) = test_road_map(&[(TileCoord { x: 4, y: 8 }, TileCoord { x: 20, y: 8 })]);
        let geometry = RoadGeometryNetwork::default();
        let mut buildings = BuildingSnapshot::default();
        buildings.replace([
            test_building_record(
                1,
                TileCoord { x: 7, y: 9 },
                BuildingKind::Residential,
                5,
                0,
                ConstructionState::Complete,
            ),
            test_building_record(
                2,
                TileCoord { x: 15, y: 9 },
                BuildingKind::Commercial,
                0,
                8,
                ConstructionState::Complete,
            ),
            test_building_record(
                3,
                TileCoord { x: 11, y: 9 },
                BuildingKind::Residential,
                0,
                0,
                ConstructionState::Complete,
            ),
            test_building_record(
                4,
                TileCoord { x: 19, y: 9 },
                BuildingKind::Commercial,
                0,
                0,
                ConstructionState::Underway {
                    progress: 0,
                    required: std::num::NonZeroU32::new(100).unwrap(),
                },
            ),
        ]);

        let inputs = collect_activity_inputs(&buildings, &roads, &geometry);
        assert_eq!(inputs.anchors.len(), 2);
        assert_eq!(inputs.access_points.len(), 2);
        let weights: BTreeMap<_, _> = inputs
            .anchors
            .iter()
            .map(|anchor| (anchor.building_id.get(), anchor.weight))
            .collect();
        assert_eq!(weights.get(&1), Some(&5));
        assert_eq!(weights.get(&2), Some(&8));
        assert_eq!(
            inputs
                .anchors
                .iter()
                .filter(|anchor| anchor.role == ActivityRole::Home)
                .count(),
            1
        );
        assert_eq!(
            inputs
                .anchors
                .iter()
                .filter(|anchor| anchor.role == ActivityRole::Workplace)
                .count(),
            1
        );

        let _ = map;
    }

    #[test]
    fn connected_home_and_workplace_frontages_create_a_real_route_and_trip() {
        let (map, roads) = test_road_map(&[(TileCoord { x: 4, y: 8 }, TileCoord { x: 20, y: 8 })]);
        let geometry = RoadGeometryNetwork::default();
        let mut buildings = BuildingSnapshot::default();
        buildings.replace([
            test_building_record(
                1,
                TileCoord { x: 7, y: 9 },
                BuildingKind::Residential,
                5,
                0,
                ConstructionState::Complete,
            ),
            test_building_record(
                2,
                TileCoord { x: 15, y: 9 },
                BuildingKind::Commercial,
                0,
                8,
                ConstructionState::Complete,
            ),
        ]);
        let inputs = collect_activity_inputs(&buildings, &roads, &geometry);
        let graph = build_route_graph_with_access_points(
            &map,
            &roads,
            &geometry,
            Default::default(),
            &inputs.access_points,
        )
        .unwrap();
        let anchors = retain_connected_activity_anchors(inputs.anchors, &graph);
        let home = anchors
            .iter()
            .find(|anchor| anchor.role == ActivityRole::Home)
            .unwrap();
        let work = anchors
            .iter()
            .find(|anchor| anchor.role == ActivityRole::Workplace)
            .unwrap();
        assert!(graph.shortest_route(home.node, work.node).is_ok());

        let render_paths = build_route_render_paths_with_access_points(
            &authoritative_topology_plan(&roads, &geometry).unwrap(),
            &roads,
            &geometry,
            &inputs.access_points,
        )
        .unwrap();
        assert_eq!(render_paths.len(), graph.edges().len());

        let mut morning_simulation = TrafficSim::new(graph.clone(), TickRate::new(20).unwrap());
        let mut morning_sequence = 0;
        spawn_activity_trip(
            &mut morning_simulation,
            &anchors,
            None,
            &mut morning_sequence,
            20,
            6.0 * 3_600.0,
        );
        let morning_vehicle = morning_simulation.vehicles().next().unwrap();
        assert_eq!(morning_vehicle.destination, work.node);
        assert_eq!(morning_sequence, 1);

        let mut evening_simulation = TrafficSim::new(graph, TickRate::new(20).unwrap());
        let mut evening_sequence = 0;
        spawn_activity_trip(
            &mut evening_simulation,
            &anchors,
            None,
            &mut evening_sequence,
            20,
            17.0 * 3_600.0,
        );
        let evening_vehicle = evening_simulation.vehicles().next().unwrap();
        assert_eq!(evening_vehicle.destination, home.node);
        assert_eq!(evening_sequence, 1);
    }

    #[test]
    fn simulation_plugin_rebuilds_access_graph_when_buildings_change_and_spawns_commutes() {
        let map_config = AppConfig {
            map_width_tiles: 24,
            map_height_tiles: 24,
            infinite_world: false,
            ..AppConfig::default()
        };
        let app_config = AppConfig {
            simulation_tick_hz: 1.0,
            ..AppConfig::default()
        };
        let mut map = MapResource::from_config(&map_config);
        let mut roads = RoadGraph::default();
        let plan = roads
            .plan_profile_segment(
                &map,
                TileCoord { x: 4, y: 8 },
                TileCoord { x: 20, y: 8 },
                game_shared::profile_ids::SMALL_TWO_LANE_TWO_WAY,
            )
            .unwrap();
        roads.apply_segment(&mut map, plan).unwrap();

        let mut buildings = BuildingSnapshot::default();
        buildings.replace([
            test_building_record(
                1,
                TileCoord { x: 7, y: 9 },
                BuildingKind::Residential,
                5,
                0,
                ConstructionState::Complete,
            ),
            test_building_record(
                2,
                TileCoord { x: 15, y: 9 },
                BuildingKind::Commercial,
                0,
                8,
                ConstructionState::Complete,
            ),
        ]);

        let mut app = App::new();
        app.add_plugins(TimePlugin);
        app.insert_resource(app_config);
        app.insert_resource(map);
        app.insert_resource(roads);
        app.insert_resource(RoadGeometryNetwork::default());
        app.insert_resource(buildings);
        app.add_plugins(SimulationPlugin);
        app.update();

        for _ in 0..12 {
            app.world_mut().run_schedule(bevy_app::FixedUpdate);
        }

        let runtime = app.world().resource::<TrafficRuntime>();
        assert_eq!(runtime.activity_anchor_count(), 2);
        let simulation = runtime.simulation().unwrap();
        assert_eq!(simulation.tick(), 12);
        assert_eq!(simulation.vehicle_count(), 1);
    }

    #[test]
    fn disconnected_home_and_workplace_frontages_do_not_spawn_traffic() {
        let (map, roads) = test_road_map(&[
            (TileCoord { x: 4, y: 8 }, TileCoord { x: 8, y: 8 }),
            (TileCoord { x: 14, y: 8 }, TileCoord { x: 18, y: 8 }),
        ]);
        let geometry = RoadGeometryNetwork::default();
        let mut buildings = BuildingSnapshot::default();
        buildings.replace([
            test_building_record(
                1,
                TileCoord { x: 6, y: 9 },
                BuildingKind::Residential,
                5,
                0,
                ConstructionState::Complete,
            ),
            test_building_record(
                2,
                TileCoord { x: 16, y: 9 },
                BuildingKind::Commercial,
                0,
                8,
                ConstructionState::Complete,
            ),
        ]);
        let inputs = collect_activity_inputs(&buildings, &roads, &geometry);
        assert_eq!(inputs.anchors.len(), 2);
        let graph = build_route_graph_with_access_points(
            &map,
            &roads,
            &geometry,
            Default::default(),
            &inputs.access_points,
        )
        .unwrap();
        let anchors = retain_connected_activity_anchors(inputs.anchors, &graph);
        let home = anchors
            .iter()
            .find(|anchor| anchor.role == ActivityRole::Home)
            .unwrap();
        let work = anchors
            .iter()
            .find(|anchor| anchor.role == ActivityRole::Workplace)
            .unwrap();
        assert_eq!(
            graph.shortest_route(home.node, work.node),
            Err(super::super::traffic::RouteError::NoRoute)
        );

        let mut simulation = TrafficSim::new(graph, TickRate::new(20).unwrap());
        let mut sequence = 0;
        spawn_activity_trip(&mut simulation, &anchors, None, &mut sequence, 20, 0.0);
        assert_eq!(simulation.vehicle_count(), 0);
        assert_eq!(sequence, 1);
    }

    #[test]
    fn fixed_tick_runtime_spawns_vehicles_from_starter_gateways() {
        let mut app = App::new();
        app.add_plugins((TimePlugin, SimulationPlugin, StarterScenarioPlugin));
        app.update();

        for _ in 0..120 {
            app.world_mut().run_schedule(bevy_app::FixedUpdate);
        }

        let runtime = app.world().resource::<TrafficRuntime>();
        let simulation = runtime
            .simulation()
            .expect("fixed-tick runtime should initialize its route graph");
        assert!(simulation.tick() >= 120);
        assert!(
            simulation.vehicle_count() > 0,
            "reachable starter gateways should produce deterministic traffic"
        );
        assert!(simulation.vehicle_count() <= super::super::traffic::MAX_TRAFFIC_VEHICLES);
        assert!(
            simulation
                .vehicles()
                .all(|vehicle| !vehicle.route.is_empty())
        );
        assert_eq!(
            runtime.vehicle_snapshots().len(),
            simulation.vehicle_count()
        );
        assert!(
            runtime
                .vehicle_snapshots()
                .iter()
                .all(|snapshot| snapshot.direction != (0, 0))
        );
    }

    #[test]
    fn invalid_tick_rate_freezes_traffic_with_the_simulation_clock() {
        let mut app = App::new();
        app.insert_resource(AppConfig {
            simulation_tick_hz: 0.0,
            ..AppConfig::default()
        });
        app.add_plugins((TimePlugin, SimulationPlugin, StarterScenarioPlugin));
        app.update();

        for _ in 0..8 {
            app.world_mut().run_schedule(bevy_app::FixedUpdate);
        }

        let runtime = app.world().resource::<TrafficRuntime>();
        assert_eq!(runtime.simulation().map(TrafficSim::tick), Some(0));
        assert_eq!(app.world().resource::<TimeResource>().tick, 0);
    }

    #[test]
    fn lane_render_offsets_place_opposing_directions_on_their_right_sides() {
        let profile = RouteLaneProfile::new(1, 1, 3_000).unwrap();
        let center = RoadPoint::new(0, 0).unwrap();
        let forward =
            offset_road_point_for_lane(center, (256, 0), profile, 0, 16.0).unwrap();
        let reverse =
            offset_road_point_for_lane(center, (-256, 0), profile, 0, 16.0).unwrap();

        assert_eq!(forward, RoadPoint::new(0, -24).unwrap());
        assert_eq!(reverse, RoadPoint::new(0, 24).unwrap());
        assert_ne!(forward, reverse);
    }

    #[test]
    fn lane_render_offsets_separate_multiple_lanes_in_one_direction() {
        let profile = RouteLaneProfile::new(2, 2, 3_000).unwrap();
        let center = RoadPoint::new(100, 100).unwrap();
        let outer =
            offset_road_point_for_lane(center, (256, 0), profile, 0, 16.0).unwrap();
        let inner =
            offset_road_point_for_lane(center, (256, 0), profile, 1, 16.0).unwrap();

        assert_eq!(outer, RoadPoint::new(100, 28).unwrap());
        assert_eq!(inner, RoadPoint::new(100, 76).unwrap());
    }

    #[test]
    fn render_path_sampling_preserves_polyline_turn_and_direction() {
        let path = TrafficRenderPath::new(vec![
            RoadPoint::new(0, 0).unwrap(),
            RoadPoint::new(256, 0).unwrap(),
            RoadPoint::new(256, 256).unwrap(),
        ])
        .unwrap();

        let (turn, tangent) = path.sample(16_000_000, 0, 32_000).unwrap();
        assert_eq!(turn, RoadPoint::new(256, 0).unwrap());
        assert_eq!(tangent, (0, 256));

        let reverse = TrafficRenderPath::new(vec![
            RoadPoint::new(256, 256).unwrap(),
            RoadPoint::new(256, 0).unwrap(),
            RoadPoint::new(0, 0).unwrap(),
        ])
        .unwrap();
        let (reverse_turn, reverse_tangent) = reverse.sample(16_000_000, 0, 32_000).unwrap();
        assert_eq!(reverse_turn, RoadPoint::new(256, 0).unwrap());
        assert_eq!(reverse_tangent, (-256, 0));
    }

    #[test]
    fn starter_highway_builds_authoritative_routes_and_priority_junctions() {
        let mut app = App::new();
        app.add_plugins((TimePlugin, SimulationPlugin, StarterScenarioPlugin));
        app.update();

        let map = app.world().resource::<MapResource>().clone();
        let roads = app.world().resource::<RoadGraph>().clone();
        let geometry = app.world().resource::<RoadGeometryNetwork>().clone();
        let config = app.world().resource::<AppConfig>().clone();
        let graph =
            crate::traffic::build_route_graph(&map, &roads, &geometry, Default::default()).unwrap();
        let topology = authoritative_topology_plan(&roads, &geometry).unwrap();
        let controls = TrafficControlNetwork::build(
            &topology,
            &graph,
            config.effective_simulation_tick_hz().round() as u32,
        )
        .unwrap();

        assert!(!graph.edges().is_empty());
        assert_eq!(controls.signalized_count(), 0);
        assert!(controls.priority_count() >= 1);
    }
}
