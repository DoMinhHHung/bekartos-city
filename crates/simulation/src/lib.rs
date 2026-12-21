use std::collections::VecDeque;

mod buildings;
mod starter_scenario;
pub mod traffic;
mod traffic_runtime;

pub use traffic_runtime::{
    TrafficJunctionSignalSnapshot, TrafficRuntime, TrafficSignalArmSnapshot,
    TrafficVehicleRenderSnapshot,
};

pub use starter_scenario::{
    HighwayGateway, HighwayGatewayFlow, HighwayGatewayKind, HighwayTravelDirection,
    StarterScenario, StarterScenarioPlugin,
};

use buildings::{BuildingRegistry, BuildingRegistryError};

use bevy_app::{App, FixedUpdate, Plugin, Startup};
use bevy_ecs::{
    prelude::{MessageReader, MessageWriter, Res, ResMut, Resource, SystemSet},
    schedule::IntoScheduleConfigs,
};
use bevy_time::{Fixed, Time};
use game_shared::{
    AppConfig, BuildAction, BuildKind, BuildOutcome, BuildOutcomeStatus, BuildRejectionReason,
    BuildRequested, BuildingChangeKind, BuildingChanged, BuildingIdError, BuildingSnapshot,
    BuildingState, CityBudget, CreateBuildingRequested, DemolishBuildingRequested,
    DemolitionApproval, LotError, LotId, MapResource, RemovalPolicy,
    RoadCurveSegmentRemovalRequested, RoadCurveSegmentRequested, RoadGeometryNetwork, RoadGraph,
    RoadGraphChanged, RoadGraphError, RoadProfileSegmentRequested, RoadSegmentRemovalRequested,
    RoadSegmentRequested, TileChanged, TileCoord, TimeResource, build_request_changes_zone,
};

pub const MAX_COMMANDS_PER_TICK: usize = 64;
pub const MAX_COMMAND_WORK_UNITS_PER_TICK: usize = 4_096;
pub const MAX_PENDING_COMMANDS: usize = 4_096;

#[derive(Resource, Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct CommandQueueMetrics {
    pub command_queue_depth: usize,
    /// Number processed by the most recent FixedUpdate; this is a tick snapshot, not a frame counter.
    pub commands_processed_last_tick: usize,
    /// Cumulative number of enqueue attempts rejected because the pending queue was full.
    pub commands_rejected_queue_full: usize,
}

#[derive(SystemSet, Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum SimulationFixedSet {
    ApplyCommands,
    AdvanceClock,
}

#[derive(SystemSet, Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum SimulationStartupSet {
    InitializeWorld,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum SimulationCommand {
    RoadSegment(RoadSegmentRequested),
    RoadProfileSegment(RoadProfileSegmentRequested),
    RoadRemoval(RoadSegmentRemovalRequested),
    RoadCurveSegment(RoadCurveSegmentRequested),
    RoadCurveRemoval(RoadCurveSegmentRemovalRequested),
    Build(BuildRequested),
    CreateBuilding(CreateBuildingRequested),
    DemolishBuilding(DemolishBuildingRequested),
}

#[derive(Resource, Debug, Default)]
pub struct CommandQueue {
    pending: VecDeque<SimulationCommand>,
    commands_rejected_queue_full: usize,
}

impl CommandQueue {
    /// Returns false when the bounded pending queue is full.
    pub fn enqueue(&mut self, command: SimulationCommand) -> bool {
        if self.pending.len() >= MAX_PENDING_COMMANDS {
            self.commands_rejected_queue_full = self.commands_rejected_queue_full.saturating_add(1);
            return false;
        }
        self.pending.push_back(command);
        true
    }

    pub fn enqueue_road_segment(&mut self, request: RoadSegmentRequested) -> bool {
        self.enqueue(SimulationCommand::RoadSegment(request))
    }

    pub fn enqueue_road_profile_segment(&mut self, request: RoadProfileSegmentRequested) -> bool {
        self.enqueue(SimulationCommand::RoadProfileSegment(request))
    }

    pub fn enqueue_road_removal(&mut self, request: RoadSegmentRemovalRequested) -> bool {
        self.enqueue(SimulationCommand::RoadRemoval(request))
    }

    pub fn enqueue_road_curve_segment(&mut self, request: RoadCurveSegmentRequested) -> bool {
        self.enqueue(SimulationCommand::RoadCurveSegment(request))
    }

    pub fn enqueue_road_curve_removal(
        &mut self,
        request: RoadCurveSegmentRemovalRequested,
    ) -> bool {
        self.enqueue(SimulationCommand::RoadCurveRemoval(request))
    }

    pub fn enqueue_build(&mut self, request: BuildRequested) -> bool {
        self.enqueue(SimulationCommand::Build(request))
    }

