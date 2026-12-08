use std::collections::VecDeque;

use bevy_app::{App, FixedUpdate, Plugin, Startup};
use bevy_ecs::{
    prelude::{MessageWriter, Res, ResMut, Resource, SystemSet},
    schedule::IntoScheduleConfigs,
};
use bevy_time::{Fixed, Time};
use game_shared::{
    AppConfig, BuildAction, BuildKind, BuildOutcome, BuildOutcomeStatus, BuildRejectionReason,
    BuildRequested, CityBudget, MapResource, RoadGraph, RoadGraphChanged, RoadGraphError,
    RoadSegmentRemovalRequested, RoadSegmentRequested, TileChanged, TileCoord, TimeResource,
};

/// Ordered FixedUpdate stages for the simulation tick.
///
/// Contract (stable for future demand/growth systems):
/// 1. [`SimulationFixedSet::ApplyCommands`] — drain the persistent FIFO command queue
///    and apply each command exactly once. Mutates authoritative world state and emits
///    output messages (`TileChanged`, `RoadGraphChanged`, `BuildOutcome`).
/// 2. [`SimulationFixedSet::AdvanceClock`] — advance `TimeResource` by one fixed step
///    when the clock is not paused and was configured with a valid tick rate.
///
/// Commands are never applied in Update. Client input enqueues into [`CommandQueue`]
/// during Update; the queue survives frames with zero FixedUpdate runs and is drained
/// only at the ApplyCommands boundary.
///
/// Bevy runs `RunFixedMainLoop` (FixedUpdate) **before** Update each frame. Input
/// collected in Update is therefore eligible for the **next** frame's fixed ticks,
/// not a FixedUpdate that already ran earlier in the same frame. If a frame runs N
/// fixed ticks, ApplyCommands drains once per tick with a length snapshot so
/// commands enqueued after the snapshot wait for a later tick.
///
/// Future demand/growth systems should be scheduled after AdvanceClock (or in a new
/// set ordered after it) so they observe the post-command world and the updated clock.
#[derive(SystemSet, Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum SimulationFixedSet {
    ApplyCommands,
    AdvanceClock,
}

#[derive(SystemSet, Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum SimulationStartupSet {
    InitializeWorld,
}

/// Typed authoritative construction command. Client input enqueues these; FixedUpdate applies them.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SimulationCommand {
    RoadSegment(RoadSegmentRequested),
    RoadRemoval(RoadSegmentRemovalRequested),
    Build(BuildRequested),
}

/// Persistent FIFO queue of construction commands owned by the simulation layer.
///
/// Commands survive Update frames that do not run FixedUpdate. Each command is applied
/// exactly once when drained in [`SimulationFixedSet::ApplyCommands`]. Order is strict
/// FIFO enqueue order.
///
/// ApplyCommands snapshots `len()` at the start of the tick and processes exactly that
/// many commands via `pop_front`, preserving the `VecDeque` allocation and capacity.
/// Commands enqueued during or after the snapshot wait for a later tick.
///
/// No capacity cap is enforced at this milestone: the only producers are local input
/// systems that enqueue a small number of construction intents per frame. A bound
/// would require an explicit `try_enqueue` / overflow policy; that is deferred until
/// multiplayer or automated producers exist.
#[derive(Resource, Debug, Default)]
pub struct CommandQueue {
    pending: VecDeque<SimulationCommand>,
}

impl CommandQueue {
    pub fn enqueue(&mut self, command: SimulationCommand) {
        self.pending.push_back(command);
    }

    pub fn enqueue_road_segment(&mut self, request: RoadSegmentRequested) {
        self.enqueue(SimulationCommand::RoadSegment(request));
    }

    pub fn enqueue_road_removal(&mut self, request: RoadSegmentRemovalRequested) {
        self.enqueue(SimulationCommand::RoadRemoval(request));
    }

    pub fn enqueue_build(&mut self, request: BuildRequested) {
        self.enqueue(SimulationCommand::Build(request));
    }

    pub fn len(&self) -> usize {
        self.pending.len()
    }

    pub fn is_empty(&self) -> bool {
        self.pending.is_empty()
    }

    /// Pop the next pending command without discarding queue capacity.
    fn pop_front(&mut self) -> Option<SimulationCommand> {
        self.pending.pop_front()
    }
}

/// Locked simulation clock policy after Startup.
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
            .init_resource::<CityBudget>()
            .init_resource::<TimeResource>()
            .init_resource::<CommandQueue>()
            .insert_resource(SimulationClockState {
                advances_game_time: true,
            })
            // Output messages for presentation. Request DTOs are enqueued into
            // CommandQueue directly; they are not registered as buffered messages.
            .add_message::<RoadGraphChanged>()
            .add_message::<BuildOutcome>()
            .add_message::<TileChanged>()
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
                advance_simulation_time.in_set(SimulationFixedSet::AdvanceClock),
            );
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
    if map.tiles.is_empty() {
        *map = MapResource::from_config(&config);
    }
}

