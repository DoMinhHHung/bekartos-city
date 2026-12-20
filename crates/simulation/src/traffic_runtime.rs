//! Fixed-tick integration between authoritative road topology and the traffic core.
use std::collections::BTreeMap;

use bevy_ecs::prelude::{MessageReader, Res, ResMut, Resource};
use game_shared::{
    AppConfig, MapResource, RoadClass, RoadGeometryNetwork, RoadGraph, RoadGraphChanged,
    RoadPoint, RoadProfileCatalog, RoadTopologyEdge, RoadTopologyPlan, TimeResource,
};

use crate::{HighwayGatewayFlow, SimulationFixedSet, StarterScenario};

use super::traffic::{
    ArmId, EdgeEndControl, IncidentEdge, JunctionControl, JunctionRoadKind, RouteEdgeId,
    SignalAspect, SignalController, SignalError, SignalTiming, TickRate, TrafficSim, VehicleClass,
    YieldState, authoritative_topology_plan, build_phases, build_route_graph, classify_junction,
    detect_arms, merge_gap_clear, route_edge_id_for_source, route_node_id_for_point,
};

const SIGNAL_GREEN_MILLIS: u32 = 8_000;
const SIGNAL_AMBER_MILLIS: u32 = 3_000;
const SIGNAL_ALL_RED_MILLIS: u32 = 1_000;
const RAMP_MINIMUM_GAP_SECONDS: u64 = 3;
const GATEWAY_SPAWN_INTERVAL_SECONDS: u64 = 2;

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

        let mut junctions = Vec::with_capacity(topology.junctions().len());
        for junction in topology.junctions() {
            let point = junction.point();
            let mut incidents = Vec::new();
            let mut pending_incoming = Vec::new();

            for incident in junction.incidents() {
                let Some(profile) = catalog.get(incident.profile_id()) else {
                    continue;
                };
                let kind = if profile.class != RoadClass::Highway {
                    JunctionRoadKind::Urban
                } else if incident.profile_id().0 == 31 {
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
                        let route_edge = route_edge_id_for_source(
                            edge.segment_id().value(),
                            range.start(),
                            range.end(),
                            reverse,
                        );
                        if graph.edge(route_edge).is_some() {
                            pending_incoming.push((edge_key, route_edge, kind));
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
                    for (edge, _, kind) in &incoming {
                        match kind {
                            JunctionRoadKind::HighwayMainline => priority_edges.push(*edge),
                            JunctionRoadKind::HighwayRamp => yielding_edges.push(*edge),
                            JunctionRoadKind::Urban => {}
                        }
                    }
                }
                JunctionControl::RampTerminalYield => {
                    for (edge, _, kind) in &incoming {
                        match kind {
                            JunctionRoadKind::Urban => priority_edges.push(*edge),
                            JunctionRoadKind::HighwayRamp => yielding_edges.push(*edge),
                            JunctionRoadKind::HighwayMainline => {}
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

/// Simulation-owned runtime state. Client entities are never authoritative.
#[derive(Resource, Debug, Default)]
pub struct TrafficRuntime {
    simulation: Option<TrafficSim>,
    controls: TrafficControlNetwork,
    signal_snapshots: Vec<TrafficJunctionSignalSnapshot>,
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
}

pub(crate) fn install_traffic_runtime(app: &mut bevy_app::App) {
    use bevy_ecs::schedule::IntoScheduleConfigs;

    app.init_resource::<TrafficRuntime>().add_systems(
        bevy_app::FixedUpdate,
        advance_traffic
            .after(SimulationFixedSet::ApplyCommands)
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
    mut runtime: ResMut<TrafficRuntime>,
) {
    let topology_changed = road_changes.read().count() != 0;
    let tick_hz = config
        .effective_simulation_tick_hz()
        .round()
        .clamp(1.0, 1_000.0) as u32;

    if runtime.simulation.is_none() || topology_changed {
        let graph = match build_route_graph(&map, &roads, &geometry, Default::default()) {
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
        let signal_tick = runtime.simulation.as_ref().map_or(0, TrafficSim::tick);
        runtime.signal_snapshots = runtime.controls.signal_snapshots(signal_tick);
        runtime.last_error = None;
    }

    if game_time.paused {
        return;
    }

    let runtime = &mut *runtime;
    let (
        simulation_slot,
        control_network,
        gateway_spawn_sequence,
        signal_snapshots,
    ) = (
        &mut runtime.simulation,
        &runtime.controls,
        &mut runtime.gateway_spawn_sequence,
        &mut runtime.signal_snapshots,
    );
    let Some(simulation) = simulation_slot.as_mut() else {
        return;
    };
    *signal_snapshots = control_network.signal_snapshots(simulation.tick());
    let controls = control_network.edge_controls(simulation, tick_hz);
    simulation.step(&|edge| controls.get(&edge).copied().unwrap_or(EdgeEndControl::Free));

    if let Some(scenario) = scenario.as_deref() {
        spawn_gateway_trip(simulation, scenario, gateway_spawn_sequence, tick_hz);
    }
}

fn spawn_gateway_trip(
    simulation: &mut TrafficSim,
    scenario: &StarterScenario,
    sequence: &mut u64,
    tick_hz: u32,
) {
    let interval = GATEWAY_SPAWN_INTERVAL_SECONDS.saturating_mul(u64::from(tick_hz));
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

    #[test]
    fn fixed_tick_runtime_spawns_vehicles_from_starter_gateways() {
        let mut app = App::new();
        app.add_plugins((TimePlugin, SimulationPlugin, StarterScenarioPlugin));
        app.update();

        for _ in 0..40 {
            app.world_mut().run_schedule(bevy_app::FixedUpdate);
        }

        let runtime = app.world().resource::<TrafficRuntime>();
        let simulation = runtime
            .simulation()
            .expect("fixed-tick runtime should initialize its route graph");
        assert!(simulation.tick() >= 40);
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
        let graph = build_route_graph(&map, &roads, &geometry, Default::default()).unwrap();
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