    pub fn enqueue_create_building(&mut self, request: CreateBuildingRequested) -> bool {
        self.enqueue(SimulationCommand::CreateBuilding(request))
    }

    pub fn enqueue_demolish_building(&mut self, request: DemolishBuildingRequested) -> bool {
        self.enqueue(SimulationCommand::DemolishBuilding(request))
    }

    pub fn len(&self) -> usize {
        self.pending.len()
    }

    pub fn is_empty(&self) -> bool {
        self.pending.is_empty()
    }

    fn pop_front(&mut self) -> Option<SimulationCommand> {
        self.pending.pop_front()
    }
}

#[derive(Resource, Clone, Copy, Debug)]
struct SimulationClockState {
    advances_game_time: bool,
}

pub struct SimulationPlugin;

impl Plugin for SimulationPlugin {
    fn build(&self, app: &mut App) {
        app.init_resource::<AppConfig>()
            .init_resource::<MapResource>()
            .init_resource::<RoadGraph>()
            .init_resource::<RoadGeometryNetwork>()
            .init_resource::<BuildingRegistry>()
            .init_resource::<BuildingSnapshot>()
            .init_resource::<CityBudget>()
            .init_resource::<TimeResource>()
            .init_resource::<CommandQueue>()
            .init_resource::<CommandQueueMetrics>()
            .insert_resource(SimulationClockState {
                advances_game_time: true,
            })
            .add_message::<RoadGraphChanged>()
            .add_message::<BuildOutcome>()
            .add_message::<TileChanged>()
            .add_message::<BuildingChanged>()
            .insert_resource(Time::<Fixed>::from_hz(
                AppConfig::default().simulation_tick_hz,
            ))
            .configure_sets(Startup, SimulationStartupSet::InitializeWorld)
            .configure_sets(
                FixedUpdate,
                (
                    SimulationFixedSet::ApplyCommands,
                    SimulationFixedSet::AdvanceClock,
                )
                    .chain(),
            )
            .add_systems(
                Startup,
                (
                    configure_fixed_timestep,
                    initialize_map.in_set(SimulationStartupSet::InitializeWorld),
                ),
            )
            .add_systems(
                FixedUpdate,
                process_command_queue.in_set(SimulationFixedSet::ApplyCommands),
            )
            .add_systems(
                FixedUpdate,
                publish_building_snapshot.after(SimulationFixedSet::ApplyCommands),
            )
            .add_systems(
                FixedUpdate,
                advance_simulation_time.in_set(SimulationFixedSet::AdvanceClock),
            );
        traffic_runtime::install_traffic_runtime(app);
    }
}

fn configure_fixed_timestep(
    mut fixed: ResMut<Time<Fixed>>,
    mut clock: ResMut<SimulationClockState>,
    config: Res<AppConfig>,
) {
    let valid = config.has_valid_simulation_tick_hz();
    let hz = config.effective_simulation_tick_hz();
    if !valid {
        eprintln!(
            "warning: invalid AppConfig.simulation_tick_hz={}; using default {} Hz for the fixed clock and freezing game time",
            config.simulation_tick_hz, hz
        );
    }
    *fixed = Time::<Fixed>::from_hz(hz);
    clock.advances_game_time = valid;
}

fn initialize_map(mut map: ResMut<MapResource>, config: Res<AppConfig>) {
    let map_has_no_resident_chunks = map.chunks.is_empty();
    let preserve_preconfigured_finite_map = config.infinite_world && !map.is_infinite();

    if map_has_no_resident_chunks && !preserve_preconfigured_finite_map {
        *map = MapResource::from_config(&config);
    }
}

fn publish_building_snapshot(
    mut changes: MessageReader<BuildingChanged>,
    mut snapshot: ResMut<BuildingSnapshot>,
) {
    for change in changes.read().copied() {
        snapshot.apply_change(change);
    }
}

fn road_command_work_units(start: TileCoord, end: TileCoord) -> usize {
    let units = u64::from(start.x.abs_diff(end.x))
        .saturating_add(u64::from(start.y.abs_diff(end.y)))
        .saturating_add(1);
    usize::try_from(units).unwrap_or(usize::MAX)
}

fn command_work_units(command: &SimulationCommand, has_curved_geometry: bool) -> usize {
    let changes_road_topology = matches!(
        command,
        SimulationCommand::RoadSegment(_)
            | SimulationCommand::RoadProfileSegment(_)
            | SimulationCommand::RoadRemoval(_)
            | SimulationCommand::Build(BuildRequested {
                kind: BuildKind::Clear | BuildKind::Remove,
                ..
            })
    );
    if has_curved_geometry && changes_road_topology {
        return game_shared::MAX_CURVED_ROAD_COMMAND_WORK_UNITS;
    }
    match command {
        SimulationCommand::RoadSegment(request) => {
            road_command_work_units(request.start, request.end)
        }
        SimulationCommand::RoadProfileSegment(request) => {
            road_command_work_units(request.start, request.end)
        }
        SimulationCommand::RoadRemoval(request) => {
            road_command_work_units(request.start, request.end)
        }
        SimulationCommand::RoadCurveSegment(_) | SimulationCommand::RoadCurveRemoval(_) => {
            game_shared::MAX_CURVED_ROAD_COMMAND_WORK_UNITS
        }
        SimulationCommand::Build(_)
        | SimulationCommand::CreateBuilding(_)
        | SimulationCommand::DemolishBuilding(_) => 1,
    }
}