fn process_command_queue(
    mut queue: ResMut<CommandQueue>,
    mut map: ResMut<MapResource>,
    mut roads: ResMut<RoadGraph>,
    mut budget: ResMut<CityBudget>,
    mut changes: MessageWriter<TileChanged>,
    mut graph_changes: MessageWriter<RoadGraphChanged>,
    mut outcomes: MessageWriter<BuildOutcome>,
) {
    // Snapshot length so commands enqueued during this drain wait for a later tick.
    // pop_front preserves VecDeque capacity (unlike mem::take).
    let batch_len = queue.len();
    for _ in 0..batch_len {
        let Some(command) = queue.pop_front() else {
            break;
        };
        match command {
            SimulationCommand::RoadSegment(request) => {
                apply_one_road_segment(
                    request,
                    &mut map,
                    &mut roads,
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
                    &mut changes,
                    &mut graph_changes,
                    &mut outcomes,
                );
            }
            SimulationCommand::Build(request) => {
                apply_one_build(
                    request,
                    &mut map,
                    &mut roads,
                    &mut changes,
                    &mut graph_changes,
                    &mut outcomes,
                );
            }
        }
    }
}

fn apply_one_road_segment(
    request: RoadSegmentRequested,
    map: &mut MapResource,
    roads: &mut RoadGraph,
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
    match apply_road_segment(map, roads, budget, request) {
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
    changes: &mut MessageWriter<TileChanged>,
    graph_changes: &mut MessageWriter<RoadGraphChanged>,
    outcomes: &mut MessageWriter<BuildOutcome>,
) {
    let action = BuildAction::RemoveRoadSegment {
        start: request.start,
        end: request.end,
    };
    match roads.remove_segment(map, request.start, request.end) {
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
        Err(error) => {
            outcomes.write(BuildOutcome {
                action,
                status: BuildOutcomeStatus::Rejected(BuildRejectionReason::RoadGraph(error)),
            });
        }
    }
}

fn apply_one_build(
    request: BuildRequested,
    map: &mut MapResource,
    roads: &mut RoadGraph,
    changes: &mut MessageWriter<TileChanged>,
    graph_changes: &mut MessageWriter<RoadGraphChanged>,
    outcomes: &mut MessageWriter<BuildOutcome>,
) {
    let clearing_road = request.kind == BuildKind::Clear
        && map.get(request.position).is_some_and(|tile| tile.has_road);
    let action = match request.kind {
        BuildKind::Road => BuildAction::PlaceRoadSegment {
            start: request.position,
            end: request.position,
            road_type: Default::default(),
        },
        BuildKind::Zone(kind) => BuildAction::PaintZone {
            position: request.position,
            kind,
        },
        BuildKind::Clear => BuildAction::ClearTile {
            position: request.position,
        },
    };

    match apply_build_request(map, roads, request) {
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
                    if map.get(neighbor).is_some() {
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

pub fn apply_road_segment(
    map: &mut MapResource,
    roads: &mut RoadGraph,
    budget: &mut CityBudget,
    request: RoadSegmentRequested,
) -> Result<(Vec<TileChanged>, i64), BuildRejectionReason> {
    let plan = roads
        .plan_segment(map, request.start, request.end, request.road_type)
        .map_err(BuildRejectionReason::RoadGraph)?;
    let cost = plan.cost_minor_units();
    if budget.available_minor_units < cost {
        return Err(BuildRejectionReason::InsufficientFunds);
    }
    let changes = roads.apply_segment(map, plan);
    budget.available_minor_units -= cost;
    Ok((changes, cost))
}

pub fn apply_build_request(
    map: &mut MapResource,
    roads: &mut RoadGraph,
    request: BuildRequested,
) -> Result<Vec<TileChanged>, BuildRejectionReason> {
    let before = *map
        .get(request.position)
        .ok_or(BuildRejectionReason::RoadGraph(RoadGraphError::OutOfBounds))?;
    match request.kind {
        BuildKind::Road => Err(BuildRejectionReason::InvalidRoadCommand),
        BuildKind::Zone(kind) => {
            if before.has_road {
                return Err(BuildRejectionReason::OccupiedByRoad);
            }
            if kind != Default::default() && !roads.has_road_frontage(request.position) {
                return Err(BuildRejectionReason::NoRoadAccess);
            }
            if before.zone == kind {
                return Ok(Vec::new());
            }
            let tile = map
                .get_mut(request.position)
                .ok_or(BuildRejectionReason::RoadGraph(RoadGraphError::OutOfBounds))?;
            tile.zone = kind;
            Ok(vec![TileChanged {
                position: request.position,
                before,
                after: *tile,
            }])
        }
        BuildKind::Clear => {
            if before.has_road {
                return roads
                    .remove_road_tile(map, request.position)
                    .map_err(BuildRejectionReason::RoadGraph);
            }
            if before.zone == Default::default() {
                return Ok(Vec::new());
            }
            let tile = map
                .get_mut(request.position)
                .ok_or(BuildRejectionReason::RoadGraph(RoadGraphError::OutOfBounds))?;
            tile.zone = Default::default();
            Ok(vec![TileChanged {
                position: request.position,
                before,
                after: *tile,
            }])
        }
    }
}

fn for_each_segment_position(
    start: TileCoord,
    end: TileCoord,
    mut visit: impl FnMut(TileCoord),
) {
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