#[allow(clippy::too_many_arguments)]
fn process_command_queue(
    mut queue: ResMut<CommandQueue>,
    mut queue_metrics: ResMut<CommandQueueMetrics>,
    mut map: ResMut<MapResource>,
    mut roads: ResMut<RoadGraph>,
    mut geometry: ResMut<RoadGeometryNetwork>,
    mut buildings: ResMut<BuildingRegistry>,
    mut budget: ResMut<CityBudget>,
    mut changes: MessageWriter<TileChanged>,
    mut graph_changes: MessageWriter<RoadGraphChanged>,
    mut building_changes: MessageWriter<BuildingChanged>,
    mut outcomes: MessageWriter<BuildOutcome>,
) {
    let mut processed_commands = 0;
    let mut used_work_units = 0;
    while processed_commands < MAX_COMMANDS_PER_TICK {
        let Some(next_command) = queue.pending.front().cloned() else {
            break;
        };
        let command_units = command_work_units(&next_command, !geometry.is_empty());
        if processed_commands > 0
            && command_units > MAX_COMMAND_WORK_UNITS_PER_TICK.saturating_sub(used_work_units)
        {
            break;
        }
        let Some(command) = queue.pop_front() else {
            break;
        };
        processed_commands += 1;
        used_work_units = used_work_units.saturating_add(command_units);
        match command {
            SimulationCommand::RoadSegment(request) => {
                apply_one_road_segment(
                    request,
                    &mut map,
                    &mut roads,
                    &mut geometry,
                    &mut budget,
                    &mut changes,
                    &mut graph_changes,
                    &mut outcomes,
                );
            }
            SimulationCommand::RoadProfileSegment(request) => {
                apply_one_road_profile_segment(
                    request,
                    &mut map,
                    &mut roads,
                    &mut geometry,
                    &mut budget,
                    &mut changes,
                    &mut graph_changes,
                    &mut outcomes,
                );
            }
            SimulationCommand::RoadRemoval(request) => {
                apply_one_road_removal(
                    request,
                    &mut map,
                    &mut roads,
                    &mut geometry,
                    &mut changes,
                    &mut graph_changes,
                    &mut outcomes,
                );
            }
            SimulationCommand::RoadCurveSegment(request) => {
                apply_one_road_curve_segment(
                    request,
                    &map,
                    &mut roads,
                    &mut geometry,
                    &mut budget,
                    &mut graph_changes,
                    &mut outcomes,
                );
            }
            SimulationCommand::RoadCurveRemoval(request) => {
                apply_one_road_curve_removal(
                    request,
                    &roads,
                    &mut geometry,
                    &mut graph_changes,
                    &mut outcomes,
                );
            }
            SimulationCommand::Build(request) => {
                apply_one_build(
                    request,
                    &mut map,
                    &mut roads,
                    &mut geometry,
                    &buildings,
                    &mut changes,
                    &mut graph_changes,
                    &mut outcomes,
                );
            }
            SimulationCommand::CreateBuilding(request) => {
                apply_one_create_building(
                    request,
                    &map,
                    &roads,
                    &geometry,
                    &mut buildings,
                    &mut building_changes,
                    &mut outcomes,
                );
            }
            SimulationCommand::DemolishBuilding(request) => {
                apply_one_demolish_building(
                    request,
                    &mut buildings,
                    &mut building_changes,
                    &mut outcomes,
                );
            }
        }
    }
    queue_metrics.command_queue_depth = queue.len();
    queue_metrics.commands_processed_last_tick = processed_commands;
    queue_metrics.commands_rejected_queue_full = queue.commands_rejected_queue_full;
}

#[allow(clippy::too_many_arguments)]
fn apply_one_road_segment(
    request: RoadSegmentRequested,
    map: &mut MapResource,
    roads: &mut RoadGraph,
    geometry: &mut RoadGeometryNetwork,
    budget: &mut CityBudget,
    changes: &mut MessageWriter<TileChanged>,
    graph_changes: &mut MessageWriter<RoadGraphChanged>,
    outcomes: &mut MessageWriter<BuildOutcome>,
) {
    let action = BuildAction::PlaceRoadSegment {
        start: request.start,
        end: request.end,
        road_type: request.road_type,
    };
    apply_one_road_profile_segment_with_action(
        RoadProfileSegmentRequested {
            start: request.start,
            end: request.end,
            profile_id: request.road_type.profile_id(),
        },
        action,
        map,
        roads,
        geometry,
        budget,
        changes,
        graph_changes,
        outcomes,
    );
}

#[allow(clippy::too_many_arguments)]
fn apply_one_road_profile_segment(
    request: RoadProfileSegmentRequested,
    map: &mut MapResource,
    roads: &mut RoadGraph,
    geometry: &mut RoadGeometryNetwork,
    budget: &mut CityBudget,
    changes: &mut MessageWriter<TileChanged>,
    graph_changes: &mut MessageWriter<RoadGraphChanged>,
    outcomes: &mut MessageWriter<BuildOutcome>,
) {
    let action = BuildAction::PlaceRoadProfileSegment {
        start: request.start,
        end: request.end,
        profile_id: request.profile_id,
    };
    apply_one_road_profile_segment_with_action(
        request,
        action,
        map,
        roads,
        geometry,
        budget,
        changes,
        graph_changes,
        outcomes,
    );
}

#[allow(clippy::too_many_arguments)]
fn apply_one_road_profile_segment_with_action(
    request: RoadProfileSegmentRequested,
    action: BuildAction,
    map: &mut MapResource,
    roads: &mut RoadGraph,
    geometry: &mut RoadGeometryNetwork,
    budget: &mut CityBudget,
    changes: &mut MessageWriter<TileChanged>,
    graph_changes: &mut MessageWriter<RoadGraphChanged>,
    outcomes: &mut MessageWriter<BuildOutcome>,
) {
    match apply_road_profile_segment_with_geometry(map, roads, geometry, budget, request) {
        Ok((tile_changes, cost_minor_units)) => {
            for change in tile_changes {
                changes.write(change);
            }
            for_each_segment_position(request.start, request.end, |position| {
                graph_changes.write(RoadGraphChanged { position });
            });
            outcomes.write(BuildOutcome {
                action,
                status: BuildOutcomeStatus::Accepted { cost_minor_units },
            });
        }
        Err(reason) => {
            outcomes.write(BuildOutcome {
                action,
                status: BuildOutcomeStatus::Rejected(reason),
            });
        }
    }
}

fn apply_one_road_removal(
    request: RoadSegmentRemovalRequested,
    map: &mut MapResource,
    roads: &mut RoadGraph,
    geometry: &mut RoadGeometryNetwork,
    changes: &mut MessageWriter<TileChanged>,
    graph_changes: &mut MessageWriter<RoadGraphChanged>,
    outcomes: &mut MessageWriter<BuildOutcome>,
) {
    let action = BuildAction::RemoveRoadSegment {
        start: request.start,
        end: request.end,
    };
    if geometry.is_empty() {
        match roads
            .remove_segment(map, request.start, request.end)
            .map_err(BuildRejectionReason::RoadGraph)
        {
            Ok(tile_changes) => {
                for change in tile_changes {
                    changes.write(change);
                }
                for_each_segment_position(request.start, request.end, |position| {
                    graph_changes.write(RoadGraphChanged { position });
                });
                outcomes.write(BuildOutcome {
                    action,
                    status: BuildOutcomeStatus::Accepted {
                        cost_minor_units: 0,
                    },
                });
            }
            Err(reason) => {
                outcomes.write(BuildOutcome {
                    action,
                    status: BuildOutcomeStatus::Rejected(reason),
                });
            }
        }
        return;
    }

    let mut touched_positions = Vec::new();
    for_each_segment_position(request.start, request.end, |position| {
        touched_positions.push(position);
    });
    let mut staged_map = map.stage_chunks_for_positions(touched_positions);
    let mut staged_roads = roads.clone();
    let result = staged_roads
        .remove_segment(&mut staged_map, request.start, request.end)
        .map_err(BuildRejectionReason::RoadGraph)
        .and_then(|tile_changes| {
            let staged_geometry = geometry
                .prepare_topology_refresh(
                    &staged_roads,
                    road_command_work_units(request.start, request.end),
                )
                .map_err(BuildRejectionReason::RoadGeometry)?;
            Ok((tile_changes, staged_geometry))
        });
    match result {
        Ok((tile_changes, staged_geometry)) => {
            if !map.commit_staged_chunks(staged_map) {
                outcomes.write(BuildOutcome {
                    action,
                    status: BuildOutcomeStatus::Rejected(BuildRejectionReason::RoadGraph(
                        RoadGraphError::StalePlan,
                    )),
                });
                return;
            }
            *roads = staged_roads;
            *geometry = staged_geometry;
            for change in tile_changes {
                changes.write(change);
            }
            for_each_segment_position(request.start, request.end, |position| {
                graph_changes.write(RoadGraphChanged { position });
            });
            outcomes.write(BuildOutcome {
                action,
                status: BuildOutcomeStatus::Accepted {
                    cost_minor_units: 0,
                },
            });
        }
        Err(reason) => {
            outcomes.write(BuildOutcome {
                action,
                status: BuildOutcomeStatus::Rejected(reason),
            });
        }
    }
}

fn apply_one_road_curve_segment(
    request: RoadCurveSegmentRequested,
    map: &MapResource,
    roads: &mut RoadGraph,
    geometry: &mut RoadGeometryNetwork,
    budget: &mut CityBudget,
    graph_changes: &mut MessageWriter<RoadGraphChanged>,
    outcomes: &mut MessageWriter<BuildOutcome>,
) {
    let mut staged_roads = roads.clone();
    let segment_id = match staged_roads.reserve_segment_id() {
        Ok(id) => id,
        Err(error) => {
            outcomes.write(BuildOutcome {
                action: BuildAction::PlaceRoadCurve {
                    segment_id: None,
                    profile_id: request.profile_id,
                    start: request.curve.start(),
                    end: request.curve.end(),
                },
                status: BuildOutcomeStatus::Rejected(BuildRejectionReason::RoadGraph(error)),
            });
            return;
        }
    };
    let action = BuildAction::PlaceRoadCurve {
        segment_id: Some(segment_id),
        profile_id: request.profile_id,
        start: request.curve.start(),
        end: request.curve.end(),
    };
    let plan = match geometry.prepare_add(
        map,
        &staged_roads,
        segment_id,
        request.curve,
        request.profile_id,
    ) {
        Ok(plan) => plan,
        Err(error) => {
            outcomes.write(BuildOutcome {
                action,
                status: BuildOutcomeStatus::Rejected(BuildRejectionReason::RoadGeometry(error)),
            });
            return;
        }
    };
    let cost = plan.cost_minor_units();
    if budget.available_minor_units < cost {
        outcomes.write(BuildOutcome {
            action,
            status: BuildOutcomeStatus::Rejected(BuildRejectionReason::InsufficientFunds),
        });
        return;
    }
    let mut staged_geometry = geometry.clone();
    let change = match staged_geometry.commit_add(map, &staged_roads, plan) {
        Ok(change) => change,
        Err(error) => {
            outcomes.write(BuildOutcome {
                action,
                status: BuildOutcomeStatus::Rejected(BuildRejectionReason::RoadGeometry(error)),
            });
            return;
        }
    };

    *roads = staged_roads;
    *geometry = staged_geometry;
    budget.available_minor_units -= cost;
    for position in change.changed_tiles() {
        graph_changes.write(RoadGraphChanged {
            position: *position,
        });
    }
    outcomes.write(BuildOutcome {
        action,
        status: BuildOutcomeStatus::Accepted {
            cost_minor_units: cost,
        },
    });
}

fn apply_one_road_curve_removal(
    request: RoadCurveSegmentRemovalRequested,
    roads: &RoadGraph,
    geometry: &mut RoadGeometryNetwork,
    graph_changes: &mut MessageWriter<RoadGraphChanged>,
    outcomes: &mut MessageWriter<BuildOutcome>,
) {
    let action = BuildAction::RemoveRoadCurve {
        segment_id: request.segment_id,
    };
    let plan = match geometry.prepare_remove(roads, request.segment_id) {
        Ok(plan) => plan,
        Err(error) => {
            outcomes.write(BuildOutcome {
                action,
                status: BuildOutcomeStatus::Rejected(BuildRejectionReason::RoadGeometry(error)),
            });
            return;
        }
    };
    let mut staged_geometry = geometry.clone();
    let change = match staged_geometry.commit_remove(roads, plan) {
        Ok(change) => change,
        Err(error) => {
            outcomes.write(BuildOutcome {
                action,
                status: BuildOutcomeStatus::Rejected(BuildRejectionReason::RoadGeometry(error)),
            });
            return;
        }
    };
    *geometry = staged_geometry;
    for position in change.changed_tiles() {
        graph_changes.write(RoadGraphChanged {
            position: *position,
        });
    }
    outcomes.write(BuildOutcome {
        action,
        status: BuildOutcomeStatus::Accepted {
            cost_minor_units: 0,
        },
    });
}

#[allow(clippy::too_many_arguments)]
fn apply_one_build(
    request: BuildRequested,
    map: &mut MapResource,
    roads: &mut RoadGraph,
    geometry: &mut RoadGeometryNetwork,
    buildings: &BuildingRegistry,
    changes: &mut MessageWriter<TileChanged>,
    graph_changes: &mut MessageWriter<RoadGraphChanged>,
    outcomes: &mut MessageWriter<BuildOutcome>,
) {
    let clearing_road = matches!(request.kind, BuildKind::Clear | BuildKind::Remove)
        && map.tile(request.position).is_some_and(|tile| tile.has_road);
    let action = match request.kind {
        BuildKind::Road => BuildAction::PlaceRoadSegment {
            start: request.position,
            end: request.position,
            road_type: Default::default(),
        },
        BuildKind::Zone(kind, density) => BuildAction::PaintZone {
            position: request.position,
            kind,
            density,
        },
        BuildKind::Clear | BuildKind::Remove => BuildAction::ClearTile {
            position: request.position,
        },
    };

    let changes_zone = map
        .tile(request.position)
        .is_some_and(|tile| build_request_changes_zone(tile, request.kind));
    if changes_zone && let Some(existing) = buildings.get(LotId::from_tile(request.position)) {
        outcomes.write(BuildOutcome {
            action,
            status: BuildOutcomeStatus::Rejected(BuildRejectionReason::LotOccupied(existing.id)),
        });
        return;
    }

    match apply_build_request_with_geometry(map, roads, geometry, request) {
        Ok(tile_changes) if tile_changes.is_empty() => {
            outcomes.write(BuildOutcome {
                action,
                status: BuildOutcomeStatus::NoChange,
            });
        }
        Ok(tile_changes) => {
            for change in tile_changes {
                changes.write(change);
            }
            if clearing_road {
                let position = request.position;
                let neighbors = [
                    position
                        .x
                        .checked_sub(1)
                        .map(|x| TileCoord { x, y: position.y }),
                    position
                        .x
                        .checked_add(1)
                        .map(|x| TileCoord { x, y: position.y }),
                    position
                        .y
                        .checked_sub(1)
                        .map(|y| TileCoord { x: position.x, y }),
                    position
                        .y
                        .checked_add(1)
                        .map(|y| TileCoord { x: position.x, y }),
                    Some(position),
                ];
                for neighbor in neighbors.into_iter().flatten() {
                    if map.is_in_bounds(neighbor) {
                        graph_changes.write(RoadGraphChanged { position: neighbor });
                    }
                }
            }
            outcomes.write(BuildOutcome {
                action,
                status: BuildOutcomeStatus::Accepted {
                    cost_minor_units: 0,
                },
            });
        }
        Err(reason) => {
            outcomes.write(BuildOutcome {
                action,
                status: BuildOutcomeStatus::Rejected(reason),
            });
        }
    }
}

fn apply_one_create_building(
    request: CreateBuildingRequested,
    map: &MapResource,
    roads: &RoadGraph,
    geometry: &RoadGeometryNetwork,
    buildings: &mut BuildingRegistry,
    building_changes: &mut MessageWriter<BuildingChanged>,
    outcomes: &mut MessageWriter<BuildOutcome>,
) {
    let action = BuildAction::CreateBuilding { lot: request.lot };
    let Some(tile) = map.tile(request.lot.tile()) else {
        outcomes.write(BuildOutcome {
            action,
            status: BuildOutcomeStatus::Rejected(BuildRejectionReason::Lot(LotError::OutOfBounds)),
        });
        return;
    };

    let zone = match request.lot.zone(map) {
        Ok(zone) => zone,
        Err(reason) => {
            outcomes.write(BuildOutcome {
                action,
                status: BuildOutcomeStatus::Rejected(BuildRejectionReason::Lot(reason)),
            });
            return;
        }
    };
    let Some(state) = BuildingState::for_zone(zone, tile.density) else {
        outcomes.write(BuildOutcome {
            action,
            status: BuildOutcomeStatus::Rejected(BuildRejectionReason::Lot(LotError::NotZoned)),
        });
        return;
    };

    match buildings.insert_new_with_geometry_policy(
        request.lot,
        state,
        RemovalPolicy::default(),
        map,
        roads,
        geometry,
    ) {
        Ok(id) => {
            building_changes.write(BuildingChanged {
                id,
                lot: request.lot,
                state,
                removal_policy: RemovalPolicy::default(),
                kind: BuildingChangeKind::Created,
            });
            outcomes.write(BuildOutcome {
                action,
                status: BuildOutcomeStatus::Accepted {
                    cost_minor_units: 0,
                },
            });
        }
        Err(err) => {
            let reason = match err {
                BuildingRegistryError::Lot(error) => BuildRejectionReason::Lot(error),
                BuildingRegistryError::ZoneMismatch { .. } => BuildRejectionReason::InvalidLot,
                BuildingRegistryError::InvalidState(_) => {
                    BuildRejectionReason::InvalidBuildingState
                }
                BuildingRegistryError::LotOccupied(existing) => {
                    BuildRejectionReason::LotOccupied(existing)
                }
                BuildingRegistryError::Id(BuildingIdError::Exhausted) => {
                    BuildRejectionReason::BuildingIdExhausted
                }
                #[cfg(test)]
                BuildingRegistryError::DuplicateLot(_)
                | BuildingRegistryError::DuplicateBuildingId(_)
                | BuildingRegistryError::IdNotIssued(_) => {
                    BuildRejectionReason::InvalidBuildingState
                }
            };
            outcomes.write(BuildOutcome {
                action,
                status: BuildOutcomeStatus::Rejected(reason),
            });
        }
    }
}

fn apply_one_demolish_building(
    request: DemolishBuildingRequested,
    buildings: &mut BuildingRegistry,
    building_changes: &mut MessageWriter<BuildingChanged>,
    outcomes: &mut MessageWriter<BuildOutcome>,
) {
    let action = BuildAction::DemolishBuilding { id: request.id };
    let Some(existing) = buildings.find(request.id).copied() else {
        outcomes.write(BuildOutcome {
            action,
            status: BuildOutcomeStatus::Rejected(BuildRejectionReason::BuildingNotFound(
                request.id,
            )),
        });
        return;
    };
    if existing.removal_policy == game_shared::RemovalPolicy::RequireConfirmation
        && request.approval != DemolitionApproval::Confirmed
    {
        outcomes.write(BuildOutcome {
            action,
            status: BuildOutcomeStatus::Rejected(BuildRejectionReason::ConfirmationRequired),
        });
        return;
    }
    let Some(record) = buildings.remove_by_id(request.id) else {
        outcomes.write(BuildOutcome {
            action,
            status: BuildOutcomeStatus::Rejected(BuildRejectionReason::BuildingNotFound(
                request.id,
            )),
        });
        return;
    };

    building_changes.write(BuildingChanged {
        id: record.id,
        lot: record.lot,
        state: record.state,
        removal_policy: record.removal_policy,
        kind: BuildingChangeKind::Removed,
    });
    outcomes.write(BuildOutcome {
        action,
        status: BuildOutcomeStatus::Accepted {
            cost_minor_units: 0,
        },
    });
}

#[cfg(test)]
pub(crate) fn apply_road_segment(
    map: &mut MapResource,
    roads: &mut RoadGraph,
    budget: &mut CityBudget,
    request: RoadSegmentRequested,
) -> Result<(Vec<TileChanged>, i64), BuildRejectionReason> {
    apply_road_profile_segment(
        map,
        roads,
        budget,
        RoadProfileSegmentRequested {
            start: request.start,
            end: request.end,
            profile_id: request.road_type.profile_id(),
        },
    )
}

#[cfg(test)]
pub(crate) fn apply_road_profile_segment(
    map: &mut MapResource,
    roads: &mut RoadGraph,
    budget: &mut CityBudget,
    request: RoadProfileSegmentRequested,
) -> Result<(Vec<TileChanged>, i64), BuildRejectionReason> {
    let mut geometry = RoadGeometryNetwork::default();
    apply_road_profile_segment_with_geometry(map, roads, &mut geometry, budget, request)
}

fn apply_road_profile_segment_with_geometry(
    map: &mut MapResource,
    roads: &mut RoadGraph,
    geometry: &mut RoadGeometryNetwork,
    budget: &mut CityBudget,
    request: RoadProfileSegmentRequested,
) -> Result<(Vec<TileChanged>, i64), BuildRejectionReason> {
    let plan = roads
        .plan_profile_segment(map, request.start, request.end, request.profile_id)
        .map_err(BuildRejectionReason::RoadGraph)?;
    let cost = plan.cost_minor_units();
    if budget.available_minor_units < cost {
        return Err(BuildRejectionReason::InsufficientFunds);
    }
    if geometry.is_empty() {
        let changes = roads
            .apply_segment(map, plan)
            .map_err(BuildRejectionReason::RoadGraph)?;
        budget.available_minor_units -= cost;
        return Ok((changes, cost));
    }

    let mut touched_positions = Vec::new();
    for_each_segment_position(request.start, request.end, |position| {
        touched_positions.push(position);
    });
    let mut staged_map = map.stage_chunks_for_positions(touched_positions);
    let mut staged_roads = roads.clone();
    let changes = staged_roads
        .apply_segment(&mut staged_map, plan)
        .map_err(BuildRejectionReason::RoadGraph)?;
    let staged_geometry = geometry
        .prepare_topology_refresh(
            &staged_roads,
            road_command_work_units(request.start, request.end),
        )
        .map_err(BuildRejectionReason::RoadGeometry)?;
    if !map.commit_staged_chunks(staged_map) {
        return Err(BuildRejectionReason::RoadGraph(RoadGraphError::StalePlan));
    }
    *roads = staged_roads;
    *geometry = staged_geometry;
    budget.available_minor_units -= cost;
    Ok((changes, cost))
}

/// Applies a tile-level build request without consulting `BuildingRegistry`.
///
/// Crate-private on purpose: the occupied-lot guard for rezone/clear lives in
/// `apply_one_build`, so callers outside the command queue would bypass it.
#[cfg(test)]
pub(crate) fn apply_build_request(
    map: &mut MapResource,
    roads: &mut RoadGraph,
    request: BuildRequested,
) -> Result<Vec<TileChanged>, BuildRejectionReason> {
    let mut geometry = RoadGeometryNetwork::default();
    apply_build_request_with_geometry(map, roads, &mut geometry, request)
}

fn apply_build_request_with_geometry(
    map: &mut MapResource,
    roads: &mut RoadGraph,
    geometry: &mut RoadGeometryNetwork,
    request: BuildRequested,
) -> Result<Vec<TileChanged>, BuildRejectionReason> {
    let before = map
        .tile(request.position)
        .ok_or(BuildRejectionReason::RoadGraph(RoadGraphError::OutOfBounds))?;
    match request.kind {
        BuildKind::Road => Err(BuildRejectionReason::InvalidRoadCommand),
        BuildKind::Zone(kind, density) => {
            if before.has_road || geometry.has_road_tile(request.position) {
                return Err(BuildRejectionReason::OccupiedByRoad);
            }
            if kind != game_shared::ZoneKind::None
                && !roads.has_road_frontage_for(request.position, kind)
                && !geometry.has_frontage_for(request.position, kind)
            {
                return Err(BuildRejectionReason::NoRoadAccess);
            }
            let density = if kind == game_shared::ZoneKind::None {
                game_shared::ZoneDensity::Low
            } else {
                density
            };
            if before.zone == kind && before.density == density {
                return Ok(Vec::new());
            }
            let mut tile = map
                .get_mut(request.position)
                .ok_or(BuildRejectionReason::RoadGraph(RoadGraphError::OutOfBounds))?;
            tile.zone = kind;
            tile.density = density;
            Ok(vec![TileChanged {
                position: request.position,
                before,
                after: *tile,
            }])
        }
        BuildKind::Clear | BuildKind::Remove => {
            if geometry.has_road_tile(request.position) {
                return Err(BuildRejectionReason::CurvedRoadRequiresSegmentRemoval);
            }
            if before.has_road {
                if geometry.is_empty() {
                    return roads
                        .remove_road_tile(map, request.position)
                        .map_err(BuildRejectionReason::RoadGraph);
                }
                let mut touched_positions = vec![request.position];
                for (dx, dy) in [(-1, 0), (1, 0), (0, -1), (0, 1)] {
                    if let (Some(x), Some(y)) = (
                        request.position.x.checked_add(dx),
                        request.position.y.checked_add(dy),
                    ) {
                        touched_positions.push(TileCoord { x, y });
                    }
                }
                let mut staged_map = map.stage_chunks_for_positions(touched_positions);
                let mut staged_roads = roads.clone();
                let changes = staged_roads
                    .remove_road_tile(&mut staged_map, request.position)
                    .map_err(BuildRejectionReason::RoadGraph)?;
                let staged_geometry = geometry
                    .prepare_topology_refresh(&staged_roads, 1)
                    .map_err(BuildRejectionReason::RoadGeometry)?;
                if !map.commit_staged_chunks(staged_map) {
                    return Err(BuildRejectionReason::RoadGraph(RoadGraphError::StalePlan));
                }
                *roads = staged_roads;
                *geometry = staged_geometry;
                return Ok(changes);
            }
            if before.zone == Default::default() && before.density == game_shared::ZoneDensity::Low
            {
                return Ok(Vec::new());
            }
            let mut tile = map
                .get_mut(request.position)
                .ok_or(BuildRejectionReason::RoadGraph(RoadGraphError::OutOfBounds))?;
            tile.zone = Default::default();
            tile.density = Default::default();
            Ok(vec![TileChanged {
                position: request.position,
                before,
                after: *tile,
            }])
        }
    }
}

fn for_each_segment_position(start: TileCoord, end: TileCoord, mut visit: impl FnMut(TileCoord)) {
    if start.x == end.x {
        for y in start.y.min(end.y)..=start.y.max(end.y) {
            visit(TileCoord { x: start.x, y });
        }
    } else if start.y == end.y {
        for x in start.x.min(end.x)..=start.x.max(end.x) {
            visit(TileCoord { x, y: start.y });
        }
    }
}

fn advance_simulation_time(
    mut game_time: ResMut<TimeResource>,
    fixed: Res<Time<Fixed>>,
    clock: Res<SimulationClockState>,
) {
    if game_time.paused || !clock.advances_game_time {
        return;
    }
    game_time.tick = game_time.tick.saturating_add(1);
    game_time.game_seconds += fixed.delta_secs_f64() * f64::from(game_time.speed_multiplier);
}

#[cfg(test)]
mod tests;
